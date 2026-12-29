use crate::Check;
use crate::state::{Outcome, Screen, State};
use cleaner_core::clean::Prepared;
use cleaner_core::disk::human;
use cleaner_core::rules::{Action, Item, Target};
use dioxus::prelude::*;

#[component]
pub fn Review() -> Element {
    let st = use_context::<State>();
    let mut sure = use_signal(|| false);
    // Cada lista nueva exige confirmar otra vez lo permanente.
    use_effect(move || {
        st.prepared.read();
        sure.set(false);
    });
    if let Some(o) = st.outcome.read().clone() {
        return rsx! { Done { outcome: o } };
    }
    let Some(items) = st.prepared.read().clone() else {
        return rsx! { div { class: "empty", h2 { "Comprobando." } p { class: "dim", "Validando cada elemento antes de mostrártelo." } } };
    };
    let (perm, trash): (Vec<Prepared>, Vec<Prepared>) = items.iter().cloned().partition(|p| p.permanent());
    let sum = |v: &[Prepared]| {
        let known = human(v.iter().filter_map(|p| p.size).sum());
        if v.iter().any(|p| p.size.is_none()) { format!("{known} y más, sin medir") } else { format!("hasta {known}") }
    };
    let cleaning = *st.cleaning.read();
    let ok = *sure.read();
    rsx! {
        div { class: "head", h2 { "Revisa." } span { class: "dim", "Esto es exactamente lo que se va a limpiar." } }
        div { class: "list",
            if !perm.is_empty() {
                div { class: "warn",
                    div { class: "row", b { "Se borra para siempre" } b { class: "push num", "{sum(&perm)}" } }
                    for p in perm.iter() { Row { p: p.clone() } }
                    div { class: "row",
                        Check { on: ok, disabled: cleaning.is_some(), label: "Entiendo que esto no se puede recuperar", onpick: move |_| sure.set(!ok) }
                        "Entiendo que esto no se puede recuperar"
                    }
                }
            }
            if !trash.is_empty() {
                div { class: "group",
                    div { class: "row", b { "Va a la Papelera" } b { class: "accent push num", "{sum(&trash)}" } }
                    p { "Se puede recuperar. El espacio se libera cuando vacíes la Papelera." }
                    div { class: "items", for p in trash.iter() { Row { p: p.clone() } } }
                }
            }
            if !st.rejected.read().is_empty() {
                div { class: "group", b { "No se tocará" }
                    for (what, why) in st.rejected.read().iter() { p { "{what}: {why}" } }
                }
            }
            if items.is_empty() { div { class: "empty", p { class: "dim", "No hay nada que limpiar en esta selección." } } }
        }
        div { class: "foot",
            button { class: "pill", disabled: cleaning.is_some(), onclick: move |_| st.go(Screen::Clean), "Volver" }
            if let Some(n) = cleaning { span { class: "dim num", "Limpiando {n + 1} de {items.len()}…" } }
            button { class: "pill main push",
                disabled: cleaning.is_some() || items.is_empty() || (!perm.is_empty() && !ok),
                onclick: move |_| st.execute(),
                if perm.is_empty() { "Mover a la Papelera" } else { "Limpiar" }
            }
        }
    }
}

#[component]
fn Row(p: Prepared) -> Element {
    let what = p.describe();
    let size = p.size.map_or("tamaño desconocido".into(), human);
    rsx! {
        div { class: "line",
            div { class: "full", "{what}"
                if let Some(w) = p.warning() { div { class: "dim", "{w}" } }
            }
            span { class: "num", "{size}" }
        }
    }
}

#[component]
fn Done(outcome: Outcome) -> Element {
    let st = use_context::<State>();
    let r = outcome.report;
    let empty = move |_| {
        st.review_items(vec![Item { label: "Vaciar la Papelera".into(), size: 0, target: Target::Action(Action::EmptyTrash), owner: None }])
    };
    let problems: Vec<_> = r.skipped.iter().map(|x| ("Omitido", x)).chain(r.failed.iter().map(|x| ("Error", x))).collect();
    rsx! {
        div { class: "head", h2 { if r.done.is_empty() { "Sin cambios." } else { "Listo." } } }
        div { class: "list",
            p { class: "lead",
                "{r.done.len()} elementos limpiados. "
                if outcome.moved > 0 { span { class: "accent", "{human(outcome.moved)}" } " están en la Papelera. " }
                if outcome.freed > 0 { "Espacio libre ganado: " span { class: "accent", "{human(outcome.freed as u64)}" } "." }
            }
            if outcome.moved > 0 { p { class: "dim", "Vacía la Papelera para recuperar ese espacio, o déjala unos días por si echas algo en falta." } }
            if let Some(e) = &r.history_error { p { class: "note", "No se pudo guardar el historial: {e}" } }
            if !problems.is_empty() {
                div { class: "group", b { "{problems.len()} sin limpiar" }
                    for (kind, (what, why)) in problems { p { b { "{kind}: " } "{what}. {why}" } }
                }
            }
        }
        div { class: "foot",
            button { class: "pill", onclick: move |_| st.go(Screen::Home), "Inicio" }
            if outcome.moved > 0 { button { class: "pill", onclick: empty, "Vaciar la Papelera…" } }
            button { class: "pill main push", onclick: move |_| { st.go(Screen::Home); st.analyze() }, "Analizar de nuevo" }
        }
    }
}
