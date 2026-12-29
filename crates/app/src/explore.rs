use crate::{Check, NeedScan};
use crate::state::{State, home};
use cleaner_core::disk::{date, human};
use cleaner_core::scan::Node;
use cleaner_core::{system, treemap};
use dioxus::prelude::*;
use std::path::PathBuf;

const MAX_TILES: usize = 150;

#[derive(Clone, Copy, PartialEq)]
enum Tab {
    Map,
    Types,
    Large,
}

#[component]
pub fn Explore() -> Element {
    let st = use_context::<State>();
    let mut tab = use_signal(|| Tab::Map);
    if st.scan.read().is_none() {
        return rsx! { NeedScan {} };
    }
    let now = *tab.read();
    rsx! {
        div { class: "head",
            h2 { "Explora." }
            div { class: "tabs push",
                for (t, name) in [(Tab::Map, "Mapa"), (Tab::Types, "Tipos"), (Tab::Large, "Archivos grandes")] {
                    button { class: if t == now { "on" }, onclick: move |_| tab.set(t), "{name}" }
                }
            }
        }
        match now {
            Tab::Map => rsx! { Map {} },
            Tab::Types => rsx! { Types {} },
            Tab::Large => rsx! { Large {} },
        }
        Foot {}
    }
}

/// Resumen de lo elegido y paso a la revisión.
#[component]
pub fn Foot() -> Element {
    let st = use_context::<State>();
    let sel = st.selection.read();
    let size: u64 = sel.iter().map(|i| i.size).sum();
    rsx! {
        div { class: "foot",
            span { class: "dim", if sel.is_empty() { "Nada seleccionado" } else { "{sel.len()} seleccionados" } }
            b { class: "accent num", "hasta {human(size)}" }
            button { class: "pill main push", disabled: sel.is_empty(), onclick: move |_| st.review(), "Revisar" }
        }
    }
}

struct Entry {
    name: String,
    size: u64,
    path: Option<PathBuf>,
    is_dir: bool,
}

fn title(name: &str) -> String {
    if *name == *home().to_string_lossy() { "Carpeta personal".into() } else { name.into() }
}

#[component]
fn Map() -> Element {
    let mut st = use_context::<State>();
    let scan = st.scan.read().clone();
    let Some(scan) = scan else { return rsx! {} };
    let path = st.path.read().clone();
    let full: PathBuf = path.iter().collect();
    let node = if path.is_empty() { None } else { scan.find(&full) };

    let children: &[Node] = node.map_or(&scan.roots, |n| &n.children);
    let mut entries: Vec<Entry> = children
        .iter()
        .filter(|c| c.size > 0)
        .take(MAX_TILES - 1)
        .map(|c| Entry { name: title(&c.name), size: c.size, path: Some(full.join(&c.name)), is_dir: c.is_dir })
        .collect();
    let shown: u64 = entries.iter().map(|e| e.size).sum();
    let (rest, name) = match node {
        Some(n) => (n.size.saturating_sub(shown), "Otros"),
        None => (st.space.read().used().saturating_sub(shown), "Sistema y no analizado"),
    };
    if rest > 0 {
        entries.push(Entry { name: name.into(), size: rest, path: None, is_dir: false });
        entries.sort_by_key(|e| std::cmp::Reverse(e.size));
    }
    let rects = treemap::layout(&entries.iter().map(|e| e.size).collect::<Vec<_>>(), 100.0, 60.0);
    let tiles: Vec<_> = entries.iter().zip(rects).enumerate().map(|(i, (e, r))| {
        let class = if e.path.is_none() { "tx".to_string() } else { format!("t{}", i.min(4)) };
        let style = format!("left:{:.3}%;top:{:.3}%;width:{:.3}%;height:{:.3}%", r.x, r.y / 0.6, r.w, r.h / 0.6);
        (e.name.clone(), human(e.size), class, style, r.w > 7.0 && r.h > 4.0, e.path.clone().filter(|_| e.is_dir), e.path.clone())
    }).collect();
    let mut open = move |p: Option<PathBuf>| {
        let Some(p) = p else { return };
        let scan = st.scan.peek().clone();
        let Some(root) = scan.as_ref().and_then(|s| s.roots.iter().find(|r| p.starts_with(&r.name))) else { return };
        let mut parts = vec![root.name.clone()];
        parts.extend(p.strip_prefix(&root.name).unwrap().iter().map(|x| x.to_string_lossy().into_owned()));
        st.path.set(parts);
    };
    rsx! {
        div { class: "crumbs",
            button { onclick: move |_| st.path.set(vec![]), "Disco" }
            for (i, part) in path.iter().enumerate() {
                button { onclick: move |_| st.path.write().truncate(i + 1), "› {title(part)}" }
            }
        }
        div { class: "split",
            div { class: "map",
                for (name, size, class, style, big, dir, any) in tiles {
                    button { key: "{name}", class: if big { "tile {class}" } else { "tile tiny {class}" }, style, title: "{name} · {size}",
                        onclick: move |_| if dir.is_some() { open(dir.clone()) } else if let Some(p) = &any { system::reveal(p) },
                        if big { span { class: "clip", "{name}" } span { class: "num", "{size}" } }
                    }
                }
            }
            div { class: "list",
                for e in entries.iter() {
                    Line { key: "{e.name}", name: e.name.clone(), detail: "", size: e.size, path: e.path.clone(),
                        onopen: { let p = e.path.clone().filter(|_| e.is_dir); move |_| open(p.clone()) } }
                }
            }
        }
    }
}

