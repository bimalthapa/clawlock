//! First-run "create vault" and everyday "unlock" screen.

use std::sync::Arc;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::{ActiveTheme, Sizable};
use gpui_kit::*;
use zeroize::Zeroize;

use clawlock::vault::Vault;

use super::assets::CLAW_ICON;
use super::prefs;

/// Minimum master password length, same rule as the Tauri app.
const MIN_MASTER_LEN: usize = 8;

#[derive(Clone, Copy, PartialEq, Eq)]
enum Mode {
    /// No vault yet: choose a master password.
    Create,
    /// Vault exists: enter the master password.
    Unlock,
}

pub enum LockScreenEvent {
    Unlocked,
}

pub struct LockScreen {
    vault: Arc<Vault>,
    mode: Mode,
    password: Entity<InputState>,
    confirm: Entity<InputState>,
    error: Option<SharedString>,
    busy: bool,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<LockScreenEvent> for LockScreen {}

impl LockScreen {
    pub fn new(vault: Arc<Vault>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let initialized = vault.status().map(|s| s.initialized).unwrap_or(false);
        let mode = if initialized { Mode::Unlock } else { Mode::Create };

        let password = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder(match mode {
                    Mode::Create => "At least 8 characters",
                    Mode::Unlock => "Master password",
                })
        });
        let confirm = cx.new(|cx| {
            InputState::new(window, cx)
                .masked(true)
                .placeholder("Type it again")
        });

        let mut subs = Vec::new();
        for input in [&password, &confirm] {
            subs.push(cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => this.submit(window, cx),
                InputEvent::Change => {
                    if this.error.take().is_some() {
                        cx.notify();
                    }
                }
                _ => {}
            }));
        }

        password.update(cx, |input, cx| input.focus(window, cx));

        Self {
            vault,
            mode,
            password,
            confirm,
            error: None,
            busy: false,
            _subscriptions: subs,
        }
    }

    /// Read a masked field and empty it (which also drops its undo history).
    fn take_value(input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) -> String {
        let value = input.read(cx).value().to_string();
        input.update(cx, |input, cx| input.set_value("", window, cx));
        value
    }

    fn submit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.busy {
            return;
        }
        let mut password = Self::take_value(&self.password, window, cx);

        if self.mode == Mode::Create {
            let mut confirm = Self::take_value(&self.confirm, window, cx);
            let problem = if password.chars().count() < MIN_MASTER_LEN {
                Some("Use at least 8 characters.")
            } else if password != confirm {
                Some("The two passwords don't match. Type them again.")
            } else {
                None
            };
            confirm.zeroize();
            if let Some(problem) = problem {
                password.zeroize();
                self.fail(problem.into(), window, cx);
                return;
            }
        } else if password.is_empty() {
            return;
        }

        self.busy = true;
        self.error = None;
        cx.notify();

        let vault = self.vault.clone();
        let mode = self.mode;
        cx.spawn_in(window, async move |this, cx| {
            // Argon2id takes a moment by design; keep it off the UI thread.
            let result = cx
                .background_executor()
                .spawn(async move {
                    match mode {
                        Mode::Create => vault.initialize(&mut password),
                        Mode::Unlock => vault.unlock(&mut password),
                    }
                })
                .await;

            this.update_in(cx, |this, window, cx| {
                // On success the spinner stays until the vault replaces this screen.
                this.busy = result.is_ok();
                match result {
                    Ok(()) => cx.emit(LockScreenEvent::Unlocked),
                    Err(e) if e == "Invalid master password" => {
                        this.fail("Wrong master password. Try again.".into(), window, cx)
                    }
                    Err(e) => this.fail(format!("Couldn't open the vault: {e}").into(), window, cx),
                }
                cx.notify();
            })
            .ok();
        })
        .detach();
    }

    fn fail(&mut self, message: SharedString, window: &mut Window, cx: &mut Context<Self>) {
        self.error = Some(message);
        self.password.update(cx, |input, cx| input.focus(window, cx));
        cx.notify();
    }

    fn field(label: &'static str, input: &Entity<InputState>, cx: &App) -> Div {
        v_flex_gap(6.)
            .w_full()
            .child(
                div()
                    .text_sm()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(cx.theme().foreground)
                    .child(label),
            )
            .child(
                // Passwords render in JetBrains Mono so 0/O and l/1/I are distinct.
                div()
                    .font_family(cx.theme().mono_font_family.clone())
                    .child(Input::new(input).mask_toggle().large()),
            )
    }
}

impl LockScreen {
    /// "Locks again after 5 minutes idle", from the auto-lock setting.
    fn auto_lock_hint(&self, cx: &App) -> Option<String> {
        if self.mode != Mode::Unlock {
            return None;
        }
        match prefs::get(cx).auto_lock_minutes {
            0 => None,
            1 => Some("Locks again after 1 minute idle".into()),
            m => Some(format!("Locks again after {m} minutes idle")),
        }
    }
}

fn v_flex_gap(gap: f32) -> Div {
    div().flex().flex_col().gap(px(gap))
}

impl Render for LockScreen {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        let (title, subtitle, action) = match self.mode {
            Mode::Create => (
                "Create your vault",
                "Choose a master password. It's the only way into your vault and can't be recovered, so keep it somewhere safe.",
                "Create vault",
            ),
            Mode::Unlock => (
                "Clawlock is locked",
                "Enter your master password to open your vault.",
                "Unlock",
            ),
        };

        let mut form = v_flex_gap(14.)
            .w_full()
            .child(Self::field("Master password", &self.password, cx));
        if self.mode == Mode::Create {
            form = form.child(Self::field("Confirm master password", &self.confirm, cx));
        }
        if let Some(error) = &self.error {
            form = form.child(div().text_sm().text_color(theme.danger).child(error.clone()));
        }
        form = form.child(
            Button::new("submit")
                .primary()
                .large()
                .w_full()
                // gpui-kit's large button is 32px; match the 44px inputs above it.
                .h(px(44.))
                .label(action)
                .loading(self.busy)
                .on_click(cx.listener(|this, _, window, cx| this.submit(window, cx))),
        );

        div()
            .size_full()
            .flex()
            .items_center()
            .justify_center()
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(
                v_flex_gap(0.)
                    .w(px(340.))
                    .items_center()
                    .child(
                        div()
                            .size(px(84.))
                            .rounded_full()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(theme.sidebar_accent)
                            .child(svg().path(CLAW_ICON).size(px(46.)).text_color(theme.primary)),
                    )
                    .child(
                        div()
                            .mt(px(20.))
                            .text_size(px(26.))
                            .font_weight(FontWeight::BOLD)
                            .child(title),
                    )
                    .child(
                        div()
                            .mt(px(6.))
                            .mb(px(28.))
                            .text_sm()
                            .text_center()
                            .text_color(theme.muted_foreground)
                            .child(subtitle),
                    )
                    .child(form)
                    .children(self.auto_lock_hint(cx).map(|hint| {
                        div().mt(px(18.)).text_size(px(12.)).text_color(theme.muted_foreground).child(hint)
                    })),
            )
    }
}
