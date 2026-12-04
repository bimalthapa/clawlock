//! The Locksmith theme: aluminium/graphite light, gunmetal/steel dark, brass accent.

use gpui_kit::component::theme::{Theme, ThemeRegistry};
use gpui_kit::{App, Window};

const LOCKSMITH_JSON: &str = include_str!("../../assets/themes/locksmith.json");
const LIGHT: &str = "Locksmith Light";
const DARK: &str = "Locksmith Dark";

/// Register Locksmith and make it the light and dark theme.
pub fn install(cx: &mut App) {
    ThemeRegistry::global_mut(cx)
        .load_themes_from_str(LOCKSMITH_JSON)
        .expect("bundled Locksmith theme is valid JSON");

    let (light, dark) = {
        let themes = ThemeRegistry::global(cx).themes();
        (
            themes.get(LIGHT).cloned().expect("Locksmith Light registered"),
            themes.get(DARK).cloned().expect("Locksmith Dark registered"),
        )
    };
    let theme = Theme::global_mut(cx);
    theme.light_theme = light;
    theme.dark_theme = dark;
}

/// Match the Mac's current light/dark setting.
pub fn follow_system(window: &mut Window, cx: &mut App) {
    Theme::sync_system_appearance(Some(window), cx);
}
