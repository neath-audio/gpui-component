use std::time::Duration;

use gpui::{
    AppContext as _, Background, Context, MouseButton, Render, TestAppContext, VisualTestContext,
    div, hsla, point, px, size,
};

use super::*;
use crate::{
    Root, Theme,
    material::{clear_painted_materials, take_painted_materials},
};

struct Probe {
    state: Entity<ColorPickerState>,
    inline: bool,
    disabled: bool,
    mode: ColorPickerMode,
    swatches: Option<Vec<ColorSwatch>>,
    changes: Vec<Option<Hsla>>,
    /// Stores each committed color as hex and hands it back, as a theme editor does.
    echo: bool,
    _events: Subscription,
}

impl Render for Probe {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(320.)).child(
            ColorPicker::new(&self.state)
                .inline(self.inline)
                .disabled(self.disabled)
                .default_mode(self.mode)
                .when_some(self.swatches.clone(), |this, swatches| {
                    this.swatches(swatches)
                }),
        )
    }
}

impl Probe {
    fn new(
        initial: Hsla,
        configure: impl FnOnce(&mut Probe),
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let state = cx.new(|cx| ColorPickerState::new(window, cx).default_value(initial));
        let events = cx.subscribe_in(
            &state,
            window,
            |this: &mut Probe, state, event: &ColorPickerEvent, window, cx| {
                let ColorPickerEvent::Change(color) = event;
                this.changes.push(*color);
                if let (true, Some(color)) = (this.echo, color) {
                    let stored = Hsla::parse_hex(&color.to_hex()).unwrap();
                    state.update(cx, |state, cx| state.set_value(stored, window, cx));
                }
                cx.notify();
            },
        );
        let mut probe = Probe {
            state,
            inline: true,
            disabled: false,
            mode: ColorPickerMode::Spectrum,
            swatches: None,
            changes: Vec::new(),
            echo: false,
            _events: events,
        };
        configure(&mut probe);
        probe
    }
}

fn setup(
    cx: &mut TestAppContext,
    initial: impl Into<Hsla>,
    configure: impl FnOnce(&mut Probe),
) -> (Entity<Probe>, &mut VisualTestContext) {
    cx.update(crate::init);
    let initial = initial.into();
    let (view, visual) = cx.add_window_view(move |window, cx| {
        window.activate_window();
        Probe::new(initial, configure, window, cx)
    });
    visual.simulate_resize(size(px(700.), px(600.)));
    draw(visual);
    (view, visual)
}

fn draw(visual: &mut VisualTestContext) {
    visual.update(|window, cx| window.draw(cx).clear(cx));
}

fn model(view: &Entity<Probe>, visual: &mut VisualTestContext) -> (Option<Hsla>, Option<Hsla>) {
    visual.update(|_, cx| {
        let state = view.read(cx).state.read(cx);
        (state.value(), state.displayed_color())
    })
}

fn focus_hex(view: &Entity<Probe>, visual: &mut VisualTestContext) {
    visual.update(|window, cx| {
        let input = view.read(cx).state.read(cx).hex_input().clone();
        input.update(cx, |input, cx| {
            input.focus(window, cx);
            input.select_all(window, cx);
        });
    });
}

fn open_popup(visual: &mut VisualTestContext) {
    let trigger = visual.debug_bounds("color-picker-trigger").unwrap();
    visual.simulate_click(trigger.center(), Default::default());
    draw(visual);
}

fn swatch_selector(color: Hsla) -> &'static str {
    Box::leak(format!("color-picker-swatch-{}", color.to_hex()).into_boxed_str())
}

#[gpui::test]
fn an_explicit_accessibility_label_replaces_the_visible_one(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let state = cx.new(|cx| ColorPickerState::new(window, cx));

        let plain = ColorPicker::new(&state).label("Color");
        assert_eq!(plain.accessibility_label, None);
        assert_eq!(plain.label.as_deref(), Some("Color"));

        let named = ColorPicker::new(&state)
            .label("Color")
            .accessibility_label("Text color");
        assert_eq!(
            named.accessibility_label.as_deref(),
            Some("Text color"),
            "an explicit name must win over the visible label"
        );
        assert_eq!(
            named.label.as_deref(),
            Some("Color"),
            "and must not change what is drawn"
        );
    });
}

