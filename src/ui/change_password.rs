//! "Change master password" form, shown in a dialog over Settings.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Disableable, WindowExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zeroize::Zeroize;

use clawlock::vault::{MIN_MASTER_LEN, Vault};

pub enum ChangePasswordEvent {
    Changed,
}

pub struct ChangePasswordForm {
    vault: Arc<Vault>,
    current: Entity<InputState>,
    new: Entity<InputState>,
    confirm: Entity<InputState>,
    error: Option<SharedString>,
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<ChangePasswordEvent> for ChangePasswordForm {}

impl ChangePasswordForm {
    pub fn new(vault: Arc<Vault>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let masked = |placeholder: &'static str, window: &mut Window, cx: &mut Context<Self>| {
            cx.new(|cx| InputState::new(window, cx).masked(true).placeholder(placeholder))
        };
        let current = masked("Your current master password", window, cx);
        let new = masked("At least 8 characters", window, cx);
        let confirm = masked("Type it again", window, cx);

        let mut subs = Vec::new();
        for input in [&current, &new, &confirm] {
            subs.push(cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change if this.error.is_some() => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }));
        }
        current.update(cx, |s, cx| s.focus(window, cx));

        Self { vault, current, new, confirm, error: None, busy: false, _subscriptions: subs }
    }

    /// Read a masked field and empty it.
    fn take(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> String {
        let value = input.read(cx).value().to_string();
        input.update(cx, |s, cx| s.set_value("", window, cx));
        value
    }

    fn fail(&mut self, message: SharedString, focus: Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        self.error = Some(message);
        focus.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    pub fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        // Check the cheap things before clearing anything, so a typo in
        // "confirm" doesn't make you retype the other two.
        let new_len = self.new.read(cx).value().chars().count();
        if self.current.read(cx).value().is_empty() {
            return self.fail("Enter your current master password.".into(), self.current.clone(), window, cx);
        }
        if new_len < MIN_MASTER_LEN {
            return self.fail(
                format!("The new password needs at least {MIN_MASTER_LEN} characters.").into(),
                self.new.clone(),
                window,
                cx,
            );
        }
        if self.new.read(cx).value() != self.confirm.read(cx).value() {
            self.confirm.update(cx, |s, cx| s.set_value("", window, cx));
            return self.fail("The new passwords don't match. Type it again.".into(), self.confirm.clone(), window, cx);
        }

        let mut current = Self::take(&self.current, window, cx);
        let mut new = Self::take(&self.new, window, cx);
        let mut confirm = Self::take(&self.confirm, window, cx);
        confirm.zeroize();

        self.busy = true;
        self.error = None;
        cx.notify();

        let vault = self.vault.clone();
        cx.spawn_in(window, async move |this, cx| {
            // Two Argon2id runs plus re-encrypting every entry: off the UI thread.
            let result = cx
                .background_executor()
                .spawn(async move { vault.change_master_password(&mut current, &mut new) })
                .await;
            this.update_in(cx, |this, window, cx| {
                this.busy = false;
                match result {
                    Ok(()) => cx.emit(ChangePasswordEvent::Changed),
                    Err(e) if e == "Invalid master password" => this.fail(
                        "That's not your current master password. Nothing was changed.".into(),
                        this.current.clone(),
                        window,
                        cx,
                    ),
                    Err(e) => this.fail(
                        format!("Couldn't change it: {e}. Your old password still works.").into(),
                        this.current.clone(),
                        window,
                        cx,
                    ),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    pub fn is_busy(&self) -> bool {
        self.busy
    }
}

fn field(label: &'static str, input: &Entity<InputState>, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child(label))
        .child(
            div()
                .font_family(cx.theme().mono_font_family.clone())
                .child(Input::new(input).mask_toggle().aria_label(label)),
        )
}

impl Render for ChangePasswordForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_color(theme.foreground)
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child("Every entry is re-encrypted with the new password. If you forget it, your vault can't be recovered."),
            )
            .child(field("Current master password", &self.current, cx))
            .child(field("New master password", &self.new, cx))
            .child(field("Confirm new master password", &self.confirm, cx))
            .when_some(self.error.clone(), |d, e| d.child(div().text_sm().text_color(theme.danger).child(e)))
            .when(self.busy, |d| {
                d.child(div().text_sm().text_color(theme.muted_foreground).child("Re-encrypting your vault…"))
            })
    }
}

/// The dialog's footer buttons (Cancel, Change password).
pub fn footer(form: Entity<ChangePasswordForm>, cx: &App) -> impl IntoElement {
    let busy = form.read(cx).is_busy();
    div()
        .flex()
        .justify_end()
        .gap(px(8.))
        .child(
            Button::new("pw-cancel")
                .label("Cancel")
                .when(busy, |b| b.disabled(true))
                .on_click(|_, window, cx| window.close_dialog(cx)),
        )
        .child(
            Button::new("pw-change")
                .primary()
                .label("Change password")
                .loading(busy)
                .on_click(move |_, window, cx| form.update(cx, |f, cx| f.submit(window, cx))),
        )
}
