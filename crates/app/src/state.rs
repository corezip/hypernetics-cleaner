use cleaner_core::apps::{self, App};
use cleaner_core::clean::{self, Prepared, Report};
use cleaner_core::disk::{self, Space};
use cleaner_core::dups::{self, Group};
use cleaner_core::guard::{Origin, Policy};
use cleaner_core::rules::{self, Finding, Item, Risk, Target};
use cleaner_core::scan::{Progress, Scan};
use cleaner_core::system;
use dioxus::core::{ScopeId, spawn_forever};
use dioxus::prelude::*;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::Ordering::Relaxed;
use std::time::Duration;

#[derive(Clone, Copy, PartialEq)]
pub enum Screen {
    Home,
    Explore,
    Clean,
    Apps,
    Review,
    History,
}

#[derive(Clone, PartialEq)]
pub struct Outcome {
    pub report: Report,
    pub freed: i64,
    pub moved: u64,
}

#[derive(Clone, Copy, PartialEq)]
pub struct State {
    pub screen: Signal<Screen>,
    pub space: Signal<Space>,
    pub scan: Signal<Option<Arc<Scan>>>,
    pub findings: Signal<Vec<Finding>>,
    /// Archivos y bytes leídos mientras hay un análisis en marcha.
    pub progress: Signal<Option<(u64, u64)>>,
    cancel: Signal<Option<Arc<Progress>>>,
    /// Preparando la lista de limpieza.
    pub searching: Signal<bool>,
    pub selection: Signal<Vec<Item>>,
    pub prepared: Signal<Option<Vec<Prepared>>>,
    pub rejected: Signal<Vec<(String, String)>>,
    pub cleaning: Signal<Option<usize>>,
    pub outcome: Signal<Option<Outcome>>,
    pub toast: Signal<Option<String>>,
    toast_id: Signal<u64>,
    pub path: Signal<Vec<String>>,
    pub apps: Signal<Option<Vec<App>>>,
    pub groups: Signal<Option<Vec<Group>>>,
    /// Archivos vistos y bytes comparados mientras se buscan duplicados.
    pub comparing: Signal<Option<(u64, u64)>>,
    compare_cancel: Signal<Option<Arc<Progress>>>,
    /// Descartan resultados de búsquedas y revisiones ya superadas.
    show_id: Signal<u64>,
    apps_id: Signal<u64>,
    review_id: Signal<u64>,
}

pub fn home() -> PathBuf {
    std::env::home_dir().expect("carpeta personal")
}

fn data(file: &str) -> PathBuf {
    home().join("Library/Application Support/Cleaner Mac").join(file)
}

pub fn history_file() -> PathBuf {
    data("history.jsonl")
}

pub fn space() -> Space {
    disk::space(&home()).unwrap_or_default()
}

fn policy() -> Option<Policy> {
    Policy::new(&home(), system::icloud_synced()).ok()
}

/// Ejecuta trabajo pesado fuera del hilo de la interfaz.
pub async fn blocking<T: Send + 'static>(f: impl FnOnce() -> T + Send + 'static) -> Option<T> {
    tokio::task::spawn_blocking(f).await.ok()
}

/// Las tareas largas viven en la raíz, así que sus señales también.
fn shared<T: 'static>(value: T) -> Signal<T> {
    Signal::new_in_scope(value, ScopeId::ROOT)
}

impl State {
    pub fn new() -> State {
        State {
            screen: shared(Screen::Home),
            space: shared(space()),
            scan: shared(None),
            findings: shared(vec![]),
            progress: shared(None),
            cancel: shared(None),
            searching: shared(false),
            selection: shared(vec![]),
            prepared: shared(None),
            rejected: shared(vec![]),
            cleaning: shared(None),
            outcome: shared(None),
            toast: shared(None),
            toast_id: shared(0),
            path: shared(vec![]),
            show_id: shared(0),
            apps_id: shared(0),
            apps: shared(None),
            groups: shared(None),
            comparing: shared(None),
            compare_cancel: shared(None),
            review_id: shared(0),
        }
    }

