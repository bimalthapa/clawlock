//! The main window: shows the lock screen or the vault, and owns app-wide actions.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::*;

use clawlock::vault::{Vault, clipboard};

use super::lock_screen::{LockScreen, LockScreenEvent};
use super::vault_view::{self, VaultView, VaultViewEvent};
use super::{theme, window_size};

actions!(clawlock, [Quit, CloseWindow, LockVault]);

/// App-level actions, shortcuts and menus. Call once at startup.
pub fn init(cx: &mut App) {
    cx.on_action(|_: &Quit, cx: &mut App| cx.quit());
    // Don't leave a copied password behind.
    cx.on_app_quit(|_| async { clipboard::clear_now() }).detach();
    vault_view::init(cx);
    cx.bind_keys([
        KeyBinding::new("cmd-q", Quit, None),
        KeyBinding::new("cmd-w", CloseWindow, None),
        KeyBinding::new("cmd-l", LockVault, None),
    ]);
    cx.set_menus(vec![
        Menu {
            name: "Clawlock".into(),
            items: vec![
                MenuItem::action("Lock Vault", LockVault),
                MenuItem::separator(),
                MenuItem::action("Quit Clawlock", Quit),
            ],
            disabled: false,
        },
        Menu {
            name: "Entry".into(),
            items: vec![
                MenuItem::action("New Entry…", vault_view::NewEntry),
                MenuItem::action("Password Generator…", vault_view::OpenGenerator),
                MenuItem::action("Edit Entry…", vault_view::EditEntry),
                MenuItem::separator(),
                MenuItem::action("Copy Password", vault_view::CopyPassword),
                MenuItem::action("Copy Username", vault_view::CopyUsername),
                MenuItem::separator(),
                MenuItem::action("Delete Entry…", vault_view::DeleteEntry),
            ],
            disabled: false,
        },
    ]);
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
    Unlocked(Entity<VaultView>),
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
        let lock = cx.new(|cx| LockScreen::new(vault.clone(), window, cx));
        let mut this = Self {
            vault,
            screen: Screen::Locked(lock.clone()),
            vault_size: window_size::VAULT_DEFAULT,
            focus_handle: cx.focus_handle(),
            _subscriptions: vec![appearance],
        };
        this.set_lock_screen(lock, window, cx);
        this
    }

    fn show_lock_screen(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let lock = cx.new(|cx| LockScreen::new(self.vault.clone(), window, cx));
        self.set_lock_screen(lock, window, cx);
    }

    fn set_lock_screen(&mut self, lock: Entity<LockScreen>, window: &mut Window, cx: &mut Context<Self>) {
        let sub = cx.subscribe_in(&lock, window, |this, _, event, window, cx| match event {
            LockScreenEvent::Unlocked => {
                // Grow first, then show the vault, so it never squeezes into
                // the small window mid-animation.
                let grow = window_size::resize_centered(window, this.vault_size, cx);
                cx.spawn_in(window, async move |this, cx| {
                    grow.await;
                    this.update_in(cx, |this, window, cx| this.show_vault(window, cx)).ok();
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

    fn show_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| VaultView::new(self.vault.clone(), window, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            VaultViewEvent::Lock => this.lock(&LockVault, window, cx),
        });
        self._subscriptions.truncate(1);
        self._subscriptions.push(sub);
        window.focus(&view.read(cx).list_focus_handle(), cx);
        self.screen = Screen::Unlocked(view);
        cx.notify();
    }

    fn lock(&mut self, _: &LockVault, window: &mut Window, cx: &mut Context<Self>) {
        if matches!(self.screen, Screen::Unlocked(_)) {
            // A New/Edit form or delete prompt must not outlive the vault view.
            window.close_all_dialogs(cx);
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

}

impl Render for ClawlockApp {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let content = match &self.screen {
            Screen::Locked(lock) => div().size_full().child(lock.clone()),
            Screen::Unlocked(view) => {
                // Keep a focus target so the list's shortcuts (and cmd-w/cmd-l) work.
                // Only when nothing has focus: dialogs and menus live outside this
                // view, and taking focus from them would swallow their typing.
                if window.focused(cx).is_none() {
                    window.focus(&view.read(cx).list_focus_handle(), cx);
                }
                div().size_full().child(view.clone())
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
