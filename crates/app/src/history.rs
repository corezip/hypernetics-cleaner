use crate::state::{blocking, history_file};
use cleaner_core::clean;
use cleaner_core::disk::{date, human};
use dioxus::prelude::*;

#[component]
pub fn History() -> Element {
    let entries = use_resource(|| async { blocking(|| clean::history(&history_file())).await.unwrap_or_default() });
    let list = entries.read().clone().unwrap_or_default();
    rsx! {
        div { class: "head", h2 { "Historial." } span { class: "dim", "Las 500 limpiezas más recientes." } }
        div { class: "list",
            if list.is_empty() { p { class: "dim", "Todavía no has limpiado nada." } }
            for e in list.iter().take(500) {
                div { class: "line",
                    span { class: "dim num", "{date(e.at)}" }
                    span { class: "clip", title: "{e.what}", "{e.what}" }
                    if let Some(err) = &e.error { span { class: "note", "Error: {err}" } }
                    span { class: "tag", "{e.method}" }
                    span { class: "num", "{human(e.size)}" }
                }
            }
        }
    }
}
