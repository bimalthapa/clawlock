//! The main window: shows the lock screen or the vault, and owns app-wide actions.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::{ActiveTheme, Icon, Sizable};
use gpui_kit::*;

use clawlock::vault::Vault;

use gpui_kit::assets::IconName;
use super::lock_screen::{LockScreen, LockScreenEvent};
use super::{theme, window_size};

actions!(clawlock, [Quit, CloseWindow, LockVault]);

/// App-level actions, shortcuts and menus. Call once at startup.
pub fn init(cx: &mut App) {
    cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-l", LockVault, None),
    ]);
    cx.set_menus(vec![Menu {
        name: "Clawlock".into(),
        items: vec![
            MenuItem::action("Lock Vault", LockVault),
            MenuItem::separator(),
            MenuItem::action("Quit Clawlock", Quit),
        ],
        disabled: false,
    }]);
    // A Mac app normally keeps running with no windows; Clawlock is one window.
    cx.on_window_closed(|cx, _window_id| {
        if cx.windows().is_empty() {
            cx.quit();
        }
    })
    .detach();
}

pub fn open_main_window(vault: Arc<Vault>, cx: &mut App) {
    // Starts as the portrait lock screen; grows into the vault once unlocked.
    let bounds = Bounds::centered(None, window_size::LOCKED, cx);
    let options = WindowOptions {
        window_bounds: Some(WindowBounds::Windowed(bounds)),
        window_min_size: Some(window_size::MIN),
        titlebar: Some(TitlebarOptions {
            title: Some("Clawlock".into()),
            appears_transparent: true,
            traffic_light_position: Some(point(px(16.), px(16.))),
        }),
        ..Default::default()
    };
    gpui_kit::open_window(options, cx, |window, cx| {
        theme::follow_system(window, cx);
        cx.new(|cx| ClawlockApp::new(vault, window, cx))
    })
    .expect("failed to open the Clawlock window");
    cx.activate(true);
}

enum Screen {
    Locked(Entity<LockScreen>),
    Unlocked,
}

pub struct ClawlockApp {
    vault: Arc<Vault>,
    screen: Screen,
    /// Size to restore when unlocking: the default, then whatever was last used.
    vault_size: Size<Pixels>,
    focus_handle: FocusHandle,
    _subscriptions: Vec<Subscription>,
}

impl ClawlockApp {
    fn new(vault: Arc<Vault>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let appearance = cx.observe_window_appearance(window, |_, window, cx| {
            theme::follow_system(window, cx);
        });
        let mut this = Self {
            vault,
            screen: Screen::Unlocked,
            vault_size: window_size::VAULT_DEFAULT,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![appearance],
        };
        this.show_lock_screen(window, cx);
        this
    }

    fn show_lock_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lock = cx.new(|cx| LockScreen::new(self.vault.clone(), window, cx));
        let sub = cx.subscribe_in(&lock, window, |this, _, event, window, cx| match event {
            LockScreenEvent::Unlocked => {
                // Grow first, then show the vault, so it never squeezes into
                // the small window mid-animation.
                let grow = window_size::resize_centered(window, this.vault_size, cx);
                cx.spawn_in(window, async move |this, cx| {
                    grow.await;
                    this.update(cx, |this, cx| {
                        this.screen = Screen::Unlocked;
                        cx.notify();
                    })
                    .ok();
                })
                .detach();
            }
        });
        // Keep only the window-appearance subscription plus this one.
        self._subscriptions.truncate(1);
        self._subscriptions.push(sub);
        self.screen = Screen::Locked(lock);
        cx.notify();
    }

    fn lock(&mut self, _: &LockVault, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, Screen::Unlocked) {
            self.vault.lock();
            self.vault_size = window_size::current(window);
            // Show the lock screen first, then shrink once it has been drawn.
            self.show_lock_screen(window, cx);
            cx.spawn_in(window, async move |_, cx| {
                cx.background_executor().timer(Duration::from_millis(32)).await;
                if let Ok(shrink) = cx.update(|window, cx| window_size::resize_centered(window, window_size::LOCKED, cx)) {
                    shrink.await;
                }
            })
            .detach();
        }
    }

    /// Placeholder until step 2 adds the real vault screen.
    fn render_unlocked(&self, cx: &mut Context<Self>) -> Div {
        let theme = cx.theme().colors.clone();
        let count = self.vault.entries().map(|e| e.len()).unwrap_or(0);
        div()
            .size_full()
            .flex()
            .flex_col()
            .items_center()
            .justify_center()
            .gap(px(12.))
            .bg(theme.background)
            .child(div().text_size(px(22.)).font_weight(FontWeight::BOLD).child("Vault unlocked"))
            .child(
                div()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!(
                        "{count} {}. The full vault screen arrives in step 2.",
                        if count == 1 { "entry" } else { "entries" }
                    )),
            )
            .child(
                Button::new("lock")
                    .primary()
                    .large()
                    .icon(Icon::new(IconName::Lock))
                    .label("Lock vault")
                    .on_click(cx.listener(|this, _, window, cx| this.lock(&LockVault, window, cx))),
            )
    }
}

impl Render for ClawlockApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.screen {
            Screen::Locked(lock) => div().size_full().child(lock.clone()),
            Screen::Unlocked => {
                // Keep a focus target so shortcuts like cmd-w/cmd-l work with no input focused.
                if !self.focus_handle.contains_focused(window, cx) {
                    window.focus(&self.focus_handle, cx);
                }
                self.render_unlocked(cx)
            }
        };
        div()
            .size_full()
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::lock))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .font_family(cx.theme().font_family.clone())
            .child(content)
    }
}