#[gpui::test]
fn test_color_select_builder(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let cx = cx.add_empty_window();
    cx.update(|window, cx| {
        let state = cx.new(|cx| ColorPickerState::new(window, cx));
        let select = ColorSelect::new(&state)
            .large()
            .placeholder("Pick a color")
            .accessibility_label("Theme color")
            .featured_colors(vec![hsla(0., 1., 0.5, 1.)])
            .swatches([ColorSwatch::new("Red", hsla(0., 1., 0.5, 1.))])
            .default_mode(ColorPickerMode::Palette)
            .disabled(true);

        assert!(select.picker.field);
        assert_eq!(select.picker.size, Size::Large);
        assert_eq!(select.picker.placeholder.as_deref(), Some("Pick a color"));
        assert_eq!(
            select.picker.accessibility_label.as_deref(),
            Some("Theme color")
        );
        assert_eq!(
            select.picker.featured_colors.as_ref().map(Vec::len),
            Some(1)
        );
        assert_eq!(select.picker.swatches.as_ref().map(|s| s.len()), Some(1));
        assert_eq!(select.picker.default_mode, Some(ColorPickerMode::Palette));
        assert!(select.picker.disabled);
    });
}

struct AnchorHarness {
    state: Entity<ColorPickerState>,
    anchor: Anchor,
}

impl Render for AnchorHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            div()
                .absolute()
                .left(px(400.))
                .top(px(200.))
                .child(ColorPicker::new(&self.state).anchor(self.anchor)),
        )
    }
}

/// `anchor` is a public builder, so it must place the popover on the named
/// corner of the trigger instead of always using the default top-left.
#[gpui::test]
fn anchor_places_the_popover_on_the_named_corner(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (view, window) = cx.add_window_view(|window, cx| {
        let state = cx.new(|cx| ColorPickerState::new(window, cx));
        state.update(cx, |state, cx| state.set_open(true, cx));
        AnchorHarness {
            state,
            anchor: Anchor::TopLeft,
        }
    });
    window.update(|window, cx| crate::test_redraw(window, cx));
    window.update(|window, cx| crate::test_redraw(window, cx));
    let top_left = window
        .debug_bounds("color-picker-panel")
        .expect("the open picker draws its panel");

    window.update(|window, cx| {
        view.update(cx, |view, cx| {
            view.anchor = Anchor::BottomRight;
            cx.notify();
        });
        crate::test_redraw(window, cx);
    });
    window.update(|window, cx| crate::test_redraw(window, cx));
    let bottom_right = window
        .debug_bounds("color-picker-panel")
        .expect("the open picker draws its panel");

    assert!(
        bottom_right.left() < top_left.left() - px(50.),
        "BottomRight anchors the popover to the trigger's right edge while \
         TopLeft anchors it to the left edge: {top_left:?} vs {bottom_right:?}"
    );
}

struct SelectHarness {
    state: Entity<ColorPickerState>,
}

impl Render for SelectHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(400.)).child(ColorSelect::new(&self.state))
    }
}

#[gpui::test]
fn a_click_anywhere_on_the_color_select_opens_the_picker(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (view, cx) = cx.add_window_view(|window, cx| SelectHarness {
        state: cx.new(|cx| ColorPickerState::new(window, cx)),
    });
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let open = cx.update(|_, cx| view.read(cx).state.read(cx).is_open());
    assert!(!open, "the picker starts closed");

    // Far from the swatch, where only the field frame can take the click.
    cx.simulate_click(point(px(300.), px(16.)), Default::default());
    cx.update(|window, cx| window.draw(cx).clear(cx));
    let open = cx.update(|_, cx| view.read(cx).state.read(cx).is_open());
    assert!(open, "the whole field is the trigger, like a Select");
}

struct PixelSizedHarness {
    state: Entity<ColorPickerState>,
}

impl Render for PixelSizedHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().child(ColorPicker::new(&self.state).with_size(px(36.)))
    }
}

/// An application lays the trigger out with a pixel size, as a theme editor's
/// color cell does. That sizes the swatch only; the popup keeps its own controls.
#[gpui::test]
fn a_pixel_sized_trigger_opens_the_full_panel(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (view, visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        PixelSizedHarness {
            state: cx
                .new(|cx| ColorPickerState::new(window, cx).default_value(hsla(0.2, 0.5, 0.5, 1.))),
        }
    });
    visual.simulate_resize(size(px(700.), px(600.)));
    draw(visual);
    assert!(visual.debug_bounds("color-picker-panel").is_none());
    let trigger = visual.debug_bounds("color-picker-trigger").unwrap();
    assert_eq!(trigger.size.height, px(36.));
    open_popup(visual);
    assert!(visual.update(|_, cx| view.read(cx).state.read(cx).is_open()));
    assert!(visual.debug_bounds("color-picker-spectrum").is_some());
}

struct SizedHarness {
    state: Entity<ColorPickerState>,
    size: Size,
    inline: bool,
}

