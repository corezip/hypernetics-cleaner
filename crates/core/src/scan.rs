//! Análisis del disco en paralelo y en solo lectura.

use crate::disk;
use crate::kind::Kind;
use rayon::prelude::*;
use serde::{Deserialize, Serialize};
use std::collections::{BTreeMap, HashSet};
use std::fs::{self, Metadata};
use std::os::darwin::fs::MetadataExt as _;
use std::os::unix::fs::MetadataExt as _;
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::Relaxed};

/// Lo que pese menos se suma a su carpeta sin guardarse por separado.
const MIN_NODE: u64 = 1_000_000;
const MIN_LARGE: u64 = 50_000_000;
const MAX_LARGE: usize = 1000;
/// Contenido que solo está en iCloud: leerlo provocaría su descarga.
pub const SF_DATALESS: u32 = 0x4000_0000;

#[derive(Default)]
pub struct Progress {
    pub files: AtomicU64,
    pub bytes: AtomicU64,
    pub cancel: AtomicBool,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Node {
    /// Nombre; en las raíces, la ruta completa.
    pub name: String,
    pub size: u64,
    pub files: u64,
    pub is_dir: bool,
    /// De mayor a menor.
    pub children: Vec<Node>,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
pub struct FileInfo {
    pub path: PathBuf,
    pub size: u64,
    pub modified: u64,
    pub accessed: u64,
    pub kind: Kind,
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Total {
    pub size: u64,
    pub files: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Scan {
    pub roots: Vec<Node>,
    pub kinds: BTreeMap<Kind, Total>,
    pub large: Vec<FileInfo>,
    pub denied: u64,
    pub files: u64,
    pub at: u64,
}

impl Scan {
    pub fn total(&self) -> u64 {
        self.roots.iter().map(|r| r.size).sum()
    }

    /// Nodo de una ruta, si pesa lo suficiente para haberse guardado.
    pub fn find(&self, path: &Path) -> Option<&Node> {
        let root = self.roots.iter().find(|r| path.starts_with(&r.name))?;
        let mut node = root;
        for part in path.strip_prefix(&root.name).ok()? {
            let part = part.to_str()?;
            node = node.children.iter().find(|c| c.name == part)?;
        }
        Some(node)
    }

    pub fn save(&self, file: &Path) -> std::io::Result<()> {
        if let Some(dir) = file.parent() {
            fs::create_dir_all(dir)?;
        }
        let tmp = file.with_extension("tmp");
        fs::write(&tmp, serde_json::to_vec(self)?)?;
        fs::rename(tmp, file)
    }

    pub fn load(file: &Path) -> Option<Scan> {
        serde_json::from_slice(&fs::read(file).ok()?).ok()
    }
}

struct Ctx<'a> {
    progress: &'a Progress,
    dev: u64,
    links: &'a Mutex<HashSet<(u64, u64)>>,
    large: &'a Mutex<Vec<FileInfo>>,
    kinds: &'a [(AtomicU64, AtomicU64)],
    denied: &'a AtomicU64,
}

/// Espacio realmente ocupado en disco.
pub fn allocated(m: &Metadata) -> u64 {
    m.blocks() * 512
}

/// Analiza las raíces, que no deben contenerse entre sí. `None` si se cancela.
pub fn scan(roots: &[PathBuf], progress: &Progress) -> Option<Scan> {
    let links = Mutex::default();
    let large = Mutex::default();
    let denied = AtomicU64::new(0);
    let kinds: Vec<(AtomicU64, AtomicU64)> = Kind::ALL.iter().map(|_| Default::default()).collect();

    let pool = rayon::ThreadPoolBuilder::new()
        .num_threads(std::thread::available_parallelism().map_or(8, |n| n.get()).max(4))
        .stack_size(16 << 20)
        .build()
        .ok()?;
    let mut nodes: Vec<Node> = pool.install(|| {
        roots
            .par_iter()
            .filter_map(|root| {
                let meta = fs::symlink_metadata(root).ok().filter(Metadata::is_dir)?;
                let ctx = Ctx {
                    progress,
                    dev: meta.dev(),
                    links: &links,
                    large: &large,
                    kinds: &kinds,
                    denied: &denied,
                };
                let hint = root.file_name().and_then(|n| n.to_str()).and_then(Kind::of_dir);
                Some(walk(root, root.to_str()?.to_owned(), &meta, hint, &ctx))
            })
            .collect()
    });
    if progress.cancel.load(Relaxed) {
        return None;
    }
    nodes.sort_by(|a, b| b.size.cmp(&a.size));
    let mut large: Vec<FileInfo> = large.into_inner().unwrap();
    large.sort_by(|a, b| b.size.cmp(&a.size));
    large.truncate(MAX_LARGE);
    Some(Scan {
        roots: nodes,
        kinds: Kind::ALL
            .iter()
            .zip(&kinds)
            .map(|(k, (s, n))| (*k, Total { size: s.load(Relaxed), files: n.load(Relaxed) }))
            .collect(),
        large,
        denied: denied.into_inner(),
        files: progress.files.load(Relaxed),
        at: disk::now(),
    })
}

fn walk(path: &Path, name: String, meta: &Metadata, hint: Option<Kind>, ctx: &Ctx) -> Node {
    let mut node = Node { name, size: allocated(meta), files: 0, is_dir: true, children: vec![] };
    if ctx.progress.cancel.load(Relaxed) || meta.st_flags() & SF_DATALESS != 0 {
        return node;
    }
    let Ok(entries) = fs::read_dir(path) else {
        ctx.denied.fetch_add(1, Relaxed);
        return node;
    };
    let mut dirs = vec![];
    for entry in entries.flatten() {
        // `DirEntry::metadata` no sigue enlaces simbólicos.
        let Ok(meta) = entry.metadata() else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        if meta.is_dir() {
            if meta.dev() == ctx.dev {
                dirs.push((entry.path(), name, meta));
            }
            continue;
        }
        node.files += 1;
        if meta.nlink() > 1 && !ctx.links.lock().unwrap().insert((meta.dev(), meta.ino())) {
            continue;
        }
        let size = allocated(&meta);
        node.size += size;
        let kind = hint.unwrap_or_else(|| Kind::of_file(&name));
        let (bytes, count) = &ctx.kinds[kind as usize];
        bytes.fetch_add(size, Relaxed);
        count.fetch_add(1, Relaxed);
        ctx.progress.bytes.fetch_add(size, Relaxed);
        if size >= MIN_LARGE && meta.is_file() {
            ctx.large.lock().unwrap().push(FileInfo {
                path: entry.path(),
                size,
                modified: meta.mtime().max(0) as u64,
                accessed: meta.atime().max(0) as u64,
                kind,
            });
        }
        if size >= MIN_NODE {
            node.children.push(Node { name, size, files: 1, is_dir: false, children: vec![] });
        }
    }
    ctx.progress.files.fetch_add(node.files, Relaxed);
    let subs: Vec<Node> = dirs
        .into_par_iter()
        .map(|(path, name, meta)| {
            let hint = hint.or_else(|| Kind::of_dir(&name));
            walk(&path, name, &meta, hint, ctx)
        })
        .collect();
    for sub in subs {
        node.size += sub.size;
        node.files += sub.files;
        if sub.size >= MIN_NODE {
            node.children.push(sub);
        }
    }
    node.children.sort_by(|a, b| b.size.cmp(&a.size));
    node.children.shrink_to_fit();
    node
}

/// Tamaño de una ruta suelta.
pub fn measure(path: &Path) -> u64 {
    match fs::symlink_metadata(path) {
        Ok(m) if m.is_dir() => {
            scan(&[path.to_owned()], &Progress::default()).map_or(0, |s| s.total())
        }
        Ok(m) => allocated(&m),
        Err(_) => 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::{Seek, SeekFrom, Write};
    use std::os::unix::fs::{PermissionsExt, symlink};
    use std::process::Command;

    fn file(p: PathBuf, len: usize) {
        fs::create_dir_all(p.parent().unwrap()).unwrap();
        fs::write(p, vec![7u8; len]).unwrap();
    }

    fn run(p: &Path) -> Scan {
        scan(&[p.to_owned()], &Progress::default()).unwrap()
    }

    #[test]
    fn matches_du() {
        let t = tempfile::tempdir().unwrap();
        for i in 0..60 {
            file(t.path().join(format!("d{}/s{}/f{i}.txt", i % 5, i % 3)), 1000 * i + 1);
        }
        fs::hard_link(t.path().join("d1/s1/f1.txt"), t.path().join("copia")).unwrap();
        let out = Command::new("/usr/bin/du").arg("-sk").arg(t.path()).output().unwrap();
        let kb: u64 = String::from_utf8(out.stdout).unwrap().split_whitespace().next().unwrap().parse().unwrap();
        let diff = run(t.path()).total().abs_diff(kb * 1024);
        assert!(diff * 100 <= kb * 1024, "diferencia {diff}");
    }

    #[test]
    fn hard_links_count_once_and_symlinks_are_not_followed() {
        let t = tempfile::tempdir().unwrap();
        let outside = tempfile::tempdir().unwrap();
        file(outside.path().join("grande"), 5_000_000);
        file(t.path().join("a"), 2_000_000);
        fs::hard_link(t.path().join("a"), t.path().join("b")).unwrap();
        symlink(outside.path(), t.path().join("enlace")).unwrap();
        let s = run(t.path());
        assert!((2_000_000..2_100_000).contains(&s.total()), "{}", s.total());
    }

    #[test]
    fn sparse_files_use_allocated_size() {
        let t = tempfile::tempdir().unwrap();
        let mut f = fs::File::create(t.path().join("disco.img")).unwrap();
        f.seek(SeekFrom::Start(1 << 30)).unwrap();
        f.write_all(b"x").unwrap();
        f.sync_all().unwrap();
        assert!(run(t.path()).total() < 50_000_000);
    }

    #[test]
    fn cancel_returns_none() {
        let t = tempfile::tempdir().unwrap();
        let p = Progress::default();
        p.cancel.store(true, Relaxed);
        assert!(scan(&[t.path().to_owned()], &p).is_none());
    }

    #[test]
    fn unreadable_folder_is_counted() {
        let t = tempfile::tempdir().unwrap();
        let d = t.path().join("privada");
        fs::create_dir(&d).unwrap();
        fs::set_permissions(&d, fs::Permissions::from_mode(0)).unwrap();
        let s = run(t.path());
        fs::set_permissions(&d, fs::Permissions::from_mode(0o755)).unwrap();
        assert_eq!(s.denied, 1);
    }

    #[test]
    fn finds_nodes_and_round_trips() {
        let t = tempfile::tempdir().unwrap();
        file(t.path().join("x/y/v.mov"), 3_000_000);
        file(t.path().join("x/nota.txt"), 10);
        let s = run(t.path());
        assert_eq!(s.find(&t.path().join("x/y")).unwrap().files, 1);
        assert!(s.find(&t.path().join("x/nota.txt")).is_none());
        assert_eq!(s.kinds[&Kind::Video].files, 1);
        let f = t.path().join("g/s.json");
        s.save(&f).unwrap();
        assert_eq!(Scan::load(&f).unwrap(), s);
    }
}
