//! Archivos con el mismo contenido en las carpetas personales.

use crate::guard::{Origin, Policy, is_bare_repo, is_library, is_synced, regenerable};
use crate::kind::Kind;
use crate::rules::{Item, Target};
use crate::scan::{self, Progress, SF_DATALESS};
use crate::system;
use rayon::prelude::*;
use std::collections::{HashMap, HashSet};
use std::fs::{self, File};
use std::io::{self, Read, Seek, SeekFrom};
use std::os::darwin::fs::MetadataExt as _;
use std::os::unix::ffi::OsStrExt;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering::Relaxed;

pub const ROOTS: [&str; 6] = ["Desktop", "Documents", "Downloads", "Movies", "Music", "Pictures"];
const MIN: u64 = 1_000_000;
/// Solo archivos que una persona guarda. Los demás suelen ser piezas de un programa
/// o de una base de datos, donde una copia idéntica también hace falta.
const KINDS: [Kind; 5] = [Kind::Video, Kind::Image, Kind::Audio, Kind::Document, Kind::Archive];
/// Archivos y carpetas que delatan un proyecto: ahí cada copia puede hacer falta.
const PROJECT: [&str; 16] = [
    "package.json", "Cargo.toml", "go.mod", "pyproject.toml", "pom.xml", "build.gradle", "build.gradle.kts", "composer.json",
    "Gemfile", "Package.swift", "pubspec.yaml", "CMakeLists.txt", "Makefile", "index.html", "ProjectSettings", "Ableton Project Info",
];
const PROJECT_EXT: [&str; 11] =
    ["xcodeproj", "xcworkspace", "sln", "uproject", "lrcat", "cocatalog", "prproj", "aep", "als", "flp", "indd"];
const EDGE: u64 = 64 << 10;

#[derive(Clone, Debug, PartialEq)]
pub struct Copy {
    pub path: PathBuf,
    pub modified: u64,
    /// Las copias con el mismo valor comparten el espacio en disco.
    clone: u64,
    /// Lo que ocupa de verdad; cero si otro enlace mantiene el archivo.
    disk: u64,
}

#[derive(Clone, Debug, PartialEq)]
pub struct Group {
    pub size: u64,
    /// La primera es la que se propone conservar.
    pub copies: Vec<Copy>,
}

impl Group {
    /// Espacio que se recupera al dejar solo la primera.
    pub fn reclaimable(&self) -> u64 {
        self.extras().iter().map(|i| i.size).sum()
    }

    pub fn keep(&mut self, index: usize) {
        let c = self.copies.remove(index);
        self.copies.insert(0, c);
    }

    /// Todas las copias salvo la que se conserva.
    pub fn extras(&self) -> Vec<Item> {
        let keep = &self.copies[0];
        let mut seen = HashSet::from([keep.clone]);
        self.copies[1..]
            .iter()
            .map(|c| Item {
                label: c.path.file_name().unwrap_or_default().to_string_lossy().into_owned(),
                size: if seen.insert(c.clone) { c.disk } else { 0 },
                target: Target::Path(c.path.clone(), Origin::Duplicate { keep: keep.path.clone() }),
                owner: None,
            })
            .collect()
    }
}

struct Candidate {
    copy: Copy,
    size: u64,
}

