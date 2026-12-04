//! Switch the window between the portrait lock screen and the vault size.
//!
//! gpui can resize a window but only keeps its bottom-left corner fixed, and
//! can't move it. On macOS we resize around the window's centre instead (and
//! keep it on screen) through the native NSWindow, animated with the system's
//! window resize unless "Reduce motion" is on.

use gpui_kit::{Pixels, Size, Task, Window, px, size};

/// Portrait lock screen.
pub const LOCKED: Size<Pixels> = Size { width: px(500.), height: px(780.) };
/// Vault size the first time it's unlocked.
pub const VAULT_DEFAULT: Size<Pixels> = Size { width: px(960.), height: px(640.) };
/// Smallest size the window can be dragged to (has to fit the lock screen).
pub const MIN: Size<Pixels> = Size { width: px(360.), height: px(560.) };

/// The window's current content size.
pub fn current(window: &Window) -> Size<Pixels> {
    window.bounds().size
}

/// Resize the window's content to `target`, keeping it centred where it is.
/// The returned task finishes when the resize (and its animation) is done.
pub fn resize_centered(window: &mut Window, target: Size<Pixels>, cx: &mut gpui_kit::App) -> Task<()> {
    #[cfg(target_os = "macos")]
    if let Some(task) = macos::resize_centered(window, target, cx) {
        return task;
    }
    let _ = cx;
    window.resize(size(target.width, target.height));
    Task::ready(())
}

#[cfg(target_os = "macos")]
mod macos {
    use std::time::{Duration, Instant};

    use gpui_kit::{App, Pixels, Size, Task, Window};
    use objc2_app_kit::{NSView, NSWindow, NSWorkspace};
    use objc2_foundation::{NSPoint, NSRect, NSSize};
    use raw_window_handle::{HasWindowHandle, RawWindowHandle};

    /// Returns None if the native window isn't reachable (caller falls back).
    pub(super) fn resize_centered(window: &Window, target: Size<Pixels>, cx: &mut App) -> Option<Task<()>> {
        let ns_window = native_window(window)?;

        let frame = ns_window.frame();
        let content = NSRect::new(
            NSPoint::new(0., 0.),
            NSSize::new(target.width.as_f32() as f64, target.height.as_f32() as f64),
        );
        let new_size = ns_window.frameRectForContentRect(content).size;

        // Grow/shrink around the current centre (AppKit's y axis points up).
        let centre_x = frame.origin.x + frame.size.width / 2.;
        let centre_y = frame.origin.y + frame.size.height / 2.;
        let mut origin = NSPoint::new(centre_x - new_size.width / 2., centre_y - new_size.height / 2.);

        // Keep the whole window on its screen, clear of the menu bar and Dock.
        if let Some(screen) = ns_window.screen() {
            let visible = screen.visibleFrame();
            let max_x = visible.origin.x + visible.size.width - new_size.width;
            let max_y = visible.origin.y + visible.size.height - new_size.height;
            origin.x = origin.x.min(max_x).max(visible.origin.x);
            origin.y = origin.y.min(max_y).max(visible.origin.y);
        }

        let new_frame = NSRect::new(origin, new_size);
        let animate = !NSWorkspace::sharedWorkspace().accessibilityDisplayShouldReduceMotion();

        // AppKit calls back into gpui while resizing, so do it after the
        // current update has finished (as gpui's own resize does).
        Some(cx.spawn(async move |cx| {
            if !animate {
                ns_window.setFrame_display(new_frame, true);
                return;
            }
            let duration = Duration::from_secs_f64(ns_window.animationResizeTime(new_frame).max(0.));
            let started = Instant::now();
            ns_window.setFrame_display_animate(new_frame, true, true);
            // Finish only once the animation has run its course.
            if let Some(left) = duration.checked_sub(started.elapsed()) {
                cx.background_executor().timer(left).await;
            }
        }))
    }

    fn native_window(window: &Window) -> Option<objc2::rc::Retained<NSWindow>> {
        let handle = HasWindowHandle::window_handle(window).ok()?;
        let RawWindowHandle::AppKit(appkit) = handle.as_raw() else {
            return None;
        };
        // SAFETY: gpui hands out the live NSView of this window; we only use it
        // on the main thread, which is where gpui runs UI code.
        let view: &NSView = unsafe { appkit.ns_view.cast::<NSView>().as_ref() };
        view.window()
    }
}
