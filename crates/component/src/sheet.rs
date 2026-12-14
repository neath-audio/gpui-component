use gpui_base::TestSupportExt as _;
use std::{rc::Rc, time::Duration};

use gpui::{
    Animation, AnimationExt as _, AnyElement, App, ClickEvent, DefiniteLength, DismissEvent, Edges,
    EventEmitter, FocusHandle, InteractiveElement as _, IntoElement, ParentElement, Pixels,
    RenderOnce, Role, SharedString, StatefulInteractiveElement as _, StyleRefinement, Styled,
    Window, WindowControlArea, div, prelude::FluentBuilder as _, px, rems,
};
use gpui_base::{
    ElementExt as _, LayoutDirection, LogicalStyledExt as _, Sheet as BaseSheet,
    TextSelectionScopeId, actions::Cancel,
};
use schemars::JsonSchema;
use serde::{Deserialize, Serialize};

use crate::{
    ActiveTheme, IconName, Material, MaterialDepth, Placement, Sizable, StyledExt as _,
    WindowExt as _,
    button::{Button, ButtonVariants as _},
    dialog::overlay_color,
    h_flex,
    scroll::ScrollableElement as _,
    styled::resolved_corner_radii,
    title_bar::TITLE_BAR_HEIGHT,
    v_flex,
};

pub(crate) fn init(_: &mut App) {}

/// Height of a sheet's title strip: room for a large (15) title with air
/// above and below it, still short of a window title bar.
const TITLE_STRIP_HEIGHT: Pixels = px(40.);

/// Height of a sheet's footer row.
const FOOTER_HEIGHT: Pixels = px(40.);

/// The physical side a sheet opened at `placement` slides in from.
///
/// Left and right are written for left-to-right layout, so `Right` (the
/// default) is the end edge: in RTL the sheet slides in from the left.
pub(crate) fn physical_placement(placement: Placement, direction: LayoutDirection) -> Placement {
    match (placement, direction) {
        (Placement::Left, LayoutDirection::Rtl) => Placement::Right,
        (Placement::Right, LayoutDirection::Rtl) => Placement::Left,
        (placement, _) => placement,
    }
}

/// The settings for sheets.
#[derive(Debug, Clone, Serialize, Deserialize, JsonSchema)]
#[non_exhaustive]
pub struct SheetSettings {
    /// The margin top for the sheet, default is [`TITLE_BAR_HEIGHT`].
    pub margin_top: Pixels,
}

impl Default for SheetSettings {
    fn default() -> Self {
        Self {
            margin_top: TITLE_BAR_HEIGHT,
        }
    }
}

/// Sheet component that slides in from the side of the window.
#[derive(IntoElement)]
pub struct Sheet {
    pub(crate) focus_handle: FocusHandle,
    pub(crate) placement: Placement,
    pub(crate) size: DefiniteLength,
    pub(crate) selection_scope: TextSelectionScopeId,
    resizable: bool,
    on_close: Rc<dyn Fn(&ClickEvent, &mut Window, &mut App) + 'static>,
    title: Option<AnyElement>,
    accessible_title: Option<SharedString>,
    footer: Option<AnyElement>,
    style: StyleRefinement,
    children: Vec<AnyElement>,
    overlay: bool,
    overlay_closable: bool,
    slide_in: bool,
}

impl Sheet {
    /// Creates a new Sheet.
    pub fn new(_: &mut Window, cx: &mut App) -> Self {
        Self {
            focus_handle: cx.focus_handle(),
            placement: Placement::Right,
            size: DefiniteLength::Absolute(px(350.).into()),
            selection_scope: TextSelectionScopeId::default(),
            resizable: true,
            title: None,
            accessible_title: None,
            footer: None,
            style: StyleRefinement::default(),
            children: Vec::new(),
            overlay: true,
            overlay_closable: true,
            slide_in: true,
            on_close: Rc::new(|_, _, _| {}),
        }
    }

    /// Sets the title of the sheet.
    ///
    /// A plain-text title also names the sheet for assistive technology.
    pub fn title(mut self, title: impl IntoElement + 'static) -> Self {
        self.accessible_title = crate::dialog::plain_text(&title);
        self.title = Some(title.into_any_element());
        self
    }

