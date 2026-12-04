//! The unlocked vault: sidebar of categories, search, entry list with inline
//! details, copy buttons, and a status bar with the clipboard countdown.

use std::sync::Arc;
use std::time::{Duration, Instant};

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariant, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState};
use gpui_kit::component::kbd::Kbd;
use gpui_kit::component::menu::{DropdownMenu, PopupMenuItem};
use gpui_kit::component::{ActiveTheme, Icon, Sizable, WindowExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zeroize::Zeroizing;

use clawlock::vault::{PasswordEntry, Vault, clipboard};

use super::assets::CLAW_ICON;
use super::entry_form::{EntryForm, EntryFormEvent};
use super::generator_panel::{GeneratorEvent, GeneratorPanel};
use super::settings_panel::SettingsPanel;
use clawlock::vault::generator::GeneratorOptions;
use super::listing::{self, Filter};

actions!(
    vault_view,
    [
        SelectPrev,
        SelectNext,
        ToggleDetails,
        CopyPassword,
        CopyUsername,
        FocusSearch,
        NewEntry,
        EditEntry,
        DeleteEntry,
        OpenGenerator,
        OpenSettings
    ]
);

const VIEW_CONTEXT: &str = "VaultView";
const LIST_CONTEXT: &str = "VaultList";
/// How long a "Username copied" style note stays in the status bar.
const NOTE_FOR: Duration = Duration::from_secs(3);

pub fn init(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-f", FocusSearch, Some(VIEW_CONTEXT)),
        KeyBinding::new("cmd-n", NewEntry, Some(VIEW_CONTEXT)),
        KeyBinding::new("cmd-g", OpenGenerator, Some(VIEW_CONTEXT)),
        KeyBinding::new("cmd-,", OpenSettings, Some(VIEW_CONTEXT)),
        KeyBinding::new("cmd-e", EditEntry, Some(LIST_CONTEXT)),
        KeyBinding::new("cmd-backspace", DeleteEntry, Some(LIST_CONTEXT)),
        KeyBinding::new("up", SelectPrev, Some(LIST_CONTEXT)),
        KeyBinding::new("down", SelectNext, Some(LIST_CONTEXT)),
        KeyBinding::new("enter", ToggleDetails, Some(LIST_CONTEXT)),
        KeyBinding::new("space", ToggleDetails, Some(LIST_CONTEXT)),
        KeyBinding::new("cmd-c", CopyPassword, Some(LIST_CONTEXT)),
        KeyBinding::new("cmd-shift-c", CopyUsername, Some(LIST_CONTEXT)),
    ]);
}

pub enum VaultViewEvent {
    Lock,
}

pub struct VaultView {
    vault: Arc<Vault>,
    entries: Vec<PasswordEntry>,
    load_error: Option<SharedString>,
    filter: Filter,
    search: Entity<InputState>,
    query: String,
    selected: Option<String>,
    expanded: Option<String>,
    /// The expanded entry's password while "show" is on. Wiped when dropped.
    revealed: Option<Zeroizing<String>>,
    /// When the copied password will be cleared, for the countdown.
    clipboard_clears: Option<Instant>,
    note: Option<(SharedString, bool, Instant)>,
    list_focus: FocusHandle,
    scroll: ScrollHandle,
    ticker: Option<Task<()>>,
    form_subscription: Option<Subscription>,
    /// Generator settings, shared by the panel and the form's generate button.
    generator_options: GeneratorOptions,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<VaultViewEvent> for VaultView {}

impl VaultView {
    pub fn new(vault: Arc<Vault>, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let search = cx.new(|cx| InputState::new(window, cx).placeholder("Search"));
        let sub = cx.subscribe_in(&search, window, |this, search, event, _, cx| {
            if let InputEvent::Change = event {
                this.query = search.read(cx).value().to_string();
                this.keep_selection_visible();
                cx.notify();
            }
        });
        let mut this = Self {
            vault,
            entries: Vec::new(),
            load_error: None,
            filter: Filter::All,
            search,
            query: String::new(),
            selected: None,
            expanded: None,
            revealed: None,
            clipboard_clears: None,
            note: None,
            list_focus: cx.focus_handle(),
            scroll: ScrollHandle::new(),
            ticker: None,
            form_subscription: None,
            generator_options: GeneratorOptions::default(),
            _subscriptions: vec![sub],
        };
        this.reload(window, cx);
        this
    }

