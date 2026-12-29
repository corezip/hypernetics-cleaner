//! Catálogo fijo de lo que se puede limpiar.

use crate::disk;
use crate::guard::{LOG_AGE, Origin, Policy, Scope, regenerable};
use crate::scan::{self, Node, Scan};
use crate::system;
use serde::{Deserialize, Serialize};
use std::fs;
use std::os::unix::fs::MetadataExt;
use std::path::{Path, PathBuf};
use std::time::Duration;

const DAY: u64 = 86_400;
const MB: u64 = 1_000_000;
const INSTALLERS: [&str; 4] = ["dmg", "pkg", "xip", "iso"];

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum RuleId {
    DerivedData,
    Npm,
    Pnpm,
    Yarn,
    Uv,
    Homebrew,
    Go,
    SwiftPm,
    Gradle,
    Logs,
    OtherCaches,
    HuggingFace,
    Playwright,
    XcodeArchives,
    Installers,
    LargeOld,
    ProjectBuilds,
    DockerData,
    SimRuntimes,
    TrashBin,
    ClaudeVm,
    SimDevices,
}

impl RuleId {
    /// Rutas que puede tocar. Sin alcance, la regla no borra rutas propias.
    pub fn scopes(self) -> &'static [Scope] {
        use Scope::*;
        match self {
            RuleId::DerivedData => &[ChildOf("Library/Developer/Xcode/DerivedData")],
            RuleId::Npm => &[Exact(".npm/_cacache")],
            RuleId::Pnpm => &[Exact("Library/Caches/pnpm")],
            RuleId::Yarn => &[Exact("Library/Caches/Yarn")],
            RuleId::Uv => &[Exact(".cache/uv")],
            RuleId::Homebrew => &[Exact("Library/Caches/Homebrew")],
            RuleId::Go => &[Exact("Library/Caches/go-build")],
            RuleId::SwiftPm => &[Exact("Library/Caches/org.swift.swiftpm")],
            RuleId::Gradle => &[Exact(".gradle/caches")],
            RuleId::Logs => &[FilesIn("Library/Logs", "log")],
            RuleId::OtherCaches => &[ChildOf("Library/Caches"), ChildOf("Library/Caches/Google")],
            RuleId::HuggingFace => &[Exact(".cache/huggingface/hub")],
            RuleId::Playwright => &[ChildOf("Library/Caches/ms-playwright")],
            RuleId::XcodeArchives => &[ChildOf("Library/Developer/Xcode/Archives")],
            _ => &[],
        }
    }

    /// Exclusiones dentro del alcance.
    pub fn accepts(self, rel: &Path) -> bool {
        let name = rel.file_name().and_then(|n| n.to_str()).unwrap_or("");
        match self {
            RuleId::OtherCaches => {
                !name.starts_with('.')
                    && !name.to_lowercase().starts_with("com.apple.")
                    // Guardan el historial local de cambios sin confirmar.
                    && !name.starts_with("AndroidStudio")
                    && !["pnpm", "Yarn", "Homebrew", "go-build", "org.swift.swiftpm", "ms-playwright", "CloudKit", "JetBrains", "Google"]
                        .contains(&name)
            }
            _ => !name.is_empty() && !name.starts_with(".DS_Store"),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub enum Risk {
    Safe,
    Review,
    Permanent,
    Info,
}

impl Risk {
    pub fn label(self) -> &'static str {
        match self {
            Risk::Safe => "Seguro",
            Risk::Review => "Revisar",
            Risk::Permanent => "Permanente",
            Risk::Info => "Informativo",
        }
    }
}

/// Acciones permanentes, que no pasan por la Papelera.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Action {
    /// `refs` son sus etiquetas, o el propio identificador si no tiene.
    DockerImage { id: String, refs: Vec<String> },
    DockerCache,
    SimRuntime(String),
    EmptyTrash,
}

