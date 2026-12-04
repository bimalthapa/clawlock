//! The New entry / Edit entry form, shown in a dialog.

use std::sync::Arc;

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::input::{Input, InputEvent, InputState, Textarea, TextareaState};
use gpui_kit::component::{ActiveTheme, Icon, WindowExt};
use gpui_kit::prelude::FluentBuilder as _;
use gpui_kit::*;
use zeroize::{Zeroize, Zeroizing};

use clawlock::vault::generator::GeneratorOptions;

use super::generator_panel::{GeneratorEvent, GeneratorPanel};
use clawlock::vault::{Credential, PasswordEntry, Vault};

pub enum EntryFormEvent {
    /// Saved; carries the entry's id.
    Saved(String),
    /// The generator's settings changed (to remember them for next time).
    GeneratorOptionsChanged(GeneratorOptions),
}

pub struct EntryForm {
    vault: Arc<Vault>,
    /// The entry being edited; `None` for a new one.
    editing: Option<String>,
    title: Entity<InputState>,
    username: Entity<InputState>,
    password: Entity<InputState>,
    website: Entity<InputState>,
    category: Entity<InputState>,
    notes: Entity<TextareaState>,
    /// Existing categories, offered as one-click choices.
    categories: Vec<String>,
    /// Settings for the generate button (the generator panel's last choice).
    generator_options: GeneratorOptions,
    error: Option<SharedString>,
    generator_subscription: Option<Subscription>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<EntryFormEvent> for EntryForm {}

impl EntryForm {
    pub fn new(
        vault: Arc<Vault>,
        existing: Option<&PasswordEntry>,
        categories: Vec<String>,
        generator_options: GeneratorOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let field = |placeholder: &'static str, value: &str, window: &mut Window, cx: &mut Context<Self>| {
            let value = value.to_string();
            cx.new(|cx| {
                let mut state = InputState::new(window, cx).placeholder(placeholder);
                state.set_value(value, window, cx);
                state
            })
        };
        let e = existing;
        let title = field("e.g. GitHub", e.map_or("", |e| &e.title), window, cx);
        let username = field("Username or email", e.map_or("", |e| &e.username), window, cx);
        let website = field("example.com", e.map_or("", |e| &e.website), window, cx);
        let category = field("e.g. Work", e.map_or("", |e| &e.category), window, cx);

        let mut error = None;
        let mut current_password = match e {
            Some(e) => vault.password(&e.id).map(|p| p.to_string()).unwrap_or_else(|err| {
                error = Some(format!("Couldn't read the current password: {err}").into());
                String::new()
            }),
            None => String::new(),
        };
        let password = cx.new(|cx| {
            let mut state = InputState::new(window, cx).masked(true).placeholder("Type or generate one");
            state.set_value(current_password.clone(), window, cx);
            state
        });
        current_password.zeroize();

        let notes_text = e.map_or(String::new(), |e| e.notes.clone());
        let notes = cx.new(|cx| {
            let mut state = TextareaState::new(window, cx).auto_grow(3, 8).placeholder("Optional");
            state.set_value(notes_text, window, cx);
            state
        });

        let mut subs = Vec::new();
        for input in [&title, &username, &password, &website, &category] {
            subs.push(cx.subscribe_in(input, window, |this, _, event, window, cx| match event {
                InputEvent::PressEnter { .. } => {
                    this.save(window, cx);
                }
                InputEvent::Change if this.error.is_some() => {
                    this.error = None;
                    cx.notify();
                }
                _ => {}
            }));
        }
        title.update(cx, |s, cx| s.focus(window, cx));

        Self {
            vault,
            editing: e.map(|e| e.id.clone()),
            title,
            username,
            password,
            website,
            category,
            notes,
            categories,
            generator_options,
            error,
            generator_subscription: None,
            _subscriptions: subs,
        }
    }

    pub fn is_new(&self) -> bool {
        self.editing.is_none()
    }

    /// Open the generator panel on top of this form; "Use password" fills the field.
    fn open_generator(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let options = self.generator_options;
        let panel = cx.new(|cx| GeneratorPanel::new(options, window, cx));
        self.generator_subscription = Some(cx.subscribe(&panel, |this, _, event, cx| {
            if let GeneratorEvent::OptionsChanged(options) = event {
                this.generator_options = *options;
                cx.emit(EntryFormEvent::GeneratorOptionsChanged(*options));
            }
        }));
        let form = cx.entity().downgrade();
        window.open_dialog(cx, move |dialog, _, _| {
            let (use_panel, use_form) = (panel.clone(), form.clone());
            dialog
                .title("Generate a password")
                .w(px(500.))
                .margin_top(px(64.))
                .child(panel.clone())
                .footer(
                    div()
                        .flex()
                        .justify_end()
                        .gap(px(8.))
                        .child(Button::new("gen-cancel").label("Cancel").on_click(|_, window, cx| window.close_dialog(cx)))
                        .child(Button::new("gen-use").primary().label("Use password").on_click(
                            move |_, window, cx| {
                                let password = use_panel.update(cx, |panel, _| panel.take_password());
                                // Closes only this panel; the form underneath stays open.
                                window.close_dialog(cx);
                                use_form.update(cx, |form, cx| form.use_password(password, window, cx)).ok();
                            },
                        )),
                )
        });
    }