impl Render for SizedHarness {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().w(px(320.)).child(
            ColorPicker::new(&self.state)
                .with_size(self.size)
                .inline(self.inline),
        )
    }
}

/// The heights of the mode bar and the hex field, and the panel's width. No
/// button stands beside the field: Enter or leaving it commits a typed color.
fn panel_metrics(visual: &mut VisualTestContext) -> [Pixels; 3] {
    let panel = visual.debug_bounds("color-picker-panel").unwrap();
    let content = visual.debug_bounds("color-picker-spectrum").unwrap();
    let hex = visual.debug_bounds("color-picker-hex").unwrap();
    assert!(visual.debug_bounds("color-picker-apply").is_none());
    // The bar heads the panel, and the panel's 12px gap parts it from the view.
    let bar = content.top() - panel.top() - px(12.);
    [bar, hex.size.height, panel.size.width]
}

/// The panel is one tier of small controls. The trigger's size, a pixel size
/// among them, describes the trigger alone.
#[gpui::test]
fn the_panel_controls_are_24px_high_whatever_the_trigger_size(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let (view, visual) = cx.add_window_view(|window, cx| {
        window.activate_window();
        SizedHarness {
            state: cx
                .new(|cx| ColorPickerState::new(window, cx).default_value(hsla(0.2, 0.5, 0.5, 1.))),
            size: Size::Medium,
            inline: false,
        }
    });
    visual.simulate_resize(size(px(700.), px(600.)));
    draw(visual);
    open_popup(visual);
    // 18.5rem less the popover's 12px padding and 1px border on each side.
    let popup = [px(24.), px(24.), px(270.)];
    for size in [
        Size::XSmall,
        Size::Small,
        Size::Medium,
        Size::Large,
        Size::Size(px(36.)),
    ] {
        view.update(visual, |view, cx| {
            view.size = size;
            cx.notify();
        });
        draw(visual);
        assert!(visual.update(|_, cx| view.read(cx).state.read(cx).is_open()));
        assert_eq!(panel_metrics(visual), popup, "a {size:?} trigger");
    }
    view.update(visual, |view, cx| {
        view.inline = true;
        cx.notify();
    });
    draw(visual);
    assert_eq!(
        panel_metrics(visual),
        [px(24.), px(24.), px(320.)],
        "an inline panel"
    );
}

/// A probe under a [`Root`], which owns the window's tooltip layer.
fn setup_in_root(
    cx: &mut TestAppContext,
    initial: impl Into<Hsla>,
    configure: impl FnOnce(&mut Probe) + 'static,
) -> (Entity<Probe>, VisualTestContext) {
    cx.update(|cx| {
        crate::init(cx);
        // These tests cover what is shown, not intermediate fade frames.
        cx.set_reduce_motion(true);
    });
    let initial = initial.into();
    let probe_slot = std::rc::Rc::new(std::cell::RefCell::new(None));
    let window = cx.update(|cx| {
        cx.open_window(Default::default(), {
            let probe_slot = probe_slot.clone();
            move |window, cx| {
                window.activate_window();
                let view = cx.new(|cx| Probe::new(initial, configure, window, cx));
                *probe_slot.borrow_mut() = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            }
        })
    });
    let window = cx.foreground_executor().block_test(window).unwrap();
    let view = probe_slot.take().unwrap();
    let mut visual = VisualTestContext::from_window(window.into(), cx);
    visual.simulate_resize(size(px(700.), px(600.)));
    draw(&mut visual);
    (view, visual)
}

/// Brings the pointer in from empty space, lets a tooltip's show delay run out,
/// then counts the tooltips in the scene.
fn tooltips_after_hovering(visual: &mut VisualTestContext, position: gpui::Point<Pixels>) -> usize {
    visual.simulate_mouse_move(point(px(690.), px(590.)), None, Default::default());
    draw(visual);
    visual.simulate_mouse_move(position, None, Default::default());
    visual.executor().advance_clock(Duration::from_secs(1));
    visual.run_until_parked();
    clear_painted_materials();
    visual.update(crate::test_redraw);
    take_painted_materials()
        .into_iter()
        .filter(|material| material.id.to_string().starts_with("tooltip-material"))
        .count()
}

