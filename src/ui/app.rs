//! The main window: shows the lock screen or the vault, and owns app-wide actions.

use std::sync::Arc;
use std::time::Duration;

use gpui_kit::component::{ActiveTheme, WindowExt};
use gpui_kit::*;

use clawlock::vault::{Vault, clipboard};

use super::lock_screen::{LockScreen, LockScreenEvent};
use super::vault_view::{self, VaultView, VaultViewEvent};
use super::{prefs, theme, window_size};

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
                MenuItem::action("Settings…", vault_view::OpenSettings),
                MenuItem::separator(),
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
        theme::apply(window, cx);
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
    /// Size to restore when unlocking: the saved size (or default), then
    /// whatever the unlocked window was last resized to.
    vault_size: Size<Pixels>,
    focus_handle: FocusHandle,
    /// Writes the window size to settings a moment after resizing stops.
    save_size: Option<Task<()>>,
    /// Events from the current screen (lock screen or vault view).
    screen_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
    _auto_lock: Task<()>,
}

/// How often to check whether the vault has been idle long enough to lock.
const AUTO_LOCK_CHECK: Duration = Duration::from_secs(5);
/// Wait this long after the last resize before saving the size.
const SAVE_SIZE_AFTER: Duration = Duration::from_millis(600);

impl ClawlockApp {
    fn new(vault: Arc<Vault>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let settings = prefs::get(cx);
        vault.set_lock_timeout(settings.auto_lock_secs());
        let vault_size = match (settings.window_width, settings.window_height) {
            (Some(w), Some(h)) => size(px(w).max(window_size::MIN.width), px(h).max(window_size::MIN.height)),
            _ => window_size::VAULT_DEFAULT,
        };

        let appearance = cx.observe_window_appearance(window, |_, window, cx| theme::apply(window, cx));
        let bounds = cx.observe_window_bounds(window, |this, window, cx| {
            // Only the unlocked size is remembered, not the lock screen or a
            // size mid-animation (the screen switches after growing, before shrinking).
            if matches!(this.screen, Screen::Unlocked(_)) {
                this.vault_size = window_size::current(window);
                this.schedule_size_save(cx);
            }
        });
        // Typing anywhere counts as activity, dialogs included (they're drawn
        // outside this view, so the capture handlers in render don't see them).
        let typing = {
            let vault = vault.clone();
            cx.observe_keystrokes(move |_, _, _, _| vault.touch())
        };
        let quit = cx.on_app_quit(|this, cx| {
            this.save_size_now(cx);
            async {}
        });
        let auto_lock = cx.spawn_in(window, async move |this, cx| {
            loop {
                cx.background_executor().timer(AUTO_LOCK_CHECK).await;
                let alive = this.update_in(cx, |this, window, cx| {
                    if this.vault.auto_lock_if_idle() {
                        this.lock(&LockVault, window, cx);
                    }
                });
                if alive.is_err() {
                    break;
                }
            }
        });

        let lock = cx.new(|cx| LockScreen::new(vault.clone(), window, cx));
        let mut this = Self {
            vault,
            screen: Screen::Locked(lock.clone()),
            vault_size,
            focus_handle: cx.focus_handle(),
            save_size: None,
            screen_subscription: None,
            _subscriptions: vec![appearance, bounds, typing, quit],
            _auto_lock: auto_lock,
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
        self.screen_subscription = Some(sub);
        self.screen = Screen::Locked(lock);
        cx.notify();
    }

    fn show_vault(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let view = cx.new(|cx| VaultView::new(self.vault.clone(), window, cx));
        let sub = cx.subscribe_in(&view, window, |this, _, event, window, cx| match event {
            VaultViewEvent::Lock => this.lock(&LockVault, window, cx),
        });
        self.screen_subscription = Some(sub);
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
            self.save_size_now(cx);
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

    fn schedule_size_save(&mut self, cx: &mut Context<Self>) {
        self.save_size = Some(cx.spawn(async move |this, cx| {
            cx.background_executor().timer(SAVE_SIZE_AFTER).await;
            this.update(cx, |this, cx| this.save_size_now(cx)).ok();
        }));
    }

    fn save_size_now(&mut self, cx: &mut App) {
        self.save_size = None;
        let (w, h) = (self.vault_size.width / px(1.), self.vault_size.height / px(1.));
        prefs::update(cx, |s| {
            s.window_width = Some(w.round());
            s.window_height = Some(h.round());
        });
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
        // Clicks and scrolling in the window count as activity for auto-lock
        // (key presses are observed app-wide in `new`).
        let (v1, v2) = (self.vault.clone(), self.vault.clone());
        div()
            .size_full()
            .capture_any_mouse_down(move |_, _, _| v1.touch())
            .on_scroll(move |_, _, _| v2.touch())
            .track_focus(&self.focus_handle)
            .on_action(cx.listener(Self::lock))
            .on_action(|_: &CloseWindow, window, _| window.remove_window())
            .font_family(cx.theme().font_family.clone())
            .child(content)
    }
}