    /// Set the footer of the sheet.
    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
        self
    }

    /// Sets the size of the sheet, default is 350px.
    pub fn size(mut self, size: impl Into<DefiniteLength>) -> Self {
        self.size = size.into();
        self
    }

    /// Sets whether the sheet is resizable, default is `true`.
    pub fn resizable(mut self, resizable: bool) -> Self {
        self.resizable = resizable;
        self
    }

    /// Set whether the sheet should have an overlay, default is `true`.
    ///
    /// Without one the sheet is not modal: the rest of the window stays
    /// usable and a click outside the sheet does not close it.
    pub fn overlay(mut self, overlay: bool) -> Self {
        self.overlay = overlay;
        self
    }

    /// Set whether the sheet should be closable by clicking the overlay, default is `true`.
    pub fn overlay_closable(mut self, overlay_closable: bool) -> Self {
        self.overlay_closable = overlay_closable;
        self
    }

    /// Set whether the sheet slides in from its edge when it opens, default
    /// is `true`.
    ///
    /// Without the slide it appears in place on its first frame, in step
    /// with anything the window moves to make room for it.
    pub fn slide_in(mut self, slide_in: bool) -> Self {
        self.slide_in = slide_in;
        self
    }

    /// Listen to the close event of the sheet.
    pub fn on_close(
        mut self,
        on_close: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_close = Rc::new(on_close);
        self
    }
}

impl EventEmitter<DismissEvent> for Sheet {}
impl ParentElement for Sheet {
    fn extend(&mut self, elements: impl IntoIterator<Item = AnyElement>) {
        self.children.extend(elements);
    }
}
impl Styled for Sheet {
    fn style(&mut self) -> &mut gpui::StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Sheet {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let placement = self.placement;
        let selection_scope = self.selection_scope;
        let close_focus = self.focus_handle.clone();
        let frame_insets = crate::window_border::window_content_insets(window);
        let safe_insets = crate::window_border::window_safe_insets(window);
        let frame_insets = Edges {
            top: frame_insets.top.max(safe_insets.top),
            right: frame_insets.right.max(safe_insets.right),
            bottom: frame_insets.bottom.max(safe_insets.bottom),
            left: frame_insets.left.max(safe_insets.left),
        };
        let size = window.viewport_size()
            - gpui::size(
                frame_insets.left + frame_insets.right,
                frame_insets.top + frame_insets.bottom,
            );
        let top = cx.theme().sheet.margin_top;
        let base_size = window.text_style().font_size;
        let rem_size = window.rem_size();
        let corner_radii = resolved_corner_radii(gpui::Corners::default(), &self.style, rem_size);
        let mut paddings = Edges::all(px(16.));
        if let Some(pl) = self.style.padding.left {
            paddings.left = pl.to_pixels(base_size, rem_size);
        }
        if let Some(pr) = self.style.padding.right {
            paddings.right = pr.to_pixels(base_size, rem_size);
        }
        if let Some(pt) = self.style.padding.top {
            paddings.top = pt.to_pixels(base_size, rem_size);
        }
        if let Some(pb) = self.style.padding.bottom {
            paddings.bottom = pb.to_pixels(base_size, rem_size);
        }

        // Only a shown overlay is modal: without one, presses on the app
        // beneath the sheet must reach it.
        let overlay = div()
            .w(size.width)
            .h(size.height)
            .bg(overlay_color(self.overlay, cx))
            // The overlay covers the window title bar. Keep that strip a
            // window drag area, as the dialog backdrop is, instead of a dead
            // strip that swallows the press.
            .when(self.overlay, |this| {
                this.window_control_area(WindowControlArea::Drag)
            })
            .when(self.overlay, |this| this.occlude());

        let surface = v_flex()
            .id("sheet-content")
            .test_support()
            .absolute()
            .occlude()
            .role(Role::Dialog)
            .when_some(self.accessible_title.clone(), |this, title| {
                this.aria_label(title)
            })
            // GPUI has no `aria_modal` setter. A sheet with an overlay is
            // modal: assistive technology must treat the content outside it
            // as inert. Without the overlay the app beneath stays usable.
            .when(self.overlay, |this| {
                this.a11y_synthetic_children(|builder| builder.parent_node().set_modal())
            })
            .bg(cx.theme().tokens.background)
            .shadow_xl()
            .refine_style(&self.style)
            .map(|this| {
                // Set the size of the sheet.
                if placement.is_horizontal() {
                    this.w(self.size)
                } else {
                    this.h(self.size)
                }
            })
            // No edge line: the shadow, and the overlay when there is one,
            // set the sheet apart from the window.
            .map(|this| match self.placement {
                Placement::Top => this.top(top).left_0().right_0(),
                Placement::Right => this.top(top).right_0().bottom_0(),
                Placement::Bottom => this.bottom_0().left_0().right_0(),
                Placement::Left => this.top(top).left_0().bottom_0(),
            })
            .child(
                // Title strip
                h_flex()
                    .flex_none()
                    .flex_row_dir(cx)
                    .justify_between()
                    .gap_2()
                    .h(TITLE_STRIP_HEIGHT)
                    .ps(rems(0.75), cx)
                    .pe(rems(0.5), cx)
                    .w_full()
                    .child(self.title.unwrap_or(div().into_any_element()))
                    .child(
                        Button::new("close")
                            .small()
                            .ghost()
                            .icon(IconName::Close)
                            .accessibility_label("Close")
                            .debug_selector(|| "sheet-close".into())
                            .on_click(move |_, window, cx| {
                                // Dispatch from the sheet's own focus node, not
                                // from whatever holds focus: a surface that
                                // keeps taking focus back (a web view, another
                                // window) would otherwise leave this control
                                // inert.
                                close_focus.dispatch_action(&Cancel, window, cx);
                            }),
                    ),
            )
            .child(
                div().flex_1().overflow_hidden().child(
                    // Body
                    v_flex()
                        .size_full()
                        .overflow_y_scrollbar()
                        .ps(paddings.left, cx)
                        .pe(paddings.right, cx)
                        .children(self.children),
                ),
            )
            .when_some(self.footer, |this, footer| {
                // Footer
                this.child(
                    h_flex()
                        .flex_none()
                        .justify_between()
                        .h(FOOTER_HEIGHT)
                        .px_3()
                        .w_full()
                        .child(footer),
                )
            });
        let surface = if self.slide_in {
            surface
                .with_animation(
                    "slide",
                    Animation::new(Duration::from_secs_f64(0.15)),
                    move |this, delta| {
                        let y = px(-100.) + delta * px(100.);
                        this.map(|this| match placement {
                            Placement::Top => this.top(top + y),
                            Placement::Right => this.right(y),
                            Placement::Bottom => this.bottom(y),
                            Placement::Left => this.left(y),
                        })
                    },
                )
                .text_selection_scope(selection_scope)
                .into_any_element()
        } else {
            surface
                .text_selection_scope(selection_scope)
                .into_any_element()
        };

        BaseSheet::new(cx)
            .top(frame_insets.top)
            .left(frame_insets.left)
            .w(size.width)
            .h(size.height)
            .dismiss_before_y(frame_insets.top + top)
            .focus_handle(self.focus_handle)
            .overlay_interactive(self.overlay)
            .overlay_closable(self.overlay && self.overlay_closable)
            .request_close(|window, cx| window.close_sheet(cx))
            .on_close(move |event, window, cx| (self.on_close)(event, window, cx))
            .overlay(overlay)
            .surface(
                Material::new("sheet-material", MaterialDepth::Panel, surface)
                    .corner_radii(corner_radii),
            )
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        AppContext as _, Context, Corners, Modifiers, Render, StatefulInteractiveElement as _,
        TestAppContext, VisualTestContext, point,
    };

