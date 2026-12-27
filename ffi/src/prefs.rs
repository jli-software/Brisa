//! The settings the app shows: how it looks and its language. Both are kept
//! per device, in the core's `settings.toml`.

use brisa_core::i18n::Lang;
use brisa_core::settings::{self, Appearance, LanguageChoice, Settings};

use crate::{Brisa, Result, apply_language};

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Look {
    System,
    Light,
    Dark,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Enum)]
pub enum Language {
    System,
    German,
    English,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, uniffi::Record)]
pub struct Prefs {
    pub look: Look,
    pub language: Language,
}

#[uniffi::export]
impl Brisa {
    pub fn prefs(&self) -> Prefs {
        let view = &self.state().settings.view;
        Prefs {
            look: match view.appearance() {
                Appearance::System => Look::System,
                Appearance::Light => Look::Light,
                Appearance::Dark => Look::Dark,
            },
            language: match view.language() {
                LanguageChoice::System => Language::System,
                LanguageChoice::Fixed(Lang::De) => Language::German,
                LanguageChoice::Fixed(Lang::En) => Language::English,
            },
        }
    }

    pub fn set_look(&self, look: Look) -> Result<()> {
        self.change(|s| {
            s.view.set_appearance(match look {
                Look::System => Appearance::System,
                Look::Light => Appearance::Light,
                Look::Dark => Appearance::Dark,
            });
        })
    }

    /// `system` is the phone's language as a tag, for [`Language::System`].
    pub fn choose_language(&self, language: Language, system: String) -> Result<()> {
        self.change(|s| {
            s.view.set_language(match language {
                Language::System => LanguageChoice::System,
                Language::German => LanguageChoice::Fixed(Lang::De),
                Language::English => LanguageChoice::Fixed(Lang::En),
            });
        })?;
        apply_language(&self.state().settings, &system);
        Ok(())
    }
}

impl Brisa {
    /// Changes the settings: on disk first, so what shows is what is kept.
    pub(crate) fn change(&self, edit: impl FnOnce(&mut Settings)) -> Result<()> {
        self.keep(edit)?;
        self.state().sync.settings_changed();
        Ok(())
    }

    /// [`Brisa::change`] for what is not the sync folder's business.
    pub(crate) fn keep(&self, edit: impl FnOnce(&mut Settings)) -> Result<()> {
        let mut state = self.state();
        let mut changed = state.settings.clone();
        edit(&mut changed);
        settings::save(&self.settings_path, &changed)?;
        state.settings = changed;
        Ok(())
    }
}
