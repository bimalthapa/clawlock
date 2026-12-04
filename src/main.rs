mod ui;

use std::sync::Arc;

use clawlock::vault::Vault;

fn main() {
    let vault = match Vault::open_default() {
        Ok(vault) => Arc::new(vault),
        Err(e) => {
            eprintln!("Clawlock couldn't open its vault: {e}");
            std::process::exit(1);
        }
    };

    gpui_kit::application()
        .with_assets(ui::assets::AppAssets)
        .run(move |cx| {
            gpui_kit::init(cx);
            ui::assets::load_fonts(cx);
            ui::theme::install(cx);
            ui::prefs::init(cx);
            ui::app::init(cx);
            ui::app::open_main_window(vault, cx);
        });
}