#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub enum Target {
    Path(PathBuf, Origin),
    Action(Action),
    Info,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Item {
    pub label: String,
    pub size: u64,
    pub target: Target,
    /// App o proceso que no debe estar abierto al borrar.
    pub owner: Option<String>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Finding {
    pub id: RuleId,
    pub title: &'static str,
    pub why: &'static str,
    pub risk: Risk,
    pub items: Vec<Item>,
    pub note: Option<String>,
}

impl Finding {
    pub fn size(&self) -> u64 {
        self.items.iter().map(|i| i.size).sum()
    }
}

struct Finder<'a> {
    policy: &'a Policy,
    scan: &'a Scan,
}

impl Finder<'_> {
    fn size(&self, path: &Path) -> u64 {
        self.scan.find(path).map_or_else(|| scan::measure(path), |n| n.size)
    }

    fn item(&self, path: PathBuf, origin: Origin, owner: Option<&str>) -> Option<Item> {
        // La comprobación completa se hace al revisar y al borrar.
        if self.policy.plausible(&path, &origin).is_err() {
            return None;
        }
        let label = path.file_name()?.to_string_lossy().into_owned();
        Some(Item { label, size: self.size(&path), target: Target::Path(path, origin), owner: owner.map(Into::into) })
    }

    /// Rutas de las reglas exactas o de "hijos de".
    fn by_scope(&self, id: RuleId, owner: Option<&str>, min: u64) -> Vec<Item> {
        let mut paths = vec![];
        for scope in id.scopes() {
            match scope {
                Scope::Exact(p) => paths.push(self.policy.home().join(p)),
                Scope::ChildOf(p) => paths.extend(children(&self.policy.home().join(p))),
                Scope::FilesIn(..) => {}
            }
        }
        sorted(paths.into_iter().filter_map(|p| self.item(p, Origin::Rule(id), owner)).filter(|i| i.size > min).collect())
    }
}

pub fn children(dir: &Path) -> Vec<PathBuf> {
    fs::read_dir(dir).map(|d| d.flatten().map(|e| e.path()).collect()).unwrap_or_default()
}

fn sorted(mut items: Vec<Item>) -> Vec<Item> {
    items.sort_by(|a, b| b.size.cmp(&a.size));
    items
}

