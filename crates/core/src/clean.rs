//! Único lugar desde el que se borra algo.

use crate::disk;
use crate::guard::{Deny, Identity, Origin, Policy};
use crate::{apps, dups};
use crate::rules::{self, Action, Item, Target};
use crate::scan;
use crate::system::{is_running, is_running_app};
use serde::{Deserialize, Serialize};
use std::fs;
use std::io::Write;
use std::path::{Path, PathBuf};

pub trait System: Sync {
    fn trash(&self, path: &Path) -> Result<(), String>;
    fn act(&self, action: &Action) -> Result<(), String>;
    fn running(&self) -> Vec<String>;
}

#[derive(Clone, Debug, PartialEq)]
pub enum Step {
    Trash { path: PathBuf, origin: Origin, id: Identity },
    Action(Action),
}

/// Elemento ya validado y mostrado al usuario.
#[derive(Clone, Debug, PartialEq)]
pub struct Prepared {
    pub label: String,
    /// Medido al preparar la revisión; `None` si no se puede saber.
    pub size: Option<u64>,
    pub owner: Option<String>,
    pub step: Step,
}

impl Prepared {
    fn path(&self) -> Option<&PathBuf> {
        match &self.step {
            Step::Trash { path, .. } => Some(path),
            Step::Action(_) => None,
        }
    }

    pub fn permanent(&self) -> bool {
        matches!(self.step, Step::Action(_))
    }

