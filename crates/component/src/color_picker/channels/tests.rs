use super::{Channels, ColorEditor, ColorPickerMode, panel};
use crate::color_picker::{ColorPickerEvent, ColorPickerState};
use crate::{Colorize as _, inline_edit::InlineEditState};
use gpui::{
    AppContext as _, Context, ElementId, Entity, Hsla, InteractiveElement as _, IntoElement,
    KeyBinding, ParentElement as _, Render, SharedString, Styled as _, Subscription,
    TestAppContext, VisualTestContext, Window, div, px,
};
use gpui_base::actions::Confirm;

const CONTEXT: &str = "ChannelsHost";

struct Probe {
    model: Entity<ColorPickerState>,
    disabled: bool,
    changes: usize,
    /// How many confirms reached the panel's parent, which a number's Enter must not.
    enters: usize,
    /// Stores each committed color as hex and hands it back, as a theme editor does.
    echo: bool,
    edits: Option<[Entity<InlineEditState>; 4]>,
    _subscription: Subscription,
}

impl Render for Probe {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.model
            .update(cx, |model, cx| model.sync_pending_value(window, cx));
        let id: ElementId = "picker".into();
        let editor = ColorEditor::new(&id, &self.model, None, window, cx);
        let content = panel(id.clone(), editor, self.disabled, window, cx);
        let model_id = self.model.entity_id().as_u64();
        self.edits = Some(
            window
                .use_keyed_state(
                    (id, format!("hsla-fields-{model_id}")),
                    cx,
                    |_, _: &mut Context<Channels>| panic!("HSLA panel was not mounted"),
                )
                .read(cx)
                .edits
                .clone(),
        );
        div()
            .w(px(272.))
            .key_context(CONTEXT)
            .on_action(cx.listener(|this, _: &Confirm, _, _| this.enters += 1))
            .child(content)
    }
}

fn initial() -> Hsla {
    gpui::hsla(0.27182818, 0.618034, 0.4123456, 0.7312345)
}

fn setup(cx: &mut TestAppContext) -> (Entity<Probe>, &mut VisualTestContext) {
    cx.update(|cx| {
        crate::init(cx);
        cx.bind_keys([KeyBinding::new(
            "enter",
            Confirm { secondary: false },
            Some(CONTEXT),
        )]);
    });
    let (view, visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        let model = cx.new(|cx| {
            let mut model = ColorPickerState::new(window, cx).default_value(initial());
            model.set_active_tab(ColorPickerMode::Hsla as usize, cx);
            model
        });
        let subscription = cx.subscribe_in(
            &model,
            window,
            |this: &mut Probe, model, event: &ColorPickerEvent, window, cx| {
                this.changes += 1;
                let ColorPickerEvent::Change(Some(color)) = event else {
                    return;
                };
                if this.echo {
                    let stored = Hsla::parse_hex(&color.to_hex()).unwrap();
                    model.update(cx, |model, cx| model.set_value(stored, window, cx));
                }
                cx.notify();
            },
        );
        Probe {
            model,
            disabled: false,
            changes: 0,
            enters: 0,
            echo: false,
            edits: None,
            _subscription: subscription,
        }
    });
    draw(visual);
    (view, visual)
}

fn draw(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.draw(cx).clear(cx));
}

fn edit(
    view: &Entity<Probe>,
    visual: &mut VisualTestContext,
    index: usize,
) -> Entity<InlineEditState> {
    visual.update(|_, cx| view.read(cx).edits.as_ref().unwrap()[index].clone())
}

fn is_editing(view: &Entity<Probe>, visual: &mut VisualTestContext, index: usize) -> bool {
    let edit = edit(view, visual, index);
    visual.update(|_, cx| edit.read(cx).is_editing())
}

/// The text last committed to a channel, which the next edit opens on.
fn committed(view: &Entity<Probe>, visual: &mut VisualTestContext, index: usize) -> SharedString {
    let edit = edit(view, visual, index);
    visual.update(|_, cx| edit.read(cx).value().clone())
}

