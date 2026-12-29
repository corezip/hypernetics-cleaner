//! Decide qué se puede borrar. Lista cerrada: ante la duda, se rechaza.

use crate::rules::RuleId;
use crate::{apps, disk, system};
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::fs::{self, Metadata};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};

/// Dentro de la carpeta personal; nada de aquí se toca nunca.
const BLOCKED: [&str; 7] = [
    ".gnupg",
    ".ssh",
    "Library/CloudStorage",
    "Library/Keychains",
    "Library/Mail",
    "Library/Messages",
    "Library/Mobile Documents",
];
/// Bibliotecas que solo debe modificar su propia app.
const LIBRARIES: [&str; 5] = ["photoslibrary", "photolibrary", "musiclibrary", "tvlibrary", "aplibrary"];
/// Paquetes que se borran enteros o nada.
const PACKAGES: [&str; 14] = [
    "app", "bundle", "fcpbundle", "imovielibrary", "band", "logicx", "xcodeproj", "xcworkspace", "framework",
    "utm", "pvm", "vmwarevm", "sparsebundle", "backupbundle",
];
/// Carpetas que otros servicios sincronizan con más dispositivos o personas.
const SYNCED: [&str; 9] =
    ["Dropbox", "OneDrive", "Google Drive", "GoogleDrive", "MEGA", "Nextcloud", "pCloud", "Box Sync", "Creative Cloud Files"];
/// Un registro es antiguo a partir de esta edad.
pub const LOG_AGE: u64 = 30 * 86_400;
/// Datos que no se van con su app: bases de datos de Docker y máquinas de Claude.
const KEPT: [&str; 3] = [
    "Library/Containers/com.docker.docker",
    "Library/Group Containers/group.com.docker",
    "Library/Application Support/Claude",
];
const ROOTS: [&str; 8] =
    ["Applications", "Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures", "Public"];

#[derive(Clone, Debug, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Origin {
    /// Propuesto por una regla del catálogo.
    Rule(RuleId),
    /// Elegido por el usuario.
    Manual,
    /// Copia de `keep`, que se conserva.
    Duplicate { keep: PathBuf },
    /// Una app completa.
    App,
    /// Datos de `app`, que debe desinstalarse antes.
    Leftover { app: PathBuf, id: String, name: String },
}