    /// Lo que el usuario debe saber antes de confirmar.
    pub fn warning(&self) -> Option<&'static str> {
        match &self.step {
            Step::Action(Action::EmptyTrash) => Some(
                "Elimina todo el contenido de la Papelera: también lo que ya estaba y lo de discos externos conectados.",
            ),
            Step::Action(Action::DockerImage { .. }) => Some("Si la creaste tú, tendrás que volver a construirla."),
            _ => None,
        }
    }

    pub fn describe(&self) -> String {
        match &self.step {
            Step::Trash { path, .. } => path.display().to_string(),
            Step::Action(_) => self.label.clone(),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct Entry {
    pub at: u64,
    pub what: String,
    pub size: u64,
    pub method: String,
    pub error: Option<String>,
}

#[derive(Clone, Debug, Default, PartialEq)]
pub struct Report {
    pub done: Vec<Entry>,
    pub skipped: Vec<(String, String)>,
    pub failed: Vec<(String, String)>,
    /// El historial no se pudo guardar.
    pub history_error: Option<String>,
}

/// Valida la selección. Lo que queda dentro de otra carpeta elegida se une a ella.
pub fn prepare(policy: &Policy, items: Vec<Item>) -> (Vec<Prepared>, Vec<(String, String)>) {
    let (mut ok, mut rejected) = (vec![], vec![]);
    for Item { label, size, target, owner } in items {
        let step = match target {
            Target::Info => continue,
            Target::Action(a) => {
                let size = if a == Action::EmptyTrash { rules::trash_size(policy) } else { Some(size) };
                ok.push(Prepared { label, size, owner, step: Step::Action(a) });
                continue;
            }
            Target::Path(path, origin) => match policy.check(&path, &origin) {
                Ok(id) => Step::Trash { path, origin, id },
                Err(d) => {
                    rejected.push((path.display().to_string(), d.reason().to_owned()));
                    continue;
                }
            },
        };
        // El análisis puede ser antiguo: se vuelve a medir.
        let size = match &step {
            // Una copia puede compartir su espacio con otras: medirla sola lo exagera.
            Step::Trash { path, origin: Origin::Duplicate { .. }, .. } => Some(size.min(scan::measure(path))),
            Step::Trash { path, .. } => Some(scan::measure(path)),
            Step::Action(_) => None,
        };
        ok.push(Prepared { label, size, owner, step });
    }
    // Si el mismo archivo llega por dos vías, manda la que garantiza otra copia.
    ok.sort_by_key(|p| !matches!(&p.step, Step::Trash { origin: Origin::Duplicate { .. }, .. }));
    let paths: Vec<PathBuf> = ok.iter().filter_map(|p| p.path().cloned()).collect();
    let going: Vec<PathBuf> = ok
        .iter()
        .filter_map(|p| match &p.step {
            Step::Trash { path, origin: Origin::App, .. } => Some(path.clone()),
            _ => None,
        })
        .collect();
    // Copias que no se pueden tocar, por ninguna vía: ni sueltas ni con su carpeta.
    let mut veto: Vec<(PathBuf, Deny)> = vec![];
    for p in &ok {
        if let Step::Trash { path, origin: Origin::Duplicate { keep }, .. } = &p.step {
            if !solid(keep) {
                veto.push((path.clone(), Deny::KeeperGone));
            } else if paths.iter().any(|q| keep.starts_with(q)) {
                veto.push((path.clone(), Deny::LastCopy));
            }
        }
    }
    let mut left: Vec<Prepared> = vec![];
    for p in ok {
        let denied = match &p.step {
            Step::Trash { path, origin, .. } => match (veto.iter().find(|(v, _)| v.starts_with(path)), origin) {
                (Some((_, d)), _) => Some(*d),
                (None, Origin::Leftover { app, id, name }) => {
                    // Solo se van con su app, y si no queda otra copia que use los datos.
                    let used = !going.contains(app) || apps::other_copy(policy, app, id, name).is_some();
                    used.then_some(Deny::StillInstalled)
                }
                _ => None,
            },
            Step::Action(_) => None,
        };
        match denied {
            Some(d) => {
                let row = (p.describe(), d.reason().to_owned());
                if !rejected.contains(&row) {
                    rejected.push(row);
                }
            }
            None => left.push(p),
        }
    }
    let paths: Vec<PathBuf> = left.iter().filter_map(|p| p.path().cloned()).collect();
    // Una caché puede llegar también por su regla, que no exige quitar la app.
    rejected.retain(|(what, _)| !paths.iter().any(|p| p.display().to_string() == *what));
    let mut kept: Vec<Prepared> = vec![];
    for p in left {
        let nested = p.path().is_some_and(|path| paths.iter().any(|q| path != q && path.starts_with(q)));
        if !nested && !kept.iter().any(|k| same(&k.step, &p.step)) {
            kept.push(p);
        }
    }
    kept.sort_by(|a, b| a.permanent().cmp(&b.permanent()).then(b.size.cmp(&a.size)));
    (kept, rejected)
}

/// ¿La copia que se conserva es un archivo real, sin enlaces en su ruta?
fn solid(keep: &Path) -> bool {
    keep.is_file() && fs::canonicalize(keep).is_ok_and(|real| real == keep)
}

fn same(a: &Step, b: &Step) -> bool {
    match (a, b) {
        (Step::Trash { path: a, .. }, Step::Trash { path: b, .. }) => a == b,
        _ => a == b,
    }
}

/// Ejecuta la limpieza. Un fallo no detiene el resto.
pub fn run(policy: &Policy, items: &[Prepared], system: &dyn System, history: &Path, step: &dyn Fn(usize)) -> Report {
    let mut report = Report::default();
    let mut running = system.running();
    let mut trash_unsafe = false;
    let mut removed: Vec<&PathBuf> = vec![];
    // La Papelera se vacía primero: así lo que se mueva ahora sigue siendo recuperable.
    let mut order: Vec<&Prepared> = items.iter().collect();
    // Las apps van antes que sus datos, que solo se tocan si la app ya no está.
    order.sort_by_key(|p| match &p.step {
        Step::Action(Action::EmptyTrash) => 0,
        Step::Trash { origin: Origin::App, .. } => 1,
        _ => 2,
    });
    for (n, item) in order.into_iter().enumerate() {
        step(n);
        let what = item.describe();
        if let Some(owner) = item.owner.as_ref().filter(|o| is_running(&running, o)) {
            report.skipped.push((what, format!("{owner} está abierto. Ciérralo e inténtalo de nuevo.")));
            continue;
        }
        if let Step::Trash { path: app, origin: Origin::App, .. } | Step::Trash { origin: Origin::Leftover { app, .. }, .. } = &item.step
            && is_running_app(&running, app)
        {
            report.skipped.push((what, "Alguna parte de la app está abierta. Ciérrala e inténtalo de nuevo.".into()));
            continue;
        }
        let (result, method) = match &item.step {
            Step::Trash { path, origin, id } => match policy.check(path, origin) {
                Err(d) => {
                    report.skipped.push((what, d.reason().to_owned()));
                    continue;
                }
                Ok(now) if now != *id => {
                    report.skipped.push((what, "Cambió después de la revisión.".into()));
                    continue;
                }
                Ok(_) if trash_unsafe => {
                    report.skipped.push((what, "No se pudo confirmar el vaciado de la Papelera, y podría borrarse para siempre.".into()));
                    continue;
                }
                Ok(_) => {
                    let problem = match origin {
                        Origin::Leftover { app, id, name }
                            if !removed.contains(&app) || app.exists() || apps::other_copy(policy, app, id, name).is_some() =>
                        {
                            Some(Deny::StillInstalled.reason())
                        }
                        Origin::Duplicate { keep } if !solid(keep) || !dups::identical(path, keep) => Some("La copia que se conserva cambió o ya no está."),
                        _ => None,
                    };
                    if let Some(why) = problem {
                        report.skipped.push((what, why.into()));
                        continue;
                    }
                    let result = system.trash(path);
                    if result.is_ok() && *origin == Origin::App {
                        removed.push(path);
                    }
                    (result, "Papelera")
                }
            },
            Step::Action(a) => {
                let result = system.act(a);
                if *a == Action::EmptyTrash {
                    // Finder puede seguir vaciándola aunque aquí conste un error.
                    trash_unsafe = result.is_err();
                    running = system.running();
                }
                (result, "Permanente")
            }
        };
        let entry = Entry { at: disk::now(), what, size: item.size.unwrap_or(0), method: method.into(), error: result.err() };
        if let Err(e) = append(history, &entry) {
            report.history_error = Some(e.to_string());
        }
        match entry.error.clone() {
            Some(e) => report.failed.push((entry.what, e)),
            None => report.done.push(entry),
        }
    }
    report
}

fn append(file: &Path, entry: &Entry) -> std::io::Result<()> {
    if let Some(dir) = file.parent() {
        fs::create_dir_all(dir)?;
    }
    let mut line = serde_json::to_vec(entry)?;
    line.push(b'\n');
    fs::File::options().create(true).append(true).open(file)?.write_all(&line)
}

/// Del más reciente al más antiguo.
pub fn history(file: &Path) -> Vec<Entry> {
    let text = fs::read_to_string(file).unwrap_or_default();
    text.lines().rev().filter_map(|l| serde_json::from_str(l).ok()).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    #[derive(Default)]
    struct Fake {
        log: Mutex<Vec<String>>,
        running: Vec<String>,
        broken: bool,
    }

    impl System for Fake {
        fn trash(&self, path: &Path) -> Result<(), String> {
            let name = path.file_name().unwrap().to_str().unwrap();
            if name.starts_with("falla") {
                return Err("sin permiso".into());
            }
            self.log.lock().unwrap().push(name.into());
            if path.is_dir() { fs::remove_dir_all(path) } else { fs::remove_file(path) }.map_err(|e| e.to_string())
        }
        fn act(&self, a: &Action) -> Result<(), String> {
            self.log.lock().unwrap().push(format!("{a:?}"));
            if self.broken { Err("Finder no respondió a tiempo.".into()) } else { Ok(()) }
        }
        fn running(&self) -> Vec<String> {
            self.running.clone()
        }
    }

    struct Env {
        _t: tempfile::TempDir,
        home: PathBuf,
        policy: Policy,
        sys: Fake,
    }

    impl Env {
        fn new() -> Env {
            let t = tempfile::tempdir().unwrap();
            let home = fs::canonicalize(t.path()).unwrap();
            Env { policy: Policy::new(&home, false).unwrap(), home, _t: t, sys: Fake::default() }
        }
        fn item(&self, rel: &str) -> Item {
            let p = self.home.join(rel);
            if !p.exists() {
                fs::create_dir_all(p.parent().unwrap()).unwrap();
                fs::write(&p, "x").unwrap();
            }
            Item { label: rel.into(), size: 10, target: Target::Path(p, Origin::Manual), owner: None }
        }
        fn hist(&self) -> PathBuf {
            self.home.join("Library/h.jsonl")
        }
        fn run(&self, p: &[Prepared]) -> Report {
            run(&self.policy, p, &self.sys, &self.hist(), &|_| {})
        }
        fn log(&self) -> Vec<String> {
            self.sys.log.lock().unwrap().clone()
        }
    }

    #[test]
    fn failure_does_not_stop_and_history_is_kept() {
        let e = Env::new();
        let (p, r) = prepare(&e.policy, vec![e.item("Downloads/falla"), e.item("Downloads/b")]);
        assert!(r.is_empty());
        let rep = e.run(&p);
        assert_eq!((rep.done.len(), rep.failed.len()), (1, 1));
        assert!(!e.home.join("Downloads/b").exists() && e.home.join("Downloads/falla").exists());
        let h = history(&e.hist());
        assert_eq!(h.len(), 2);
        assert_eq!(h[0].what, e.home.join("Downloads/b").display().to_string());
        assert_eq!((h[0].size, h[0].method.as_str(), h[0].at > 0), (4096, "Papelera", true));
        assert_eq!(h[1].error.as_deref(), Some("sin permiso"));
    }

    #[test]
    fn replaced_file_is_skipped() {
        let e = Env::new();
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/a")]);
        fs::write(e.home.join("Downloads/nuevo"), "importante").unwrap();
        fs::rename(e.home.join("Downloads/nuevo"), e.home.join("Downloads/a")).unwrap();
        let rep = e.run(&p);
        assert_eq!(rep.skipped.len(), 1);
        assert!(e.home.join("Downloads/a").exists() && e.log().is_empty());
    }

    #[test]
    fn path_swapped_for_symlink_is_skipped() {
        let e = Env::new();
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/d/a")]);
        fs::rename(e.home.join("Downloads/d"), e.home.join("Downloads/e")).unwrap();
        std::os::unix::fs::symlink(e.home.join("Downloads/e"), e.home.join("Downloads/d")).unwrap();
        assert_eq!(e.run(&p).skipped.len(), 1);
        assert!(e.home.join("Downloads/e/a").exists());
    }

    #[test]
    fn repo_created_after_review_is_kept() {
        let e = Env::new();
        e.item("Downloads/d/a");
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/d")]);
        fs::create_dir(e.home.join("Downloads/d/.git")).unwrap();
        assert_eq!(e.run(&p).skipped.len(), 1);
        assert!(e.home.join("Downloads/d/a").exists());
    }

    #[test]
    fn nested_and_repeated_items_count_once() {
        let e = Env::new();
        let inner = e.item("Downloads/d/a");
        let outer = e.item("Downloads/d");
        let sibling = e.item("Downloads/d2");
        let (p, _) = prepare(&e.policy, vec![inner, outer.clone(), outer, sibling]);
        assert_eq!(p.len(), 2);
        assert_eq!(e.run(&p).done.len(), 2);
    }

    fn dup(path: &Path, keep: &Path) -> Item {
        let target = Target::Path(path.into(), Origin::Duplicate { keep: keep.into() });
        Item { label: "d".into(), size: 1, target, owner: None }
    }

    #[test]
    fn duplicates_always_leave_one_copy() {
        let e = Env::new();
        let put = |n: &str, text: &str| {
            let p = e.home.join("Downloads").join(n);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, text).unwrap();
            p
        };
        let (a, b, c) = (put("a", "igual"), put("b", "igual"), put("c/c", "igual"));
        // La copia conservada también está elegida, directamente o por su carpeta.
        let (p, r) = prepare(&e.policy, vec![dup(&a, &b), e.item("Downloads/b")]);
        assert_eq!((p.len(), r.len()), (1, 1));
        let (p, r) = prepare(&e.policy, vec![dup(&a, &c), e.item("Downloads/c")]);
        assert_eq!((p.len(), r.len()), (1, 1));
        // Dos copias que se señalan entre sí.
        assert!(prepare(&e.policy, vec![dup(&a, &b), dup(&b, &a)]).0.is_empty());
        // Elegido por dos vías: se comprueba como duplicado.
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/a"), dup(&a, &b)]);
        assert!(p.len() == 1 && matches!(&p[0].step, Step::Trash { origin: Origin::Duplicate { .. }, .. }));
        // La conservada cambia después de revisar.
        fs::write(&b, "otro!").unwrap();
        assert_eq!(e.run(&p).skipped.len(), 1);
        fs::remove_file(&b).unwrap();
        assert_eq!(e.run(&p).skipped.len(), 1);
        fs::write(&b, "igual").unwrap();
        assert_eq!(e.run(&p).done.len(), 1);
        assert!(!a.exists() && b.exists());
    }

    #[test]
    fn a_kept_copy_wins_over_any_other_selection() {
        let e = Env::new();
        let dir = e.home.join("Downloads/d");
        fs::create_dir_all(&dir).unwrap();
        let (a, b) = (dir.join("a.dmg"), dir.join("b.dmg"));
        fs::write(&a, "igual").unwrap();
        fs::write(&b, "igual").unwrap();
        // Ambas elegidas a mano y una, además, como duplicado.
        let (p, r) = prepare(&e.policy, vec![e.item("Downloads/d/a.dmg"), e.item("Downloads/d/b.dmg"), dup(&b, &a)]);
        assert_eq!((p.len(), r.len()), (1, 1));
        e.run(&p);
        assert!(!a.exists() && b.exists());
        // La carpeta con las dos copias.
        fs::write(&a, "igual").unwrap();
        let (p, r) = prepare(&e.policy, vec![e.item("Downloads/d"), dup(&b, &a)]);
        assert_eq!((p.len(), r.len()), (0, 2));
        // La conservada ya no está.
        fs::remove_file(&a).unwrap();
        assert!(prepare(&e.policy, vec![dup(&b, &a)]).0.is_empty());
    }

    #[test]
    fn kept_copy_behind_a_link_is_rejected() {
        let e = Env::new();
        fs::create_dir_all(e.home.join("Datos")).unwrap();
        fs::create_dir_all(e.home.join("Downloads")).unwrap();
        fs::write(e.home.join("Datos/a"), "igual").unwrap();
        fs::write(e.home.join("Downloads/a"), "igual").unwrap();
        std::os::unix::fs::symlink(e.home.join("Datos"), e.home.join("Enlace")).unwrap();
        let d = dup(&e.home.join("Downloads/a"), &e.home.join("Enlace/a"));
        let (p, _) = prepare(&e.policy, vec![d, e.item("Datos")]);
        e.run(&p);
        assert!(e.home.join("Downloads/a").exists());
    }

    #[test]
    fn app_data_stays_while_another_copy_exists() {
        use crate::apps::tests::make_app;
        let mut e = Env::new();
        e.policy = Policy::for_tests(&e.home);
        let app = make_app(&e.home, "Applications/A.app", "com.foo.x2");
        let data = e.home.join("Library/Preferences/com.foo.x2.plist");
        fs::create_dir_all(data.parent().unwrap()).unwrap();
        fs::write(&data, "x").unwrap();
        let item = |p: &Path, o| Item { label: "x".into(), size: 1, target: Target::Path(p.into(), o), owner: None };
        let all = vec![
            item(&app, Origin::App),
            item(&data, Origin::Leftover { app: app.clone(), id: "com.foo.x2".into(), name: "A".into() }),
        ];
        let (p, _) = prepare(&e.policy, all.clone());
        assert_eq!(p.len(), 2);
        // Aparece otra copia entre la revisión y la limpieza.
        let twin = make_app(&e.home, "Applications/Viejas/A.app", "com.foo.x2");
        assert_eq!(e.run(&p).skipped.len(), 1);
        assert!(!app.exists() && data.exists());
        // La app se movió: sus datos no se tocan.
        assert!(prepare(&e.policy, all.clone()).0.is_empty());
        fs::remove_dir_all(&twin).unwrap();
        assert!(prepare(&e.policy, all).0.is_empty());
        assert!(e.run(&p).done.is_empty() && data.exists());
    }

    #[test]
    fn app_data_only_goes_after_the_app() {
        for name in ["Buena", "falla"] {
            let mut e = Env::new();
            e.policy = Policy::for_tests(&e.home);
            let app = crate::apps::tests::make_app(&e.home, &format!("Applications/{name}.app"), "com.foo.x1");
            let data = e.home.join("Library/Caches/com.foo.x1");
            fs::create_dir_all(&data).unwrap();
            let item = |p: &Path, o| Item { label: "x".into(), size: 1, target: Target::Path(p.into(), o), owner: None };
            let origin = Origin::Leftover { app: app.clone(), id: "com.foo.x1".into(), name: name.into() };
            let left = item(&data, origin);
            // Sin elegir la app, sus datos no se tocan.
            assert!(prepare(&e.policy, vec![left.clone()]).0.is_empty());
            let (p, r) = prepare(&e.policy, vec![left, item(&app, Origin::App)]);
            assert!(p.len() == 2 && r.is_empty());
            let rep = e.run(&p);
            if name == "falla" {
                assert_eq!((rep.failed.len(), rep.skipped.len()), (1, 1));
                assert!(app.exists() && data.exists());
            } else {
                assert_eq!(rep.done.len(), 2);
                assert_eq!(e.log(), ["Buena.app", "com.foo.x1"]);
            }
        }
    }

    #[test]
    fn protected_items_are_rejected_with_reason() {
        let e = Env::new();
        let (p, r) = prepare(&e.policy, vec![e.item(".ssh/id_rsa")]);
        assert!(p.is_empty() && r[0].1.contains("protegida"));
    }

    #[test]
    fn open_app_is_skipped() {
        let mut e = Env::new();
        e.sys.running = vec!["xcode".into()];
        let mut i = e.item("Downloads/a");
        i.owner = Some("Xcode".into());
        let (p, _) = prepare(&e.policy, vec![i]);
        assert!(e.run(&p).skipped[0].1.contains("Xcode está abierto"));
        assert!(e.log().is_empty());
    }

    #[test]
    fn edited_after_review_is_skipped() {
        let e = Env::new();
        e.item("Downloads/d/a");
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/f"), e.item("Downloads/d")]);
        fs::write(e.home.join("Downloads/f"), "texto nuevo").unwrap();
        fs::write(e.home.join("Downloads/d/b"), "archivo nuevo").unwrap();
        assert_eq!(e.run(&p).skipped.len(), 2);
        assert!(e.log().is_empty());
    }

    #[test]
    fn failed_trash_emptying_stops_new_moves() {
        let mut e = Env::new();
        e.sys.broken = true;
        let empty = Item { label: "v".into(), size: 0, target: Target::Action(Action::EmptyTrash), owner: None };
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/a"), empty]);
        let rep = e.run(&p);
        assert_eq!((rep.done.len(), rep.skipped.len(), rep.failed.len()), (0, 1, 1));
        assert!(e.home.join("Downloads/a").exists());
    }

    #[test]
    fn trash_review_shows_real_size_and_warning() {
        let e = Env::new();
        let empty = |size| Item { label: "v".into(), size, target: Target::Action(Action::EmptyTrash), owner: None };
        assert_eq!(prepare(&e.policy, vec![empty(5)]).0[0].size, None);
        fs::create_dir(e.home.join(".Trash")).unwrap();
        fs::write(e.home.join(".Trash/antiguo"), vec![1u8; 50_000]).unwrap();
        let p = &prepare(&e.policy, vec![empty(5)]).0[0];
        assert!(p.size.unwrap() >= 50_000 && p.warning().unwrap().contains("lo que ya estaba"));
    }

    #[test]
    fn trash_is_emptied_before_moving_new_items() {
        let e = Env::new();
        let empty = Item { label: "v".into(), size: 0, target: Target::Action(Action::EmptyTrash), owner: None };
        let (p, _) = prepare(&e.policy, vec![e.item("Downloads/a"), empty]);
        e.run(&p);
        assert_eq!(e.log(), ["EmptyTrash", "a"]);
    }
}