/// What the editor of a channel holds while it is being typed in.
fn draft(view: &Entity<Probe>, visual: &mut VisualTestContext, index: usize) -> SharedString {
    let edit = edit(view, visual, index);
    visual.update(|_, cx| {
        let edit = edit.read(cx);
        assert!(edit.is_editing(), "channel {index} is not being edited");
        edit.input().unwrap().read(cx).value()
    })
}

fn model(view: &Entity<Probe>, visual: &mut VisualTestContext) -> Hsla {
    visual.update(|_, cx| view.read(cx).model.read(cx).value().unwrap())
}

fn changes(view: &Entity<Probe>, visual: &mut VisualTestContext) -> usize {
    visual.update(|_, cx| view.read(cx).changes)
}

/// Clicks a channel's number, which starts its edit with the whole text selected.
fn click_channel(visual: &mut VisualTestContext, index: usize) {
    let number = visual
        .debug_bounds(Box::leak(
            format!("color-picker-channel-value-{index}").into_boxed_str(),
        ))
        .unwrap();
    visual.simulate_click(number.center(), Default::default());
    draw(visual);
}

/// Clicks a channel's label, where nothing takes the press.
fn click_away(visual: &mut VisualTestContext) {
    let label = visual.debug_bounds("color-picker-channel-label-3").unwrap();
    visual.simulate_click(label.center(), Default::default());
    draw(visual);
}

fn type_channel(view: &Entity<Probe>, visual: &mut VisualTestContext, index: usize, text: &str) {
    click_channel(visual, index);
    assert!(
        is_editing(view, visual, index),
        "a click on the number starts its edit"
    );
    visual.simulate_input(text);
    draw(visual);
}

/// A channel's number commits its value on Enter and keeps the confirm, so a dialog
/// around the panel does not also take it for its own.
#[gpui::test]
fn enter_in_a_channel_field_stays_in_the_panel(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 1, "50");
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (initial(), 0),
        "a draft is not a color yet"
    );
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(model(&view, visual).s, 0.5);
    assert_eq!(changes(&view, visual), 1);
    assert!(!is_editing(&view, visual, 1), "Enter ends the edit");
    visual.update(|_, cx| {
        assert_eq!(
            view.read(cx).enters,
            0,
            "the panel keeps the Enter it acts on"
        );
    });
}

/// A popover binds Enter and Space to its own confirm, and an action comes before
/// the key itself. On a number that is only focused, the key must still open it.
#[gpui::test]
fn enter_or_space_on_a_focused_number_opens_it_under_a_confirm_binding(cx: &mut TestAppContext) {
    cx.update(|cx| {
        cx.bind_keys([KeyBinding::new(
            "space",
            Confirm { secondary: false },
            Some(CONTEXT),
        )]);
    });
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 1, "50");
    for key in ["enter", "space"] {
        // Enter ends the edit and leaves focus on the number.
        visual.simulate_keystrokes("enter");
        draw(visual);
        assert!(!is_editing(&view, visual, 1));
        visual.simulate_keystrokes(key);
        draw(visual);
        assert!(is_editing(&view, visual, 1), "{key} opens the number");
        assert_eq!(draft(&view, visual, 1).as_ref(), "50");
    }
    visual.update(|_, cx| assert_eq!(view.read(cx).enters, 0));
    assert_eq!(changes(&view, visual), 1);
}

/// The row is text until it is clicked: 24px high, the number in a 44px column
/// at the row's right edge.
#[gpui::test]
fn a_channel_row_is_one_small_line_with_a_narrow_number(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    let row = |visual: &mut VisualTestContext, index: usize| {
        let name = |part: &str| -> &'static str {
            Box::leak(format!("color-picker-channel-{part}-{index}").into_boxed_str())
        };
        (
            visual.debug_bounds(name("row")).unwrap(),
            visual.debug_bounds(name("value")).unwrap(),
        )
    };
    for index in 0..4 {
        let (line, number) = row(visual, index);
        assert_eq!(line.size.height, px(24.), "row {index} at rest");
        assert_eq!(number.size.width, px(44.));
        assert_eq!(number.right(), line.right());
    }
    type_channel(&view, visual, 2, "12.5");
    for index in 0..4 {
        let (line, number) = row(visual, index);
        assert_eq!(line.size.height, px(24.), "row {index} during an edit");
        assert_eq!(number.size.width, px(44.));
    }
}

