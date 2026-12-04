//! The loaded settings, shared app-wide, saved whenever they change.

use std::path::PathBuf;

use gpui_kit::{App, Global};

use clawlock::settings::Settings;

struct Prefs {
    settings: Settings,
    /// `None` if the settings folder couldn't be found: work, just don't save.
    path: Option<PathBuf>,
}

impl Global for Prefs {}

/// Load settings from disk. Call once at startup, before opening the window.
pub fn init(cx: &mut App) {
    let path = Settings::default_path().ok();
    let settings = path.as_deref().map(Settings::load).unwrap_or_default();
    cx.set_global(Prefs { settings, path });
}

pub fn get(cx: &App) -> Settings {
    cx.global::<Prefs>().settings
}

/// Change settings and save them. A failed save is reported on stderr only:
/// the change still applies for this run.
pub fn update(cx: &mut App, f: impl FnOnce(&mut Settings)) {
    let prefs = cx.global_mut::<Prefs>();
    let before = prefs.settings;
    f(&mut prefs.settings);
    if prefs.settings == before {
        return;
    }
    if let Some(path) = &prefs.path {
        if let Err(e) = prefs.settings.save(path) {
            eprintln!("Clawlock couldn't save its settings: {e}");
        }
    }
}