    /// Re-read every entry from the vault.
    pub fn reload(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        match self.vault.entries() {
            Ok(entries) => {
                self.entries = entries;
                self.load_error = None;
            }
            Err(e) => self.load_error = Some(format!("Couldn't read the vault: {e}").into()),
        }
        let count = self.entries.len();
        self.search.update(cx, |s, cx| {
            s.set_placeholder(format!("Search {count} {}", plural(count, "entry", "entries")), window, cx)
        });
        if !listing::filters(&self.entries).iter().any(|(f, _)| *f == self.filter) {
            self.filter = Filter::All;
        }
        self.keep_selection_visible();
        cx.notify();
    }

    pub fn focus_list(&self, window: &mut Window, cx: &mut App) {
        window.focus(&self.list_focus, cx);
    }

    pub fn list_focus_handle(&self) -> FocusHandle {
        self.list_focus.clone()
    }

    fn visible(&self) -> Vec<&PasswordEntry> {
        listing::visible(&self.entries, &self.filter, &self.query)
    }

    /// After the list changes, drop a selection that's no longer shown.
    fn keep_selection_visible(&mut self) {
        let ids: Vec<String> = self.visible().iter().map(|e| e.id.clone()).collect();
        if self.selected.as_ref().is_some_and(|id| !ids.contains(id)) {
            self.selected = None;
        }
        if self.expanded.as_ref().is_some_and(|id| !ids.contains(id)) {
            self.collapse();
        }
    }

    fn collapse(&mut self) {
        self.expanded = None;
        self.revealed = None;
    }

    fn select_index(&mut self, ix: usize, cx: &mut Context<Self>) {
        if let Some(entry) = self.visible().get(ix) {
            self.selected = Some(entry.id.clone());
            self.scroll.scroll_to_item(ix);
            cx.notify();
        }
    }

    fn selected_index(&self) -> Option<usize> {
        let id = self.selected.as_ref()?;
        self.visible().iter().position(|e| &e.id == id)
    }

    fn select_prev(&mut self, _: &SelectPrev, _: &mut Window, cx: &mut Context<Self>) {
        self.vault.touch();
        let ix = self.selected_index().map_or(0, |ix| ix.saturating_sub(1));
        self.select_index(ix, cx);
    }

    fn select_next(&mut self, _: &SelectNext, _: &mut Window, cx: &mut Context<Self>) {
        self.vault.touch();
        let len = self.visible().len();
        let ix = self.selected_index().map_or(0, |ix| (ix + 1).min(len.saturating_sub(1)));
        self.select_index(ix, cx);
    }

    fn toggle_details(&mut self, _: &ToggleDetails, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.toggle(id, cx);
        }
    }

    fn toggle(&mut self, id: String, cx: &mut Context<Self>) {
        self.vault.touch();
        if self.expanded.as_ref() == Some(&id) {
            self.collapse();
        } else {
            self.expanded = Some(id);
            self.revealed = None;
        }
        cx.notify();
    }

    fn toggle_reveal(&mut self, cx: &mut Context<Self>) {
        self.vault.touch();
        if self.revealed.take().is_none() {
            if let Some(id) = &self.expanded {
                match self.vault.password(id) {
                    Ok(pw) => self.revealed = Some(pw),
                    Err(e) => self.show_note(format!("Couldn't show the password: {e}"), true, cx),
                }
            }
        }
        cx.notify();
    }