/// The trigger shows its color and says nothing more of it on hover. A swatch in
/// the palette still names itself.
#[gpui::test]
fn the_trigger_has_no_tooltip_and_a_palette_swatch_keeps_its_name(cx: &mut TestAppContext) {
    let swatch = hsla(0.1, 0.8, 0.5, 1.);
    let (view, mut visual) = setup_in_root(cx, gpui::rgb(0x336699), move |probe| {
        probe.inline = false;
        probe.mode = ColorPickerMode::Palette;
        probe.swatches = Some(vec![ColorSwatch::new("One", swatch)]);
    });
    let visual = &mut visual;
    // The trigger spans its container, and its swatch is the square at its left.
    let trigger = visual.debug_bounds("color-picker-trigger").unwrap();
    let swatch_of_trigger = point(trigger.left() + px(8.), trigger.center().y);
    assert_eq!(
        tooltips_after_hovering(visual, swatch_of_trigger),
        0,
        "hovering the trigger must not show the color's hex"
    );
    open_popup(visual);
    assert!(visual.update(|_, cx| view.read(cx).state.read(cx).is_open()));
    let bounds = visual.debug_bounds(swatch_selector(swatch)).unwrap();
    assert_eq!(
        tooltips_after_hovering(visual, bounds.center()),
        1,
        "a palette swatch shows its name"
    );
    assert_eq!(
        tooltips_after_hovering(visual, swatch_of_trigger),
        0,
        "nor does the trigger of an open picker show one"
    );
}

fn paints(visual: &mut VisualTestContext, color: Hsla) -> bool {
    let fill = Background::from(color);
    visual.update(|window, _| {
        window
            .painted_quads()
            .iter()
            .any(|quad| quad.background == fill)
    })
}

/// Gives the theme a segmented track of the popover's own color, as several
/// themes have, and returns the two colors the bar chooses between.
fn merge_track_into_popover(visual: &mut VisualTestContext) -> (Hsla, Hsla) {
    visual.update(|window, cx| {
        let theme = Theme::global_mut(cx);
        let popover = theme.popover;
        theme.colors.tab_bar_segmented = popover;
        theme.tokens.tab_bar_segmented = popover.into();
        let stepped = track_on_popover(popover, popover, theme.foreground, theme.is_dark());
        window.refresh();
        (popover, stepped)
    })
}

#[gpui::test]
fn the_mode_bar_track_steps_off_a_popover_of_its_own_color(cx: &mut TestAppContext) {
    let (_, visual) = setup(cx, gpui::rgb(0x336699), |probe| probe.inline = false);
    // A color no theme surface uses, so only the track can paint it.
    let own: Hsla = gpui::rgb(0x7a135e).into();
    visual.update(|window, cx| {
        let theme = Theme::global_mut(cx);
        theme.colors.tab_bar_segmented = own;
        theme.tokens.tab_bar_segmented = own.into();
        window.refresh();
    });
    open_popup(visual);
    assert!(
        paints(visual, own),
        "a track the theme set apart from the popover is the theme's to keep"
    );

    let (popover, stepped) = merge_track_into_popover(visual);
    assert_ne!(opaque_rgb(stepped), opaque_rgb(popover));
    draw(visual);
    assert!(!paints(visual, own));
    assert!(
        paints(visual, stepped),
        "a track of the popover's color is drawn a step toward the foreground"
    );
}

/// An inline panel lies on a surface the picker knows nothing of, so its track
/// stays the theme's.
#[gpui::test]
fn the_mode_bar_track_of_an_inline_panel_is_the_theme_s(cx: &mut TestAppContext) {
    let (_, visual) = setup(cx, gpui::rgb(0x336699), |_| {});
    let (_, stepped) = merge_track_into_popover(visual);
    draw(visual);
    assert!(visual.debug_bounds("color-picker-panel").is_some());
    assert!(!paints(visual, stepped));
}

#[test]
fn the_mode_track_steps_only_off_a_popover_of_its_own_color() {
    let rgb = |hex: u32| -> Hsla { gpui::rgb(hex).into() };

    // The same color: 3% of the way to the foreground in a light theme, 4% in a
    // dark one.
    let (white, ink) = (rgb(0xffffff), rgb(0x0a0a0a));
    assert_eq!(
        opaque_rgb(track_on_popover(white, white, ink, false)),
        [0xf8, 0xf8, 0xf8]
    );
    assert_eq!(
        opaque_rgb(track_on_popover(white, white, ink, true)),
        [0xf5, 0xf5, 0xf5]
    );
    let (night, paper) = (rgb(0x1e1f22), rgb(0xdfe1e5));
    assert_eq!(
        opaque_rgb(track_on_popover(night, night, paper, true)),
        [38, 39, 42]
    );
    assert_eq!(
        opaque_rgb(track_on_popover(night, night, paper, false)),
        [36, 37, 40]
    );

    // "The same" is the same opaque hex: neither float noise from another color
    // model nor a translucent track makes the track visible.
    let noisy = hsla(night.h + 1e-5, night.s, night.l + 1e-5, 1.);
    assert_ne!(noisy, night);
    assert_eq!(
        opaque_rgb(track_on_popover(noisy, night, paper, true)),
        [38, 39, 42]
    );
    assert_eq!(
        opaque_rgb(track_on_popover(night.opacity(0.5), night, paper, true)),
        [38, 39, 42]
    );
    let glass = night.opacity(0.8);
    assert_eq!(
        track_on_popover(glass, glass, paper, true).a,
        0.8,
        "a translucent popover keeps its alpha in the step"
    );

    // A different color is returned as it is, in both modes, however close.
    for track in [rgb(0x1f1f22), rgb(0x171717), rgb(0xf5f5f5), paper] {
        for dark in [true, false] {
            assert_eq!(track_on_popover(track, night, paper, dark), track);
        }
    }
}