/// Todo lo que se puede limpiar en la carpeta personal, sin consultar herramientas externas.
pub fn find(policy: &Policy, scan: &Scan) -> Vec<Finding> {
    use RuleId::*;
    let f = Finder { policy, scan };
    let mut out = vec![];
    let simple: [(RuleId, &str, &str, Risk, Option<&str>); 12] = [
        (DerivedData, "Compilaciones de Xcode", "Archivos intermedios y resultados de pruebas. Xcode recrea lo necesario al compilar; la primera vez tardará más.", Risk::Safe, Some("Xcode")),
        (Uv, "Caché de uv", "Paquetes de Python descargados. Se vuelven a bajar cuando hagan falta.", Risk::Safe, Some("uv")),
        (Npm, "Caché de npm", "Paquetes descargados. No afecta a tus proyectos.", Risk::Safe, None),
        (Pnpm, "Caché de pnpm", "Datos de paquetes descargados. No afecta a tus proyectos.", Risk::Safe, None),
        (Yarn, "Caché de Yarn", "Paquetes descargados. No afecta a tus proyectos.", Risk::Safe, None),
        (Homebrew, "Descargas de Homebrew", "Instaladores ya usados. Los programas siguen instalados.", Risk::Safe, Some("brew")),
        (Go, "Caché de Go", "Resultados de compilación. Go los vuelve a crear.", Risk::Safe, Some("go")),
        (SwiftPm, "Caché de Swift", "Paquetes descargados. Se vuelven a bajar al compilar.", Risk::Safe, Some("Xcode")),
        (Gradle, "Caché de Gradle", "Dependencias de Java y Android. Se vuelven a bajar.", Risk::Safe, Some("gradle")),
        (HuggingFace, "Modelos de Hugging Face", "Modelos de IA descargados. Volver a bajarlos puede tardar.", Risk::Review, None),
        (Playwright, "Navegadores de Playwright", "Se usan en pruebas automáticas. Se reinstalan con «playwright install».", Risk::Review, None),
        (XcodeArchives, "Archivos de Xcode", "Versiones publicadas de tus apps. Sirven para interpretar informes de errores antiguos.", Risk::Review, None),
    ];
    for (id, title, why, risk, owner) in simple {
        out.push(Finding { id, title, why, risk, items: f.by_scope(id, owner, 0), note: None });
    }

    let mut builds = vec![];
    if let Some(home) = scan.find(policy.home()) {
        for top in home.children.iter().filter(|c| c.name != "Library") {
            collect_builds(top, &policy.home().join(&top.name), &mut builds);
        }
    }
    let builds = builds.into_iter().filter_map(|p| {
        let mut item = f.item(p.clone(), Origin::Manual, None)?;
        item.label = format!("~/{}", p.strip_prefix(policy.home()).ok()?.display());
        Some(item)
    });
    out.push(Finding {
        id: ProjectBuilds,
        title: "Compilaciones de proyectos",
        why: "Carpetas node_modules y target. Se recrean al instalar o compilar cada proyecto; tu código no se toca. Cierra antes los proyectos que estés ejecutando.",
        risk: Risk::Review,
        items: sorted(builds.collect()),
        note: None,
    });

    let mut logs = vec![];
    collect_logs(&policy.home().join("Library/Logs"), disk::now().saturating_sub(LOG_AGE), &mut logs);
    out.push(Finding {
        id: Logs,
        title: "Registros antiguos",
        why: "Mensajes técnicos de hace más de 30 días.",
        risk: Risk::Safe,
        items: sorted(logs.into_iter().filter_map(|p| f.item(p, Origin::Rule(Logs), None)).collect()),
        note: None,
    });

    let mut caches = f.by_scope(OtherCaches, None, 10 * MB);
    for c in &mut caches {
        c.owner = Some(c.label.clone());
    }
    out.push(Finding {
        id: OtherCaches,
        title: "Cachés de otras apps",
        why: "Datos temporales. Las apps los recrean, aunque alguna puede tardar más o pedirte iniciar sesión.",
        risk: Risk::Review,
        items: caches,
        note: None,
    });

    let installers = children(&policy.home().join("Downloads")).into_iter().filter(|p| {
        p.extension().and_then(|e| e.to_str()).is_some_and(|e| INSTALLERS.iter().any(|x| e.eq_ignore_ascii_case(x)))
    });
    let installers = sorted(installers.filter_map(|p| f.item(p, Origin::Manual, None)).collect());
    out.push(Finding {
        id: Installers,
        title: "Instaladores en Descargas",
        why: "Normalmente sobran una vez instalada la app.",
        risk: Risk::Review,
        note: None,
        items: installers.clone(),
    });

    let (old, note) = old_files(scan, policy, disk::now().saturating_sub(182 * DAY), spotlight_dates);
    out.push(Finding {
        id: LargeOld,
        title: "Archivos grandes sin uso reciente",
        why: "Más de 500 MB y sin uso registrado en 6 meses. Comprueba que no los necesites.",
        risk: Risk::Review,
        note,
        items: old
            .into_iter()
            .filter_map(|p| f.item(p, Origin::Manual, None))
            .filter(|i| !installers.iter().any(|x| x.target == i.target))
            .collect(),
    });

    for (id, title, why, path) in [
        (ClaudeVm, "Máquinas virtuales de Claude", "Las usa la app de Claude. Solo se muestran: no está comprobado que se puedan borrar sin perder datos.", "Library/Application Support/Claude/vm_bundles"),
        (SimDevices, "Datos de simuladores", "Simuladores creados en Xcode, con sus apps y datos. Se gestionan desde Xcode, en Devices and Simulators.", "Library/Developer/CoreSimulator/Devices"),
    ] {
        let path = policy.home().join(path);
        if path.is_dir() {
            let item = Item { label: path.display().to_string(), size: f.size(&path), target: Target::Info, owner: None };
            out.push(Finding { id, title, why, risk: Risk::Info, items: vec![item], note: None });
        }
    }
    out.retain(|f| f.size() > 0 || f.note.is_some());
    order(&mut out);
    out
}