    fn copy_password_action(&mut self, _: &CopyPassword, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.copy_password(&id, cx);
        }
    }

    fn copy_username_action(&mut self, _: &CopyUsername, _: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.copy_username(&id, cx);
        }
    }

    fn copy_password(&mut self, id: &str, cx: &mut Context<Self>) {
        self.vault.touch();
        match self.vault.copy_password(id) {
            Ok(()) => {
                self.note = None;
                self.clipboard_clears = Some(Instant::now() + clipboard::CLEAR_AFTER);
                self.start_ticker(cx);
            }
            Err(e) => self.show_note(format!("Couldn't copy the password: {e}"), true, cx),
        }
        cx.notify();
    }

    fn copy_username(&mut self, id: &str, cx: &mut Context<Self>) {
        self.vault.touch();
        let Some(entry) = self.entries.iter().find(|e| e.id == id) else { return };
        if entry.username.is_empty() {
            self.show_note("This entry has no username".into(), false, cx);
            return;
        }
        match clipboard::copy_plain(&entry.username) {
            Ok(()) => {
                // The password (if any) is no longer on the clipboard.
                self.clipboard_clears = None;
                self.show_note("Username copied".into(), false, cx);
            }
            Err(e) => self.show_note(format!("Couldn't copy the username: {e}"), true, cx),
        }
    }

    fn show_note(&mut self, text: String, is_error: bool, cx: &mut Context<Self>) {
        self.note = Some((text.into(), is_error, Instant::now() + NOTE_FOR));
        self.start_ticker(cx);
        cx.notify();
    }

    /// Redraw a few times a second while a countdown or note is showing.
    fn start_ticker(&mut self, cx: &mut Context<Self>) {
        if self.ticker.is_some() {
            return;
        }
        self.ticker = Some(cx.spawn(async move |this, cx| {
            loop {
                cx.background_executor().timer(Duration::from_millis(250)).await;
                let keep_going = this
                    .update(cx, |this, cx| {
                        let now = Instant::now();
                        if this.clipboard_clears.is_some_and(|t| t <= now) {
                            this.clipboard_clears = None;
                        }
                        if this.note.as_ref().is_some_and(|(_, _, t)| *t <= now) {
                            this.note = None;
                        }
                        cx.notify();
                        let busy = this.clipboard_clears.is_some() || this.note.is_some();
                        if !busy {
                            this.ticker = None;
                        }
                        busy
                    })
                    .unwrap_or(false);
                if !keep_going {
                    break;
                }
            }
        }));
    }

    fn set_filter(&mut self, filter: Filter, cx: &mut Context<Self>) {
        self.vault.touch();
        self.filter = filter;
        self.keep_selection_visible();
        cx.notify();
    }

    fn focus_search(&mut self, _: &FocusSearch, window: &mut Window, cx: &mut Context<Self>) {
        self.search.update(cx, |s, cx| s.focus(window, cx));
    }

    /// Down/Escape in the search box move to the list; Escape clears first.
    fn on_search_key(&mut self, event: &KeyDownEvent, window: &mut Window, cx: &mut Context<Self>) {
        let ks = &event.keystroke;
        if ks.modifiers.modified() {
            return;
        }
        match ks.key.as_str() {
            "down" => {
                cx.stop_propagation();
                self.focus_list(window, cx);
                if self.selected_index().is_none() {
                    self.select_index(0, cx);
                }
            }
            "escape" => {
                cx.stop_propagation();
                if self.query.is_empty() {
                    self.focus_list(window, cx);
                } else {
                    self.search.update(cx, |s, cx| s.set_value("", window, cx));
                }
            }
            _ => {}
        }
    }

    // ----- add, edit, delete -----

    fn new_entry(&mut self, _: &NewEntry, window: &mut Window, cx: &mut Context<Self>) {
        self.open_entry_dialog(None, window, cx);
    }

    fn edit_entry(&mut self, _: &EditEntry, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.open_entry_dialog(Some(id), window, cx);
        }
    }

    fn delete_entry(&mut self, _: &DeleteEntry, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(id) = self.selected.clone() {
            self.confirm_delete(id, window, cx);
        }
    }

    /// Category names already in use, for the form's quick picks.
    fn category_names(&self) -> Vec<String> {
        listing::filters(&self.entries)
            .into_iter()
            .filter_map(|(f, _)| match f {
                Filter::Category(name) => Some(name),
                _ => None,
            })
            .collect()
    }

    fn open_entry_dialog(&mut self, id: Option<String>, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.vault.touch();
        let existing = id.and_then(|id| self.entries.iter().find(|e| e.id == id).cloned());
        let categories = self.category_names();
        let vault = self.vault.clone();
        let options = self.generator_options;
        let form = cx.new(|cx| EntryForm::new(vault, existing.as_ref(), categories, options, window, cx));
        self.form_subscription = Some(cx.subscribe_in(&form, window, |this, _, event, window, cx| match event {
            EntryFormEvent::Saved(id) => {
                window.close_dialog(cx);
                this.after_save(id.clone(), window, cx);
            }
            EntryFormEvent::GeneratorOptionsChanged(options) => {
                this.vault.touch();
                this.generator_options = *options;
            }
        }));

        let is_new = form.read(cx).is_new();
        let (title, save_label) = if is_new { ("New entry", "Add entry") } else { ("Edit entry", "Save changes") };
        window.open_dialog(cx, move |dialog, _, _| {
            let save_form = form.clone();
            dialog
                .title(title)
                .w(px(480.))
                .margin_top(px(48.))
                .child(form.clone())
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(
                            Button::new("cancel")
                                .label("Cancel")
                                .on_click(|_, window, cx| window.close_dialog(cx)),
                        )
                        .child(Button::new("save").primary().label(save_label).on_click(
                            move |_, window, cx| {
                                save_form.update(cx, |form, cx| form.save(window, cx));
                            },
                        )),
                )
        });
    }

    fn open_generator(&mut self, _: &OpenGenerator, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.vault.touch();
        let options = self.generator_options;
        let panel = cx.new(|cx| GeneratorPanel::new(options, window, cx));
        self.form_subscription = Some(cx.subscribe_in(&panel, window, |this, _, event, window, cx| match event {
            GeneratorEvent::OptionsChanged(options) => {
                this.vault.touch();
                this.generator_options = *options;
            }
            GeneratorEvent::Copied => {
                window.close_dialog(cx);
                this.form_subscription = None;
                this.note = None;
                this.clipboard_clears = Some(Instant::now() + clipboard::CLEAR_AFTER);
                this.start_ticker(cx);
                this.focus_list(window, cx);
                cx.notify();
            }
        }));
        window.open_dialog(cx, move |dialog, _, _| {
            let copy_panel = panel.clone();
            dialog
                .title("Password generator")
                .w(px(500.))
                .margin_top(px(48.))
                .child(panel.clone())
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(Button::new("close").label("Close").on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(
                            Button::new("copy")
                                .primary()
                                .icon(Icon::new(IconName::Copy))
                                .label("Copy password")
                                .on_click(move |_, _, cx| {
                                    copy_panel.update(cx, |panel, cx| panel.copy(cx));
                                }),
                        ),
                )
        });
    }

    fn open_settings(&mut self, _: &OpenSettings, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        self.vault.touch();
        let vault = self.vault.clone();
        let panel = cx.new(|_| SettingsPanel::new(vault));
        window.open_dialog(cx, move |dialog, _, _| {
            dialog
                .title("Settings")
                .w(px(460.))
                .margin_top(px(64.))
                .child(panel.clone())
                .footer(
                    div().flex().justify_end().child(
                        Button::new("done").primary().label("Done").on_click(|_, window, cx| window.close_dialog(cx)),
                    ),
                )
        });
    }

    fn after_save(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        self.form_subscription = None;
        self.reload(window, cx);
        // Make sure the saved entry is on screen.
        if !self.visible().iter().any(|e| e.id == id) {
            self.filter = Filter::All;
            self.search.update(cx, |s, cx| s.set_value("", window, cx));
            self.query.clear();
        }
        if let Some(ix) = self.visible().iter().position(|e| e.id == id) {
            self.select_index(ix, cx);
        }
        self.expanded = Some(id);
        self.revealed = None;
        self.show_note("Saved".into(), false, cx);
        self.focus_list(window, cx);
    }

    fn confirm_delete(&mut self, id: String, window: &mut Window, cx: &mut Context<Self>) {
        if window.has_active_dialog(cx) {
            return;
        }
        let Some(entry) = self.entries.iter().find(|e| e.id == id) else { return };
        let title = format!("Delete “{}”?", entry.title);
        let view = cx.entity().downgrade();
        window.open_alert_dialog(cx, move |alert, _, _| {
            let view = view.clone();
            let id = id.clone();
            alert
                .confirm()
                .title(title.clone())
                .description("Its password and notes will be gone for good. This can't be undone.")
                .ok_text("Delete")
                .ok_variant(ButtonVariant::Danger)
                .on_ok(move |_, window, cx| {
                    view.update(cx, |this, cx| this.delete(&id, window, cx)).ok();
                    true
                })
        });
    }

    fn delete(&mut self, id: &str, window: &mut Window, cx: &mut Context<Self>) {
        self.vault.touch();
        let ix = self.visible().iter().position(|e| e.id == id);
        let title = self.entries.iter().find(|e| e.id == id).map(|e| e.title.clone()).unwrap_or_default();
        if let Err(e) = self.vault.delete_entry(id) {
            self.show_note(format!("Couldn't delete: {e}"), true, cx);
            return;
        }
        self.reload(window, cx);
        // Select the entry that took its place, so the keyboard keeps working.
        if let Some(ix) = ix {
            let len = self.visible().len();
            if len > 0 {
                self.select_index(ix.min(len - 1), cx);
            }
        }
        self.show_note(format!("Deleted “{title}”"), false, cx);
        self.focus_list(window, cx);
    }

    // ----- rendering -----

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        let items = listing::filters(&self.entries);

        let nav = div().flex().flex_col().gap(px(2.)).children(items.into_iter().enumerate().map(
            |(ix, (filter, count))| {
                let on = filter == self.filter;
                let label: SharedString = filter.label().to_string().into();
                div()
                    .id(("filter", ix))
                    .flex()
                    .items_center()
                    .justify_between()
                    .px(px(10.))
                    .py(px(7.))
                    .rounded(px(4.))
                    .text_size(px(14.))
                    .cursor_pointer()
                    .when(on, |d| {
                        d.bg(theme.sidebar_accent)
                            .text_color(theme.sidebar_accent_foreground)
                            .font_weight(FontWeight::SEMIBOLD)
                    })
                    .when(!on, |d| {
                        d.text_color(theme.sidebar_foreground)
                            .font_weight(FontWeight::MEDIUM)
                            .hover(|d| d.bg(theme.secondary_hover))
                    })
                    .child(div().truncate().child(label))
                    .child(
                        div()
                            .text_size(px(12.))
                            .when(!on, |d| d.text_color(theme.muted_foreground))
                            .child(count.to_string()),
                    )
                    .on_click(cx.listener(move |this, _, _, cx| this.set_filter(filter.clone(), cx)))
            },
        ));

        div()
            .w(px(220.))
            .flex_shrink_0()
            .h_full()
            .flex()
            .flex_col()
            .px(px(12.))
            .pb(px(12.))
            .bg(theme.sidebar)
            .border_r_1()
            .border_color(theme.sidebar_border)
            // Room for the traffic lights, and a place to drag the window.
            .child(div().h(px(44.)).flex_shrink_0().window_control_area(WindowControlArea::Drag))
            .child(
                div()
                    .flex()
                    .items_center()
                    .gap(px(10.))
                    .mx(px(6.))
                    .mb(px(20.))
                    .child(svg().path(CLAW_ICON).size(px(24.)).text_color(theme.primary))
                    .child(
                        div()
                            .text_size(px(17.))
                            .font_weight(FontWeight::BOLD)
                            .text_color(theme.foreground)
                            .child("Clawlock"),
                    ),
            )
            .child(
                div()
                    .px(px(10.))
                    .pb(px(6.))
                    .text_size(px(12.))
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(theme.muted_foreground)
                    .child("Vault"),
            )
            .child(div().id("filters").flex_1().min_h_0().overflow_y_scroll().child(nav))
            .child(
                div().pt(px(8.)).flex().gap(px(4.)).child(
                    Button::new("generator")
                        .ghost()
                        .icon(Icon::new(IconName::Dices))
                        .tooltip("Password generator (⌘G)")
                        .on_click(cx.listener(|this, _, window, cx| this.open_generator(&OpenGenerator, window, cx))),
                ).child(
                    Button::new("settings")
                        .ghost()
                        .icon(Icon::new(IconName::Settings))
                        .tooltip("Settings (⌘,)")
                        .on_click(cx.listener(|this, _, window, cx| this.open_settings(&OpenSettings, window, cx))),
                ).child(
                    Button::new("lock")
                        .ghost()
                        .icon(Icon::new(IconName::Lock))
                        .tooltip("Lock vault (⌘L)")
                        .on_click(cx.listener(|_, _, _, cx| cx.emit(VaultViewEvent::Lock))),
                ),
            )
    }

    fn render_toolbar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        div()
            .h(px(58.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .gap(px(12.))
            .px(px(16.))
            .border_b_1()
            .border_color(theme.border)
            .window_control_area(WindowControlArea::Drag)
            .child(
                div()
                    .flex_1()
                    .capture_key_down(cx.listener(Self::on_search_key))
                    .child(
                        Input::new(&self.search)
                            .cleanable(true)
                            .aria_label("Search entries")
                            .prefix(Icon::new(IconName::Search).text_color(theme.muted_foreground))
                            .suffix(Kbd::label("⌘F").outline()),
                    ),
            )
            .child(
                Button::new("new-entry")
                    .primary()
                    .icon(Icon::new(IconName::Plus))
                    .label("New entry")
                    .tooltip("New entry (⌘N)")
                    .on_click(cx.listener(|this, _, window, cx| this.open_entry_dialog(None, window, cx))),
            )
    }

    fn render_row(&self, ix: usize, entry: &PasswordEntry, focused: bool, cx: &mut Context<Self>) -> Stateful<Div> {
        let theme = cx.theme().colors.clone();
        let selected = self.selected.as_ref() == Some(&entry.id);
        let expanded = self.expanded.as_ref() == Some(&entry.id);
        let id = entry.id.clone();

        let site: SharedString = if entry.website.is_empty() {
            "No website".into()
        } else {
            entry.website.clone().into()
        };

        let copy_button = |name: &'static str, icon: IconName, tip: &'static str| {
            Button::new((name, ix)).ghost().small().icon(Icon::new(icon)).tooltip(tip).tab_stop(false)
        };
        let id_user = id.clone();
        let id_pw = id.clone();
        let id_menu = id.clone();
        let view = cx.entity().downgrade();
        let actions = div()
            .flex()
            .gap(px(2.))
            // Clicks on these buttons shouldn't also open/close the row.
            .on_mouse_down(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .on_mouse_up(MouseButton::Left, |_, _, cx| cx.stop_propagation())
            .child(copy_button("copy-user", IconName::User, "Copy username (⇧⌘C)").on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.copy_username(&id_user, cx);
                },
            )))
            .child(copy_button("copy-pw", IconName::KeyRound, "Copy password (⌘C)").on_click(cx.listener(
                move |this, _, _, cx| {
                    cx.stop_propagation();
                    this.copy_password(&id_pw, cx);
                },
            )))
            .child(
                Button::new(("more", ix))
                    .ghost()
                    .small()
                    .icon(Icon::new(IconName::Ellipsis))
                    .tab_stop(false)
                    .dropdown_menu(move |menu, _, _| {
                        let (edit_view, edit_id) = (view.clone(), id_menu.clone());
                        let (delete_view, delete_id) = (view.clone(), id_menu.clone());
                        menu.item(PopupMenuItem::new("Edit…").icon(IconName::Pencil).on_click(
                            move |_, window, cx| {
                                edit_view
                                    .update(cx, |this, cx| this.open_entry_dialog(Some(edit_id.clone()), window, cx))
                                    .ok();
                            },
                        ))
                        .separator()
                        .item(PopupMenuItem::new("Delete…").icon(IconName::Trash).danger().on_click(
                            move |_, window, cx| {
                                delete_view
                                    .update(cx, |this, cx| this.confirm_delete(delete_id.clone(), window, cx))
                                    .ok();
                            },
                        ))
                    }),
            );

        let summary = div()
            .flex()
            .items_center()
            .gap(px(16.))
            .px(px(12.))
            .py(px(9.))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .child(
                        div()
                            .text_size(px(14.))
                            .font_weight(FontWeight::SEMIBOLD)
                            .truncate()
                            .child(entry.title.clone()),
                    )
                    .child(
                        div()
                            .mt(px(1.))
                            .text_size(px(13.))
                            .text_color(theme.muted_foreground)
                            .truncate()
                            .child(if entry.username.is_empty() { "No username".to_string() } else { entry.username.clone() }),
                    ),
            )
            .child(
                div()
                    .w(px(190.))
                    .flex_shrink_0()
                    .text_size(px(13.))
                    .text_color(theme.muted_foreground)
                    .truncate()
                    .child(site),
            )
            .child(actions);

        let row = div()
            .id(("entry", ix))
            .flex_shrink_0()
            .rounded(px(4.))
            .border_1()
            .border_color(transparent_black())
            .cursor_pointer()
            .when(!selected && !expanded, |d| d.hover(|d| d.bg(theme.list_hover)))
            .when(expanded, |d| d.bg(theme.popover).border_color(theme.border))
            .when(selected && !expanded, |d| d.bg(theme.list_active))
            .when(selected && focused, |d| d.border_color(theme.list_active_border))
            .child(summary)
            .on_click(cx.listener(move |this, _, window, cx| {
                this.selected = Some(id.clone());
                this.focus_list(window, cx);
                this.toggle(id.clone(), cx);
            }));

        if expanded {
            row.child(self.render_details(entry, cx))
        } else {
            row
        }
    }

    fn render_details(&self, entry: &PasswordEntry, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        let mono = cx.theme().mono_font_family.clone();
        let label = |text: &'static str| div().text_color(theme.muted_foreground).child(text);
        let value = |text: String| div().text_color(theme.foreground).child(text);
        let or_dash = |s: &str| if s.trim().is_empty() { "—".to_string() } else { s.to_string() };

        let shown = self.revealed.is_some();
        let password: SharedString = match &self.revealed {
            Some(pw) => pw.as_str().to_string().into(),
            None => "••••••••••••".into(),
        };
        let now = chrono::Utc::now().timestamp_millis();

        div()
            .px(px(12.))
            .pt(px(2.))
            .pb(px(14.))
            .text_size(px(13.))
            .child(
                div()
                    .flex()
                    .flex_col()
                    .gap(px(10.))
                    .child(detail_row(
                        label("Password"),
                        div()
                            .flex()
                            .items_center()
                            .gap(px(10.))
                            .child(
                                div()
                                    .font_family(mono)
                                    .text_size(px(14.))
                                    .text_color(theme.foreground)
                                    .child(password),
                            )
                            .child(
                                Button::new("reveal")
                                    .ghost()
                                    .xsmall()
                                    .icon(Icon::new(if shown { IconName::EyeOff } else { IconName::Eye }))
                                    .tooltip(if shown { "Hide password" } else { "Show password" })
                                    .on_click(cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.toggle_reveal(cx);
                                    })),
                            ),
                    ))
                    .child(detail_row(label("Website"), value(or_dash(&entry.website))))
                    .child(detail_row(label("Category"), value(or_dash(&entry.category))))
                    .child(detail_row(label("Notes"), value(or_dash(&entry.notes))))
                    .child(detail_row(
                        label("Updated"),
                        div()
                            .text_color(theme.muted_foreground)
                            .child(listing::relative_time(entry.updated_at, now)),
                    )),
            )
    }

    fn render_list(&self, window: &mut Window, cx: &mut Context<Self>) -> AnyElement {
        let theme = cx.theme().colors.clone();
        if let Some(error) = &self.load_error {
            return empty_state("Couldn't open your entries", error.clone(), theme.danger, cx).into_any_element();
        }
        if self.entries.is_empty() {
            return empty_state(
                "Your vault is empty",
                "Add your first login to get started.".into(),
                theme.muted_foreground,
                cx,
            )
            .child(
                div().mt(px(12.)).child(
                    Button::new("first-entry")
                        .primary()
                        .icon(Icon::new(IconName::Plus))
                        .label("New entry")
                        .on_click(cx.listener(|this, _, window, cx| this.open_entry_dialog(None, window, cx))),
                ),
            )
            .into_any_element();
        }
        let visible = self.visible();
        if visible.is_empty() {
            let detail = if self.query.trim().is_empty() {
                format!("Nothing in {}.", self.filter.label())
            } else {
                format!("Nothing matches “{}”.", self.query.trim())
            };
            return empty_state("No matches", detail.into(), theme.muted_foreground, cx).into_any_element();
        }

        let focused = self.list_focus.is_focused(window);
        let rows: Vec<_> = visible
            .iter()
            .enumerate()
            .map(|(ix, entry)| self.render_row(ix, entry, focused, cx))
            .collect();

        div()
            .id("entries")
            .key_context(LIST_CONTEXT)
            .track_focus(&self.list_focus)
            .on_action(cx.listener(Self::select_prev))
            .on_action(cx.listener(Self::select_next))
            .on_action(cx.listener(Self::toggle_details))
            .on_action(cx.listener(Self::copy_password_action))
            .on_action(cx.listener(Self::copy_username_action))
            .on_action(cx.listener(Self::edit_entry))
            .on_action(cx.listener(Self::delete_entry))
            .flex_1()
            .min_h_0()
            .overflow_y_scroll()
            .track_scroll(&self.scroll)
            .p(px(8.))
            .flex()
            .flex_col()
            .gap(px(2.))
            .children(rows)
            .into_any_element()
    }

    fn render_status_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        let total = self.entries.len();
        let shown = self.visible().len();
        let count = if shown == total {
            format!("{total} {}", plural(total, "entry", "entries"))
        } else {
            format!("{shown} of {total} {}", plural(total, "entry", "entries"))
        };

        let right: AnyElement = if let Some((text, is_error, _)) = &self.note {
            div()
                .when(*is_error, |d| d.text_color(theme.danger))
                .child(text.clone())
                .into_any_element()
        } else if let Some(until) = self.clipboard_clears {
            let left = until.saturating_duration_since(Instant::now());
            let fraction = left.as_secs_f32() / clipboard::CLEAR_AFTER.as_secs_f32();
            div()
                .flex()
                .items_center()
                .gap(px(8.))
                .child(format!("Clipboard clears in {}s", left.as_secs_f32().ceil() as u64))
                .child(
                    div().w(px(60.)).h(px(4.)).rounded(px(2.)).bg(theme.border).child(
                        div().h_full().rounded(px(2.)).bg(theme.primary).w(relative(fraction.clamp(0., 1.))),
                    ),
                )
                .into_any_element()
        } else {
            div().into_any_element()
        };

        div()
            .h(px(32.))
            .flex_shrink_0()
            .flex()
            .items_center()
            .justify_between()
            .px(px(16.))
            .border_t_1()
            .border_color(theme.border)
            .text_size(px(12.))
            .text_color(theme.muted_foreground)
            .child(count)
            .child(right)
    }
}

