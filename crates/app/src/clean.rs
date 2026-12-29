use crate::{Check, NeedScan};
use crate::explore::Foot;
use crate::state::State;
use cleaner_core::disk::human;
use cleaner_core::rules::{Finding, Risk, Target};
use cleaner_core::system;
use dioxus::prelude::*;

const SHOWN: usize = 100;

#[component]
pub fn Clean() -> Element {
    let st = use_context::<State>();
    let mut twins = use_signal(|| false);
    let on = *twins.read();
    let tabs = rsx! {
        div { class: "tabs push",
            button { class: if !on { "on" }, onclick: move |_| twins.set(false), "Basura" }
            button { class: if on { "on" }, onclick: move |_| twins.set(true), "Duplicados" }
        }
    };
    if on {
        return rsx! {
            div { class: "head", h2 { "Limpia." } span { class: "dim", "Siempre se conserva una copia de cada archivo." } {tabs} }
            crate::dups::Duplicates {}
            Foot {}
        };
    }
    if st.scan.read().is_none() || st.progress.read().is_some() {
        return rsx! { NeedScan {} };
    }
    rsx! {
        div { class: "head",
            h2 { "Limpia." }
            span { class: "dim", if *st.searching.read() { "Buscando qué se puede limpiar…" } else { "Lo seguro ya está marcado. Tú decides el resto." } }
            {tabs}
        }
        div { class: "list",
            for f in st.findings.read().iter() {
                Group { key: "{f.title}", finding: f.clone() }
            }
        }
        Foot {}
    }
}

#[component]
fn Group(finding: Finding) -> Element {
    let st = use_context::<State>();
    let mut open = use_signal(|| false);
    let expanded = *open.read();
    let items = finding.items.clone();
    let pickable = finding.risk != Risk::Info && !items.is_empty();
    let on = pickable && items.iter().all(|i| st.selected(&i.target));
    let hidden = items.len().saturating_sub(SHOWN);
    rsx! {
        div { class: "group",
            div { class: "row",
                if pickable {
                    Check { on, label: "Seleccionar {finding.title}", onpick: { let items = items.clone(); move |_| st.set(&items, !on) } }
                }
                span { class: "title", "{finding.title}" }
                span { class: "tag {finding.risk:?}", "{finding.risk.label()}" }
                b { class: "accent push num", if finding.size() == 0 { "—" } else { "{human(finding.size())}" } }
                if !items.is_empty() {
                    button { class: "pill small", onclick: move |_| open.toggle(), if expanded { "Ocultar" } else { "Ver {items.len()}" } }
                }
            }
            p { "{finding.why}" }
            if let Some(n) = &finding.note { div { class: "note", "{n}" } }
            if expanded {
                div { class: "items",
                    for i in items.iter().take(SHOWN).cloned() {
                        div { class: "line",
                            if pickable {
                                Check { on: st.selected(&i.target), label: "Seleccionar {i.label}",
                                    onpick: { let i = i.clone(); move |_| { let v = st.selected(&i.target); st.set(std::slice::from_ref(&i), !v) } } }
                            }
                            span { class: "clip", "{i.label}" }
                            span { class: "num", "{human(i.size)}" }
                            if let Target::Path(p, _) = i.target {
                                button { class: "pill small", onclick: move |_| system::reveal(&p), "Finder" }
                            }
                        }
                    }
                    if hidden > 0 { p { "Y {hidden} más pequeños. Los verás todos al revisar." } }
                }
            }
        }
    }
}
