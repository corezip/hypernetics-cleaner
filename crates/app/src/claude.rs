use crate::explore::Foot;
use crate::state::State;
use crate::{Check, NeedScan};
use cleaner_core::advisor::{self, Candidate, Confidence, Pick, Tip, Verdict};
use cleaner_core::disk::human;
use cleaner_core::system;
use dioxus::prelude::*;

#[component]
pub fn Claude() -> Element {
    let st = use_context::<State>();
    use_hook(|| st.connect());
    // La lista se rehace cuando cambian el análisis, la limpieza o las apps.
    use_effect(move || {
        let ready = st.scan.read().is_some() && !*st.searching.read() && st.apps.read().is_some();
        if ready && st.candidates.read().is_none() {
            st.gather();
        }
    });
    if let Some(s) = *st.asking.read() {
        return rsx! {
            div { class: "empty",
                h2 { "Pensando." }
                p { class: "dim num", "Claude está revisando tu lista. Suele tardar menos de un minuto. Van {s} segundos." }
                button { class: "pill", onclick: move |_| st.stop_asking(), "Cancelar" }
            }
        };
    }
    if st.scan.read().is_none() || st.progress.read().is_some() {
        return rsx! { NeedScan {} };
    }
    if st.advice.read().is_some() {
        return rsx! { Results {} };
    }
    rsx! { Preview {} }
}

#[component]
fn Preview() -> Element {
    let st = use_context::<State>();
    let mut text = use_signal(|| false);
    let raw = *text.read();
    let session = st.session.read().clone();
    let list = st.candidates.read();
    let Some(list) = list.as_ref() else {
        return rsx! { div { class: "empty", h2 { "Preparando." } p { class: "dim", "Eligiendo qué elementos conviene consultar." } } };
    };
    let skip = st.excluded.read();
    let sent = list.iter().filter(|c| !skip.contains(&c.name)).count();
    let total = list.len();
    let ok = matches!(session, Some(Ok(_)));
    rsx! {
        div { class: "head",
            h2 { "Consulta." }
            span { class: "dim", "Claude recomienda. Tú decides qué se borra." }
            div { class: "tabs push",
                button { class: if !raw { "on" }, onclick: move |_| text.set(false), "Lista" }
                button { class: if raw { "on" }, onclick: move |_| text.set(true), "Texto exacto" }
            }
        }
        match &session {
            None => rsx! { p { class: "dim", "Comprobando tu sesión de Claude…" } },
            Some(Ok(plan)) => rsx! { p { class: "dim", "Conectado con tu plan {plan}. Se envían solo estos datos, nunca el contenido de los archivos. Quita lo que no quieras compartir. La consulta cuenta para el límite de tu plan; si tienes activado el uso extra y lo superas, podría cobrarse." } },
            Some(Err(f)) => rsx! {
                div { class: "row", style: "margin-bottom:12px",
                    div { class: "note", "{f.message()}" }
                    button { class: "pill small push", onclick: move |_| st.connect(), "Comprobar de nuevo" }
                }
            },
        }
        if let Some(e) = st.ask_error.read().as_ref() { div { class: "note", style: "margin-bottom:12px", "{e}" } }
        div { class: "list",
            if raw {
                pre { class: "raw", "{advisor::SYSTEM}\n\n{st.message()}" }
            } else {
                div { class: "group", div { class: "items flat",
                    for c in list.iter().cloned() {
                        Row { key: "{c.id}", on: !skip.contains(&c.name), c }
                    }
                } }
            }
        }
        div { class: "foot",
            span { class: "dim", "{sent} de {total} elementos" }
            if sent < total {
                button { class: "pill small", onclick: move |_| st.include_all(true), "Incluir todos" }
            } else {
                button { class: "pill small", onclick: move |_| st.include_all(false), "Quitar todos" }
            }
            button { class: "pill main push", disabled: !ok || sent == 0, onclick: move |_| st.ask(), "Pedir recomendaciones" }
        }
    }
}

