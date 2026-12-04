//! Icons and fonts bundled into the binary.

use std::borrow::Cow;

use gpui_kit::{App, AssetSource, Result, SharedString};

/// Path of Clawlock's own claw mark.
pub const CLAW_ICON: &str = "icons/claw.svg";

// Lucide icons we use that aren't in gpui-kit's default set.
gpui_kit::assets::icon_assets!(ExtraIcons, [Lock, LockOpen, Dices, KeyRound, Trash, Pencil]);

/// Our icons first, then the extra Lucide ones, then gpui-kit's defaults.
pub struct AppAssets;

impl AssetSource for AppAssets {
    fn load(&self, path: &str) -> Result<Option<Cow<'static, [u8]>>> {
        if path == CLAW_ICON {
            return Ok(Some(Cow::Borrowed(include_bytes!("../../assets/icons/claw.svg"))));
        }
        if let Some(bytes) = ExtraIcons.load(path)? {
            return Ok(Some(bytes));
        }
        gpui_kit::assets::Assets.load(path)
    }

    fn list(&self, path: &str) -> Result<Vec<SharedString>> {
        let mut paths = gpui_kit::assets::Assets.list(path)?;
        paths.extend(ExtraIcons.list(path)?);
        if CLAW_ICON.starts_with(path) {
            paths.push(CLAW_ICON.into());
        }
        paths.sort();
        paths.dedup();
        Ok(paths)
    }
}

/// Register Hanken Grotesk (UI) and JetBrains Mono (passwords).
pub fn load_fonts(cx: &mut App) {
    let fonts: Vec<Cow<'static, [u8]>> = vec![
        Cow::Borrowed(include_bytes!("../../assets/fonts/hanken-grotesk/HankenGrotesk-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/hanken-grotesk/HankenGrotesk-Medium.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/hanken-grotesk/HankenGrotesk-SemiBold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/hanken-grotesk/HankenGrotesk-Bold.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/jetbrains-mono/JetBrainsMono-Regular.ttf")),
        Cow::Borrowed(include_bytes!("../../assets/fonts/jetbrains-mono/JetBrainsMono-Medium.ttf")),
    ];
    cx.text_system()
        .add_fonts(fonts)
        .expect("bundled fonts are valid TTF files");
}
