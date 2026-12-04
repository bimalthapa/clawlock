//! Settings: auto-lock time and appearance. Changes apply and save at once.

use std::sync::Arc;

use gpui_kit::component::button::Button;
use gpui_kit::component::radio::Radio;
use gpui_kit::component::{ActiveTheme, Icon, WindowExt};
use gpui_kit::assets::IconName;
use gpui_kit::*;

use clawlock::settings::{AUTO_LOCK_CHOICES, ThemeChoice};
use clawlock::vault::{Vault, clipboard};

use super::change_password::{self, ChangePasswordEvent, ChangePasswordForm};
use super::{prefs, theme};

pub struct SettingsPanel {
    vault: Arc<Vault>,
    password_changed: bool,
    password_subscription: Option<Subscription>,
}

impl SettingsPanel {
    pub fn new(vault: Arc<Vault>) -> Self {
        Self { vault, password_changed: false, password_subscription: None }
    }

    fn open_change_password(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.vault.touch();
        let vault = self.vault.clone();
        let form = cx.new(|cx| ChangePasswordForm::new(vault, window, cx));
        self.password_subscription = Some(cx.subscribe_in(&form, window, |this, _, event, window, cx| match event {
            ChangePasswordEvent::Changed => {
                // Close only the password dialog; Settings stays open underneath.
                window.close_dialog(cx);
                this.password_subscription = None;
                this.password_changed = true;
                cx.notify();
            }
        }));
        window.open_dialog(cx, move |dialog, _, cx| {
            dialog
                .title("Change master password")
                .w(px(440.))
                .margin_top(px(80.))
                .child(form.clone())
                .footer(change_password::footer(form.clone(), cx))
        });
    }
}

pub fn auto_lock_label(minutes: u32) -> &'static str {
    match minutes {
        0 => "Never",
        1 => "1 minute",
        5 => "5 minutes",
        15 => "15 minutes",
        30 => "30 minutes",
        _ => "",
    }
}

fn section(title: &'static str, hint: Option<String>, body: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(10.))
        .child(
            div()
                .flex()
                .flex_col()
                .gap(px(2.))
                .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(title))
                .children(hint.map(|h| div().text_sm().text_color(cx.theme().muted_foreground).child(h))),
        )
        .child(body)
}

impl Render for SettingsPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = prefs::get(cx);

        let auto_lock = div().flex().flex_wrap().gap_x(px(18.)).gap_y(px(10.)).children(
            AUTO_LOCK_CHOICES.iter().map(|&minutes| {
                Radio::new(("auto-lock", minutes as usize))
                    .label(auto_lock_label(minutes))
                    .checked(settings.auto_lock_minutes == minutes)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        prefs::update(cx, |s| s.auto_lock_minutes = minutes);
                        this.vault.set_lock_timeout(prefs::get(cx).auto_lock_secs());
                        this.vault.touch();
                        cx.notify();
                    }))
            }),
        );

        let themes = [
            (ThemeChoice::System, "Match macOS"),
            (ThemeChoice::Light, "Light"),
            (ThemeChoice::Dark, "Dark"),
        ];
        let appearance = div().flex().gap(px(18.)).children(themes.into_iter().enumerate().map(
            |(ix, (choice, label))| {
                Radio::new(("theme", ix))
                    .label(label)
                    .checked(settings.theme == choice)
                    .on_click(cx.listener(move |_, _, window, cx| {
                        prefs::update(cx, |s| s.theme = choice);
                        theme::apply(window, cx);
                        cx.notify();
                    }))
            },
        ));

        div()
            .flex()
            .flex_col()
            .gap(px(22.))
            .text_color(cx.theme().foreground)
            .child(section(
                "Lock automatically after",
                Some("Clawlock locks when you haven't clicked, typed or scrolled in it for this long.".into()),
                auto_lock,
                cx,
            ))
            .child(section("Appearance", None, appearance, cx))
            .child(section(
                "Master password",
                Some(if self.password_changed {
                    "Changed. Use your new master password from now on.".into()
                } else {
                    "The password that unlocks your vault.".into()
                }),
                div().child(
                    Button::new("change-password")
                        .outline()
                        .icon(Icon::new(IconName::KeyRound))
                        .label("Change master password…")
                        .on_click(cx.listener(|this, _, window, cx| this.open_change_password(window, cx))),
                ),
                cx,
            ))
            .child(
                div().text_sm().text_color(cx.theme().muted_foreground).child(format!(
                    "Copied passwords are cleared from the clipboard after {} seconds, and when Clawlock locks or quits.",
                    clipboard::CLEAR_AFTER.as_secs()
                )),
            )
    }
}