#[component]
fn Row(c: Candidate, on: bool) -> Element {
    let st = use_context::<State>();
    let name = c.name.clone();
    rsx! {
        div { class: "line",
            Check { on, label: "Enviar {c.name}", onpick: move |_| st.include(&name, !on) }
            span { class: "clip", title: "{c.name}", "{c.name}" }
            span { class: "tag", "{c.category}" }
            span { class: "num", "{human(c.size)}" }
        }
    }
}

#[component]
fn Results() -> Element {
    let st = use_context::<State>();
    let advice = st.advice.read();
    let Some((sent, advice)) = advice.as_ref() else { return rsx! {} };
    let part = |v: Verdict| -> Vec<(Candidate, Tip)> {
        let mut all: Vec<_> = advice.items.iter().filter(|t| t.verdict == v)
            .filter_map(|t| {
                // Se muestra según las listas de ahora: tras limpiar, lo que ya no está desaparece.
                let mut c = sent.iter().find(|c| c.id == t.id)?.clone();
                c.pick = st.current(&c.pick)?;
                if let Pick::Items(v) = &c.pick {
                    c.size = v.iter().map(|i| i.size).sum();
                }
                Some((c, t.clone()))
            }).collect();
        all.sort_by_key(|(c, _)| std::cmp::Reverse(c.size));
        all
    };
    let parts = [
        ("Puedes eliminar", part(Verdict::Eliminar)),
        ("Revisa antes", part(Verdict::Revisar)),
        ("Mejor conservar", part(Verdict::Conservar)),
    ];
    let none = parts.iter().all(|(_, p)| p.is_empty());
    rsx! {
        div { class: "head",
            h2 { "Consejos." }
            span { class: "dim", "Son de una IA que solo ha visto nombres, tamaños y fechas: puede equivocarse." }
            button { class: "pill small push", onclick: move |_| st.new_question(), "Nueva consulta" }
        }
        div { class: "list",
            div { class: "group", p { "{advice.summary}" } }
            if none { p { class: "dim", "No quedan recomendaciones pendientes." } }
            for (title, list) in parts.into_iter().filter(|(_, p)| !p.is_empty()) {
                div { class: "group", key: "{title}",
                    div { class: "row",
                        span { class: "title", "{title}" }
                        span { class: "tag", "{list.len()}" }
                    }
                    div { class: "items",
                        for (c, t) in list { Advised { key: "{c.id}", c, t } }
                    }
                }
            }
        }
        Foot {}
    }
}

#[component]
fn Advised(c: Candidate, t: Tip) -> Element {
    let st = use_context::<State>();
    let on = st.picked(&c.pick);
    // Si ya estaba elegido, se puede quitar aunque el consejo sea conservarlo.
    let warn = on && t.verdict == Verdict::Conservar;
    let can = !matches!(c.pick, Pick::Show(_)) && (t.verdict != Verdict::Conservar || on);
    let place = c.path().map(Into::<std::path::PathBuf>::into);
    let sure = match t.confidence {
        Confidence::Alta => "Confianza alta",
        Confidence::Media => "Confianza media",
        Confidence::Baja => "Confianza baja",
    };
    rsx! {
        div { class: "line",
            if can { Check { on, label: "Seleccionar {c.name}", onpick: { let c = c.clone(); move |_| st.pick(&c) } } }
            div { class: "tip",
                div { class: "clip", title: "{c.name}", "{c.name}" }
                p { "{t.reason}" }
                if let Some(n) = c.note { p { class: "accent", "Ojo: {n}." } }
            }
            if warn { span { class: "tag Permanent", "Está seleccionado" } }
            span { class: "tag", "{sure}" }
            span { class: "num", "{human(c.size)}" }
            if let Some(p) = place { button { class: "pill small", onclick: move |_| system::reveal(&p), "Finder" } }
        }
    }
}