/// `None` si se cancela. `progress.files` cuenta los archivos vistos y `bytes`, lo leído.
pub fn find(policy: &Policy, progress: &Progress) -> Option<Vec<Group>> {
    system::keep_access_times();
    let found: Vec<Candidate> = ROOTS
        .par_iter()
        .filter(|r| !(policy.icloud() && ["Desktop", "Documents"].contains(*r)))
        .flat_map(|r| walk(&policy.home().join(r), true, progress))
        .collect();
    let mut inodes = HashSet::new();
    let mut by_size: HashMap<u64, Vec<Candidate>> = HashMap::new();
    for c in found {
        let Ok(m) = fs::symlink_metadata(&c.copy.path) else { continue };
        // Un enlace duro es el mismo archivo, no una copia.
        if inodes.insert((m.dev(), m.ino())) {
            by_size.entry(c.size).or_default().push(c);
        }
    }
    let same_size = by_size.into_values().filter(|v| v.len() > 1);
    let same_edges: Vec<Vec<Candidate>> = split(same_size.collect(), progress, edges);
    let equal = split(same_edges, progress, whole);
    if progress.cancel.load(Relaxed) {
        return None;
    }
    let mut groups: Vec<Group> = equal
        .into_iter()
        .map(|v| {
            let size = v[0].size;
            let mut copies: Vec<Copy> = v.into_iter().map(|c| c.copy).collect();
            let downloads = policy.home().join("Downloads");
            // Se prefiere conservar la más antigua fuera de Descargas.
            copies.sort_by_key(|c| (c.path.starts_with(&downloads), c.modified, c.path.as_os_str().len(), c.path.clone()));
            Group { size, copies }
        })
        .collect();
    groups.sort_by_key(|g| (std::cmp::Reverse(g.reclaimable()), g.copies[0].path.clone()));
    Some(groups)
}

/// `root`: un archivo de proyecto suelto en Descargas no la convierte en un proyecto.
fn walk(dir: &Path, root: bool, progress: &Progress) -> Vec<Candidate> {
    if progress.cancel.load(Relaxed) || dir.join(".git").symlink_metadata().is_ok() || is_bare_repo(dir) || regenerable(dir) {
        return vec![];
    }
    let Ok(here) = fs::symlink_metadata(dir) else { return vec![] };
    // Una carpeta principal que es un enlace lleva a rutas que no se pueden comprobar.
    if !here.is_dir() {
        return vec![];
    }
    let entries: Vec<fs::DirEntry> = fs::read_dir(dir).into_iter().flatten().flatten().collect();
    let project = |e: &fs::DirEntry| {
        let name = e.file_name();
        PROJECT.iter().any(|p| name == *p)
            || Path::new(&name).extension().is_some_and(|x| PROJECT_EXT.iter().any(|p| x.eq_ignore_ascii_case(p)))
    };
    if !root && entries.iter().any(project) {
        return vec![];
    }
    let (mut dirs, mut out) = (vec![], vec![]);
    for entry in entries {
        let name = entry.file_name();
        let Some(name) = name.to_str() else { continue };
        let Ok(meta) = entry.metadata() else { continue };
        if name.starts_with('.') || meta.dev() != here.dev() || meta.st_flags() & SF_DATALESS != 0 {
            continue;
        }
        let path = entry.path();
        if meta.is_dir() {
            if !is_library(&path) && !is_synced(name) && !system::is_package(&path) {
                dirs.push(path);
            }
        } else if meta.is_file() {
            progress.files.fetch_add(1, Relaxed);
            if meta.len() >= MIN && KINDS.contains(&Kind::of_file(name)) {
                let clone = system::clone_id(&path).unwrap_or(meta.ino());
                let disk = if meta.nlink() > 1 { 0 } else { scan::allocated(&meta) };
                out.push(Candidate { size: meta.len(), copy: Copy { path, modified: meta.mtime().max(0) as u64, clone, disk } });
            }
        }
    }
    out.extend(dirs.into_par_iter().flat_map(|d| walk(&d, false, progress)).collect::<Vec<_>>());
    out
}

type Hash = fn(&Path, u64, &Progress) -> io::Result<blake3::Hash>;

/// Separa cada grupo según el hash y descarta lo que se queda solo.
fn split(groups: Vec<Vec<Candidate>>, progress: &Progress, hash: Hash) -> Vec<Vec<Candidate>> {
    groups
        .into_par_iter()
        .flat_map(|group| {
            let hashed: Vec<_> = group.into_par_iter().filter_map(|c| Some((hash(&c.copy.path, c.size, progress).ok()?, c))).collect();
            let mut by_hash: HashMap<blake3::Hash, Vec<Candidate>> = HashMap::new();
            for (h, c) in hashed {
                by_hash.entry(h).or_default().push(c);
            }
            by_hash.into_values().filter(|v| v.len() > 1).collect::<Vec<_>>()
        })
        .collect()
}

