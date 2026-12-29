use crate::state::{State, home};
use crate::{Check, thousands};
use cleaner_core::disk::{date, human};
use cleaner_core::dups::Group;
use cleaner_core::system;
use dioxus::prelude::*;

const SHOWN: usize = 100;

#[component]
pub fn Duplicates() -> Element {
    let st = use_context::<State>();
    if let Some((files, bytes)) = *st.comparing.read() {
        return rsx! {
            div { class: "empty",
                h2 { "Comparando." }
                p { class: "dim num", "{thousands(files)} archivos revisados · {human(bytes)} comparados" }
                p { class: "dim", "Si macOS pide permiso para una carpeta, acéptalo para poder compararla." }
                button { class: "pill", onclick: move |_| st.stop_duplicates(), "Cancelar" }
            }
        };
    }
    let groups = st.groups.read();
    let Some(groups) = groups.as_ref() else {
        return rsx! {
            div { class: "empty",
                h2 { "Busca copias." }
                p { class: "dim", "Compara el contenido de los archivos de más de 1 MB en Escritorio, Documentos, Descargas, Películas, Música e Imágenes. No entra en fototecas ni en carpetas de proyectos." }
                button { class: "pill main", onclick: move |_| st.find_duplicates(), "Buscar duplicados" }
            }
        };
    };
    let total: u64 = groups.iter().map(Group::reclaimable).sum();
    let hidden = groups.len().saturating_sub(SHOWN);
    rsx! {
        div { class: "row", style: "margin-bottom:12px",
            if groups.is_empty() { span { "No hay archivos repetidos." } }
            else { span { "{groups.len()} archivos con copias. Puedes recuperar hasta " b { class: "accent", "{human(total)}" } "." } }
            button { class: "pill small push", onclick: move |_| st.find_duplicates(), "Buscar de nuevo" }
        }
        div { class: "list",
            for (n, g) in groups.iter().take(SHOWN).enumerate() {
                Twins { key: "{g.copies[0].path.display()}", n, group: g.clone() }
            }
            if hidden > 0 { p { class: "dim", "Y {hidden} grupos más pequeños. Aparecerán cuando limpies estos y busques de nuevo." } }
        }
    }
}

#[component]
fn Twins(n: usize, group: Group) -> Element {
    let st = use_context::<State>();
    let extras = group.extras();
    let on = extras.iter().all(|i| st.selected(&i.target));
    let name = group.copies[0].path.file_name().unwrap_or_default().to_string_lossy().into_owned();
    let free = group.reclaimable();
    rsx! {
        div { class: "group",
            div { class: "row",
                Check { on, label: "Seleccionar las copias de {name}", onpick: { let e = extras.clone(); move |_| st.set(&e, !on) } }
                span { class: "title clip", "{name}" }
                span { class: "tag", "{group.copies.len()} copias de {human(group.size)}" }
                b { class: "accent push num", "{human(free)}" }
            }
            if free == 0 { p { "Estas copias comparten el mismo espacio en disco: borrarlas no libera nada." } }
            div { class: "items",
                for (i, c) in group.copies.iter().cloned().enumerate() {
                    div { class: "line",
                        if i > 0 {
                            Check { on: st.selected(&extras[i - 1].target), label: "Seleccionar esta copia",
                                onpick: { let e = extras[i - 1].clone(); move |_| { let v = st.selected(&e.target); st.set(std::slice::from_ref(&e), !v) } } }
                        }
                        div { class: "full", title: "Mostrar en Finder", onclick: { let p = c.path.clone(); move |_| system::reveal(&p) },
                            "{short(&c.path)}"
                        }
                        span { class: "dim num", "{&date(c.modified)[..10]}" }
                        if i == 0 { span { class: "tag keep", "Se conserva" } }
                        else { button { class: "pill small", onclick: move |_| st.keep(n, i), "Conservar esta" } }
                    }
                }
            }
        }
    }
}

fn short(p: &std::path::Path) -> String {
    p.strip_prefix(home()).map_or(p.display().to_string(), |r| format!("~/{}", r.display()))
}
