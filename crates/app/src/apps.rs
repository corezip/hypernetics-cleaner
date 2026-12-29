use crate::Check;
use crate::explore::Foot;
use crate::state::State;
use cleaner_core::apps::{App, Match, Status, Usage};
use cleaner_core::disk::human;
use cleaner_core::system;
use dioxus::prelude::*;

#[component]
pub fn Apps() -> Element {
    let st = use_context::<State>();
    let mut all = use_signal(|| false);
    use_hook(|| {
        if st.apps.peek().is_none() {
            st.load_apps();
        }
    });
    let every = *all.read();
    let Some(apps) = st.apps.read().clone() else {
        return rsx! { div { class: "empty", h2 { "Buscando apps." } p { class: "dim", "Calculando su tamaño y sus restos." } } };
    };
    let unused = apps.iter().filter(|a| a.unused()).count();
    let total = apps.len();
    rsx! {
        div { class: "head",
            h2 { "Apps." }
            span { class: "dim", "La app y sus datos van a la Papelera." }
            div { class: "tabs push",
                button { class: if !every { "on" }, onclick: move |_| all.set(false), "Sin usar · {unused}" }
                button { class: if every { "on" }, onclick: move |_| all.set(true), "Todas · {total}" }
            }
        }
        div { class: "list",
            for a in apps.into_iter().filter(|a| every || a.unused()) {
                Card { key: "{a.path.display()}", app: a }
            }
            if !every && unused == 0 { p { class: "dim", "Ninguna app consta sin usar desde hace más de 90 días. En Todas verás también las que no tienen datos de uso." } }
        }
        Foot {}
    }
}

#[component]
fn Card(app: App) -> Element {
    let st = use_context::<State>();
    let mut open = use_signal(|| false);
    let expanded = *open.read();
    let same_name = st.apps.read().iter().flatten().filter(|a| a.name == app.name).count() > 1;
    let removable = app.status == Status::Removable;
    let on = st.path_selected(&app.path);
    let rest: u64 = app.leftovers.iter().filter(|(_, m)| *m == Match::Id).map(|(i, _)| i.size).sum();
    let usage = match app.usage {
        Usage::Running => "Abierta ahora".to_string(),
        Usage::Days(0) => "Usada hoy".into(),
        Usage::Days(1) => "Usada ayer".into(),
        Usage::Days(d) => format!("Hace {d} días"),
        Usage::Unknown => "Sin datos de uso".into(),
    };
    let (why, button, place) = match &app.status {
        Status::Removable if app.usage == Usage::Running => ("Ciérrala antes de quitarla.", None, None),
        Status::Removable => ("", None, None),
        Status::Admin => ("macOS pide tu contraseña para quitarla. Arrástrala a la Papelera desde Finder.", Some("Finder"), Some(app.path.clone())),
        Status::Uninstaller(p) => ("Trae su propio desinstalador, que la quita por completo.", Some("Ver desinstalador"), Some(p.clone())),
        Status::Blocked(d) => (d.reason(), None, None),
    };
    let toggle = {
        let app = app.clone();
        move |_| {
            // Al desmarcarla se quitan también los restos dudosos elegidos a mano.
            let every: Vec<_> = std::iter::once(app.item()).chain(app.leftovers.iter().map(|(i, _)| i.clone())).collect();
            st.set(&every, false);
            if !on {
                st.set(&app.all(), true);
            }
        }
    };
    rsx! {
        div { class: "group",
            div { class: "row",
                if removable { Check { on, label: "Seleccionar {app.name}", onpick: toggle } }
                span { class: "title", "{app.name}" }
                span { class: if app.unused() { "tag Review" } else { "tag" }, "{usage}" }
                b { class: "accent push num", "{human(app.size + rest)}" }
                if let (Some(b), Some(p)) = (button, place) {
                    button { class: "pill small", onclick: move |_| system::reveal(&p), "{b}" }
                }
                if !app.leftovers.is_empty() {
                    button { class: "pill small", onclick: move |_| open.toggle(), if expanded { "Ocultar" } else { "Restos {app.leftovers.len()}" } }
                }
            }
            if !why.is_empty() { p { "{why}" } }
            if same_name { p { "{app.path.display()}" } }
            if let Some(t) = app.twin.as_ref().filter(|_| removable) { p { "Hay otra copia en {t.display()}: sus datos se conservan." } }
            if expanded {
                div { class: "items",
                    for (i, m) in app.leftovers.iter().cloned() {
                        div { class: "line",
                            Check { on: st.selected(&i.target), disabled: !on, label: "Seleccionar {i.label}",
                                onpick: { let i = i.clone(); move |_| { let v = st.selected(&i.target); st.set(std::slice::from_ref(&i), !v) } } }
                            span { class: "clip", title: "{i.label}", "{i.label}" }
                            if m == Match::Maybe { span { class: "tag Review", "Podría ser de otra app" } }
                            if m == Match::Documents { span { class: "tag Review", "Contiene documentos tuyos" } }
                            span { class: "num", "{human(i.size)}" }
                        }
                    }
                    p { "Incluyen ajustes, sesiones y datos que la app guardó en tu Mac." }
                }
            }
        }
    }
}
