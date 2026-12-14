//! Brisa – a personal news reader: start, actions, key bindings.

// Windows: release builds without a console window next to them.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

mod ask;
mod card;
mod colors;
mod dev;
mod fonts;
mod github;
mod icons;
mod manage;
mod palette;
mod prefs;
#[cfg(feature = "screenshot")]
mod screenshot;
mod spaces;
mod start;
mod status;
mod sync;
mod theme;
mod updates;
mod view;

use std::sync::Arc;
use std::time::Instant;

use gpui_kit::*;

pub(crate) use view::Brisa;

actions!(
    brisa,
    [
        Refresh,
        NextArticle,
        PrevArticle,
        ToggleRead,
        OpenInBrowser,
        ToggleOriginal,
        OpenSettings,
        Quit,
        CopyText,
        ClearSelection,
        OpenPalette,
        FocusSearch,
        AddSource,
        PasteAddress,
        ManageSources,
        AddCategory,
        ToggleTheme,
        ToggleLanguage,
        ImportOpml,
        ExportOpml,
        Rerate,
        AskAi,
        ShowNew,
        MarkLast,
        Color1,
        Color2,
        Color3,
        Color4,
        Color5
    ]
);

/// Process start, for the cold start measurement (`BRISA_MEASURE=1`).
pub(crate) static START: std::sync::OnceLock<Instant> = std::sync::OnceLock::new();

/// Key bindings in the window (context `Brisa`). Cmd on the Mac, else Ctrl.
/// The single keys rest in the search field (`!Input`): there they are
/// letters.
pub(crate) fn bind_keys(cx: &mut App) {
    let ctx = Some("Brisa");
    let keys = Some("Brisa && !Input");
    macro_rules! primary {
        ($key:literal) => {
            if cfg!(target_os = "macos") {
                concat!("cmd-", $key)
            } else {
                concat!("ctrl-", $key)
            }
        };
    }
    cx.bind_keys([
        KeyBinding::new(primary!("r"), Refresh, ctx),
        KeyBinding::new("f5", Refresh, ctx),
        KeyBinding::new("j", NextArticle, keys),
        KeyBinding::new("down", NextArticle, keys),
        KeyBinding::new("k", PrevArticle, keys),
        KeyBinding::new("up", PrevArticle, keys),
        KeyBinding::new("right", NextArticle, keys),
        KeyBinding::new("left", PrevArticle, keys),
        KeyBinding::new("m", ToggleRead, keys),
        KeyBinding::new("o", OpenInBrowser, keys),
        KeyBinding::new("enter", OpenInBrowser, keys),
        KeyBinding::new("t", ToggleOriginal, keys),
        KeyBinding::new("a", AskAi, keys),
        KeyBinding::new("r", ShowNew, keys),
        // Colors (stage 28): 1–5 switch one, b the one used last.
        KeyBinding::new("b", MarkLast, keys),
        KeyBinding::new("1", Color1, keys),
        KeyBinding::new("2", Color2, keys),
        KeyBinding::new("3", Color3, keys),
        KeyBinding::new("4", Color4, keys),
        KeyBinding::new("5", Color5, keys),
        KeyBinding::new(primary!("q"), Quit, ctx),
        KeyBinding::new(primary!(","), OpenSettings, ctx),
        KeyBinding::new(primary!("c"), CopyText, keys),
        KeyBinding::new("escape", ClearSelection, keys),
        KeyBinding::new(primary!("k"), OpenPalette, ctx),
        KeyBinding::new(primary!("f"), FocusSearch, ctx),
        KeyBinding::new(primary!("n"), AddSource, ctx),
        // In a text field Cmd/Ctrl+V pastes there.
        KeyBinding::new(primary!("v"), PasteAddress, keys),
    ]);
}