fn is_open(view: &Entity<Probe>, visual: &mut VisualTestContext) -> bool {
    visual.update(|_, cx| view.read(cx).state.read(cx).is_open())
}

/// A popup picker with a color typed into its hex field, not yet committed.
fn popup_with_typed_hex(cx: &mut TestAppContext) -> (Entity<Probe>, &mut VisualTestContext, Hsla) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let (view, visual) = setup(cx, initial, |probe| probe.inline = false);
    open_popup(visual);
    assert!(is_open(&view, visual));
    focus_hex(&view, visual);
    visual.simulate_input("#FF0000");
    draw(visual);
    assert_eq!(model(&view, visual).0, Some(initial));
    (view, visual, initial)
}

#[gpui::test]
fn a_typed_color_is_kept_on_leaving_the_field_and_the_popup_stays_open(cx: &mut TestAppContext) {
    let (view, visual, _) = popup_with_typed_hex(cx);
    // Focus moves on inside the popup, as a click on another control does.
    visual.update(|window, cx| view.read(cx).state.focus_handle(cx).focus(window, cx));
    draw(visual);
    assert_eq!(model(&view, visual).0, Some(gpui::rgb(0xFF0000).into()));
    visual.update(|_, cx| assert_eq!(view.read(cx).changes.len(), 1));
    assert!(is_open(&view, visual));
}

#[gpui::test]
fn a_typed_color_is_kept_when_a_press_outside_closes_the_popup(cx: &mut TestAppContext) {
    let (view, visual, _) = popup_with_typed_hex(cx);
    visual.simulate_click(gpui::point(px(690.), px(590.)), Default::default());
    draw(visual);
    assert!(!is_open(&view, visual));
    assert_eq!(model(&view, visual).0, Some(gpui::rgb(0xFF0000).into()));
    visual.update(|_, cx| assert_eq!(view.read(cx).changes.len(), 1));
}

#[gpui::test]
fn escape_drops_a_typed_color_and_closes_the_popup(cx: &mut TestAppContext) {
    let (view, visual, initial) = popup_with_typed_hex(cx);
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert!(!is_open(&view, visual));
    assert_eq!(model(&view, visual).0, Some(initial));
    visual.update(|_, cx| assert!(view.read(cx).changes.is_empty()));
}

#[gpui::test]
fn text_that_is_not_a_color_is_put_back_on_leaving_the_field(cx: &mut TestAppContext) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let (view, visual) = setup(cx, initial, |probe| probe.inline = false);
    open_popup(visual);
    focus_hex(&view, visual);
    visual.simulate_input("#12");
    // Focus moves on inside the popup, as a click on another control does.
    visual.update(|window, cx| view.read(cx).state.focus_handle(cx).focus(window, cx));
    draw(visual);
    assert_eq!(model(&view, visual).0, Some(initial));
    visual.update(|_, cx| {
        assert!(view.read(cx).changes.is_empty());
        let state = view.read(cx).state.read(cx);
        assert_eq!(state.hex_input().read(cx).value().as_ref(), "#336699");
    });
}

