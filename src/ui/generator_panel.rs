//! The password generator panel: length slider, character types, strength,
//! regenerate and copy. Shown in a dialog.

use gpui_kit::assets::IconName;
use gpui_kit::component::button::{Button, ButtonVariants};
use gpui_kit::component::checkbox::Checkbox;
use gpui_kit::component::slider::{Slider, SliderEvent, SliderState};
use gpui_kit::component::{ActiveTheme, Disableable, Icon};
use gpui_kit::*;
use zeroize::Zeroizing;

use clawlock::vault::clipboard;
use clawlock::vault::generator::{
    GeneratorOptions, MAX_LENGTH, MIN_LENGTH, Strength, entropy_bits, generate_password,
};

pub enum GeneratorEvent {
    /// The options changed; remember them for next time (and for the entry form).
    OptionsChanged(GeneratorOptions),
    /// The password was copied to the clipboard.
    Copied,
}

#[derive(Clone, Copy)]
enum Set {
    Upper,
    Lower,
    Numbers,
    Symbols,
}

impl Set {
    const ALL: [Set; 4] = [Set::Upper, Set::Lower, Set::Numbers, Set::Symbols];

    fn label(self) -> &'static str {
        match self {
            Set::Upper => "Uppercase (A–Z)",
            Set::Lower => "Lowercase (a–z)",
            Set::Numbers => "Numbers (0–9)",
            Set::Symbols => "Symbols (!@#…)",
        }
    }

    fn get(self, o: &GeneratorOptions) -> bool {
        match self {
            Set::Upper => o.uppercase,
            Set::Lower => o.lowercase,
            Set::Numbers => o.numbers,
            Set::Symbols => o.symbols,
        }
    }

    fn set(self, o: &mut GeneratorOptions, on: bool) {
        match self {
            Set::Upper => o.uppercase = on,
            Set::Lower => o.lowercase = on,
            Set::Numbers => o.numbers = on,
            Set::Symbols => o.symbols = on,
        }
    }
}

pub struct GeneratorPanel {
    options: GeneratorOptions,
    /// Wiped from memory when replaced or when the panel closes.
    password: Zeroizing<String>,
    length: Entity<SliderState>,
    error: Option<SharedString>,
    _subscriptions: Vec<Subscription>,
}

impl EventEmitter<GeneratorEvent> for GeneratorPanel {}

impl GeneratorPanel {
    pub fn new(options: GeneratorOptions, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let length = cx.new(|_| {
            SliderState::new()
                .min(MIN_LENGTH as f32)
                .max(MAX_LENGTH as f32)
                .step(1.)
                .default_value(options.length as f32)
        });
        let sub = cx.subscribe_in(&length, window, |this, _, event, _, cx| {
            let (SliderEvent::Change(value) | SliderEvent::Release(value)) = event;
            let length = (value.start().round() as u32).clamp(MIN_LENGTH, MAX_LENGTH);
            if length != this.options.length {
                this.options.length = length;
                this.options_changed(cx);
            }
        });
        let mut this = Self {
            options,
            password: Zeroizing::new(String::new()),
            length,
            error: None,
            _subscriptions: vec![sub],
        };
        this.regenerate(cx);
        this
    }

    fn regenerate(&mut self, cx: &mut Context<Self>) {
        match generate_password(self.options) {
            Ok(pw) => {
                self.password = Zeroizing::new(pw);
                self.error = None;
            }
            Err(e) => self.error = Some(e.into()),
        }
        cx.notify();
    }

    fn options_changed(&mut self, cx: &mut Context<Self>) {
        cx.emit(GeneratorEvent::OptionsChanged(self.options));
        self.regenerate(cx);
    }

    fn toggle(&mut self, set: Set, on: bool, cx: &mut Context<Self>) {
        set.set(&mut self.options, on);
        self.options_changed(cx);
    }

    /// Hand over the current password (for the entry form's "Use password").
    pub fn take_password(&mut self) -> Zeroizing<String> {
        std::mem::replace(&mut self.password, Zeroizing::new(String::new()))
    }