fn edges(path: &Path, size: u64, _: &Progress) -> io::Result<blake3::Hash> {
    let mut f = File::open(path)?;
    let mut buf = vec![0; EDGE as usize];
    let mut h = blake3::Hasher::new();
    f.read_exact(&mut buf)?;
    h.update(&buf);
    f.seek(SeekFrom::Start(size - EDGE))?;
    f.read_exact(&mut buf)?;
    h.update(&buf);
    Ok(h.finalize())
}

fn whole(path: &Path, _: u64, progress: &Progress) -> io::Result<blake3::Hash> {
    let mut f = File::open(path)?;
    let mut buf = vec![0; 1 << 20];
    let mut h = blake3::Hasher::new();
    loop {
        if progress.cancel.load(Relaxed) {
            return Err(io::ErrorKind::Interrupted.into());
        }
        match f.read(&mut buf)? {
            0 => return Ok(h.finalize()),
            n => {
                h.update(&buf[..n]);
                progress.bytes.fetch_add(n as u64, Relaxed);
            }
        }
    }
}

/// Comparación byte a byte. Falso también si son el mismo archivo o no se pueden leer.
pub fn identical(a: &Path, b: &Path) -> bool {
    let check = || -> io::Result<bool> {
        let (ma, mb) = (fs::symlink_metadata(a)?, fs::symlink_metadata(b)?);
        if !ma.is_file() || !mb.is_file() || ma.len() != mb.len() || (ma.dev(), ma.ino()) == (mb.dev(), mb.ino()) {
            return Ok(false);
        }
        let (mut fa, mut fb) = (File::open(a)?, File::open(b)?);
        let (mut ba, mut bb) = (vec![0; 1 << 20], vec![0; 1 << 20]);
        let mut left = ma.len();
        while left > 0 {
            let n = left.min(1 << 20) as usize;
            fa.read_exact(&mut ba[..n])?;
            fb.read_exact(&mut bb[..n])?;
            if ba[..n] != bb[..n] {
                return Ok(false);
            }
            left -= n as u64;
        }
        Ok(true)
    };
    system::keep_access_times();
    a.as_os_str().as_bytes() != b.as_os_str().as_bytes() && check().unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Env(#[allow(dead_code)] tempfile::TempDir, PathBuf);

    impl Env {
        fn new() -> Env {
            let t = tempfile::tempdir().unwrap();
            let p = fs::canonicalize(t.path()).unwrap();
            Env(t, p)
        }
        fn put(&self, rel: &str, fill: u8, last: u8) -> PathBuf {
            let p = self.1.join(rel);
            fs::create_dir_all(p.parent().unwrap()).unwrap();
            let mut v = vec![fill; 1_500_000];
            *v.last_mut().unwrap() = last;
            fs::write(&p, v).unwrap();
            p
        }
        fn find(&self) -> Vec<Group> {
            find(&Policy::for_tests(&self.1), &Progress::default()).unwrap()
        }
    }

    #[test]
    fn groups_equal_files_only() {
        let e = Env::new();
        let keep = e.put("Documents/a.mov", 1, 1);
        let extra = e.put("Downloads/a (1).mov", 1, 1);
        e.put("Downloads/otro_final.mov", 1, 2);
        // Distinto solo en el centro: lo detecta el hash completo.
        let mid = e.put("Downloads/centro.mov", 1, 1);
        let mut v = fs::read(&mid).unwrap();
        v[700_000] = 9;
        fs::write(&mid, v).unwrap();
        fs::write(e.1.join("Downloads/chico1"), "x").unwrap();
        fs::write(e.1.join("Downloads/chico2"), "x").unwrap();
        let g = e.find();
        assert_eq!(g.len(), 1);
        assert_eq!(g[0].copies.iter().map(|c| &c.path).collect::<Vec<_>>(), [&keep, &extra]);
        assert_eq!(g[0].reclaimable(), scan::measure(&e.1.join("Documents/a.mov")));
        let x = g[0].extras();
        assert_eq!(x.len(), 1);
        assert_eq!(x[0].target, Target::Path(extra, Origin::Duplicate { keep }));
    }

    #[test]
    fn skips_projects_packages_hidden_and_links() {
        let e = Env::new();
        let a = e.put("Documents/a.mov", 1, 1);
        for p in ["Desktop/repo/b.mov", "Desktop/.oculta/b.mov", "Desktop/X.app/b.mov", "Pictures/F.photoslibrary/b.mov", "Documents/Dropbox/b.mov", "Library/b.mov"] {
            e.put(p, 1, 1);
        }
        // Piezas de una base de datos y recursos de un proyecto.
        for p in ["Desktop/db/#ib_redo1", "Desktop/db/#ib_redo2", "Desktop/db/t.ibd", "Desktop/web/logo.png"] {
            e.put(p, 1, 1);
        }
        fs::write(e.1.join("Desktop/web/package.json"), "{}").unwrap();
        fs::create_dir(e.1.join("Desktop/repo/.git")).unwrap();
        fs::hard_link(&a, e.1.join("Documents/duro.mov")).unwrap();
        std::os::unix::fs::symlink(&a, e.1.join("Documents/simbolico.mov")).unwrap();
        assert!(e.find().is_empty());
    }

    #[test]
    fn clones_do_not_count_as_space() {
        let e = Env::new();
        let a = e.put("Documents/a.mov", 1, 1);
        let ok = std::process::Command::new("/bin/cp").arg("-c").args([&a, &e.1.join("Documents/clon.mov")]).status().unwrap();
        assert!(ok.success());
        let g = e.find();
        assert_eq!((g.len(), g[0].reclaimable()), (1, 0));
        e.put("Documents/real.mov", 1, 1);
        assert_eq!(e.find()[0].reclaimable(), scan::measure(&e.1.join("Documents/a.mov")));
    }

    #[test]
    fn reading_keeps_access_time() {
        let e = Env::new();
        let (a, _) = (e.put("Documents/a.mov", 1, 1), e.put("Documents/b.mov", 1, 1));
        let old = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        File::options().write(true).open(&a).unwrap().set_times(fs::FileTimes::new().set_accessed(old)).unwrap();
        assert_eq!(e.find().len(), 1);
        assert_eq!(fs::metadata(&a).unwrap().atime(), 1_000_000);
    }

    #[test]
    fn projects_links_and_sizes() {
        let e = Env::new();
        for (dir, mark) in [("w", "index.html"), ("s", "Package.swift"), ("l", "Fotos.lrcat"), ("x", "A.xcodeproj")] {
            e.put(&format!("Documents/{dir}/logo.png"), 1, 1);
            fs::write(e.1.join(format!("Documents/{dir}/{mark}")), "x").unwrap();
        }
        // Una carpeta principal enlazada no se recorre.
        e.put("Datos/a.mov", 1, 1);
        std::os::unix::fs::symlink(e.1.join("Datos"), e.1.join("Movies")).unwrap();
        let a = e.put("Downloads/a.mov", 1, 1);
        assert!(e.find().is_empty());
        // Un archivo de proyecto suelto en Descargas no la descarta.
        fs::write(e.1.join("Downloads/package.json"), "{}").unwrap();
        let b = e.put("Downloads/b.mov", 1, 1);
        assert_eq!(e.find().len(), 1);
        // Otro enlace mantiene el espacio ocupado.
        fs::hard_link(&a, e.1.join("otro1")).unwrap();
        fs::hard_link(&b, e.1.join("otro2")).unwrap();
        assert_eq!(e.find()[0].reclaimable(), 0);
    }

    #[test]
    fn identical_is_exact() {
        let e = Env::new();
        let a = e.put("a", 1, 1);
        assert!(identical(&a, &e.put("b", 1, 1)));
        assert!(!identical(&a, &e.put("c", 1, 2)));
        assert!(!identical(&a, &a) && !identical(&a, &e.1.join("no")));
        fs::hard_link(&a, e.1.join("d")).unwrap();
        assert!(!identical(&a, &e.1.join("d")));
    }
}