pub fn order(findings: &mut [Finding]) {
    findings.sort_by(|a, b| a.risk.cmp(&b.risk).then(b.size().cmp(&a.size())));
}

/// Carpetas regenerables de más de 10 MB, sin entrar en ellas ni en carpetas ocultas.
fn collect_builds(node: &Node, path: &Path, out: &mut Vec<PathBuf>) {
    if !node.is_dir || node.size < 10 * MB || node.name.starts_with('.') {
        return;
    }
    if regenerable(path) {
        out.push(path.to_path_buf());
        return;
    }
    for c in &node.children {
        collect_builds(c, &path.join(&c.name), out);
    }
}

fn collect_logs(dir: &Path, before: u64, out: &mut Vec<PathBuf>) {
    for path in children(dir) {
        let Ok(m) = fs::symlink_metadata(&path) else { continue };
        if m.is_dir() {
            collect_logs(&path, before, out);
        } else if m.is_file() && m.len() > 0 && (m.mtime().max(0) as u64) < before
            && path.extension().is_some_and(|e| e == "log")
        {
            out.push(path);
        }
    }
}

pub type LastUsed = Option<Vec<Option<u64>>>;

/// macOS no siempre actualiza la fecha de acceso, así que también se consulta Spotlight.
/// Las fechas se leen de nuevo: el análisis puede ser de hace días.
fn old_files(scan: &Scan, policy: &Policy, before: u64, last_used: impl Fn(&[PathBuf]) -> LastUsed) -> (Vec<PathBuf>, Option<String>) {
    let unused = |p: &Path| {
        fs::symlink_metadata(p).is_ok_and(|m| (m.mtime().max(m.atime()).max(0) as u64) < before)
    };
    let paths: Vec<PathBuf> = scan
        .large
        .iter()
        .filter(|f| f.size > 500 * MB && f.path.starts_with(policy.home()) && unused(&f.path))
        .map(|f| f.path.clone())
        .collect();
    if paths.is_empty() {
        return (paths, None);
    }
    match last_used(&paths) {
        Some(used) if used.len() == paths.len() => {
            (paths.into_iter().zip(used).filter(|(_, u)| u.is_none_or(|u| u < before)).map(|(p, _)| p).collect(), None)
        }
        _ => (vec![], Some("No se pudo comprobar cuándo se usaron. Vuelve a analizar.".into())),
    }
}

/// Último uso según Spotlight, o `None` si no se puede consultar.
pub fn spotlight_dates(paths: &[PathBuf]) -> LastUsed {
    let mut args = vec!["-raw", "-name", "kMDItemLastUsedDate"];
    for p in paths {
        args.push(p.to_str()?);
    }
    let out = system::run(Path::new("/usr/bin/mdls"), &args, Duration::from_secs(20)).ok()?;
    Some(out.split(|b| *b == 0).map(|s| parse_date(&String::from_utf8_lossy(s))).collect())
}

/// `2026-12-03 02:16:30 +0000` a segundos.
fn parse_date(s: &str) -> Option<u64> {
    let mut n = s.trim().get(..10)?.split('-').map(|x| x.parse::<i64>().ok());
    let (y, m, d) = (n.next()??, n.next()??, n.next()??);
    let y = if m <= 2 { y - 1 } else { y };
    let doy = (153 * ((m + 9) % 12) + 2) / 5 + d - 1;
    let days = 365 * y + y.div_euclid(4) - y.div_euclid(100) + y.div_euclid(400) + doy - 719_468;
    let time: Vec<i64> = s.trim().get(11..19)?.split(':').filter_map(|x| x.parse().ok()).collect();
    let [h, min, sec] = time[..] else { return None };
    u64::try_from(days * DAY as i64 + h * 3600 + min * 60 + sec).ok()
}