/// Losing focus keeps a valid draft, as Enter does.
#[gpui::test]
fn a_press_outside_a_channel_number_commits_its_draft(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 2, "12.5");
    click_away(visual);
    assert!(!is_editing(&view, visual, 2));
    let color = model(&view, visual);
    assert_eq!(color.l, 0.125);
    assert_eq!(
        (color.h, color.s, color.a),
        (initial().h, initial().s, initial().a)
    );
    assert_eq!(changes(&view, visual), 1);
}

/// Escape drops the draft and leaves the color alone.
#[gpui::test]
fn escape_in_a_channel_number_drops_its_draft(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    let shown = committed(&view, visual, 2);
    type_channel(&view, visual, 2, "12.5");
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert!(!is_editing(&view, visual, 2));
    assert_eq!(committed(&view, visual, 2), shown);
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (initial(), 0)
    );
}

/// A draft that is no number, or lies outside the channel's range, is not clamped
/// into a color: the number goes back to the model's value.
#[gpui::test]
fn an_invalid_or_out_of_range_draft_reverts_to_the_model(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    let shown: [SharedString; 4] = std::array::from_fn(|index| committed(&view, visual, index));
    assert_eq!(shown[0].as_ref(), "97.86");
    for (index, text, by_enter) in [
        (0, "400", true),
        (0, "360.5", false),
        (1, "100.01", true),
        (3, "-1", false),
        (2, "", true),
        (2, ".", false),
        (0, "-", true),
    ] {
        type_channel(&view, visual, index, text);
        if text.is_empty() {
            visual.simulate_keystrokes("backspace");
            draw(visual);
        }
        assert_eq!(draft(&view, visual, index).as_ref(), text);
        if by_enter {
            visual.simulate_keystrokes("enter");
            draw(visual);
        } else {
            click_away(visual);
        }
        assert!(!is_editing(&view, visual, index), "{text:?} ends the edit");
        assert_eq!(committed(&view, visual, index), shown[index], "{text:?}");
        assert_eq!(
            (model(&view, visual), changes(&view, visual)),
            (initial(), 0),
            "{text:?} must not reach the model"
        );
    }
    // The range is closed: its two ends are values.
    type_channel(&view, visual, 0, "360");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(model(&view, visual).h, 1.);
    type_channel(&view, visual, 3, "0");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(model(&view, visual).a, 0.);
    assert_eq!(changes(&view, visual), 2);
}

#[gpui::test]
fn hsla_keyboard_steps_preserve_undo_and_typed_precision(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 0, "123.456789");
    visual.simulate_keystrokes("up");
    draw(visual);
    assert_eq!(draft(&view, visual, 0).as_ref(), "124.456789");
    visual.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    draw(visual);
    assert_eq!(draft(&view, visual, 0).as_ref(), "123.456789");
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (initial(), 0),
        "steps move the draft, not the color"
    );
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(
        model(&view, visual).h,
        "123.456789".parse::<f32>().unwrap() / 360.
    );
    assert_eq!(changes(&view, visual), 1);
}

/// A step stays inside the channel's range, as it did in the number field.
#[gpui::test]
fn hsla_keyboard_steps_stop_at_the_ends_of_the_range(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 1, "99.5");
    visual.simulate_keystrokes("up up");
    draw(visual);
    assert_eq!(draft(&view, visual, 1).as_ref(), "100.0");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(model(&view, visual).s, 1.);
    type_channel(&view, visual, 1, "0.5");
    visual.simulate_keystrokes("down down");
    draw(visual);
    assert_eq!(draft(&view, visual, 1).as_ref(), "0.0");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(model(&view, visual).s, 0.);
}