    /// Copy to the clipboard (cleared after 30s). Returns true on success.
    pub fn copy(&mut self, cx: &mut Context<Self>) -> bool {
        if self.password.is_empty() {
            return false;
        }
        match clipboard::copy_with_auto_clear(self.password.to_string(), clipboard::CLEAR_AFTER) {
            Ok(()) => {
                cx.emit(GeneratorEvent::Copied);
                true
            }
            Err(e) => {
                self.error = Some(e.into());
                cx.notify();
                false
            }
        }
    }
}

impl Render for GeneratorPanel {
    fn render(&mut self, _window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let theme = cx.theme().colors.clone();
        let mono = cx.theme().mono_font_family.clone();

        let bits = entropy_bits(self.options);
        let strength = Strength::from_bits(bits);
        let (filled, color) = match strength {
            Strength::Weak => (1, theme.danger),
            Strength::Fair => (2, theme.warning),
            Strength::Strong => (3, theme.success),
            Strength::VeryStrong => (4, theme.success),
        };

        let password = div()
            .min_h(px(76.))
            .p(px(14.))
            .rounded(px(4.))
            .border_1()
            .border_color(theme.border)
            .bg(theme.popover)
            .flex()
            .items_center()
            .font_family(mono)
            .text_size(px(17.))
            .line_height(px(26.))
            .text_color(theme.foreground)
            .child(div().w_full().child(SharedString::from(self.password.to_string())));

        let strength_row = div()
            .flex()
            .items_center()
            .gap(px(12.))
            .child(div().flex().gap(px(4.)).children((0..4).map(|i| {
                div()
                    .w(px(28.))
                    .h(px(4.))
                    .rounded(px(2.))
                    .bg(if i < filled { color } else { theme.border })
            })))
            .child(
                div()
                    .flex_1()
                    .text_sm()
                    .text_color(theme.muted_foreground)
                    .child(format!("{} · about {} bits", strength.label(), bits.round() as u32)),
            )
            .child(
                Button::new("regenerate")
                    .ghost()
                    .icon(Icon::new(IconName::RefreshCw))
                    .label("New password")
                    .on_click(cx.listener(|this, _, _, cx| this.regenerate(cx))),
            );

        let length = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_sm()
                    .child(div().font_weight(FontWeight::SEMIBOLD).child("Length"))
                    .child(
                        div()
                            .font_weight(FontWeight::SEMIBOLD)
                            .text_color(theme.primary)
                            .child(self.options.length.to_string()),
                    ),
            )
            .child(Slider::new(&self.length).accessibility_label("Password length"))
            .child(
                div()
                    .flex()
                    .justify_between()
                    .text_size(px(12.))
                    .text_color(theme.muted_foreground)
                    .child(MIN_LENGTH.to_string())
                    .child(MAX_LENGTH.to_string()),
            );

        let enabled = Set::ALL.iter().filter(|s| s.get(&self.options)).count();
        let sets = div()
            .flex()
            .flex_col()
            .gap(px(10.))
            .child(div().text_sm().font_weight(FontWeight::SEMIBOLD).child("Characters"))
            .child(div().grid().grid_cols(2).gap(px(10.)).children(Set::ALL.iter().enumerate().map(
                |(ix, &set)| {
                    let on = set.get(&self.options);
                    Checkbox::new(("set", ix))
                        .label(set.label())
                        .checked(on)
                        // Keep at least one type on.
                        .disabled(on && enabled == 1)
                        .on_click(cx.listener(move |this, checked: &bool, _, cx| this.toggle(set, *checked, cx)))
                },
            )));

        div()
            .flex()
            .flex_col()
            .gap(px(18.))
            .text_color(theme.foreground)
            .child(div().flex().flex_col().gap(px(10.)).child(password).child(strength_row))
            .child(length)
            .child(sets)
            .children(
                self.error
                    .clone()
                    .map(|e| div().text_sm().text_color(theme.danger).child(e)),
            )
    }
}