#[gpui::test]
fn hex_preview_does_not_commit_until_enter_and_bad_input_cannot_commit(cx: &mut TestAppContext) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let (view, visual) = setup(cx, initial, |_| {});
    focus_hex(&view, visual);
    visual.simulate_input("#FF000080");
    draw(visual);
    let (value, displayed) = model(&view, visual);
    assert_eq!(value, Some(initial));
    visual.update(|_, cx| assert!(view.read(cx).changes.is_empty()));
    let preview = Rgba::from(displayed.unwrap());
    assert_eq!(preview.r, 1.);
    assert!((preview.a - 128. / 255.).abs() < 0.001);

    visual.simulate_keystrokes("enter");
    draw(visual);
    let color = Rgba::from(model(&view, visual).0.unwrap());
    assert_eq!(color.r, 1.);
    assert!((color.a - 128. / 255.).abs() < 0.001);
    visual.update(|_, cx| assert_eq!(view.read(cx).changes.len(), 1));

    focus_hex(&view, visual);
    visual.simulate_input("#12");
    visual.simulate_keystrokes("enter");
    draw(visual);
    visual.update(|_, cx| assert_eq!(view.read(cx).changes.len(), 1));
}

/// The first edit after the model writes the field does not reach the model's own
/// subscriber, so a single-edit paste of a complete value must preview from here.
#[gpui::test]
fn the_first_hex_edit_after_programmatic_sync_previews_without_a_commit(cx: &mut TestAppContext) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let (view, visual) = setup(cx, initial, |_| {});
    for next in [gpui::rgb(0x336699), gpui::rgb(0x995533)] {
        visual.update(|window, cx| {
            let state = view.read(cx).state.clone();
            state.update(cx, |state, cx| state.set_value(next, window, cx));
            let input = state.read(cx).hex_input().clone();
            input.update(cx, |input, cx| {
                input.replace_all("#00FF0080", window, cx);
            });
        });
        draw(visual);
        let (value, displayed) = model(&view, visual);
        assert_eq!(value, Some(next.into()));
        let preview = Rgba::from(displayed.unwrap());
        assert_eq!((preview.g, preview.r), (1., 0.));
        assert!((preview.a - 128. / 255.).abs() < 0.001);
        visual.update(|_, cx| assert!(view.read(cx).changes.is_empty()));
    }
}

#[gpui::test]
fn slider_keyboard_and_disabled_state_are_effective(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx, gpui::rgb(0xff0000), |probe| {
        probe.mode = ColorPickerMode::Hsla;
    });
    let rail = visual.debug_bounds("color-picker-hue").unwrap();
    visual.simulate_click(rail.center(), Default::default());
    visual.simulate_keystrokes("right");
    draw(visual);
    visual.update(|_, cx| assert!(view.read(cx).changes.len() >= 2));
    view.update(visual, |view, cx| {
        view.disabled = true;
        view.changes.clear();
        cx.notify();
    });
    draw(visual);
    visual.simulate_click(rail.center(), Default::default());
    visual.simulate_keystrokes("right end");
    draw(visual);
    visual.update(|_, cx| assert!(view.read(cx).changes.is_empty()));
}

/// In the popup, a channel's number is text that a click turns into an editor.
/// Enter and Escape end the edit and are not the popup's to act on.
#[gpui::test]
fn a_channel_number_edits_in_place_and_the_popup_stays_open(cx: &mut TestAppContext) {
    let initial = hsla(0.25, 0.5, 0.5, 1.);
    let (view, visual) = setup(cx, initial, |probe| {
        probe.inline = false;
        probe.mode = ColorPickerMode::Hsla;
    });
    open_popup(visual);
    let type_saturation = |visual: &mut VisualTestContext, text: &str| {
        let number = visual
            .debug_bounds("color-picker-channel-value-1")
            .expect("the HSLA view is open");
        visual.simulate_click(number.center(), Default::default());
        draw(visual);
        visual.simulate_input(text);
        draw(visual);
    };
    let is_open = |visual: &mut VisualTestContext| {
        visual.update(|_, cx| view.read(cx).state.read(cx).is_open())
    };
    let changes =
        |visual: &mut VisualTestContext| visual.update(|_, cx| view.read(cx).changes.len());

    type_saturation(visual, "80");
    assert_eq!(model(&view, visual), (Some(initial), Some(initial)));
    visual.simulate_keystrokes("enter");
    draw(visual);
    let committed = hsla(0.25, 0.8, 0.5, 1.);
    assert_eq!(model(&view, visual), (Some(committed), Some(committed)));
    assert_eq!(changes(visual), 1);
    assert!(is_open(visual), "Enter commits the number, not the popup");

    // A draft outside the channel's range goes back to the model's value.
    type_saturation(visual, "180");
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert_eq!(model(&view, visual), (Some(committed), Some(committed)));
    assert_eq!(changes(visual), 1);
    assert!(is_open(visual));

    type_saturation(visual, "20");
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert_eq!(model(&view, visual), (Some(committed), Some(committed)));
    assert_eq!(changes(visual), 1);
    assert!(is_open(visual), "Escape drops the draft, not the popup");

    visual.simulate_keystrokes("escape");
    draw(visual);
    assert!(!is_open(visual), "with no edit under way, Escape closes it");
}