#[gpui::test]
fn hsla_numeric_edits_and_arrow_keys_commit_only_the_edited_channel(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 0, "123.456789");
    assert_eq!(changes(&view, visual), 0);
    visual.simulate_keystrokes("enter");
    draw(visual);
    let color = model(&view, visual);
    assert_eq!(color.h, "123.456789".parse::<f32>().unwrap() / 360.);
    assert_eq!(
        (color.s, color.l, color.a),
        (initial().s, initial().l, initial().a)
    );
    assert_eq!(changes(&view, visual), 1);
    // Opening another channel on its two shown decimals and leaving it as it is
    // must not write those decimals to the model.
    click_channel(visual, 1);
    assert_eq!(draft(&view, visual, 1).as_ref(), "61.8");
    visual.simulate_keystrokes("enter");
    draw(visual);
    click_channel(visual, 2);
    click_away(visual);
    assert_eq!(model(&view, visual), color);
    assert_eq!(changes(&view, visual), 1);
    // The typed digits stay for the next edit, beyond the two the row shows.
    click_channel(visual, 0);
    assert_eq!(draft(&view, visual, 0).as_ref(), "123.456789");
    visual.simulate_keystrokes("up enter");
    draw(visual);
    let color = model(&view, visual);
    assert_eq!(color.h, "124.456789".parse::<f32>().unwrap() / 360.);
    assert_eq!(
        (color.s, color.l, color.a),
        (initial().s, initial().l, initial().a)
    );
    assert_eq!(changes(&view, visual), 2);
    click_channel(visual, 0);
    visual.simulate_keystrokes("down enter");
    draw(visual);
    assert_eq!(
        model(&view, visual).h,
        "123.456789".parse::<f32>().unwrap() / 360.
    );
    assert_eq!(changes(&view, visual), 3);
    // Enter and repeated rendering must not feed number and model sync back into
    // another commit, even though the text has more than display precision.
    click_channel(visual, 0);
    visual.simulate_keystrokes("enter");
    draw(visual);
    draw(visual);
    assert_eq!(changes(&view, visual), 3);
    assert_eq!(committed(&view, visual, 0).as_ref(), "123.456789");
}

#[gpui::test]
fn hsla_programmatic_sync_preserves_precision_and_incomplete_edits_do_not_commit(
    cx: &mut TestAppContext,
) {
    let (view, visual) = setup(cx);
    let replacement = gpui::hsla(0.8765432, 0.2345678, 0.3456789, 0.456789);
    visual.update(|window, cx| {
        view.read(cx)
            .model
            .clone()
            .update(cx, |model, cx| model.set_value(replacement, window, cx));
    });
    draw(visual);
    assert_eq!(committed(&view, visual, 1).as_ref(), "23.46");
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (replacement, 0)
    );
    click_channel(visual, 1);
    assert_eq!(draft(&view, visual, 1).as_ref(), "23.46");
    visual.simulate_keystrokes("backspace");
    draw(visual);
    assert!(draft(&view, visual, 1).is_empty());
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (replacement, 0)
    );
    visual.simulate_input("52.25");
    draw(visual);
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (replacement, 0),
        "typing alone commits nothing"
    );
    visual.simulate_keystrokes("enter");
    draw(visual);
    let color = model(&view, visual);
    assert_eq!(color.s, 0.5225);
    assert_eq!(
        (color.h, color.l, color.a),
        (replacement.h, replacement.l, replacement.a)
    );
    assert_eq!(changes(&view, visual), 1);
    // Replacing a value with itself is one edit that must not emit at all.
    type_channel(&view, visual, 1, "52.25");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(changes(&view, visual), 1);
}