    use super::*;
    use crate::Root;
    use crate::material::{clear_painted_materials, take_painted_materials};
    use crate::root::WindowState;
    use gpui::size;

    struct SheetLayerHarness;

    impl Render for SheetLayerHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            div().size_full()
        }
    }

    struct LiveWindowHarness {
        clicks: Rc<Cell<usize>>,
    }

    impl Render for LiveWindowHarness {
        fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.clicks.clone();
            div()
                .id("behind-the-sheet")
                .size_full()
                .on_click(move |_, _, _| clicks.set(clicks.get() + 1))
        }
    }

    fn harness(cx: &mut TestAppContext) -> &mut VisualTestContext {
        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| SheetLayerHarness);
            Root::new(view, window, cx)
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx
    }

    #[gpui::test]
    fn panel_material_keeps_content_and_backdrop_dismissal_in_their_existing_hosts(
        cx: &mut TestAppContext,
    ) {
        let cx = harness(cx);
        let closed = Rc::new(Cell::new(false));
        let closed_for_builder = closed.clone();
        cx.update(|window, cx| {
            window.open_sheet(cx, move |sheet, _, _| {
                let closed = closed_for_builder.clone();
                sheet
                    .rounded(px(31.))
                    .on_close(move |_, _, _| closed.set(true))
                    .child(
                        div()
                            .debug_selector(|| "sheet-surface-content".into())
                            .size(px(12.)),
                    )
            });
        });
        clear_painted_materials();
        cx.update(|window, cx| crate::test_redraw(window, cx));

        assert!(cx.debug_bounds("sheet-surface-content").is_some());
        assert!(cx.update(|window, cx| window.has_active_sheet(cx)));
        let materials = take_painted_materials();
        let material = materials
            .iter()
            .filter(|material| material.id.to_string() == "sheet-material")
            .collect::<Vec<_>>();
        assert_eq!(material.len(), 1, "Sheet mounts one panel Material");
        assert_eq!(material[0].depth, MaterialDepth::Panel);
        assert_eq!(material[0].corner_radii, Corners::all(px(31.)));

        cx.simulate_click(point(px(20.), px(100.)), Modifiers::default());

        assert!(closed.get());
        assert!(!cx.update(|window, cx| window.has_active_sheet(cx)));
    }

    #[gpui::test]
    fn a_sheet_without_an_overlay_leaves_the_window_behind_it_usable(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let clicks = clicks.clone();
            move |window, cx| {
                let view = cx.new(|_| LiveWindowHarness { clicks });
                Root::new(view, window, cx)
            }
        });
        cx.update(|window, cx| {
            window.open_sheet(cx, |sheet, _, _| sheet.overlay(false));
            window.draw(cx).clear(cx);
        });

        cx.simulate_click(point(px(20.), px(100.)), Modifiers::default());

        assert_eq!(clicks.get(), 1, "the click reached the window's content");
        assert!(cx.update(|window, cx| window.has_active_sheet(cx)));
    }

    #[gpui::test]
    fn a_modal_sheet_keeps_clicks_from_the_window_behind_it(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let clicks = Rc::new(Cell::new(0));
        let (_, cx) = cx.add_window_view({
            let clicks = clicks.clone();
            move |window, cx| {
                let view = cx.new(|_| LiveWindowHarness { clicks });
                Root::new(view, window, cx)
            }
        });
        cx.update(|window, cx| {
            window.open_sheet(cx, |sheet, _, _| sheet.overlay_closable(false));
            window.draw(cx).clear(cx);
        });

        cx.simulate_click(point(px(20.), px(100.)), Modifiers::default());

        assert_eq!(clicks.get(), 0);
        assert!(cx.update(|window, cx| window.has_active_sheet(cx)));
    }

    /// Opens a 200-tall bottom sheet and returns where its first child's
    /// top sits on the first frame, with where it sits once in place.
    fn first_frame_child_top(
        cx: &mut TestAppContext,
        slide_in: bool,
    ) -> (gpui::Pixels, gpui::Pixels) {
        let cx = harness(cx);
        cx.update(|window, cx| {
            window.open_sheet_at(Placement::Bottom, cx, move |sheet, _, _| {
                sheet
                    .slide_in(slide_in)
                    .overlay(false)
                    .size(px(200.))
                    .child(div().debug_selector(|| "sheet-child".into()).h(px(10.)))
            });
            window.draw(cx).clear(cx);
        });
        let viewport = cx.update(|window, _| window.viewport_size());
        let child = cx.debug_bounds("sheet-child").expect("sheet child");
        (child.top(), viewport.height - px(200.) + TITLE_STRIP_HEIGHT)
    }

    #[gpui::test]
    fn a_sheet_without_the_slide_is_in_place_on_its_first_frame(cx: &mut TestAppContext) {
        let (top, in_place) = first_frame_child_top(cx, false);
        assert_eq!(top, in_place);
    }

    #[gpui::test]
    fn a_sheet_slides_in_by_default(cx: &mut TestAppContext) {
        let (top, in_place) = first_frame_child_top(cx, true);
        assert!(top > in_place, "still below its place on the first frame");
    }

    struct SheetHost {
        clicks: Rc<Cell<usize>>,
    }

    impl Render for SheetHost {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let clicks = self.clicks.clone();
            div().size_full().child(
                // A target beneath the sheet, so the test can observe whether a
                // press reaches the application while the sheet is open.
                div()
                    .id("background-target")
                    .absolute()
                    .top_0()
                    .left_0()
                    .w_full()
                    .h(px(200.))
                    .on_click(move |_, _, _| clicks.set(clicks.get() + 1)),
            )
        }
    }

    /// A window whose root renders the sheet layer, with motion reduced so
    /// the entrance animation settles on its first frame.
    fn window(cx: &mut TestAppContext) -> (&mut VisualTestContext, Rc<Cell<usize>>) {
        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let clicks = Rc::new(Cell::new(0));
        let counter = clicks.clone();
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| SheetHost { clicks: counter });
            crate::Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, cx| window.draw(cx).clear(cx));
        (cx, clicks)
    }

    fn open(
        cx: &mut VisualTestContext,
        build: impl Fn(Sheet, &mut Window, &mut App) -> Sheet + 'static,
    ) {
        cx.update(|window, cx| window.open_sheet(cx, build));
        cx.run_until_parked();
        // Mount the layer and paint the current animation sample.
        cx.update(|window, cx| window.draw(cx).clear(cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));
    }

    /// The overlay covers the window title bar, which is window chrome. A
    /// press there must neither dismiss the sheet nor reach the application
    /// below it, while the overlay below still dismisses.
    #[gpui::test]
    fn a_press_on_the_title_bar_does_not_dismiss_the_sheet(cx: &mut TestAppContext) {
        let (cx, clicks) = window(cx);
        open(cx, |sheet, _, _| sheet.title("Inspector").child("Details"));

        cx.simulate_click(point(px(100.), px(10.)), Modifiers::default());
        cx.update(|window, cx| {
            assert!(
                WindowState::read(window, cx).active_sheet.is_some(),
                "a press on the title bar dismissed the sheet"
            );
        });
        assert_eq!(clicks.get(), 0, "the press reached the application");

        cx.simulate_click(point(px(100.), px(100.)), Modifiers::default());
        cx.update(|window, cx| {
            assert!(
                WindowState::read(window, cx).active_sheet.is_none(),
                "the overlay below the title bar no longer dismisses the sheet"
            );
        });
    }

    /// `overlay(false)` means the sheet is not modal, so a press on the
    /// application beneath it must reach the application.
    #[gpui::test]
    fn an_overlay_less_sheet_leaves_the_application_interactive(cx: &mut TestAppContext) {
        let (cx, clicks) = window(cx);
        let backdrop = point(px(100.), px(60.));

        open(cx, |sheet, _, _| sheet.title("Inspector").child("Details"));
        cx.simulate_click(backdrop, Modifiers::default());
        assert_eq!(clicks.get(), 0, "the default overlay keeps the sheet modal");

        cx.update(|window, cx| window.close_sheet(cx));
        cx.run_until_parked();
        open(cx, |sheet, _, _| {
            sheet
                .overlay(false)
                .title("Inspector")
                .child(div().h(px(20.)).debug_selector(|| "sheet-probe".into()))
        });
        assert!(
            cx.debug_bounds("sheet-probe").is_some(),
            "the sheet without an overlay did not open"
        );
        cx.simulate_click(backdrop, Modifiers::default());
        assert_eq!(
            clicks.get(),
            1,
            "a sheet without an overlay blocked the application beneath it"
        );
    }

    /// The close button dispatches from the sheet's own focus node, so it
    /// still reaches the sheet when something outside it holds focus, such as
    /// a native web view or another window.
    #[gpui::test]
    fn close_button_reaches_the_sheet_when_focus_is_outside_it(cx: &mut gpui::TestAppContext) {
        use crate::root::WindowState;
        use gpui::{AppContext as _, Context, FocusHandle, Modifiers, Render, size};

        struct Host {
            outside: FocusHandle,
        }

        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div()
                    .size_full()
                    .child(div().id("outside").track_focus(&self.outside).size(px(10.)))
            }
        }

        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let outside = cx.update(|cx| cx.focus_handle());
        let (_, cx) = cx.add_window_view({
            let outside = outside.clone();
            move |window, cx| {
                let view = cx.new(|_| Host { outside });
                crate::Root::new(view, window, cx)
            }
        });
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, _| window.activate_window());
        cx.update(|window, cx| {
            window.open_sheet(cx, |sheet, _, _| sheet.title("Sheet").child("body"));
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| outside.focus(window, cx));
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let close = cx
            .debug_bounds("sheet-close")
            .expect("the close button painted");
        cx.simulate_click(close.center(), Modifiers::default());

        cx.update(|window, cx| {
            assert!(
                WindowState::read(window, cx).active_sheet.is_none(),
                "the close button must close the sheet whatever holds focus"
            );
        });
    }

    #[test]
    fn rtl_mirrors_left_and_right_sheets() {
        let rtl = LayoutDirection::Rtl;
        assert_eq!(physical_placement(Placement::Right, rtl), Placement::Left);
        assert_eq!(physical_placement(Placement::Left, rtl), Placement::Right);
        assert_eq!(
            physical_placement(Placement::Bottom, rtl),
            Placement::Bottom
        );
        assert_eq!(
            physical_placement(Placement::Right, LayoutDirection::Ltr),
            Placement::Right
        );
    }

    /// The dialog nodes of the last frame, by accessible name.
    fn a11y_dialogs(cx: &mut VisualTestContext) -> Vec<Option<String>> {
        let json = cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("accessibility tree");
        let tree: serde_json::Value = serde_json::from_str(&json).expect("valid tree json");
        let mut dialogs: Vec<_> = tree["nodes"]
            .as_object()
            .expect("nodes")
            .values()
            .map(|node| &node["aria"])
            .filter(|aria| aria["role"] == "Dialog")
            .map(|aria| aria["label"].as_str().map(str::to_owned))
            .collect();
        dialogs.sort();
        dialogs
    }

    /// A sheet is a modal surface with a close button, so assistive
    /// technology must see a dialog named by its title, as it does for a
    /// dialog. Without a role and a name the whole sheet is absent from the
    /// accessibility tree: only its close button can be reached.
    #[gpui::test]
    fn a_sheet_is_a_dialog_named_by_its_title_for_assistive_technology(cx: &mut TestAppContext) {
        let (cx, _) = window(cx);
        open(cx, |sheet, _, _| sheet.title("Inspector").child("Details"));
        cx.simulate_accessibility_activation();
        cx.update(|window, cx| window.draw(cx).clear(cx));
        assert_eq!(a11y_dialogs(cx), [Some("Inspector".to_string())]);
    }

    /// Closing a sheet gives focus back to what had it before, but only while
    /// that element is still rendered. A trigger removed in the meantime must
    /// not keep focus: a handle outside the tree drops every key event.
    #[gpui::test]
    fn closing_a_sheet_does_not_restore_focus_to_a_removed_trigger(cx: &mut TestAppContext) {
        use gpui::FocusHandle;

        struct Host {
            opener: FocusHandle,
            show_opener: Rc<Cell<bool>>,
        }

        impl Render for Host {
            fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
                div().size_full().when(self.show_opener.get(), |this| {
                    this.child(
                        div()
                            .id("opener")
                            .track_focus(&self.opener)
                            .size(px(40.))
                            .child("opener"),
                    )
                })
            }
        }

        cx.update(|cx| {
            crate::init(cx);
            cx.set_reduce_motion(true);
        });
        let opener = cx.update(|cx| cx.focus_handle());
        let show_opener = Rc::new(Cell::new(true));
        let (opener_for_view, show_for_view) = (opener.clone(), show_opener.clone());
        let host: Rc<std::cell::RefCell<Option<gpui::Entity<Host>>>> = Rc::default();
        let host_slot = host.clone();
        let (_, cx) = cx.add_window_view(move |window, cx| {
            let view = cx.new(|_| Host {
                opener: opener_for_view,
                show_opener: show_for_view,
            });
            *host_slot.borrow_mut() = Some(view.clone());
            crate::Root::new(view, window, cx)
        });
        let host = host.borrow().clone().expect("the host view was created");
        cx.simulate_resize(size(px(800.), px(600.)));
        cx.update(|window, cx| {
            opener.focus(window, cx);
            window.draw(cx).clear(cx);
        });

        open(cx, |sheet, _, _| sheet.title("Inspector").child("Details"));
        cx.update(|window, cx| window.close_sheet(cx));
        cx.run_until_parked();
        assert_eq!(
            cx.update(|window, cx| window.focused(cx)),
            Some(opener),
            "a rendered trigger gets focus back"
        );

        // The trigger leaves the tree while the sheet is open.
        open(cx, |sheet, _, _| sheet.title("Inspector").child("Details"));
        // The host reads `show_opener` while rendering, so it is told to render
        // again; a backend that keeps views nobody notified would still draw
        // the trigger otherwise.
        show_opener.set(false);
        cx.update(|window, cx| {
            host.update(cx, |_, cx| cx.notify());
            window.draw(cx).clear(cx);
        });
        cx.update(|window, cx| window.close_sheet(cx));
        cx.run_until_parked();
        assert!(
            cx.update(|window, cx| window.focused(cx)).is_none(),
            "focus was restored to a trigger that is no longer rendered"
        );
    }
}