/// A shortcut as the menus show it: „Ctrl+K“, on the Mac „⌘K“.
pub(crate) fn shortcut(key: &str) -> String {
    if cfg!(target_os = "macos") {
        format!("⌘{}", key.to_uppercase())
    } else {
        format!("Ctrl+{}", key.to_uppercase())
    }
}

/// The real fetcher; a broken HTTP client turns into an error per request.
fn network_fetch() -> view::FetchFn {
    let fetcher = brisa_core::fetch::Fetcher::new();
    Arc::new(move |url, kind| fetcher.as_ref().map_err(Clone::clone)?.fetch(url, kind))
}

/// The real AI provider: Claude Haiku 5.5 with the key from the keyring,
/// or the ChatGPT subscription through the sign-in of the Codex CLI.
fn real_provider() -> view::ProviderFn {
    use brisa_core::ai::{Access, Provider, claude::Claude, codex::Codex};
    Arc::new(|access: &Access| match access {
        Access::Key(key) => Ok(Arc::new(Claude::new(key)?) as Arc<dyn Provider>),
        Access::Codex { home, model } => {
            Ok(Arc::new(Codex::new(home.clone(), model)?) as Arc<dyn Provider>)
        }
    })
}

/// Where the key lives and which provider makes the AI's answers.
/// Screenshots with `BRISA_FAKE_AI` use invented answers without network
/// (a title part after `=` is declined, e.g. `BRISA_FAKE_AI=Exploit`;
/// `BRISA_FAKE_AI=schreibt`: the overview comes, the reading help stays
/// open – the reader while it is being written).
fn ai_setup() -> (Arc<dyn brisa_core::secret::KeyStore>, view::ProviderFn) {
    #[cfg(feature = "screenshot")]
    if let Some(value) = std::env::var_os("BRISA_FAKE_AI") {
        let refuse = value.to_string_lossy().to_string();
        let keys = brisa_core::secret::MemoryKeyStore::with("sk-ant-fake-screenshot-0000");
        let provider: view::ProviderFn = Arc::new(move |access: &brisa_core::ai::Access| {
            let mut fake = brisa_core::ai::fake::Fake::inventing();
            if matches!(access, brisa_core::ai::Access::Codex { .. }) {
                fake = fake.as_codex();
            }
            if refuse == "schreibt" {
                fake = fake.busy_on_reading();
            } else if !refuse.is_empty() && refuse != "1" {
                fake = fake.refuse_titles(&refuse);
            }
            Ok(Arc::new(fake) as Arc<dyn brisa_core::ai::Provider>)
        });
        return (Arc::new(keys), provider);
    }
    (
        Arc::new(brisa_core::secret::SystemKeyStore),
        real_provider(),
    )
}

/// The interface language: `BRISA_LANG` (`de`, `en`: screenshots,
/// trying), else „Sprache“ in `settings.toml`, else the system's. Set
/// before the window, so its first texts are right.
fn init_language(settings_path: &std::path::Path) {
    use brisa_core::settings::LanguageChoice;
    let choice = match std::env::var("BRISA_LANG") {
        Ok(code) => LanguageChoice::from_key(&code),
        Err(_) => brisa_core::settings::load(settings_path)
            .map(|s| s.view.language())
            .unwrap_or_default(),
    };
    brisa_core::i18n::set_lang(choice.resolve());
}

/// Windows: Brisa's own title bar, so it blends into the window.
fn own_title_bar() -> bool {
    cfg!(target_os = "windows")
}

