//! Lazily mounted HSLA controls. The model remains the full-precision source.

use std::sync::Arc;

use gpui::{
    AnyElement, App, AppContext as _, Context, ElementId, Entity, FontFeatures, Hsla,
    InteractiveElement as _, IntoElement, ParentElement as _, Pixels, SharedString, Styled as _,
    Subscription, Window, div, px, rems,
};
use gpui_base::{Decrement, Increment, StepAction, actions::Confirm, step_value};
use rust_i18n::t;

use super::{ColorEditor, ColorPickerMode, PANEL_SIZE};
use crate::{
    ActiveTheme as _, Disableable as _, Sizable as _, StyledTypography as _, TextSize, h_flex,
    inline_edit::{InlineEdit, InlineEditEvent, InlineEditState},
    v_flex,
};

const MAXIMA: [f32; 4] = [360., 100., 100., 100.];

/// The width of a row's number: "359.99" in the row's text size with digits of
/// equal width, which is 41.4px in the macOS system font.
const NUMBER_WIDTH: Pixels = px(44.);

fn components(color: Hsla) -> [f32; 4] {
    [color.h, color.s, color.l, color.a]
}

fn labels() -> [SharedString; 4] {
    [
        t!("ColorPicker.Hue").into(),
        t!("ColorPicker.Saturation").into(),
        t!("ColorPicker.Lightness").into(),
        t!("ColorPicker.Alpha").into(),
    ]
}

fn display_value(value: f32, index: usize) -> SharedString {
    // Display precision never becomes model precision unless this channel is edited.
    format!("{:.2}", value * MAXIMA[index])
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
        .into()
}

fn parse_channel(text: &str, index: usize) -> Option<f32> {
    text.trim()
        .parse::<f32>()
        .ok()
        .filter(|value| value.is_finite())
        .map(|value| value.clamp(0., MAXIMA[index]) / MAXIMA[index])
}

/// Whether a draft is a number the channel can hold. Anything else is not
/// clamped into range: the edit goes back to the model's value.
fn in_range(text: &str, index: usize) -> bool {
    text.trim()
        .parse::<f32>()
        .is_ok_and(|value| value.is_finite() && (0. ..=MAXIMA[index]).contains(&value))
}

/// Digits of equal width, so a number does not shift as its rail is dragged.
fn tabular_figures() -> FontFeatures {
    FontFeatures(Arc::new(vec![("tnum".into(), 1)]))
}

struct Channels {
    editor: ColorEditor,
    /// Each holds the text last committed to its channel, which may carry more
    /// digits than the row shows.
    edits: [Entity<InlineEditState>; 4],
    values: [f32; 4],
    disabled: bool,
    requires_open: bool,
    _subscriptions: Vec<Subscription>,
}

impl Channels {
    fn new(editor: ColorEditor, window: &mut Window, cx: &mut Context<Self>) -> Self {
        let requires_open = editor.state().read(cx).is_open();
        let values = components(editor.color(cx));
        let edits: [Entity<InlineEditState>; 4] = std::array::from_fn(|index| {
            cx.new(|cx| {
                InlineEditState::new(display_value(values[index], index), window, cx).normalize(
                    move |draft| in_range(draft, index).then(|| draft.trim().to_owned().into()),
                )
            })
        });
        let mut subscriptions = vec![cx.observe(editor.state(), |_, _, cx| cx.notify())];
        for (index, edit) in edits.iter().enumerate() {
            subscriptions.push(cx.subscribe_in(
                edit,
                window,
                move |this, edit, event: &InlineEditEvent, window, cx| match event {
                    InlineEditEvent::Begin => {
                        if let Some(input) = edit.read(cx).input().cloned() {
                            input.update(cx, |input, _| input.ensure_number_mask());
                        }
                    }
                    InlineEditEvent::Commit(text) => this.committed(index, text, window, cx),
                    InlineEditEvent::Cancel | InlineEditEvent::End => {}
                },
            ));
        }
        Self {
            editor,
            edits,
            values,
            disabled: false,
            requires_open,
            _subscriptions: subscriptions,
        }
    }

    /// Whether this panel may still write to the model: a retained panel outlives
    /// a switch to another view and the closing of its popup by a frame.
    fn live(&self, cx: &App) -> bool {
        let model = self.editor.state().read(cx);
        !self.disabled
            && model.active_tab() == ColorPickerMode::Hsla as usize
            && (!self.requires_open || model.is_open())
    }

    fn committed(&mut self, index: usize, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        match parse_channel(text, index).filter(|_| self.live(cx)) {
            Some(value) => {
                self.values[index] = value;
                let mut color = self.editor.color(cx);
                match index {
                    0 => color.h = value,
                    1 => color.s = value,
                    2 => color.l = value,
                    _ => color.a = value,
                }
                self.editor.commit(color, window, cx);
            }
            None => self.restore(index, window, cx),
        }
        cx.notify();
    }