/// Limpiezas permanentes mediante herramientas externas. Puede tardar varios segundos.
pub fn find_external(policy: &Policy) -> Vec<Finding> {
    std::thread::scope(|s| {
        let docker = s.spawn(find_docker);
        let sims = s.spawn(find_simulators);
        let trash = s.spawn(|| find_trash(policy));
        [docker, sims].into_iter().map(|t| t.join().ok().flatten()).chain([trash.join().ok().flatten()]).flatten().collect()
    })
}

fn find_docker() -> Option<Finding> {
    system::docker()?;
    let limit = Duration::from_secs(20);
    let data = || {
        let text = |args: &[&str]| system::docker_run(args, limit).map(|o| String::from_utf8_lossy(&o).into_owned());
        let images = text(&["image", "ls", "--no-trunc", "--format", "{{json .}}"])?;
        let ids = text(&["ps", "-aq", "--no-trunc"])?;
        let used = if ids.trim().is_empty() {
            String::new()
        } else {
            let mut args = vec!["inspect", "--format", "{{.Image}}"];
            args.extend(ids.split_whitespace());
            text(&args)?
        };
        Ok((images, used, text(&["system", "df", "--format", "{{json .}}"])?))
    };
    Some(docker_finding(data()))
}

/// Recibe las imágenes, los identificadores en uso y el resumen de espacio.
fn docker_finding(data: Result<(String, String, String), String>) -> Finding {
    let mut finding = Finding {
        id: RuleId::DockerData,
        title: "Docker",
        why: "Imágenes que no usa ningún contenedor y caché de compilación. Las imágenes creadas por ti no se pueden descargar: tendrías que volver a construirlas. Los volúmenes, donde suele haber bases de datos, no se tocan.",
        risk: Risk::Permanent,
        items: vec![],
        note: None,
    };
    match data {
        Ok((images, used, df)) => {
            finding.items = docker_images(&images, &used);
            if let Some(size) = docker_cache(&df).filter(|s| *s > 0) {
                finding.items.push(Item { label: "Caché de compilación".into(), size, target: Target::Action(Action::DockerCache), owner: None });
            }
            finding.items = sorted(finding.items);
            finding.note = Some(if finding.items.is_empty() {
                "No hay nada que limpiar en Docker.".into()
            } else {
                "Las imágenes comparten partes, así que el espacio real puede ser menor.".into()
            });
        }
        Err(e) => finding.note = Some(format!("Docker no está disponible, así que se omite. Ábrelo o reinícialo y vuelve a analizar. ({e})")),
    }
    finding
}

fn docker_images(images: &str, used: &str) -> Vec<Item> {
    let used: Vec<&str> = used.split_whitespace().collect();
    let mut found: Vec<(String, u64, Vec<String>)> = vec![];
    for line in images.lines() {
        let Ok(v) = serde_json::from_str::<serde_json::Value>(line) else { continue };
        let text = |k: &str| v[k].as_str().unwrap_or("").to_owned();
        let (id, repo, tag) = (text("ID"), text("Repository"), text("Tag"));
        let Some(size) = parse_size(&text("Size")) else { continue };
        if !id.starts_with("sha256:") || used.contains(&id.as_str()) {
            continue;
        }
        let name = (!repo.starts_with('<') && !tag.starts_with('<') && !repo.is_empty()).then(|| format!("{repo}:{tag}"));
        match found.iter_mut().find(|f| f.0 == id) {
            Some(f) => f.2.extend(name),
            None => found.push((id, size, name.into_iter().collect())),
        }
    }
    found
        .into_iter()
        .map(|(id, size, refs)| {
            let short = &id[7..id.len().min(19)];
            let label = if refs.is_empty() { format!("Imagen sin nombre ({short})") } else { format!("{} ({short})", refs.join(", ")) };
            let refs = if refs.is_empty() { vec![id.clone()] } else { refs };
            Item { label, size, target: Target::Action(Action::DockerImage { id, refs }), owner: None }
        })
        .collect()
}