#[gpui::test]
fn a_disabled_trigger_does_not_open(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx, gpui::rgb(0xff0000), |probe| {
        probe.inline = false;
        probe.disabled = true;
    });
    open_popup(visual);
    assert!(!visual.update(|_, cx| view.read(cx).state.read(cx).is_open()));
    assert!(visual.debug_bounds("color-picker-panel").is_none());
}

#[gpui::test]
fn cancelling_or_committing_the_popup_restores_focus_and_drops_the_preview(
    cx: &mut TestAppContext,
) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let (view, visual) = setup(cx, initial, |probe| probe.inline = false);
    let root_focus = visual.update(|window, cx| {
        let focus = view.read(cx).state.focus_handle(cx);
        focus.focus(window, cx);
        focus
    });
    visual.simulate_keystrokes("enter");
    draw(visual);
    assert!(visual.update(|_, cx| view.read(cx).state.read(cx).is_open()));
    focus_hex(&view, visual);
    visual.simulate_input("#00FF00");
    draw(visual);
    assert_ne!(model(&view, visual).1, Some(initial));

    visual.simulate_keystrokes("escape");
    draw(visual);
    assert_eq!(model(&view, visual), (Some(initial), Some(initial)));
    visual.update(|window, cx| {
        assert!(!view.read(cx).state.read(cx).is_open());
        assert!(view.read(cx).changes.is_empty());
        assert!(root_focus.is_focused(window), "focus returns to the root");
    });

    visual.simulate_keystrokes("enter");
    draw(visual);
    focus_hex(&view, visual);
    visual.simulate_input("#00FF00");
    visual.simulate_keystrokes("enter");
    draw(visual);
    visual.update(|window, cx| {
        let state = view.read(cx).state.read(cx);
        assert!(!state.is_open(), "committing a hex value closes the popup");
        assert_eq!(view.read(cx).changes.len(), 1);
        assert_eq!(Rgba::from(state.value().unwrap()).g, 1.);
        assert!(root_focus.is_focused(window));
    });
}

#[gpui::test]
fn closed_picker_omits_panels_and_only_mounts_the_selected_mode(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx, gpui::rgb(0x336699), |probe| probe.inline = false);
    for selector in [
        "color-picker-panel",
        "color-picker-spectrum",
        "color-picker-palette",
        "color-picker-hsla",
    ] {
        assert!(
            visual.debug_bounds(selector).is_none(),
            "closed picker mounted {selector}"
        );
    }
    open_popup(visual);
    let bar = visual.debug_bounds("color-picker-panel").unwrap();
    for (position, expected) in [
        (0.9, "color-picker-hsla"),
        (0.1, "color-picker-spectrum"),
        (0.5, "color-picker-palette"),
    ] {
        visual.simulate_click(
            point(bar.left() + bar.size.width * position, bar.top() + px(8.)),
            Default::default(),
        );
        draw(visual);
        for selector in [
            "color-picker-spectrum",
            "color-picker-palette",
            "color-picker-hsla",
        ] {
            assert_eq!(
                visual.debug_bounds(selector).is_some(),
                selector == expected,
                "clicking its tab must mount exactly {expected}"
            );
        }
    }
    visual.update(|_, cx| assert!(view.read(cx).changes.is_empty()));
    visual.update(|window, cx| {
        let focus = view.read(cx).state.read(cx).hex_input().focus_handle(cx);
        focus.focus(window, cx);
    });
    visual.simulate_keystrokes("escape");
    draw(visual);
    assert!(visual.debug_bounds("color-picker-panel").is_none());
    open_popup(visual);
    assert!(
        visual.debug_bounds("color-picker-palette").is_some(),
        "reopening preserves the chosen view"
    );
}

#[gpui::test]
fn spectrum_changes_show_the_same_hex_in_the_field_and_trigger(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx, gpui::rgb(0xff0000), |probe| probe.inline = false);
    open_popup(visual);
    for selector in ["color-picker-plane", "color-picker-alpha"] {
        let bounds = visual.debug_bounds(selector).unwrap();
        visual.simulate_click(bounds.center(), Default::default());
        draw(visual);
        visual.update(|_, cx| {
            let state = view.read(cx).state.read(cx);
            assert_eq!(
                state.hex_input().read(cx).value().as_str(),
                super::hex_label(state.value().unwrap())
            );
        });
    }
    visual.update(|_, cx| {
        let committed = view.read(cx).state.read(cx).value().unwrap();
        assert!((committed.s - 0.5).abs() < 0.001);
        assert!((committed.l - 0.5).abs() < 0.001);
        assert!((committed.a - 0.5).abs() < 0.001);
        assert_eq!(view.read(cx).changes.len(), 2);
    });
}