    pub fn go(mut self, s: Screen) {
        if self.cleaning.peek().is_none() {
            self.screen.set(s);
        }
    }

    pub fn say(mut self, text: impl Into<String>) {
        self.toast.set(Some(text.into()));
        self.toast_id += 1;
        let id = *self.toast_id.peek();
        spawn_forever(async move {
            tokio::time::sleep(Duration::from_secs(4)).await;
            if *self.toast_id.peek() == id {
                self.toast.set(None);
            }
        });
    }

    /// Recupera el último análisis guardado.
    pub fn restore(self) {
        spawn_forever(async move {
            if let Some(Some(s)) = blocking(|| Scan::load(&data("scan.json"))).await
                && self.progress.peek().is_none()
            {
                self.show(Arc::new(s)).await;
            }
        });
    }

    pub fn analyze(mut self) {
        if self.progress.peek().is_some() || self.cleaning.peek().is_some() {
            return;
        }
        let p = Arc::new(Progress::default());
        self.cancel.set(Some(p.clone()));
        self.progress.set(Some((0, 0)));
        spawn_forever(async move {
            let shared = p.clone();
            let mut job = tokio::task::spawn_blocking(move || {
                let mut roots = vec![home()];
                roots.extend(["/Applications", "/Library", "/opt/homebrew"].map(PathBuf::from));
                let scan = cleaner_core::scan::scan(&roots, &shared)?;
                let _ = scan.save(&data("scan.json"));
                Some(Arc::new(scan))
            });
            let done = loop {
                tokio::select! {
                    r = &mut job => break r.ok().flatten(),
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {
                        self.progress.set(Some((p.files.load(Relaxed), p.bytes.load(Relaxed))));
                    }
                }
            };
            self.progress.set(None);
            self.cancel.set(None);
            match done {
                Some(s) => self.show(s).await,
                None => self.say("Análisis cancelado."),
            }
        });
    }

    pub fn stop(self) {
        if let Some(p) = self.cancel.peek().as_ref() {
            p.cancel.store(true, Relaxed);
        }
    }

    async fn show(mut self, scan: Arc<Scan>) {
        self.show_id += 1;
        let id = *self.show_id.peek();
        self.space.set(space());
        self.path.set(vec![]);
        self.scan.set(Some(scan.clone()));
        self.searching.set(true);
        let local = blocking(move || policy().map(|p| rules::find(&p, &scan)).unwrap_or_default()).await;
        let local = local.unwrap_or_default();
        if *self.show_id.peek() != id {
            return;
        }
        // Conserva lo elegido a mano y marca lo seguro, salvo lo que el usuario desmarcó.
        let declined: Vec<Target> = self.findings.peek().iter().filter(|f| f.risk == Risk::Safe).flat_map(|f| &f.items)
            .map(|i| i.target.clone()).filter(|t| !self.selection.peek().iter().any(|s| s.target == *t)).collect();
        let mut sel: Vec<Item> = self.selection.peek().iter().filter(|i| !matches!(i.target, Target::Path(_, Origin::Rule(_)) | Target::Action(_))).cloned().collect();
        sel.extend(local.iter().filter(|f| f.risk == Risk::Safe).flat_map(|f| f.items.clone()).filter(|i| !declined.contains(&i.target)));
        self.selection.set(sel);
        self.findings.set(local.clone());
        self.load_apps();
        let external = blocking(|| policy().map(|p| rules::find_external(&p)).unwrap_or_default()).await;
        if *self.show_id.peek() != id {
            return;
        }
        let mut all = local;
        all.extend(external.unwrap_or_default());
        rules::order(&mut all);
        self.findings.set(all);
        self.searching.set(false);
    }

    pub fn selected(&self, target: &Target) -> bool {
        self.selection.read().iter().any(|i| i.target == *target)
    }

