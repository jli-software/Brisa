//! Brisa updates itself (see `brisa_core::update`): shortly after the start
//! and every 24 hours, in the background, when „Automatisch aktualisieren“
//! is on. A new version waits for the next start; the status line says so
//! and offers „Jetzt neu starten“.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use brisa_core::t;
use brisa_core::update::{self, Outcome, Platform};
use gpui_kit::*;

use crate::view::Brisa;

/// One update run: pre-releases too? → what happened.
pub type UpdateFn = Arc<dyn Fn(bool) -> Result<Outcome, String> + Send + Sync>;

/// First look after the start: the window is up, the feeds come first.
pub const FIRST_CHECK: Duration = Duration::from_secs(20);

/// How this Brisa can update itself.
#[derive(Clone)]
pub enum Updates {
    /// It can: the run, and the binary to start again.
    On { run: UpdateFn, exe: PathBuf },
    /// It cannot, and why (settings show it).
    Off(Why),
}

/// Why this Brisa does not update itself.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Why {
    NoPlatform,
    NoExe,
    Disabled,
    Screenshot,
    Skip(update::Skip),
}

impl Why {
    /// In the interface language (asked each time: it can switch).
    pub fn describe(self) -> &'static str {
        match self {
            Why::NoPlatform => t!("updates.no_platform"),
            Why::NoExe => t!("updates.no_exe"),
            Why::Disabled => t!("updates.disabled"),
            Why::Screenshot => t!("updates.screenshot"),
            Why::Skip(skip) => skip.describe(),
        }
    }
}

/// What the updater did so far, for the status line and the settings.
#[derive(Debug, Clone, Default, PartialEq)]
pub struct UpdateState {
    /// Installed, active with the next start.
    pub installed: Option<String>,
    /// The last run failed (quietly: only the settings say it).
    pub problem: Option<String>,
    pub running: bool,
    /// The last run found nothing newer.
    pub current: bool,
}

/// The real updater for this Brisa, after cleaning up the last update.
pub fn system() -> Updates {
    let Some(platform) = Platform::current() else {
        return Updates::Off(Why::NoPlatform);
    };
    let Some(exe) = update::installed_exe() else {
        return Updates::Off(Why::NoExe);
    };
    update::clean_up(platform, &exe);
    if std::env::var_os("BRISA_NO_UPDATE").is_some() {
        return Updates::Off(Why::Disabled);
    }
    if let Some(reason) = update::skip_reason(platform, &exe) {
        return Updates::Off(Why::Skip(reason));
    }
    let target = exe.clone();
    let run: UpdateFn =
        Arc::new(move |prerelease| update::Updater::new(prerelease)?.update(&target));
    Updates::On { run, exe }
}

impl Brisa {
    /// Starts the loop: first look after [`FIRST_CHECK`], then every 24 h.
    pub(crate) fn start_updates(&mut self, cx: &mut Context<Self>) {
        if !matches!(self.updates, Updates::On { .. }) {
            return;
        }
        self.update_loop = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(FIRST_CHECK).await;
            loop {
                if this.update(cx, |this, cx| this.check_updates(cx)).is_err() {
                    break;
                }
                cx.background_executor().timer(update::INTERVAL).await;
            }
        }));
    }

    /// One run in the background, if allowed and nothing is waiting yet.
    pub(crate) fn check_updates(&mut self, cx: &mut Context<Self>) {
        if self.settings.update.auto {
            self.check_updates_now(cx);
        }
    }

    /// Can „Nach Updates suchen“ run now?
    pub(crate) fn can_check_updates(&self) -> bool {
        matches!(self.updates, Updates::On { .. })
            && !self.update.running
            && self.update.installed.is_none()
    }

    /// „Nach Updates suchen“: one run now, also with „Automatisch
    /// aktualisieren“ off.
    pub(crate) fn check_updates_now(&mut self, cx: &mut Context<Self>) {
        if !self.can_check_updates() {
            return;
        }
        let Updates::On { run, .. } = &self.updates else {
            return;
        };
        let settings = &self.settings.update;
        let run = run.clone();
        let prerelease = settings.prerelease;
        self.update.running = true;
        cx.notify();
        let task = cx
            .background_executor()
            .spawn(async move { run(prerelease) });
        self.update_task = Some(cx.spawn(async move |this, cx| {
            let result = task.await;
            let _ = this.update(cx, |this, cx| {
                this.update.running = false;
                this.update.current = matches!(result, Ok(Outcome::UpToDate));
                match result {
                    Ok(Outcome::Installed(version)) => {
                        this.update.installed = Some(version.to_string());
                        this.update.problem = None;
                    }
                    Ok(Outcome::UpToDate) => this.update.problem = None,
                    Err(e) => {
                        eprintln!("Update: {e}");
                        this.update.problem = Some(e);
                    }
                }
                cx.notify();
            });
        }));
    }

    /// „Jetzt neu starten“: the new version, right away.
    pub(crate) fn restart_now(&mut self, cx: &mut Context<Self>) {
        if let Updates::On { exe, .. } = &self.updates {
            cx.set_restart_path(exe.clone());
        }
        cx.restart();
    }

    /// For the settings: version and what the updater can do.
    pub(crate) fn update_line(&self) -> SharedString {
        let version = brisa_core::VERSION;
        let state = match (&self.updates, &self.update) {
            (
                _,
                UpdateState {
                    installed: Some(v), ..
                },
            ) => {
                t!("update.installed", version = v)
            }
            (Updates::Off(why), _) => t!("updates.off", why = why.describe()),
            (
                _,
                UpdateState {
                    problem: Some(p), ..
                },
            ) => t!("updates.last_check", problem = p),
            (_, UpdateState { running: true, .. }) => t!("updates.checking").into(),
            (_, UpdateState { current: true, .. }) => t!("updates.current").into(),
            _ => t!("updates.signed").into(),
        };
        format!("Brisa {version} · {state}").into()
    }
}