fn main() {
    START.get_or_init(Instant::now);
    if std::env::args().nth(1).as_deref() == Some("--version") {
        println!("brisa {}", brisa_core::VERSION);
        return;
    }
    let db_path = brisa_core::paths::database_file();
    let data_dir = brisa_core::paths::data_dir();
    let images = brisa_core::images::Cache::in_data_dir(&data_dir);
    let settings_path = brisa_core::settings::settings_file(&data_dir);
    init_language(&settings_path);
    let app = gpui_kit::application().with_assets(icons::BrisaAssets);
    app.run(move |cx| {
        fonts::init(cx);
        gpui_kit::init(cx);
        theme::init(cx);
        // Notifications (stage 26) carry Brisa's name and bundle id.
        cx.set_app_identity("io.github.jli-software.brisa", "Brisa");
        bind_keys(cx);
        cx.on_window_closed(|cx, _| cx.quit()).detach();
        let title_bar = own_title_bar();
        let measuring = std::env::var_os("BRISA_MEASURE").is_some();
        let base = if title_bar {
            gpui_kit::component::TitleBar::window_options()
        } else {
            WindowOptions {
                titlebar: Some(TitlebarOptions {
                    title: Some("Brisa".into()),
                    ..Default::default()
                }),
                ..Default::default()
            }
        };
        // Screenshots: `BRISA_SHOT_SIZE=<w>x<h>` (small screens).
        #[cfg(feature = "screenshot")]
        let window_size = std::env::var("BRISA_SHOT_SIZE")
            .ok()
            .and_then(|s| {
                let (w, h) = s.split_once('x')?;
                Some(size(px(w.parse().ok()?), px(h.parse().ok()?)))
            })
            .unwrap_or(size(px(1360.), px(860.)));
        #[cfg(not(feature = "screenshot"))]
        let window_size = size(px(1360.), px(860.));
        let options = WindowOptions {
            window_bounds: Some(WindowBounds::Windowed(if measuring {
                Bounds::new(point(px(-20_000.), px(-20_000.)), window_size)
            } else {
                Bounds::centered(None, window_size, cx)
            })),
            window_min_size: Some(size(px(900.), px(480.))),
            // Linux (Wayland app id / X11 class): matches `brisa.desktop`.
            app_id: Some("brisa".into()),
            // Measuring (`BRISA_MEASURE`): open off screen (a hidden window
            // draws no frame) and without taking the focus.
            focus: !measuring,
            window_decorations: Some(if title_bar {
                WindowDecorations::Client
            } else {
                WindowDecorations::Server
            }),
            ..base
        };
        #[cfg(feature = "screenshot")]
        let shot = std::env::var_os("BRISA_SCREENSHOT").map(std::path::PathBuf::from);
        #[cfg(not(feature = "screenshot"))]
        let shot: Option<std::path::PathBuf> = None;
        let fetch = network_fetch();
        let (keys, provider) = ai_setup();
        let auto_refresh = shot.is_none() && std::env::var_os("BRISA_NO_REFRESH").is_none();
        let updates = if shot.is_none() {
            updates::system()
        } else {
            updates::Updates::Off(updates::Why::Screenshot)
        };
        // Screenshots never open another app.
        let open: brisa_core::ask::OpenFn = if shot.is_none() {
            Arc::new(brisa_core::ask::system_open)
        } else {
            Arc::new(|_: &str| Err("Bildschirmfoto: nichts öffnen".into()))
        };
        // Screenshots never notify.
        let notify = if shot.is_none() {
            status::Notify::System
        } else {
            status::recorder().0
        };
        let opened = gpui_kit::open_window(options, cx, move |window, cx| {
            cx.new(|cx| {
                Brisa::new(
                    view::Options {
                        db_path,
                        images,
                        fetch,
                        auto_refresh,
                        title_bar,
                        settings_path,
                        keys,
                        provider,
                        // `$CODEX_HOME`, else `~/.codex` (screenshots: a
                        // temporary `CODEX_HOME` with a made-up sign-in).
                        codex_home: brisa_core::ai::codex::auth::home(),
                        updates,
                        open,
                        notify,
                    },
                    window,
                    cx,
                )
            })
        });
        #[cfg(feature = "screenshot")]
        if let Some(target) = shot {
            screenshot::after_open(opened, target, cx);
        }
        #[cfg(not(feature = "screenshot"))]
        let _ = (opened, shot);
        if !measuring {
            cx.activate(true);
        }
    });
}

#[cfg(test)]
mod tests;