    fn restore(&mut self, index: usize, window: &mut Window, cx: &mut Context<Self>) {
        let value = components(self.editor.color(cx))[index];
        self.write(index, value, window, cx);
    }

    fn write(&mut self, index: usize, value: f32, window: &mut Window, cx: &mut Context<Self>) {
        self.values[index] = value;
        let text = display_value(value, index);
        self.edits[index].update(cx, |edit, cx| edit.set_value(text, window, cx));
    }

    fn sync(&mut self, disabled: bool, window: &mut Window, cx: &mut Context<Self>) {
        self.disabled = disabled;
        for (index, value) in components(self.editor.color(cx)).into_iter().enumerate() {
            if self.values[index] != value {
                self.write(index, value, window, cx);
            }
        }
    }

    /// Steps the draft of a number being edited. Returns whether one was.
    fn step(
        &mut self,
        index: usize,
        action: StepAction,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let edit = self.edits[index].read(cx);
        let Some(input) = edit.input().filter(|_| edit.is_editing()).cloned() else {
            return false;
        };
        if self.live(cx) {
            let text = input.read(cx).value();
            if let Some(value) = step_value(&text, action, 1., Some(0.), Some(MAXIMA[index] as f64))
            {
                input.update(cx, |input, cx| input.replace_all(value, window, cx));
            }
        }
        true
    }
}

pub(super) fn panel(
    id: ElementId,
    editor: ColorEditor,
    disabled: bool,
    window: &mut Window,
    cx: &mut App,
) -> AnyElement {
    let memory = window.use_keyed_state(
        (
            id.clone(),
            format!("hsla-fields-{}", editor.state().entity_id().as_u64()),
        ),
        cx,
        {
            let editor = editor.clone();
            move |window, cx| Channels::new(editor, window, cx)
        },
    );
    memory.update(cx, |memory, cx| memory.sync(disabled, window, cx));
    let (edits, values) = {
        let memory = memory.read(cx);
        (memory.edits.clone(), memory.values)
    };
    let tracks = super::spectrum::hsla_tracks(id.clone(), editor, disabled, window, cx);
    let labels = labels();

    v_flex()
        .id((id.clone(), "hsla-panel"))
        .debug_selector(|| "color-picker-hsla".into())
        .w_full()
        .min_w_0()
        .gap_2()
        .children(tracks.into_iter().enumerate().map(|(index, track)| {
            let label = labels[index].clone();
            let increment = memory.clone();
            let decrement = memory.clone();
            let number = div()
                .debug_selector(move || format!("color-picker-channel-value-{index}"))
                .w(NUMBER_WIDTH)
                .flex_none()
                // Up and Down step the number being typed, as in a number field.
                .key_context("NumberInput")
                .on_action(move |_: &Increment, window, cx| {
                    let stepped = increment.update(cx, |channels, cx| {
                        channels.step(index, StepAction::Increment, window, cx)
                    });
                    if !stepped {
                        cx.propagate();
                    }
                })
                .on_action(move |_: &Decrement, window, cx| {
                    let stepped = decrement.update(cx, |channels, cx| {
                        channels.step(index, StepAction::Decrement, window, cx)
                    });
                    if !stepped {
                        cx.propagate();
                    }
                })
                // Every popover and dialog around the picker binds Enter and Space to
                // its confirm, and an action comes before the key. On a number that is
                // focused and not yet open, the key opens it, as it does elsewhere.
                .on_action({
                    let edit = edits[index].clone();
                    move |_: &Confirm, window, cx| {
                        if disabled {
                            cx.propagate();
                        } else {
                            edit.update(cx, |edit, cx| edit.begin(window, cx));
                        }
                    }
                })
                .child(
                    InlineEdit::new((id.clone(), format!("field-{index}")), &edits[index])
                        .accessibility_label(label.clone())
                        // The draft may be emptied, and no hint fits the column.
                        .placeholder("")
                        // The row shows two decimals of the model, the edit opens on
                        // the text that was committed.
                        .display(display_value(values[index], index))
                        .borderless(true)
                        .with_size(PANEL_SIZE)
                        // The size of the row's label.
                        .text_ui_size(TextSize::Small)
                        .disabled(disabled)
                        .text_right()
                        .font_features(tabular_figures()),
                );
            h_flex()
                .debug_selector(move || format!("color-picker-channel-row-{index}"))
                .w_full()
                .min_w_0()
                .gap_2()
                .child(
                    div()
                        .debug_selector(move || format!("color-picker-channel-label-{index}"))
                        .w(rems(4.5))
                        .flex_none()
                        .whitespace_nowrap()
                        .text_ui_sm(cx)
                        .text_color(cx.theme().muted_foreground)
                        .child(label),
                )
                .child(div().flex_1().min_w_0().child(track))
                .child(number)
        }))
        .into_any_element()
}

#[cfg(test)]
mod tests;
