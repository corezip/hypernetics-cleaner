use crate::state::{Screen, State};
use cleaner_core::disk::{date, human};
use cleaner_core::rules::Risk;
use cleaner_core::system;
use dioxus::prelude::*;

#[derive(Clone)]
struct Card {
    title: &'static str,
    why: String,
    size: u64,
    risk: Risk,
    to: Screen,
}

#[component]
pub fn Home() -> Element {
    let st = use_context::<State>();
    let mut page = use_signal(|| 0usize);
    let space = *st.space.read();
    let progress = *st.progress.read();
    let mut cards: Vec<Card> = st.findings.read().iter().filter(|f| f.risk != Risk::Info && f.size() > 0)
        .map(|f| Card { title: f.title, why: f.why.into(), size: f.size(), risk: f.risk, to: Screen::Clean })
        .collect();
    let total: u64 = cards.iter().map(|c| c.size).sum();
    cards.sort_by_key(|c| std::cmp::Reverse(c.size));
    let unused: Vec<_> = st.apps.read().iter().flatten().filter(|a| a.unused()).cloned().collect();
    if !unused.is_empty() {
        let names: Vec<_> = unused.iter().map(|a| a.name.as_str()).collect();
        cards.insert(0, Card {
            title: "Apps sin usar",
            why: format!("Más de 90 días sin abrir: {}.", names.join(", ")),
            size: unused.iter().map(|a| a.size).sum(),
            risk: Risk::Review,
            to: Screen::Apps,
        });
    }
    let pages = cards.len().div_ceil(3);
    let at = (*page.read()).min(pages.saturating_sub(1));
    let scanned = st.scan.read().as_ref().map(|s| (s.at, s.denied));
    let pct = |b: u64| (b as f64 * 100.0 / space.used().max(1) as f64).min(99.0);
    rsx! {
        div { class: "home",
            div { class: "dots b" }
            div { class: "side",
                button { title: "Historial de limpiezas", "aria-label": "Historial de limpiezas", onclick: move |_| st.go(Screen::History),
                    svg { width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round",
                        circle { cx: "12", cy: "12", r: "9" } path { d: "M12 7v5l3 2" } }
                }
                button { title: "Dar Acceso total al disco", "aria-label": "Dar Acceso total al disco", onclick: move |_| system::open_disk_access(),
                    svg { width: "20", height: "20", view_box: "0 0 24 24", fill: "none", stroke: "currentColor", stroke_width: "2", stroke_linecap: "round",
                        rect { x: "5", y: "11", width: "14", height: "9", rx: "2" } path { d: "M8 11V8a4 4 0 0 1 8 0v3" } }
                }
            }
            button { class: "maker", title: "Abrir hypernetics.com.mx", "aria-label": "Abrir la página de Hypernetics", onclick: move |_| system::open_site(),
                dangerous_inner_html: include_str!("../assets/hypernetics-logo.svg")
            }
            div { class: "hero",
                div { class: "dots a" }
                div {
                    h1 { "Libera." }
                    p { class: "lead",
                        span { class: "accent", "{human(space.free)}" } " libres de {human(space.total)}. "
                        if total > 0 { "Hasta " span { class: "accent", "{human(total)}" } " por revisar." }
                    }
                    if let Some((files, bytes)) = progress {
                        div { class: "bar", i { width: "{pct(bytes)}%" } }
                        p { class: "dim num", "{crate::thousands(files)} archivos · {human(bytes)}" }
                    } else if let Some((at, denied)) = scanned {
                        p { class: "dim",
                            "Análisis del {date(at)}."
                            if denied > 0 { " {denied} carpetas sin permiso; el candado de la derecha abre los ajustes." }
                        }
                    } else {
                        p { class: "dim", "Analizar solo lee tu disco. Nada se borra sin tu confirmación." }
                    }
                    div { class: "row",
                        button { class: "pill", onclick: move |_| st.go(Screen::Explore), "Explorar" }
                        if progress.is_some() {
                            button { class: "pill main", onclick: move |_| st.stop(), "Cancelar" }
                        } else {
                            button { class: "pill main", onclick: move |_| st.analyze(), "Analizar" }
                        }
                    }
                }
            }
            div { class: "cards",
                div { class: "grid3",
                    for f in cards.iter().skip(at * 3).take(3).cloned() {
                        div { class: "card", key: "{f.title}",
                            div { class: "row",
                                b { class: "clip", "{f.title}" }
                                b { class: "accent push num", "{human(f.size)}" }
                            }
                            p { "{f.why}" }
                            div { class: "row",
                                span { class: "tag {f.risk:?}", "{f.risk.label()}" }
                                button { class: "pill main small", onclick: move |_| st.go(f.to), "Ver" }
                            }
                        }
                    }
                }
                if pages > 1 {
                    button { class: "chev", "aria-label": "Siguiente", onclick: move |_| page.set((at + 1) % pages), "›" }
                }
            }
            div { class: "pager",
                if pages > 1 {
                    for i in 0..pages {
                        button { class: if i == at { "on" }, "aria-label": "Página {i + 1}", onclick: move |_| page.set(i) }
                    }
                }
            }
        }
    }
}
