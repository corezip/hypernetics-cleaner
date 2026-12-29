//! Apps instaladas, su último uso y los restos que dejan en la Biblioteca.

use crate::guard::{Deny, Origin, Policy};
use crate::rules::{self, Item, Target};
use crate::scan::{self, Scan};
use crate::{disk, system};
use rayon::prelude::*;
use std::path::{Path, PathBuf};

pub const UNUSED_DAYS: u64 = 90;

/// Carpetas de `~/Library` donde las apps guardan datos con su identificador.
const BY_ID: [&str; 12] = [
    "Application Scripts",
    "Application Support",
    "Caches",
    "Containers",
    "Cookies",
    "Group Containers",
    "HTTPStorages",
    "LaunchAgents",
    "Logs",
    "Preferences",
    "Saved Application State",
    "WebKit",
];
/// Finales de identificador que no distinguen a una app.
const GENERIC: [&str; 9] = ["desktop", "macos", "client", "helper", "main", "editor", "browser", "electron", "installer"];
const BY_NAME: [&str; 3] = ["Application Support", "Caches", "Logs"];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Match {
    /// Lleva el identificador de la app.
    Id,
    /// Se parece, pero podría ser de otra app. Nunca se marca solo.
    Maybe,
    /// Es de la app, pero guarda documentos del usuario. Tampoco se marca solo.
    Documents,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Usage {
    Running,
    /// Días desde el último uso.
    Days(u64),
    Unknown,
}

#[derive(Clone, Debug, PartialEq)]
pub enum Status {
    Removable,
    /// Necesita contraseña de administrador.
    Admin,
    /// Trae su propio desinstalador, que quita más cosas.
    Uninstaller(PathBuf),
    /// No se puede quitar, con el motivo.
    Blocked(Deny),
}

#[derive(Clone, Debug, PartialEq)]
pub struct App {
    pub name: String,
    pub id: Option<String>,
    pub path: PathBuf,
    pub size: u64,
    pub usage: Usage,
    pub status: Status,
    pub leftovers: Vec<(Item, Match)>,
    /// Otra copia de la app, por la que sus datos se conservan.
    pub twin: Option<PathBuf>,
}

impl App {
    pub fn unused(&self) -> bool {
        matches!(self.usage, Usage::Days(d) if d > UNUSED_DAYS)
    }

    pub fn item(&self) -> Item {
        Item {
            label: self.name.clone(),
            size: self.size,
            target: Target::Path(self.path.clone(), Origin::App),
            owner: Some(self.id.clone().unwrap_or_else(|| self.name.clone())),
        }
    }

    /// Lo que se marca al elegirla: la app y los restos identificados con seguridad.
    pub fn all(&self) -> Vec<Item> {
        let sure = self.leftovers.iter().filter(|(_, m)| *m == Match::Id).map(|(i, _)| i.clone());
        std::iter::once(self.item()).chain(sure).collect()
    }
}

/// ¿Esta ruta, relativa a la carpeta personal, es un resto de la app?
pub fn matches(rel: &Path, id: &str, name: &str) -> Option<Match> {
    let parts: Vec<&str> = rel.iter().map(|p| p.to_str()).collect::<Option<_>>()?;
    let (dir, entry) = match parts[..] {
        ["Library", dir, entry] => (dir, entry),
        ["Library", "Preferences", "ByHost", entry] => ("Preferences", entry),
        _ => return None,
    };
    let (entry, id, name) = (entry.to_lowercase(), id.to_lowercase(), name.to_lowercase());
    if BY_ID.contains(&dir) && specific(&id) {
        // Los grupos llevan delante el equipo de desarrollo o «group».
        let entry = match entry.split_once('.') {
            Some((team, rest)) if dir == "Group Containers" && (team == "group" || team.len() == 10) => rest,
            _ => &entry,
        };
        // Un grupo existe para compartir datos entre apps: nunca es seguro que sea solo de esta.
        let sure = if dir == "Group Containers" { Match::Maybe } else { Match::Id };
        if entry == id {
            return Some(sure);
        }
        if let Some(rest) = entry.strip_prefix(&id).and_then(|r| r.strip_prefix('.')) {
            return Some(if own_suffix(rest) { sure } else { Match::Maybe });
        }
    }
    let last = id.rsplit('.').next().unwrap_or("");
    let alias = specific(&id) && last.len() >= 4 && !GENERIC.contains(&last) && entry == last;
    (BY_NAME.contains(&dir) && (alias || name.chars().count() >= 3 && entry == name)).then_some(Match::Maybe)
}

/// Finales que macOS y los actualizadores añaden al identificador. Cualquier otro
/// puede ser un producto distinto: `com.google.Chrome.for.testing` no es Chrome.
fn own_suffix(rest: &str) -> bool {
    let rest = rest.strip_prefix("shipit").map_or(rest, |r| r.strip_prefix('.').unwrap_or(r));
    let uuid = |s: &str| s.len() == 36 && s.chars().all(|c| c == '-' || c.is_ascii_hexdigit());
    ["", "plist", "savedstate", "binarycookies"].contains(&rest) || rest.strip_suffix(".plist").is_some_and(uuid)
}

/// Un identificador demasiado corto o de Apple alcanzaría datos ajenos.
fn specific(id: &str) -> bool {
    id.split('.').filter(|p| !p.is_empty()).count() >= 2 && id.len() >= 6 && !id.starts_with("com.apple.")
}

struct Found {
    path: PathBuf,
    name: String,
    id: Option<String>,
}

/// Busca en cada raíz y en sus subcarpetas directas.
fn installed(policy: &Policy) -> Vec<Found> {
    let mut out = vec![];
    for root in policy.app_roots() {
        for path in rules::children(root) {
            if is_app(&path) {
                out.push(path);
            } else if path.is_dir() && !path.is_symlink() {
                out.extend(rules::children(&path).into_iter().filter(|p| is_app(p)));
            }
        }
    }
    out.into_iter()
        .filter(|p| !p.is_symlink())
        .filter_map(|path| {
            let name = path.file_stem()?.to_str()?.to_owned();
            Some(Found { id: system::bundle_id(&path), name, path })
        })
        .collect()
}

pub fn is_app(path: &Path) -> bool {
    path.extension().is_some_and(|e| e.eq_ignore_ascii_case("app"))
}

fn is_uninstaller(name: &str) -> bool {
    let n = name.to_lowercase();
    n.contains("uninstall") || n.contains("desinstal") || n.contains("maintenancetool")
}

/// Desinstalador propio: junto a la app en su carpeta, o con su nombre si está suelta.
pub fn uninstaller(app: &Path, roots: &[PathBuf]) -> Option<PathBuf> {
    let (dir, name) = (app.parent()?, app.file_stem()?.to_str()?.to_lowercase());
    let loose = roots.iter().any(|r| r == dir);
    rules::children(dir).into_iter().find(|p| {
        let n = p.file_stem().unwrap_or_default().to_string_lossy().to_lowercase();
        p != app && is_app(p) && is_uninstaller(&n) && (!loose || n.contains(&name))
    })
}

/// Busca otra copia instalada de la app, también fuera de las carpetas de apps.
pub fn other_copy(policy: &Policy, app: &Path, id: &str, name: &str) -> Option<PathBuf> {
    let near = installed(policy).into_iter().filter(|f| match &f.id {
        Some(x) if !id.is_empty() => x.eq_ignore_ascii_case(id),
        _ => id.is_empty() && f.name.eq_ignore_ascii_case(name),
    });
    let known = if id.is_empty() { vec![] } else { system::apps_with_id(id) };
    // Los actualizadores dejan copias en las cachés, y la Papelera no cuenta.
    let caches = policy.home().join("Library/Caches");
    near.map(|f| f.path)
        .chain(known)
        .find(|p| p != app && p.exists() && !p.starts_with(&caches) && !p.iter().any(|c| c == ".Trash" || c == ".Trashes"))
}

pub fn find(policy: &Policy, scan: Option<&Scan>) -> Vec<App> {
    find_with(policy, scan, &system::running(), rules::spotlight_dates)
}

fn find_with(policy: &Policy, scan: Option<&Scan>, running: &[String], last_used: impl Fn(&[PathBuf]) -> rules::LastUsed) -> Vec<App> {
    let found = installed(policy);
    let paths: Vec<PathBuf> = found.iter().map(|f| f.path.clone()).collect();
    let dates = last_used(&paths).filter(|d| d.len() == paths.len()).unwrap_or_else(|| vec![None; paths.len()]);
    let size = |p: &Path| scan.and_then(|s| s.find(p)).map_or_else(|| scan::measure(p), |n| n.size);
    let library = entries(policy.home());
    let mut apps: Vec<App> = found
        .par_iter()
        .zip(dates)
        .filter(|(f, _)| !is_uninstaller(&f.name))
        .map(|(f, date)| {
            let status = match policy.plausible(&f.path, &Origin::App) {
                Ok(()) => Status::Removable,
                Err(Deny::Admin) => Status::Admin,
                Err(Deny::Uninstaller) => Status::Uninstaller(uninstaller(&f.path, policy.app_roots()).unwrap_or(f.path.clone())),
                Err(d) => Status::Blocked(d),
            };
            let twin = other_copy(policy, &f.path, f.id.as_deref().unwrap_or(""), &f.name);
            let usage = match date {
                _ if system::is_running_app(running, &f.path) || f.id.as_ref().is_some_and(|id| system::is_running(running, id)) => Usage::Running,
                Some(at) => Usage::Days(disk::now().saturating_sub(at) / 86_400),
                None => Usage::Unknown,
            };
            let mut leftovers: Vec<(Item, Match)> = if status == Status::Removable && twin.is_none() {
                leftovers(f, &found, &library, policy)
                    .into_iter()
                    .map(|(path, m)| {
                        let origin = Origin::Leftover {
                            app: f.path.clone(),
                            id: f.id.clone().unwrap_or_default(),
                            name: f.name.clone(),
                        };
                        let rel = path.strip_prefix(policy.home()).unwrap_or(&path);
                        let item = Item {
                            label: format!("~/{}", rel.display()),
                            size: size(&path),
                            target: Target::Path(path.clone(), origin),
                            owner: f.id.clone(),
                        };
                        let m = if m == Match::Id && has_documents(&path) { Match::Documents } else { m };
                        (item, m)
                    })
                    .collect()
            } else {
                vec![]
            };
            leftovers.sort_by_key(|(i, m)| (*m != Match::Id, std::cmp::Reverse(i.size)));
            App { name: f.name.clone(), id: f.id.clone(), size: size(&f.path), path: f.path.clone(), usage, status, leftovers, twin }
        })
        .collect();
    apps.sort_by_key(|a| (!a.unused(), std::cmp::Reverse(a.size)));
    apps
}

/// ¿El contenedor de la app guarda archivos en su carpeta Documentos?
fn has_documents(container: &Path) -> bool {
    rules::children(&container.join("Data/Documents"))
        .iter()
        .any(|p| !p.is_symlink() && p.file_name().is_some_and(|n| !n.to_string_lossy().starts_with('.')))
}

/// Todo lo que podría ser un resto, sin decidir de quién.
fn entries(home: &Path) -> Vec<PathBuf> {
    let lib = home.join("Library");
    let mut out: Vec<PathBuf> = BY_ID.iter().flat_map(|d| rules::children(&lib.join(d))).collect();
    out.extend(rules::children(&lib.join("Preferences/ByHost")));
    out
}

fn leftovers(app: &Found, all: &[Found], library: &[PathBuf], policy: &Policy) -> Vec<(PathBuf, Match)> {
    let id = app.id.as_deref().unwrap_or("");
    let others: Vec<&Found> = all.iter().filter(|o| o.path != app.path).collect();
    library
        .iter()
        .filter_map(|p| {
            let rel = p.strip_prefix(policy.home()).ok()?;
            let m = matches(rel, id, &app.name)?;
            // Si otra app instalada encaja igual o mejor, no es de esta.
            let taken = others.iter().any(|o| {
                let oid = o.id.as_deref().unwrap_or("");
                match matches(rel, oid, &o.name) {
                    Some(Match::Id | Match::Documents) => m == Match::Maybe || oid.len() > id.len(),
                    Some(Match::Maybe) => m == Match::Maybe,
                    None => false,
                }
            });
            let origin = Origin::Leftover { app: app.path.clone(), id: id.into(), name: app.name.clone() };
            (!taken && policy.plausible(p, &origin).is_ok()).then(|| (p.clone(), m))
        })
        .collect()
}

#[cfg(test)]
pub mod tests {
    use super::*;
    use std::fs;

    pub fn make_app(home: &Path, rel: &str, id: &str) -> PathBuf {
        let app = home.join(rel);
        fs::create_dir_all(app.join("Contents")).unwrap();
        let plist = format!(
            r#"<?xml version="1.0" encoding="UTF-8"?><!DOCTYPE plist PUBLIC "-//Apple//DTD PLIST 1.0//EN" "http://www.apple.com/DTDs/PropertyList-1.0.dtd"><plist version="1.0"><dict><key>CFBundleIdentifier</key><string>{id}</string></dict></plist>"#
        );
        fs::write(app.join("Contents/Info.plist"), plist).unwrap();
        app
    }

    fn home() -> (tempfile::TempDir, PathBuf, Policy) {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let policy = Policy::for_tests(&home);
        (t, home, policy)
    }

    fn put(home: &Path, rel: &str) {
        let p = home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, "x").unwrap();
    }

    fn labels(a: &App) -> Vec<(&str, Match)> {
        let mut v: Vec<_> = a.leftovers.iter().map(|(i, m)| (i.label.as_str(), *m)).collect();
        v.sort_by_key(|x| x.0);
        v
    }

    #[test]
    fn matching_is_strict() {
        let m = |rel: &str| matches(Path::new(rel), "com.foo.Bar", "Bar");
        for yes in [
            "Library/Caches/com.foo.bar",
            "Library/Caches/com.foo.Bar.ShipIt",
            "Library/Preferences/com.foo.Bar.plist",
            "Library/Preferences/ByHost/com.foo.Bar.ShipIt.9E3D8D4F-6DE4-5003-8E37-AE1551B00DA6.plist",
            "Library/Saved Application State/com.foo.Bar.savedState",
        ] {
            assert_eq!(m(yes), Some(Match::Id), "{yes}");
        }
        for maybe in [
            "Library/Group Containers/ABCDE12345.com.foo.Bar",
            "Library/Group Containers/group.com.foo.Bar.shared",
            "Library/Preferences/com.foo.Bar.for.testing.plist",
            "Library/Caches/com.foo.Bar.canary",
            "Library/Application Support/bar",
        ] {
            assert_eq!(m(maybe), Some(Match::Maybe), "{maybe}");
        }
        let obs = |rel: &str| matches(Path::new(rel), "com.obsproject.obs-studio", "OBS");
        assert_eq!(obs("Library/Application Support/obs-studio"), Some(Match::Maybe));
        assert_eq!(matches(Path::new("Library/Application Support/Desktop"), "com.foo.desktop", "Foo"), None);
        assert_eq!(m("Library/Application Support/Bar"), Some(Match::Maybe));
        for no in [
            "Library/Caches/com.foo.Barista",
            "Library/Caches/com.foo",
            "Library/Caches",
            "Library/Preferences/Bar",
            "Library/Application Support/Bar/datos",
            "Library/Keychains/com.foo.Bar",
            "Documents/com.foo.Bar",
            "Library/Group Containers/otro.com.foo.Bar",
        ] {
            assert_eq!(m(no), None, "{no}");
        }
        assert_eq!(matches(Path::new("Library/Preferences/com.apple.finder.plist"), "com.apple.finder", "x"), None);
        assert_eq!(matches(Path::new("Library/Caches/com.foo.Bar"), "com", "x"), None);
        assert_eq!(matches(Path::new("Library/Caches/x"), "", "x"), None);
    }

    #[test]
    fn finds_leftovers_and_respects_other_apps() {
        let (_t, home, policy) = home();
        make_app(&home, "Applications/Bar.app", "com.foo.Bar");
        make_app(&home, "Applications/Bar Beta.app", "com.foo.Bar.beta");
        for f in ["Caches/com.foo.Bar/x", "Caches/com.foo.Bar.beta/x", "Application Support/Bar/x", "Preferences/com.foo.Bar.plist"] {
            put(&home, &format!("Library/{f}"));
        }
        let apps = find_with(&policy, None, &[], |_| None);
        let get = |n: &str| apps.iter().find(|a| a.name == n).unwrap();
        assert_eq!(labels(get("Bar")), [
            ("~/Library/Application Support/Bar", Match::Maybe),
            ("~/Library/Caches/com.foo.Bar", Match::Id),
            ("~/Library/Preferences/com.foo.Bar.plist", Match::Id),
        ]);
        assert_eq!(labels(get("Bar Beta")), [("~/Library/Caches/com.foo.Bar.beta", Match::Id)]);
        // «Quitar todo» no incluye lo dudoso.
        assert_eq!(get("Bar").all().len(), 3);
    }

    #[test]
    fn second_copy_keeps_data() {
        let (_t, home, policy) = home();
        make_app(&home, "Applications/Bar.app", "com.foo.Bar");
        make_app(&home, "Applications/Viejas/Bar.app", "com.foo.Bar");
        put(&home, "Library/Caches/com.foo.Bar/x");
        let apps = find_with(&policy, None, &[], |_| None);
        assert_eq!(apps.len(), 2);
        assert!(apps.iter().all(|a| a.leftovers.is_empty() && a.twin.is_some()));
    }

    #[test]
    fn documents_are_not_selected_with_the_app() {
        let (_t, home, policy) = home();
        make_app(&home, "Applications/Bar.app", "com.foo.Bar");
        put(&home, "Library/Containers/com.foo.Bar/Data/Documents/Linux.utm/disco");
        let apps = find_with(&policy, None, &[], |_| None);
        assert_eq!(apps[0].leftovers[0].1, Match::Documents);
        assert_eq!(apps[0].all().len(), 1);
    }

    #[test]
    fn helpers_and_loose_uninstallers_count() {
        let (_t, home, policy) = home();
        let a = make_app(&home, "Applications/Aaa.app", "com.foo.a1");
        make_app(&home, "Applications/Bbb.app", "com.foo.b1");
        make_app(&home, "Applications/Ccc.app", "com.foo.c1");
        make_app(&home, "Applications/Uninstall Ccc.app", "com.foo.u1");
        let running = [a.to_string_lossy().to_lowercase(), "com.foo.b1.helper".into()];
        let apps = find_with(&policy, None, &running, |_| None);
        let get = |n: &str| apps.iter().find(|a| a.name == n).unwrap();
        assert!(get("Aaa").usage == Usage::Running && get("Bbb").usage == Usage::Running);
        assert!(matches!(get("Ccc").status, Status::Uninstaller(_)));
        assert_eq!(get("Aaa").status, Status::Removable);
    }

    #[test]
    fn usage_and_status() {
        let (_t, home, policy) = home();
        make_app(&home, "Applications/A.app", "com.foo.a1");
        make_app(&home, "Applications/B.app", "com.foo.b1");
        make_app(&home, "Applications/C.app", "com.apple.c1");
        make_app(&home, "Applications/Suite/D.app", "com.foo.d1");
        make_app(&home, "Applications/Suite/Uninstall D.app", "com.foo.u1");
        let old = disk::now() - 100 * 86_400;
        let apps = find_with(&policy, None, &["com.foo.b1".into()], |p| {
            Some(p.iter().map(|p| (!p.ends_with("Suite/D.app")).then_some(old)).collect())
        });
        let get = |n: &str| apps.iter().find(|a| a.name == n).unwrap();
        assert!(get("A").unused() && get("A").status == Status::Removable);
        assert_eq!(get("B").usage, Usage::Running);
        assert_eq!(get("C").status, Status::Blocked(Deny::AppleApp));
        assert!(matches!(get("D").status, Status::Uninstaller(_)));
        assert!(get("D").usage == Usage::Unknown && !get("D").unused());
        assert_eq!(apps.len(), 4);
    }
}