/// Hovering a swatch shows its color without touching the committed one, and a
/// repaint by an owner whose value did not change must leave that alone.
#[gpui::test]
fn hovering_a_swatch_previews_survives_repaints_and_ends_with_the_popup(cx: &mut TestAppContext) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let swatch = hsla(0.1, 0.8, 0.5, 1.);
    let (view, visual) = setup(cx, initial, |probe| {
        probe.inline = false;
        probe.mode = ColorPickerMode::Palette;
        probe.swatches = Some(vec![ColorSwatch::new("One", swatch)]);
    });
    open_popup(visual);
    let bounds = visual
        .debug_bounds(swatch_selector(swatch))
        .expect("the palette is open");
    visual.simulate_mouse_move(bounds.center(), None, Default::default());
    draw(visual);
    draw(visual);
    assert_eq!(model(&view, visual), (Some(initial), Some(swatch)));
    visual.update(|_, cx| assert!(view.read(cx).changes.is_empty()));

    visual.simulate_keystrokes("escape");
    draw(visual);
    assert_eq!(model(&view, visual), (Some(initial), Some(initial)));
}

/// A popover binds Enter to its own confirm. On a focused swatch that must select
/// the color rather than close the popup with nothing chosen.
#[gpui::test]
fn enter_on_a_focused_swatch_commits_in_a_popup(cx: &mut TestAppContext) {
    let initial: Hsla = gpui::rgb(0x336699).into();
    let swatch = hsla(0.1, 0.8, 0.5, 1.);
    let (view, visual) = setup(cx, initial, |probe| {
        probe.inline = false;
        probe.mode = ColorPickerMode::Palette;
        probe.swatches = Some(vec![ColorSwatch::new("One", swatch)]);
    });
    open_popup(visual);
    let bounds = visual.debug_bounds(swatch_selector(swatch)).unwrap();
    visual.simulate_mouse_down(bounds.center(), MouseButton::Left, Default::default());
    visual.simulate_mouse_up(
        point(px(690.), px(590.)),
        MouseButton::Left,
        Default::default(),
    );
    // A real key press: the popover leaves Enter in its content to the focused
    // control's own activation, which needs the key down and up pair.
    let keystroke = gpui::Keystroke::parse("enter").unwrap();
    visual.simulate_event(gpui::KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    visual.simulate_event(gpui::KeyUpEvent { keystroke });
    draw(visual);
    let (value, _) = model(&view, visual);
    assert_eq!(value, Some(swatch));
    visual.update(|_, cx| {
        assert!(!view.read(cx).state.read(cx).is_open());
        assert_eq!(view.read(cx).changes, vec![Some(swatch)]);
    });
}

/// A hex round trip loses the hue at the plane's left edge, where saturation is
/// zero. The drag must carry the hue through, not snap to red on the way back.
#[gpui::test]
fn a_hex_owner_echo_keeps_the_hue_through_the_plane_edge(cx: &mut TestAppContext) {
    let (view, visual) = setup(cx, hsla(0.6, 0.7, 0.4, 1.), |probe| probe.echo = true);
    let plane = visual.debug_bounds("color-picker-plane").unwrap();
    let edge = point(plane.left() - px(20.), plane.center().y);
    visual.simulate_mouse_down(plane.center(), MouseButton::Left, Default::default());
    visual.simulate_mouse_move(edge, MouseButton::Left, Default::default());
    draw(visual);
    let at_edge = model(&view, visual).0.unwrap();
    assert_eq!(at_edge.s, 0., "the echo stored a gray");

    let inside = point(plane.left() + plane.size.width * 0.7, plane.center().y);
    visual.simulate_mouse_move(inside, MouseButton::Left, Default::default());
    draw(visual);
    let value = model(&view, visual).0.unwrap();
    assert!(
        same_at_hex_precision(value, hsla(0.6, 0.7, 0.5, 1.)),
        "the hue survives the gray at the edge: {value:?}"
    );
    visual.simulate_mouse_up(inside, MouseButton::Left, Default::default());
}

#[test]
fn hex_field_validity_matches_the_parser_lengths() {
    for value in ["#fff", "#ffff", "#123456", "#12345678", "abc"] {
        assert!(valid_hex(value), "{value}");
    }
    for value in ["", "#12", "#12345", "#1234567", "#gggggg"] {
        assert!(!valid_hex(value), "{value}");
    }
}