fn docker_cache(df: &str) -> Option<u64> {
    df.lines().find_map(|l| {
        let v: serde_json::Value = serde_json::from_str(l).ok()?;
        (v["Type"].as_str()? == "Build Cache").then(|| parse_size(v["Reclaimable"].as_str()?))?
    })
}

/// `3.2GB (40%)` a bytes.
fn parse_size(s: &str) -> Option<u64> {
    let s = s.split_whitespace().next()?;
    let cut = s.find(|c: char| c.is_ascii_alphabetic())?;
    let unit = match s[cut..].to_ascii_lowercase().as_str() {
        "b" => 1.0,
        "kb" => 1e3,
        "mb" => 1e6,
        "gb" => 1e9,
        "tb" => 1e12,
        _ => return None,
    };
    Some((s[..cut].parse::<f64>().ok()? * unit) as u64)
}

fn find_simulators() -> Option<Finding> {
    let out = system::xcrun(&["simctl", "runtime", "list", "-j"], Duration::from_secs(20)).ok()?;
    let items = sim_items(&out);
    (!items.is_empty()).then(|| Finding {
        id: RuleId::SimRuntimes,
        title: "Versiones de simuladores",
        why: "Sistemas para probar apps en Xcode. Conserva la versión que uses; las demás se pueden volver a descargar.",
        risk: Risk::Permanent,
        items,
        note: None,
    })
}

fn sim_items(json: &[u8]) -> Vec<Item> {
    let Ok(serde_json::Value::Object(map)) = serde_json::from_slice(json) else { return vec![] };
    let items = map.values().filter_map(|v| {
        if !v["deletable"].as_bool()? {
            return None;
        }
        let id = v["identifier"].as_str()?;
        if id.is_empty() || !id.chars().all(|c| c.is_ascii_hexdigit() || c == '-') || id.starts_with('-') {
            return None;
        }
        let platform = match v["platformIdentifier"].as_str().unwrap_or("") {
            p if p.contains("iphone") => "iOS",
            p if p.contains("watch") => "watchOS",
            p if p.contains("appletv") => "tvOS",
            p if p.contains("xr") => "visionOS",
            _ => "Simulador",
        };
        let used = v["lastUsedAt"].as_str().and_then(|d| d.get(..10)).map_or("sin datos de uso".into(), |d| format!("último uso {d}"));
        Some(Item {
            label: format!("{platform} {}, compilación {} ({used})", v["version"].as_str()?, v["build"].as_str().unwrap_or("desconocida")),
            size: v["sizeBytes"].as_u64()?,
            target: Target::Action(Action::SimRuntime(id.into())),
            owner: Some("Simulator".into()),
        })
    });
    sorted(items.collect())
}

/// Tamaño de todo el contenido de la Papelera; `None` si macOS no deja verlo.
pub fn trash_size(policy: &Policy) -> Option<u64> {
    let trash = policy.home().join(".Trash");
    fs::read_dir(&trash).ok()?;
    Some(scan::measure(&trash))
}