fn plural(n: usize, one: &'static str, many: &'static str) -> &'static str {
    if n == 1 { one } else { many }
}

fn detail_row(label: impl IntoElement, value: impl IntoElement) -> Div {
    div()
        .flex()
        .items_start()
        .child(div().w(px(110.)).flex_shrink_0().child(label))
        .child(div().flex_1().min_w_0().child(value))
}

fn empty_state(title: &'static str, detail: SharedString, detail_color: Hsla, cx: &App) -> Div {
    div()
        .flex_1()
        .flex()
        .flex_col()
        .items_center()
        .justify_center()
        .gap(px(6.))
        .child(
            div()
                .size(px(56.))
                .mb(px(8.))
                .rounded_full()
                .flex()
                .items_center()
                .justify_center()
                .bg(cx.theme().sidebar_accent)
                .child(svg().path(CLAW_ICON).size(px(30.)).text_color(cx.theme().primary)),
        )
        .child(div().text_size(px(17.)).font_weight(FontWeight::SEMIBOLD).child(title))
        .child(div().text_sm().text_color(detail_color).child(detail))
}

impl Render for VaultView {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        div()
            .size_full()
            .flex()
            .key_context(VIEW_CONTEXT)
            .on_action(cx.listener(Self::focus_search))
            .on_action(cx.listener(Self::new_entry))
            .on_action(cx.listener(Self::open_generator))
            .on_action(cx.listener(Self::open_settings))
            .bg(theme.background)
            .text_color(theme.foreground)
            .child(self.render_sidebar(cx))
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .flex()
                    .flex_col()
                    .child(self.render_toolbar(cx))
                    .child(self.render_list(window, cx))
                    .child(self.render_status_bar(cx)),
            )
    }
}