#[component]
fn Line(name: String, detail: String, size: u64, path: Option<PathBuf>, onopen: EventHandler) -> Element {
    let st = use_context::<State>();
    let on = path.as_ref().is_some_and(|p| st.path_selected(p));
    rsx! {
        div { class: "line",
            div { class: "clip", title: "{name}", onclick: move |_| onopen.call(()),
                "{name}"
                if !detail.is_empty() { div { class: "dim clip", "{detail}" } }
            }
            span { class: "num", "{human(size)}" }
            if let Some(p) = path {
                button { class: "icon", title: "Mostrar en Finder", "aria-label": "Mostrar en Finder",
                    onclick: { let p = p.clone(); move |_| system::reveal(&p) },
                    svg { width: "15", height: "15", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2.2",
                        circle { cx: "11", cy: "11", r: "7" } path { d: "M16.5 16.5L21 21" } }
                }
                Check { on, label: "Seleccionar {name}", onpick: { let p = p.clone(); move |_| st.toggle_path(p.clone(), size) } }
            }
        }
    }
}

#[component]
fn Types() -> Element {
    let st = use_context::<State>();
    let scan = st.scan.read().clone();
    let Some(scan) = scan else { return rsx! {} };
    let mut kinds: Vec<_> = scan.kinds.iter().filter(|(_, t)| t.size > 0).collect();
    kinds.sort_by_key(|(_, t)| std::cmp::Reverse(t.size));
    let max = kinds.first().map_or(1, |(_, t)| t.size);
    rsx! {
        div { class: "list",
            for (k, t) in kinds {
                div { class: "type", key: "{k:?}",
                    div { class: "row",
                        b { "{k.label()}" } span { class: "dim num", "{crate::thousands(t.files)} archivos" }
                        b { class: "accent push num", "{human(t.size)}" }
                    }
                    div { class: "bar", i { width: "{t.size as f64 * 100.0 / max as f64}%" } }
                }
            }
        }
    }
}

#[component]
fn Large() -> Element {
    let st = use_context::<State>();
    let scan = st.scan.read().clone();
    let Some(scan) = scan else { return rsx! {} };
    let home = home();
    rsx! {
        div { class: "list",
            for f in scan.large.iter().take(200) {
                Line { key: "{f.path.display()}",
                    name: f.path.file_name().map_or(String::new(), |n| n.to_string_lossy().into_owned()),
                    detail: format!("{} · {} · modificado {}", f.kind.label(),
                        f.path.parent().map_or(String::new(), |p| p.strip_prefix(&home).map_or(p.display().to_string(), |r| format!("~/{}", r.display()))),
                        &date(f.modified)[..10]),
                    size: f.size, path: Some(f.path.clone()),
                    onopen: { let p = f.path.clone(); move |_| system::reveal(&p) } }
            }
        }
    }
}