fn find_trash(policy: &Policy) -> Option<Finding> {
    let size = trash_size(policy);
    if size == Some(0) {
        return None;
    }
    Some(Finding {
        id: RuleId::TrashBin,
        title: "Papelera",
        why: "Vaciarla elimina para siempre todo lo que contiene, también lo que ya estaba y lo de discos externos conectados.",
        risk: Risk::Permanent,
        items: vec![Item { label: "Vaciar la Papelera".into(), size: size.unwrap_or(0), target: Target::Action(Action::EmptyTrash), owner: None }],
        note: size.is_none().then(|| "macOS no permite ver su tamaño sin Acceso total al disco.".into()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::scan::Progress;

    fn put(home: &Path, rel: &str, len: usize) {
        let p = home.join(rel);
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![1u8; len]).unwrap();
    }

    fn age(p: &Path, days: u64) {
        let t = std::time::SystemTime::now() - Duration::from_secs(days * DAY);
        fs::File::options().write(true).open(p).unwrap().set_modified(t).unwrap();
    }

    #[test]
    fn catalog_finds_only_what_policy_allows() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        put(&home, "Library/Developer/Xcode/DerivedData/App/x.o", 2_000_000);
        put(&home, "Library/Caches/Homebrew/a", 12_000_000);
        put(&home, "Library/Caches/Google/Chrome/a", 12_000_000);
        put(&home, "Library/Caches/com.apple.Safari/a", 12_000_000);
        put(&home, "Library/Caches/mini/a", 100);
        put(&home, "Library/Logs/viejo.log", 100);
        put(&home, "Library/Logs/nuevo.log", 100);
        put(&home, "Library/Application Support/Claude/vm_bundles/d", 100);
        put(&home, "Downloads/App.DMG", 100);
        put(&home, "Downloads/foto.jpg", 100);
        age(&home.join("Library/Logs/viejo.log"), 60);
        put(&home, "Desktop/web/.git/HEAD", 10);
        put(&home, "Desktop/web/package.json", 10);
        put(&home, "Desktop/web/node_modules/a/node_modules/b", 12_000_000);
        put(&home, "Desktop/foto/target/no_es_rust", 12_000_000);
        let policy = Policy::new(&home, false).unwrap();
        let s = scan::scan(std::slice::from_ref(&home), &Progress::default()).unwrap();
        let found = find(&policy, &s);
        let labels = |id: RuleId| -> Vec<String> {
            found.iter().filter(|f| f.id == id).flat_map(|f| &f.items).map(|i| i.label.clone()).collect()
        };
        assert_eq!(labels(RuleId::DerivedData), ["App"]);
        assert_eq!(labels(RuleId::Homebrew), ["Homebrew"]);
        assert_eq!(labels(RuleId::OtherCaches), ["Chrome"]);
        assert_eq!(labels(RuleId::Logs), ["viejo.log"]);
        assert_eq!(labels(RuleId::Installers), ["App.DMG"]);
        assert_eq!(labels(RuleId::ProjectBuilds), ["~/Desktop/web/node_modules"]);
        for f in &found {
            assert_eq!(f.risk == Risk::Info, f.id == RuleId::ClaudeVm);
            for i in &f.items {
                match &i.target {
                    Target::Path(p, o) => assert!(policy.check(p, o).is_ok()),
                    t => assert_eq!(*t, Target::Info),
                }
            }
        }
    }

    #[test]
    fn large_old_files_need_size_and_age() {
        let t = tempfile::tempdir().unwrap();
        let home = fs::canonicalize(t.path()).unwrap();
        let info = |n: &str, size, days| {
            put(&home, n, 1);
            let t = std::time::SystemTime::now() - Duration::from_secs(days * DAY);
            let times = fs::FileTimes::new().set_modified(t).set_accessed(t);
            fs::File::options().write(true).open(home.join(n)).unwrap().set_times(times).unwrap();
            // El análisis guardado siempre dice "antiguo"; manda la fecha actual.
            scan::FileInfo { path: home.join(n), size, modified: 1000, accessed: 1000, kind: crate::kind::Kind::Video }
        };
        let mut large = vec![
            info("Movies/viejo.mov", 600 * MB, 400),
            info("Movies/nuevo.mov", 600 * MB, 1),
            info("Movies/chico.mov", 400 * MB, 400),
            info("Movies/borrado.mov", 600 * MB, 400),
        ];
        large.rotate_left(1);
        fs::remove_file(home.join("Movies/borrado.mov")).unwrap();
        let s = Scan { large, ..Default::default() };
        let policy = Policy::new(&home, false).unwrap();
        let limit = disk::now() - 182 * DAY;
        let old = (vec![home.join("Movies/viejo.mov")], None);
        assert_eq!(old_files(&s, &policy, limit, |_| Some(vec![None])), old);
        assert_eq!(old_files(&s, &policy, limit, |_| Some(vec![Some(limit - 1)])), old);
        // Abierto hace poco según Spotlight, aunque el archivo diga lo contrario.
        assert!(old_files(&s, &policy, limit, |_| Some(vec![Some(limit + 1)])).0.is_empty());
        // Si no se puede comprobar, no se propone nada.
        let (none, note) = old_files(&s, &policy, limit, |_| None);
        assert!(none.is_empty() && note.is_some());
    }

    #[test]
    fn docker_failure_becomes_a_note() {
        let f = docker_finding(Err("docker no respondió a tiempo.".into()));
        assert!(f.items.is_empty() && f.note.unwrap().contains("no respondió"));
    }

    #[test]
    fn docker_lists_exact_unused_images_and_never_volumes() {
        let images = r#"{"ID":"sha256:aaaaaaaaaaaaaaaa","Repository":"app","Tag":"1","Size":"2GB"}
{"ID":"sha256:aaaaaaaaaaaaaaaa","Repository":"app","Tag":"2","Size":"2GB"}
{"ID":"sha256:bbbbbbbbbbbbbbbb","Repository":"<none>","Tag":"<none>","Size":"1GB"}
{"ID":"sha256:cccccccccccccccc","Repository":"db","Tag":"latest","Size":"9GB"}"#;
        let df = r#"{"Type":"Images","Reclaimable":"3.2GB (40%)"}
{"Type":"Local Volumes","Reclaimable":"9GB (90%)"}
{"Type":"Build Cache","Reclaimable":"512.5MB"}"#;
        let f = docker_finding(Ok((images.into(), "sha256:cccccccccccccccc\n".into(), df.into())));
        let got: Vec<_> = f.items.iter().map(|i| (i.label.as_str(), i.size, i.target.clone())).collect();
        let image = |id: &str, refs: &[&str]| {
            Target::Action(Action::DockerImage { id: id.into(), refs: refs.iter().map(|r| r.to_string()).collect() })
        };
        assert_eq!(got, [
            ("app:1, app:2 (aaaaaaaaaaaa)", 2_000_000_000, image("sha256:aaaaaaaaaaaaaaaa", &["app:1", "app:2"])),
            ("Imagen sin nombre (bbbbbbbbbbbb)", 1_000_000_000, image("sha256:bbbbbbbbbbbbbbbb", &["sha256:bbbbbbbbbbbbbbbb"])),
            ("Caché de compilación", 512_500_000, Target::Action(Action::DockerCache)),
        ]);
    }

    #[test]
    fn parses_simulators() {
        let json = br#"{"a":{"deletable":true,"identifier":"9AB0-FF","platformIdentifier":"com.apple.platform.iphonesimulator","version":"26.5","build":"23F77","sizeBytes":5,"lastUsedAt":"2026-12-28T18:05:38Z"},
            "b":{"deletable":false,"identifier":"AA","version":"1","sizeBytes":5},
            "c":{"deletable":true,"identifier":"--all","version":"1","sizeBytes":5}}"#;
        let items = sim_items(json);
        assert_eq!(items.len(), 1);
        assert_eq!(items[0].label, "iOS 26.5, compilación 23F77 (último uso 2026-12-28)");
        assert!(sim_items(b"no json").is_empty());
    }

    #[test]
    fn parses_dates() {
        assert_eq!(parse_date("1970-01-02 00:00:00 +0000"), Some(DAY));
        assert_eq!(parse_date("2024-03-01 10:00:00 +0000"), Some(1_709_287_200));
        assert_eq!(parse_date("(null)"), None);
    }
}
