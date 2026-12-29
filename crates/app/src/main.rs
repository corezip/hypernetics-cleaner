mod apps;
mod claude;
mod clean;
mod dups;
mod explore;
mod history;
mod home;
mod review;
mod state;

use dioxus::desktop::tao::platform::macos::WindowBuilderExtMacOS;
use dioxus::desktop::{Config, LogicalSize, WindowBuilder, window};
use dioxus::prelude::*;
use state::{Screen, State};

fn main() {
    state::migrate();
    let win = WindowBuilder::new()
        .with_title("Hypernetics Cleaner")
        .with_inner_size(LogicalSize::new(1180.0, 760.0))
        .with_min_inner_size(LogicalSize::new(960.0, 640.0))
        .with_titlebar_transparent(true)
        .with_title_hidden(true)
        .with_fullsize_content_view(true);
    let cfg = Config::new()
        .with_window(win)
        .with_background_color((34, 33, 38, 255))
        .with_disable_context_menu(true)
        .with_custom_head(format!("<style>{}</style>", include_str!("../assets/main.css")));
    LaunchBuilder::desktop().with_cfg(cfg).launch(app);
}

fn app() -> Element {
    let st = use_context_provider(State::new);
    use_hook(|| {
        #[cfg(debug_assertions)]
        if let Ok(s) = std::env::var("CLEANER_SCREEN") {
            st.go(match s.as_str() {
                "explore" => Screen::Explore,
                "clean" => Screen::Clean,
                "apps" => Screen::Apps,
                "claude" => Screen::Claude,
                "history" => Screen::History,
                _ => Screen::Home,
            });
        }
        st.restore();
    });
    let screen = *st.screen.read();
    let busy = st.cleaning.read().is_some();
    rsx! {
        div { class: "shell",
            header { onmousedown: move |_| { let _ = window().drag_window(); },
                div { class: "logo", span { class: "hc", dangerous_inner_html: include_str!("../assets/hc.svg") } "Hypernetics Cleaner" }
                nav { onmousedown: move |e| e.stop_propagation(),
                    for (s, name) in [(Screen::Home, "Inicio"), (Screen::Explore, "Explorar"), (Screen::Clean, "Limpiar"), (Screen::Apps, "Apps"), (Screen::Claude, "Claude")] {
                        button {
                            class: if s == screen || (s == Screen::Clean && screen == Screen::Review) { "on" },
                            disabled: busy,
                            onclick: move |_| st.go(s),
                            "{name}"
                        }
                    }
                }
            }
            main {
                match screen {
                    Screen::Home => rsx! { home::Home {} },
                    Screen::Explore => rsx! { explore::Explore {} },
                    Screen::Clean => rsx! { clean::Clean {} },
                    Screen::Apps => rsx! { apps::Apps {} },
                    Screen::Claude => rsx! { claude::Claude {} },
                    Screen::Review => rsx! { review::Review {} },
                    Screen::History => rsx! { history::History {} },
                }
            }
            if let Some(t) = st.toast.read().as_ref() {
                div { class: "toast", role: "status", "{t}" }
            }
        }
    }
}

/// Aviso para las pantallas que necesitan un análisis previo.
#[component]
fn NeedScan() -> Element {
    let st = use_context::<State>();
    let progress = *st.progress.read();
    rsx! {
        div { class: "empty",
            h2 { if progress.is_some() { "Analizando." } else { "Aún no hay datos." } }
            p { class: "dim",
                if let Some((files, bytes)) = progress {
                    "{thousands(files)} archivos · {cleaner_core::disk::human(bytes)}"
                } else {
                    "Analiza el disco para ver qué ocupa espacio. No se borra nada."
                }
            }
            if progress.is_none() {
                button { class: "pill main", onclick: move |_| st.analyze(), "Analizar" }
            }
        }
    }
}

/// Casilla propia: la nativa pierde su estado cuando lo controla la app.
#[component]
fn Check(on: bool, label: String, #[props(default)] disabled: bool, onpick: EventHandler) -> Element {
    rsx! {
        button { class: "check", role: "checkbox", "aria-checked": "{on}", "aria-label": "{label}", title: "{label}", disabled,
            onclick: move |_| onpick.call(()),
            if on { "✓" }
        }
    }
}

/// `5346008` como `5,346,008`.
fn thousands(n: u64) -> String {
    let digits = n.to_string();
    let mut out = String::new();
    for (i, c) in digits.chars().enumerate() {
        if i > 0 && (digits.len() - i).is_multiple_of(3) {
            out.push(',');
        }
        out.push(c);
    }
    out
}