    fn use_password(&mut self, password: Zeroizing<String>, window: &mut Window, cx: &mut Context<Self>) {
        self.generator_subscription = None;
        if password.is_empty() {
            return;
        }
        self.password.update(cx, |s, cx| {
            s.set_value(password.as_str().to_string(), window, cx);
            s.focus(window, cx);
        });
        self.error = None;
        cx.notify();
    }

    fn text(input: &Entity<InputState>, cx: &App) -> String {
        input.read(cx).value().trim().to_string()
    }

    /// Validate and write to the vault. Returns true if saved.
    pub fn save(&mut self, window: &mut Window, cx: &mut Context<Self>) -> bool {
        let title = Self::text(&self.title, cx);
        if title.is_empty() {
            self.fail("Give the entry a title.", &self.title.clone(), window, cx);
            return false;
        }
        // Passwords are kept exactly as typed (no trimming).
        let password = self.password.read(cx).value().to_string();
        if password.is_empty() {
            self.fail("Enter a password, or generate one.", &self.password.clone(), window, cx);
            return false;
        }
        let credential = Credential {
            title,
            username: Self::text(&self.username, cx),
            password,
            website: Self::text(&self.website, cx),
            category: Self::text(&self.category, cx),
            notes: self.notes.read(cx).value().trim_end().to_string(),
        };

        let result = match &self.editing {
            Some(id) => self.vault.update_entry(id, credential).map(|()| id.clone()),
            None => self.vault.add_entry(credential).map(|e| e.id),
        };
        match result {
            Ok(id) => {
                self.vault.touch();
                self.password.update(cx, |s, cx| s.set_value("", window, cx));
                cx.emit(EntryFormEvent::Saved(id));
                true
            }
            Err(e) => {
                self.error = Some(format!("Couldn't save: {e}").into());
                cx.notify();
                false
            }
        }
    }

    fn fail(&mut self, message: &'static str, input: &Entity<InputState>, window: &mut Window, cx: &mut Context<Self>) {
        self.error = Some(message.into());
        input.update(cx, |s, cx| s.focus(window, cx));
        cx.notify();
    }

    fn render_category_choices(&self, cx: &mut Context<Self>) -> Option<Div> {
        if self.categories.is_empty() {
            return None;
        }
        let current = Self::text(&self.category, cx);
        let theme = cx.theme().colors.clone();
        Some(div().flex().flex_wrap().gap(px(6.)).children(self.categories.iter().enumerate().map(
            |(ix, name)| {
                let on = current.eq_ignore_ascii_case(name);
                let value = name.clone();
                div()
                    .id(("category", ix))
                    .px(px(8.))
                    .py(px(2.))
                    .rounded(px(4.))
                    .border_1()
                    .text_size(px(12.))
                    .cursor_pointer()
                    .when(on, |d| {
                        d.bg(theme.sidebar_accent)
                            .border_color(theme.list_active_border)
                            .text_color(theme.sidebar_accent_foreground)
                    })
                    .when(!on, |d| {
                        d.border_color(theme.border)
                            .text_color(theme.muted_foreground)
                            .hover(|d| d.bg(theme.secondary_hover))
                    })
                    .child(name.clone())
                    .on_click(cx.listener(move |this, _, window, cx| {
                        let value = value.clone();
                        this.category.update(cx, |s, cx| s.set_value(value, window, cx));
                        cx.notify();
                    }))
            },
        )))
    }
}

fn field(label: &'static str, required: bool, control: impl IntoElement, cx: &App) -> Div {
    div()
        .flex()
        .flex_col()
        .gap(px(6.))
        .child(
            div()
                .flex()
                .gap(px(3.))
                .text_sm()
                .font_weight(FontWeight::SEMIBOLD)
                .child(label)
                .when(required, |d| d.child(div().text_color(cx.theme().muted_foreground).child("*"))),
        )
        .child(control)
}

impl Render for EntryForm {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        let mono = cx.theme().mono_font_family.clone();

        let password = div()
            .flex()
            .gap(px(8.))
            .child(
                div()
                    .flex_1()
                    .font_family(mono)
                    .child(Input::new(&self.password).mask_toggle().aria_label("Password")),
            )
            .child(
                Button::new("generate")
                    .outline()
                    .icon(Icon::new(IconName::Dices))
                    .tooltip("Generate a password…")
                    .on_click(cx.listener(|this, _, window, cx| this.open_generator(window, cx))),
            );

        let category = div()
            .flex()
            .flex_col()
            .gap(px(8.))
            .child(Input::new(&self.category).cleanable(true).aria_label("Category"))
            .children(self.render_category_choices(cx));

        div()
            .flex()
            .flex_col()
            .gap(px(14.))
            .text_color(theme.foreground)
            .child(field("Title", true, Input::new(&self.title).aria_label("Title"), cx))
            .child(field("Username", false, Input::new(&self.username).aria_label("Username"), cx))
            .child(field("Password", true, password, cx))
            .child(field("Website", false, Input::new(&self.website).aria_label("Website"), cx))
            .child(field("Category", false, category, cx))
            .child(field("Notes", false, Textarea::new(&self.notes).aria_label("Notes"), cx))
            .when_some(self.error.clone(), |d, error| {
                d.child(div().text_sm().text_color(theme.danger).child(error))
            })
    }
}