    pub fn set(mut self, items: &[Item], on: bool) {
        let mut sel = self.selection.write();
        sel.retain(|s| !items.iter().any(|i| i.target == s.target));
        if on {
            sel.extend(items.iter().filter(|i| i.target != Target::Info).cloned());
        }
    }

    /// Añade o quita algo elegido en Explorar, si está permitido.
    pub fn toggle_path(self, path: PathBuf, size: u64) {
        let known = self.findings.peek().iter().flat_map(|f| &f.items).find(|i| matches!(&i.target, Target::Path(p, _) if *p == path)).cloned();
        let known = known.or_else(|| self.apps.peek().iter().flatten().find(|a| a.path == path).map(App::item));
        let label = path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned());
        let item = known.unwrap_or(Item { label, size, target: Target::Path(path.clone(), Origin::Manual), owner: None });
        if self.selected(&item.target) {
            self.set(&[item], false);
            return;
        }
        let Target::Path(_, origin) = item.target.clone() else { return };
        spawn_forever(async move {
            match blocking(move || policy().map(|p| p.check(&path, &origin))).await.flatten() {
                Some(Ok(_)) => self.set(&[item], true),
                Some(Err(d)) => self.say(d.reason()),
                None => self.say("No se pudo comprobar el elemento."),
            }
        });
    }

    pub fn path_selected(&self, path: &Path) -> bool {
        self.selection.read().iter().any(|i| matches!(&i.target, Target::Path(p, _) if p == path))
    }

    pub fn load_apps(mut self) {
        self.apps_id += 1;
        let id = *self.apps_id.peek();
        let scan = self.scan.peek().clone();
        spawn_forever(async move {
            let found = blocking(move || policy().map(|p| apps::find(&p, scan.as_deref()))).await.flatten();
            if *self.apps_id.peek() == id {
                let found = found.unwrap_or_default();
                // Un resto elegido antes puede haber dejado de serlo.
                let valid: Vec<Target> = found.iter().filter(|a| a.status == apps::Status::Removable)
                    .flat_map(|a| std::iter::once(a.item().target).chain(a.leftovers.iter().map(|(i, _)| i.target.clone()))).collect();
                self.selection.write().retain(|i| !matches!(i.target, Target::Path(_, Origin::App | Origin::Leftover { .. })) || valid.contains(&i.target));
                self.apps.set(Some(found));
            }
        });
    }

    pub fn find_duplicates(mut self) {
        if self.comparing.peek().is_some() {
            return;
        }
        let p = Arc::new(Progress::default());
        self.compare_cancel.set(Some(p.clone()));
        self.comparing.set(Some((0, 0)));
        spawn_forever(async move {
            let shared = p.clone();
            let mut job = tokio::task::spawn_blocking(move || dups::find(&policy()?, &shared));
            let done = loop {
                tokio::select! {
                    r = &mut job => break r.ok().flatten(),
                    _ = tokio::time::sleep(Duration::from_millis(200)) => {
                        // Un aviso de permiso de macOS puede tener parado el trabajo: no se le espera.
                        if p.cancel.load(Relaxed) {
                            break None;
                        }
                        self.comparing.set(Some((p.files.load(Relaxed), p.bytes.load(Relaxed))));
                    }
                }
            };
            self.comparing.set(None);
            self.compare_cancel.set(None);
            match done {
                Some(g) => {
                    // La selección anterior apunta a copias que pueden haber cambiado.
                    self.selection.write().retain(|i| !matches!(i.target, Target::Path(_, Origin::Duplicate { .. })));
                    self.groups.set(Some(g));
                }
                None => self.say("Búsqueda cancelada."),
            }
        });
    }

    pub fn stop_duplicates(self) {
        if let Some(p) = self.compare_cancel.peek().as_ref() {
            p.cancel.store(true, Relaxed);
        }
    }

    /// Cambia la copia que se conserva y rehace la selección del grupo.
    pub fn keep(mut self, group: usize, copy: usize) {
        let Some(old) = self.groups.peek().as_ref().and_then(|g| g.get(group)).map(Group::extras) else { return };
        let all = old.iter().all(|i| self.selection.peek().iter().any(|s| s.target == i.target));
        self.set(&old, false);
        let mut new = vec![];
        if let Some(g) = self.groups.write().as_mut().and_then(|g| g.get_mut(group)) {
            g.keep(copy);
            new = g.extras();
        }
        if all {
            self.set(&new, true);
        }
    }

    pub fn review(self) {
        let items = self.selection.peek().clone();
        self.review_items(items);
    }

    pub fn review_items(mut self, items: Vec<Item>) {
        self.review_id += 1;
        let id = *self.review_id.peek();
        self.outcome.set(None);
        self.prepared.set(None);
        self.go(Screen::Review);
        spawn_forever(async move {
            let r = blocking(move || policy().map(|p| clean::prepare(&p, items))).await.flatten();
            if *self.review_id.peek() != id {
                return;
            }
            let (ok, bad) = r.unwrap_or_default();
            self.rejected.set(bad);
            self.prepared.set(Some(ok));
        });
    }

    pub fn execute(mut self) {
        let Some(items) = self.prepared.peek().clone().filter(|p| !p.is_empty()) else { return };
        if self.cleaning.peek().is_some() {
            return;
        }
        self.cleaning.set(Some(0));
        spawn_forever(async move {
            let before = space().free;
            let count = Arc::new(std::sync::atomic::AtomicUsize::new(0));
            let (shared, list) = (count.clone(), items.clone());
            let mut job = tokio::task::spawn_blocking(move || {
                let policy = policy()?;
                Some(clean::run(&policy, &list, &system::Mac, &history_file(), &|n| shared.store(n, Relaxed)))
            });
            let report = loop {
                tokio::select! {
                    r = &mut job => break r.ok().flatten(),
                    _ = tokio::time::sleep(Duration::from_millis(150)) => self.cleaning.set(Some(count.load(Relaxed))),
                }
            };
            self.cleaning.set(None);
            self.prepared.set(None);
            let Some(report) = report else {
                self.say("La limpieza se interrumpió. Revisa el historial.");
                self.screen.set(Screen::History);
                return;
            };
            // Quita de las listas lo que ya no está.
            let gone: Vec<Item> = {
                let done = |what: &str| report.done.iter().any(|e| e.what == what);
                items.iter().filter(|p| done(&p.describe())).map(|p| Item {
                    label: p.label.clone(),
                    size: p.size.unwrap_or(0),
                    owner: None,
                    target: match &p.step {
                        clean::Step::Trash { path, origin, .. } => Target::Path(path.clone(), origin.clone()),
                        clean::Step::Action(a) => Target::Action(a.clone()),
                    },
                }).collect()
            };
            self.set(&gone, false);
            self.selection.write().retain(|i| !matches!(&i.target, Target::Path(p, _) if !p.exists()));
            for f in self.findings.write().iter_mut() {
                f.items.retain(|i| !gone.iter().any(|g| g.target == i.target));
            }
            self.findings.write().retain(|f| !f.items.is_empty() || f.note.is_some());
            if let Some(groups) = self.groups.write().as_mut() {
                for g in groups.iter_mut() {
                    g.copies.retain(|c| c.path.exists());
                }
                groups.retain(|g| g.copies.len() > 1);
            }
            // Las copias que apuntaban a otra que ya no se conserva dejan de estar elegidas.
            let valid: Vec<Target> = self.groups.peek().iter().flatten().flat_map(Group::extras).map(|i| i.target).collect();
            self.selection.write().retain(|i| !matches!(i.target, Target::Path(_, Origin::Duplicate { .. })) || valid.contains(&i.target));
            self.load_apps();
            let moved = report.done.iter().filter(|e| e.method == "Papelera").map(|e| e.size).sum();
            let now = space();
            self.space.set(now);
            self.outcome.set(Some(Outcome { report, freed: now.free as i64 - before as i64, moved }));
        });
    }
}