/// Alcance de una regla, relativo a la carpeta personal.
#[derive(Clone, Copy, Debug)]
pub enum Scope {
    Exact(&'static str),
    ChildOf(&'static str),
    /// Archivos con esta extensión, a cualquier profundidad.
    FilesIn(&'static str, &'static str),
}

/// Identifica lo que se revisó. En lo elegido a mano incluye su contenido, para
/// detectar cambios posteriores; las cachés cambian solas y no lo necesitan.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Identity {
    pub dev: u64,
    pub ino: u64,
    content: Content,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Content {
    entries: u64,
    bytes: u64,
    newest: (i64, i64),
}

impl Content {
    fn add(&mut self, m: &Metadata) {
        self.entries += 1;
        if !m.is_dir() {
            self.bytes = self.bytes.wrapping_add(m.len());
            self.newest = self.newest.max((m.mtime(), m.mtime_nsec()));
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Deny {
    Missing,
    NotPlain,
    Symlink,
    OutsideHome,
    Protected,
    Root,
    InfoOnly,
    OutsideRule,
    InsidePackage,
    InsideRepo,
    ContainsRepo,
    ContainsProtected,
    Unreadable,
    ICloud,
    Synced,
    ContainsVolume,
    Recent,
    NotApp,
    AppleApp,
    Admin,
    StillInstalled,
    LastCopy,
    KeeperGone,
    Uninstaller,
}

impl Deny {
    pub fn reason(self) -> &'static str {
        match self {
            Deny::Missing => "Ya no existe.",
            Deny::NotPlain => "La ruta no es válida.",
            Deny::Symlink => "Es un enlace o pasa por uno.",
            Deny::OutsideHome => "Está fuera de tu carpeta personal: solo se muestra.",
            Deny::Protected => "Es información protegida.",
            Deny::Root => "Es una carpeta principal de macOS.",
            Deny::InfoOnly => "Las carpetas de configuración solo se muestran. Usa Limpiar para sus cachés.",
            Deny::OutsideRule => "No pertenece a esta categoría.",
            Deny::InsidePackage => "Forma parte de un paquete: borrarlo suelto lo dañaría.",
            Deny::InsideRepo => "Forma parte de un proyecto con git.",
            Deny::ContainsRepo => "Contiene un proyecto con git.",
            Deny::ContainsProtected => "Contiene información protegida.",
            Deny::Unreadable => "No se pudo comprobar todo su contenido.",
            Deny::Synced => "Está en una carpeta sincronizada: se borraría también en otros dispositivos o para otras personas.",
            Deny::ContainsVolume => "Contiene otro disco o servidor conectado.",
            Deny::NotApp => "No es una app instalada.",
            Deny::AppleApp => "Es una app de Apple.",
            Deny::Admin => "Necesita contraseña de administrador: quítala desde Finder.",
            Deny::StillInstalled => "La app a la que pertenece sigue instalada.",
            Deny::LastCopy => "La copia que se iba a conservar también está seleccionada.",
            Deny::KeeperGone => "La copia que se iba a conservar ya no está en su sitio.",
            Deny::Uninstaller => "Trae su propio desinstalador.",
            Deny::Recent => "Se ha usado hace poco.",
            Deny::ICloud => "Se sincroniza con iCloud: se borraría en tus otros dispositivos.",
        }
    }
}

#[derive(Clone, Debug)]
pub struct Policy {
    home: PathBuf,
    dev: u64,
    icloud: bool,
    app_roots: Vec<PathBuf>,
    own_app: Option<PathBuf>,
}

impl Policy {
    /// `icloud`: si Escritorio y Documentos se sincronizan.
    pub fn new(home: &Path, icloud: bool) -> std::io::Result<Policy> {
        let home = fs::canonicalize(home)?;
        let dev = fs::metadata(&home)?.dev();
        let own_app = std::env::current_exe().and_then(fs::canonicalize).ok().map(|exe| {
            exe.ancestors().find(|p| ext_in(p, &["app"])).map_or(exe.clone(), Path::to_path_buf)
        });
        let app_roots = vec![PathBuf::from("/Applications"), home.join("Applications")];
        Ok(Policy { home, dev, icloud, app_roots, own_app })
    }

    /// Sin acceso a las apps reales.
    #[cfg(test)]
    pub fn for_tests(home: &Path) -> Policy {
        let mut p = Policy::new(home, false).unwrap();
        p.app_roots.remove(0);
        p
    }

    pub fn app_roots(&self) -> &[PathBuf] {
        &self.app_roots
    }

    pub fn icloud(&self) -> bool {
        self.icloud
    }

    pub fn home(&self) -> &Path {
        &self.home
    }

    /// Comprobación completa, con todo el contenido. Obligatoria antes de borrar.
    pub fn check(&self, path: &Path, origin: &Origin) -> Result<Identity, Deny> {
        self.validate(path, origin, true)
    }

    /// Solo la ruta, sin recorrer su contenido: sirve para proponer, no para borrar.
    pub fn plausible(&self, path: &Path, origin: &Origin) -> Result<(), Deny> {
        self.validate(path, origin, false).map(|_| ())
    }

    fn validate(&self, path: &Path, origin: &Origin, deep: bool) -> Result<Identity, Deny> {
        let plain = path.is_absolute()
            && path.components().all(|c| matches!(c, Component::RootDir | Component::Normal(_)));
        if !plain {
            return Err(Deny::NotPlain);
        }
        let meta = fs::symlink_metadata(path).map_err(|_| Deny::Missing)?;
        if meta.is_symlink() {
            return Err(Deny::Symlink);
        }
        // También descarta enlaces en carpetas superiores y mayúsculas distintas.
        if fs::canonicalize(path).map_err(|_| Deny::Unreadable)? != path {
            return Err(Deny::Symlink);
        }
        if *origin == Origin::App {
            self.check_app(path, &meta)?;
            if deep {
                self.inspect(path, false)?;
            }
            return Ok(Identity { dev: meta.dev(), ino: meta.ino(), content: Content::default() });
        }
        let rel = path.strip_prefix(&self.home).map_err(|_| Deny::OutsideHome)?;
        if rel.as_os_str().is_empty() {
            return Err(Deny::Root);
        }
        if meta.dev() != self.dev {
            return Err(Deny::OutsideHome);
        }
        if BLOCKED.iter().any(|b| related(rel, Path::new(b)))
            || self.own_app.as_ref().is_some_and(|own| related(path, own))
            || rel.ancestors().any(is_library)
        {
            return Err(Deny::Protected);
        }
        let mut content = Content::default();
        match origin {
            Origin::Rule(rule) => {
                self.check_rule(path, rel, &meta, *rule)?;
                if deep && meta.is_dir() {
                    self.inspect(path, false)?;
                }
            }
            Origin::Leftover { id, name, .. } => {
                if KEPT.iter().any(|k| related(rel, Path::new(k))) {
                    return Err(Deny::Protected);
                }
                apps::matches(rel, id, name).ok_or(Deny::OutsideRule)?;
                if deep && meta.is_dir() {
                    // Fuera de las cachés puede haber proyectos o fototecas del usuario.
                    self.inspect(path, !rel.starts_with("Library/Caches"))?;
                }
            }
            Origin::App => unreachable!("se resuelve antes"),
            Origin::Manual | Origin::Duplicate { .. } => {
                self.check_manual(path, rel, &meta)?;
                if !meta.is_dir() {
                    content.add(&meta);
                } else if deep {
                    let found = self.inspect(path, true)?;
                    if !regenerable(path) {
                        content = found;
                    }
                }
            }
        }
        Ok(Identity { dev: meta.dev(), ino: meta.ino(), content })
    }

    fn check_app(&self, path: &Path, meta: &Metadata) -> Result<(), Deny> {
        let parent = path.parent();
        let placed = self.app_roots.iter().any(|r| {
            parent == Some(r) || (parent.and_then(Path::parent) == Some(r) && parent.is_some_and(|p| !apps::is_app(p)))
        });
        if !placed || !meta.is_dir() || !apps::is_app(path) {
            return Err(Deny::NotApp);
        }
        if self.own_app.as_ref().is_some_and(|own| related(path, own)) {
            return Err(Deny::Protected);
        }
        if system::bundle_id(path).is_some_and(|id| id.to_lowercase().starts_with("com.apple.")) {
            return Err(Deny::AppleApp);
        }
        // SAFETY: no recibe argumentos y nunca falla.
        if meta.uid() != unsafe { libc::getuid() } || meta.dev() != self.dev {
            return Err(Deny::Admin);
        }
        if apps::uninstaller(path, &self.app_roots).is_some() {
            return Err(Deny::Uninstaller);
        }
        Ok(())
    }

    fn check_rule(&self, path: &Path, rel: &Path, meta: &Metadata, rule: RuleId) -> Result<(), Deny> {
        let is_file = meta.is_file();
        let ok = rule.scopes().iter().any(|scope| match *scope {
            Scope::Exact(p) => rel == Path::new(p),
            Scope::ChildOf(p) => rel.parent() == Some(Path::new(p)),
            Scope::FilesIn(p, ext) => is_file && rel.starts_with(p) && ext_in(rel, &[ext]),
        });
        if !ok || !rule.accepts(rel) {
            return Err(Deny::OutsideRule);
        }
        if rule == RuleId::Logs && disk::now().saturating_sub(meta.mtime().max(0) as u64) < LOG_AGE {
            return Err(Deny::Recent);
        }
        // Los casos encontrados por las pruebas «fuzz» de Go no se pueden recrear.
        if rule == RuleId::Go && path.join("fuzz").exists() {
            return Err(Deny::ContainsProtected);
        }
        Ok(())
    }

    fn check_manual(&self, path: &Path, rel: &Path, meta: &Metadata) -> Result<(), Deny> {
        let parts: Vec<String> = rel.iter().map(|p| p.to_string_lossy().into_owned()).collect();
        if parts[0] == "Library" || parts.iter().any(|p| p.starts_with('.')) {
            return Err(Deny::InfoOnly);
        }
        if parts.len() == 1 && ROOTS.contains(&parts[0].as_str()) {
            return Err(Deny::Root);
        }
        if parts[0] == "Applications" {
            return Err(Deny::InfoOnly);
        }
        if self.icloud && (parts[0] == "Desktop" || parts[0] == "Documents") {
            return Err(Deny::ICloud);
        }
        if parts.iter().any(|p| is_synced(p)) {
            return Err(Deny::Synced);
        }
        let above = || path.ancestors().skip(1).take_while(|p| *p != self.home);
        if above().any(|p| ext_in(p, &PACKAGES) || system::is_package(p)) {
            return Err(Deny::InsidePackage);
        }
        if meta.is_dir() && regenerable(path) {
            return Ok(());
        }
        if above().any(|p| fs::symlink_metadata(p.join(".git")).is_ok() || is_bare_repo(p)) {
            return Err(Deny::InsideRepo);
        }
        Ok(())
    }

    /// Recorre la carpeta en busca de algo que impida borrarla entera.
    /// `personal`: además de otros discos, busca proyectos y datos protegidos.
    fn inspect(&self, dir: &Path, personal: bool) -> Result<Content, Deny> {
        let code = regenerable(dir);
        let mut total = Content::default();
        let mut level = vec![dir.to_path_buf()];
        while !level.is_empty() {
            let found: Vec<(Vec<PathBuf>, Content)> =
                level.par_iter().map(|d| self.inspect_dir(d, personal, code)).collect::<Result<_, _>>()?;
            level = vec![];
            for (dirs, content) in found {
                level.extend(dirs);
                total.entries += content.entries;
                total.bytes = total.bytes.wrapping_add(content.bytes);
                total.newest = total.newest.max(content.newest);
            }
        }
        Ok(total)
    }

    fn inspect_dir(&self, dir: &Path, personal: bool, code: bool) -> Result<(Vec<PathBuf>, Content), Deny> {
        if personal && is_bare_repo(dir) {
            return Err(Deny::ContainsRepo);
        }
        let (mut dirs, mut content) = (vec![], Content::default());
        for entry in fs::read_dir(dir).map_err(|_| Deny::Unreadable)? {
            let entry = entry.map_err(|_| Deny::Unreadable)?;
            let name = entry.file_name();
            let name = name.to_string_lossy();
            if name == ".DS_Store" {
                continue;
            }
            let meta = entry.metadata().map_err(|_| Deny::Unreadable)?;
            if meta.dev() != self.dev {
                return Err(Deny::ContainsVolume);
            }
            if personal && name == ".git" {
                return Err(Deny::ContainsRepo);
            }
            content.add(&meta);
            if meta.is_dir() {
                let path = entry.path();
                if personal && ([".ssh", ".gnupg", "Keychains"].contains(&&*name) || is_library(&path)) {
                    return Err(Deny::ContainsProtected);
                }
                if personal && !code && is_synced(&name) {
                    return Err(Deny::Synced);
                }
                dirs.push(path);
            }
        }
        Ok((dirs, content))
    }
}

pub fn is_library(path: &Path) -> bool {
    ext_in(path, &LIBRARIES) || path.file_name().is_some_and(|n| n == "Photo Booth Library")
}

pub fn is_synced(name: &str) -> bool {
    SYNCED.iter().any(|s| name.starts_with(s))
}

/// Repositorio git sin carpeta de trabajo, normalmente `algo.git`.
pub fn is_bare_repo(dir: &Path) -> bool {
    dir.join("HEAD").is_file() && dir.join("objects").is_dir() && dir.join("refs").is_dir()
}

/// `node_modules` y `target` se vuelven a crear a partir del proyecto.
pub fn regenerable(path: &Path) -> bool {
    let beside = |f: &str| path.with_file_name(f).is_file();
    match path.file_name().and_then(|n| n.to_str()) {
        Some("node_modules") => beside("package.json"),
        Some("target") => beside("Cargo.toml"),
        _ => false,
    }
}

fn related(a: &Path, b: &Path) -> bool {
    let low = |p: &Path| PathBuf::from(p.to_string_lossy().to_lowercase());
    let (a, b) = (low(a), low(b));
    a.starts_with(&b) || b.starts_with(&a)
}

fn ext_in(path: &Path, exts: &[&str]) -> bool {
    path.extension().and_then(|e| e.to_str()).is_some_and(|e| exts.iter().any(|x| e.eq_ignore_ascii_case(x)))
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::os::unix::fs::symlink;

    struct Home(#[allow(dead_code)] tempfile::TempDir, PathBuf);

    impl Home {
        fn new() -> Home {
            let t = tempfile::tempdir().unwrap();
            let p = fs::canonicalize(t.path()).unwrap();
            Home(t, p)
        }
        fn file(&self, rel: &str) -> PathBuf {
            let p = self.1.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            fs::write(&p, "x").unwrap();
            p
        }
        fn dir(&self, rel: &str) -> PathBuf {
            let p = self.1.join(rel);
            fs::create_dir_all(&p).unwrap();
            p
        }
        fn manual(&self, p: &Path) -> Result<Identity, Deny> {
            Policy::new(&self.1, false).unwrap().check(p, &Origin::Manual)
        }
        fn rule(&self, p: &Path, r: RuleId) -> Result<Identity, Deny> {
            Policy::new(&self.1, false).unwrap().check(p, &Origin::Rule(r))
        }
    }

    #[test]
    fn accepts_personal_files() {
        let h = Home::new();
        assert!(h.manual(&h.file("Downloads/a.zip")).is_ok());
        assert!(h.manual(&h.file("suelto.mov")).is_ok());
        h.file("videos/viaje/1.mov");
        assert!(h.manual(&h.1.join("videos")).is_ok());
    }

    #[test]
    fn rejects_bad_paths() {
        let h = Home::new();
        h.file("Downloads/a.zip");
        assert_eq!(h.manual(&h.1.join("Downloads/../Downloads/a.zip")), Err(Deny::NotPlain));
        assert_eq!(h.manual(Path::new("Downloads/a.zip")), Err(Deny::NotPlain));
        assert_eq!(h.manual(&h.1.join("Downloads/no")), Err(Deny::Missing));
        assert_eq!(h.manual(Path::new("/etc")), Err(Deny::Symlink));
        assert_eq!(h.manual(Path::new("/usr/bin")), Err(Deny::OutsideHome));
        assert_eq!(h.manual(&h.1.clone()), Err(Deny::Root));
    }

    #[test]
    fn rejects_symlinks_anywhere() {
        let h = Home::new();
        let real = h.file("Movies/real/a.mov");
        symlink(&real, h.dir("Downloads").join("enlace.mov")).unwrap();
        symlink(h.1.join("Movies/real"), h.1.join("Downloads/dir")).unwrap();
        assert_eq!(h.manual(&h.1.join("Downloads/enlace.mov")), Err(Deny::Symlink));
        assert_eq!(h.manual(&h.1.join("Downloads/dir/a.mov")), Err(Deny::Symlink));
    }

    #[test]
    fn rejects_roots_config_and_secrets() {
        let h = Home::new();
        for r in ROOTS {
            assert_eq!(h.manual(&h.dir(r)), Err(Deny::Root), "{r}");
        }
        assert_eq!(h.manual(&h.file(".ssh/id")), Err(Deny::Protected));
        assert_eq!(h.manual(&h.file("Library/Keychains/k")), Err(Deny::Protected));
        assert_eq!(h.manual(&h.1.join("Library")), Err(Deny::Protected));
        assert_eq!(h.manual(&h.file("Library/Application Support/x/db")), Err(Deny::InfoOnly));
        assert_eq!(h.manual(&h.dir(".cargo")), Err(Deny::InfoOnly));
        assert_eq!(h.manual(&h.file("Desktop/.oculta/x")), Err(Deny::InfoOnly));
    }

    #[test]
    fn rejects_libraries_and_package_contents() {
        let h = Home::new();
        h.file("Pictures/Fotos.photoslibrary/originals/1.heic");
        assert_eq!(h.manual(&h.1.join("Pictures/Fotos.photoslibrary")), Err(Deny::Protected));
        assert_eq!(h.manual(&h.1.join("Pictures/Fotos.photoslibrary/originals/1.heic")), Err(Deny::Protected));
        h.file("Pictures/viejas/Otra.photoslibrary/x");
        assert_eq!(h.manual(&h.1.join("Pictures/viejas")), Err(Deny::ContainsProtected));
        assert_eq!(h.manual(&h.file("Downloads/X.app/Contents/x")), Err(Deny::InsidePackage));
        assert!(h.manual(&h.1.join("Downloads/X.app")).is_ok());
    }

    #[test]
    fn protects_git_projects() {
        let h = Home::new();
        h.dir("Desktop/trabajo/a/b/c/proyecto/.git");
        let src = h.file("Desktop/trabajo/a/b/c/proyecto/src/main.rs");
        assert_eq!(h.manual(&h.1.join("Desktop/trabajo")), Err(Deny::ContainsRepo));
        assert_eq!(h.manual(&src), Err(Deny::InsideRepo));
        assert_eq!(h.manual(src.parent().unwrap()), Err(Deny::InsideRepo));
        // `.git` puede ser un archivo en submódulos y worktrees.
        h.file("Desktop/wt/x/.git");
        assert_eq!(h.manual(&h.1.join("Desktop/wt")), Err(Deny::ContainsRepo));
    }

    #[test]
    fn allows_regenerable_folders_in_projects() {
        let h = Home::new();
        h.dir("Desktop/p/.git");
        let nm = h.dir("Desktop/p/node_modules");
        let target = h.dir("Desktop/p/target");
        assert_eq!(h.manual(&nm), Err(Deny::InsideRepo));
        h.file("Desktop/p/package.json");
        h.file("Desktop/p/Cargo.toml");
        assert!(h.manual(&nm).is_ok());
        assert!(h.manual(&target).is_ok());
        assert_eq!(h.manual(&h.file("Desktop/p/target/x")), Err(Deny::InsideRepo));
    }

    #[test]
    fn unreadable_content_blocks_folder() {
        use std::os::unix::fs::PermissionsExt;
        let h = Home::new();
        let d = h.dir("Downloads/x/cerrada");
        fs::set_permissions(&d, fs::Permissions::from_mode(0)).unwrap();
        let r = h.manual(&h.1.join("Downloads/x"));
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(r, Err(Deny::Unreadable));
    }

    #[test]
    fn protects_bare_repos() {
        let h = Home::new();
        for f in ["HEAD", "objects/pack/a.pack", "refs/x"] {
            h.file(&format!("Projects/a.git/{f}"));
        }
        assert_eq!(h.manual(&h.1.join("Projects/a.git")), Err(Deny::ContainsRepo));
        assert_eq!(h.manual(&h.1.join("Projects")), Err(Deny::ContainsRepo));
        assert_eq!(h.manual(&h.1.join("Projects/a.git/objects/pack/a.pack")), Err(Deny::InsideRepo));
    }

    #[test]
    fn protects_copies_of_private_data_and_machines() {
        let h = Home::new();
        h.file("Downloads/bk/.ssh/id_rsa");
        assert_eq!(h.manual(&h.1.join("Downloads/bk")), Err(Deny::ContainsProtected));
        h.file("Downloads/bk2/Library/Keychains/k");
        assert_eq!(h.manual(&h.1.join("Downloads/bk2")), Err(Deny::ContainsProtected));
        h.file("Pictures/Photo Booth Library/Pictures/1.jpg");
        assert_eq!(h.manual(&h.1.join("Pictures/Photo Booth Library")), Err(Deny::Protected));
        for f in ["Documents/vm.utm/Data/disk.qcow2", "Documents/w.pvm/d.hds", "Documents/c.sparsebundle/bands/1"] {
            assert_eq!(h.manual(&h.file(f)), Err(Deny::InsidePackage), "{f}");
        }
        assert_eq!(h.manual(&h.file("Dropbox/Shared/a")), Err(Deny::Synced));
        h.file("Desktop/x/OneDrive - Trabajo/a");
        assert_eq!(h.manual(&h.1.join("Desktop/x")), Err(Deny::Synced));
    }

    #[test]
    fn regenerable_folder_with_repo_or_library_is_kept() {
        let h = Home::new();
        h.file("Desktop/p/Cargo.toml");
        h.dir("Desktop/p/target/x/.git");
        assert_eq!(h.manual(&h.1.join("Desktop/p/target")), Err(Deny::ContainsRepo));
    }

    #[test]
    fn identity_changes_with_content() {
        let h = Home::new();
        let f = h.file("Downloads/d/a");
        let d = h.1.join("Downloads/d");
        let (id_f, id_d) = (h.manual(&f).unwrap(), h.manual(&d).unwrap());
        h.file("Downloads/d/.DS_Store");
        assert_eq!(h.manual(&d).unwrap(), id_d);
        fs::write(&f, "otra cosa").unwrap();
        assert_ne!(h.manual(&f).unwrap(), id_f);
        assert_ne!(h.manual(&d).unwrap(), id_d);
    }

    /// Monta una imagen de disco temporal: `cargo test -- --ignored`.
    #[test]
    #[ignore]
    fn folder_with_mounted_disk_is_kept() {
        let h = Home::new();
        let hdiutil = |args: &[&str]| assert!(std::process::Command::new("/usr/bin/hdiutil").args(args).output().unwrap().status.success());
        let mount = h.dir("Downloads/d/disco");
        let (img, mnt) = (h.1.join("x.dmg"), mount.to_str().unwrap());
        hdiutil(&["create", "-size", "5m", "-fs", "HFS+", "-volname", "prueba", img.to_str().unwrap()]);
        hdiutil(&["attach", "-nobrowse", "-mountpoint", mnt, img.to_str().unwrap()]);
        let (outer, inner) = (h.manual(&h.1.join("Downloads/d")), h.manual(&mount));
        hdiutil(&["detach", "-force", mnt]);
        assert_eq!((outer, inner), (Err(Deny::ContainsVolume), Err(Deny::OutsideHome)));
    }

    #[test]
    fn apps_must_be_installed_and_not_from_apple() {
        use crate::apps::tests::make_app;
        let h = Home::new();
        let p = Policy::for_tests(&h.1);
        let check = |a: &Path| p.check(a, &Origin::App).map(|_| ());
        assert_eq!(check(&make_app(&h.1, "Applications/A.app", "com.foo.a")), Ok(()));
        assert_eq!(check(&make_app(&h.1, "Applications/Suite/B.app", "com.foo.b")), Ok(()));
        assert_eq!(check(&make_app(&h.1, "Applications/S.app", "com.Apple.Safari")), Err(Deny::AppleApp));
        assert_eq!(check(&make_app(&h.1, "Applications/A.app/Interna.app", "com.foo.c")), Err(Deny::NotApp));
        assert_eq!(check(&make_app(&h.1, "Downloads/D.app", "com.foo.d")), Err(Deny::NotApp));
        assert_eq!(check(&h.dir("Applications/Suite")), Err(Deny::NotApp));
        assert_eq!(p.check(Path::new("/Applications/Safari.app"), &Origin::App).map(|_| ()), Err(Deny::Symlink));
    }

    #[test]
    fn leftovers_with_personal_data_are_kept() {
        let h = Home::new();
        let p = Policy::for_tests(&h.1);
        for inside in ["Data/Documents/repo/.git/HEAD", "Data/Fotos.photoslibrary/x"] {
            let h2 = Home::new();
            h2.file(&format!("Library/Containers/com.foo.a/{inside}"));
            let p = Policy::for_tests(&h2.1);
            let o = Origin::Leftover { app: h2.1.clone(), id: "com.foo.a".into(), name: "A1x".into() };
            assert!(p.check(&h2.1.join("Library/Containers/com.foo.a"), &o).is_err(), "{inside}");
        }
        h.file("Library/Containers/com.foo.a/Data/x");
        let o = Origin::Leftover { app: h.1.clone(), id: "com.foo.a".into(), name: "A1x".into() };
        assert!(p.check(&h.1.join("Library/Containers/com.foo.a"), &o).is_ok());
    }

    #[test]
    fn leftovers_are_verified_again() {
        let h = Home::new();
        let p = Policy::for_tests(&h.1);
        let check = |f: &str, id: &str| {
            h.file(f);
            p.check(&h.1.join(f), &Origin::Leftover { app: h.1.join("Applications/A.app"), id: id.into(), name: "A1x".into() }).map(|_| ())
        };
        assert_eq!(check("Library/Preferences/com.foo.a.plist", "com.foo.a"), Ok(()));
        assert_eq!(check("Library/Preferences/com.foo.b.plist", "com.foo.a"), Err(Deny::OutsideRule));
        assert_eq!(check("Library/Keychains/com.foo.a", "com.foo.a"), Err(Deny::Protected));
        assert_eq!(check("Documents/com.foo.a", "com.foo.a"), Err(Deny::OutsideRule));
        assert_eq!(check("Library/Containers/com.docker.docker/x", "com.docker.docker"), Err(Deny::Protected));
        let docker = Origin::Leftover { app: h.1.clone(), id: "com.docker.docker".into(), name: "Docker".into() };
        assert_eq!(p.check(&h.1.join("Library/Containers/com.docker.docker"), &docker), Err(Deny::Protected));
    }

    #[test]
    fn icloud_blocks_synced_folders() {
        let h = Home::new();
        let (a, b) = (h.file("Documents/a"), h.file("Downloads/b"));
        let p = Policy::new(&h.1, true).unwrap();
        assert_eq!(p.check(&a, &Origin::Manual), Err(Deny::ICloud));
        assert!(p.check(&b, &Origin::Manual).is_ok());
    }

    #[test]
    fn rules_only_reach_their_scope() {
        let h = Home::new();
        let dd = h.dir("Library/Developer/Xcode/DerivedData/App-abc");
        assert!(h.rule(&dd, RuleId::DerivedData).is_ok());
        assert_eq!(h.rule(dd.parent().unwrap(), RuleId::DerivedData), Err(Deny::OutsideRule));
        assert_eq!(h.rule(&h.dir("Library/Developer/Xcode/UserData"), RuleId::DerivedData), Err(Deny::OutsideRule));
        assert_eq!(h.rule(&dd, RuleId::Npm), Err(Deny::OutsideRule));
        let log = h.file("Library/Logs/x/a.log");
        assert_eq!(h.rule(&log, RuleId::Logs), Err(Deny::Recent));
        let old = std::time::SystemTime::now() - std::time::Duration::from_secs(LOG_AGE + 60);
        fs::File::options().write(true).open(&log).unwrap().set_modified(old).unwrap();
        assert!(h.rule(&log, RuleId::Logs).is_ok());
        let go = h.dir("Library/Caches/go-build");
        assert!(h.rule(&go, RuleId::Go).is_ok());
        h.dir("Library/Caches/go-build/fuzz");
        assert_eq!(h.rule(&go, RuleId::Go), Err(Deny::ContainsProtected));
        assert_eq!(h.rule(&h.dir("Library/Caches/JetBrains"), RuleId::OtherCaches), Err(Deny::OutsideRule));
        assert!(h.rule(&h.dir("Library/Caches/Google/Chrome"), RuleId::OtherCaches).is_ok());
        assert_eq!(h.rule(&h.dir("Library/Caches/Google/AndroidStudio2026.1"), RuleId::OtherCaches), Err(Deny::OutsideRule));
        assert_eq!(h.rule(&h.file("Library/Logs/x/a.db"), RuleId::Logs), Err(Deny::OutsideRule));
        assert_eq!(h.rule(&h.dir("Library/Caches/com.apple.Safari"), RuleId::OtherCaches), Err(Deny::OutsideRule));
        assert_eq!(h.rule(&h.dir("Library/Caches/Google"), RuleId::OtherCaches), Err(Deny::OutsideRule));
        assert!(h.rule(&h.dir("Library/Caches/Otra"), RuleId::OtherCaches).is_ok());
    }
}