#[gpui::test]
fn hsla_disabled_fields_and_sliders_block_all_mutation(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 3, "60");
    visual.simulate_keystrokes("enter");
    draw(visual);
    let committed = model(&view, visual);
    assert_eq!(committed.a, 0.6);
    // Disabling ends an edit in progress and drops its draft.
    type_channel(&view, visual, 3, "20");
    view.update(visual, |view, cx| {
        view.disabled = true;
        view.changes = 0;
        cx.notify();
    });
    draw(visual);
    assert!(!is_editing(&view, visual, 3));
    visual.simulate_keystrokes("cmd-a backspace up enter");
    visual.simulate_input("20");
    click_channel(visual, 3);
    assert!(
        !is_editing(&view, visual, 3),
        "a disabled number does not open"
    );
    visual.simulate_input("20");
    visual.simulate_keystrokes("enter");
    for selector in [
        "color-picker-hue",
        "color-picker-saturation",
        "color-picker-lightness",
        "color-picker-alpha",
    ] {
        let rail = visual.debug_bounds(selector).unwrap();
        visual.simulate_click(rail.center(), Default::default());
    }
    draw(visual);
    assert_eq!(
        (model(&view, visual), changes(&view, visual)),
        (committed, 0)
    );
}

#[gpui::test]
fn hsla_stale_field_notifications_cannot_commit_after_switching_views_or_closing(
    cx: &mut TestAppContext,
) {
    let (view, visual) = setup(cx);
    type_channel(&view, visual, 0, "30");
    let hue = edit(&view, visual, 0);
    visual.update(|window, cx| {
        let model = view.read(cx).model.clone();
        model.update(cx, |model, cx| {
            model.set_active_tab(ColorPickerMode::Palette as usize, cx)
        });
        // A delayed commit must check the live mode, even before the next paint
        // drops the previous panel's retained subscriptions.
        assert!(hue.update(cx, |edit, cx| edit.commit(window, cx)));
    });
    visual.update(|_, cx| {
        assert_eq!(view.read(cx).model.read(cx).value(), Some(initial()));
        assert_eq!(view.read(cx).changes, 0);
        assert_eq!(
            hue.read(cx).value().as_ref(),
            "97.86",
            "the refused text does not stay as the channel's value"
        );
    });
    // Mount a fresh channel model as a popup, then close it while a retained editor
    // still exists. The old editor must not revive a closed popup.
    visual.update(|window, cx| {
        let model = cx.new(|cx| {
            let mut model = ColorPickerState::new(window, cx).default_value(initial());
            model.set_active_tab(ColorPickerMode::Hsla as usize, cx);
            model.set_open(true, cx);
            model
        });
        view.update(cx, |view, cx| {
            view.model = model;
            view.changes = 0;
            cx.notify();
        });
    });
    draw(visual);
    type_channel(&view, visual, 0, "70");
    let hue = edit(&view, visual, 0);
    visual.update(|window, cx| {
        let model = view.read(cx).model.clone();
        model.update(cx, |model, cx| model.set_open(false, cx));
        assert!(hue.update(cx, |edit, cx| edit.commit(window, cx)));
    });
    visual.update(|_, cx| {
        assert_eq!(view.read(cx).model.read(cx).value(), Some(initial()));
        assert!(!view.read(cx).model.read(cx).is_open());
        assert_eq!(view.read(cx).changes, 0);
    });
}

/// A hex round trip moves each channel a little. That must not replace the digits
/// that were typed, or the next edit opens on a value the user never entered.
#[gpui::test]
fn a_hex_owner_echo_does_not_rewrite_the_number_that_was_typed(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx);
    view.update(visual, |view, _| view.echo = true);
    type_channel(&view, visual, 0, "123");
    visual.simulate_keystrokes("enter");
    draw(visual);
    draw(visual);
    let stored = model(&view, visual);
    assert_ne!(stored.h, 123. / 360., "the owner stored a rounded color");
    assert_eq!(committed(&view, visual, 0).as_ref(), "123");
    click_channel(visual, 0);
    assert_eq!(draft(&view, visual, 0).as_ref(), "123");
}
