use crate::StyledTypography as _;
use std::{panic::Location, rc::Rc};

use gpui::{
    App, ClickEvent, ElementId, InteractiveElement as _, IntoElement, ParentElement, RenderOnce,
    Role, SharedString, StatefulInteractiveElement, StyleRefinement, Styled, Window, div,
    prelude::FluentBuilder as _,
};

use crate::{
    ActiveTheme, Icon, IconName, StyledExt, h_flex,
    tooltip::{ManagedTooltipExt as _, Tooltip},
};
use gpui_base::{A11yDisabledExt as _, LayoutDirection, LogicalStyledExt as _};

/// A breadcrumb navigation element.
#[derive(IntoElement)]
pub struct Breadcrumb {
    id: ElementId,
    style: StyleRefinement,
    items: Vec<BreadcrumbItem>,
}

/// Item for the [`Breadcrumb`].
#[derive(IntoElement)]
pub struct BreadcrumbItem {
    id: ElementId,
    style: StyleRefinement,
    label: SharedString,
    on_click: Option<Rc<dyn Fn(&ClickEvent, &mut Window, &mut App)>>,
    disabled: bool,
    is_last: bool,
    tooltip: Option<SharedString>,
    debug_selector: Option<Box<dyn FnOnce() -> String>>,
}

impl BreadcrumbItem {
    /// Create a new BreadcrumbItem with the given id and label.
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            id: ElementId::Integer(0),
            style: StyleRefinement::default(),
            label: label.into(),
            on_click: None,
            disabled: false,
            is_last: false,
            tooltip: None,
            debug_selector: None,
        }
    }

    /// Name this crumb for `debug_bounds` lookups. The name is built only in debug
    /// builds with `test-support`, like [`gpui::InteractiveElement::debug_selector`].
    pub fn debug_selector(mut self, selector: impl FnOnce() -> String + 'static) -> Self {
        self.debug_selector = Some(Box::new(selector));
        self
    }

    /// Show a tooltip on hover — for a crumb whose label is truncated and
    /// whose full text the user still needs, matching
    /// [`crate::button::Button::tooltip`].
    pub fn tooltip(mut self, tooltip: impl Into<SharedString>) -> Self {
        self.tooltip = Some(tooltip.into());
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Rc::new(on_click));
        self
    }

    fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// For internal use only.
    fn is_last(mut self, is_last: bool) -> Self {
        self.is_last = is_last;
        self
    }
}

impl Styled for BreadcrumbItem {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl From<&'static str> for BreadcrumbItem {
    fn from(value: &'static str) -> Self {
        Self::new(value)
    }
}

impl From<String> for BreadcrumbItem {
    fn from(value: String) -> Self {
        Self::new(value)
    }
}

impl From<SharedString> for BreadcrumbItem {
    fn from(value: SharedString) -> Self {
        Self::new(value)
    }
}

impl RenderOnce for BreadcrumbItem {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let aria_label = self.label.clone();
        // Keep the tooltip target at the label's width even when the item fills
        // a row. Flex also anchors the tooltip's measurement canvas at the
        // label's origin; a block target places it after the text line.
        let label = div()
            .id("label")
            .flex()
            .min_w_0()
            .child(div().flex_1().min_w_0().child(self.label))
            .when_some(self.tooltip, |this, tooltip| {
                this.managed_tooltip(move |window, cx| {
                    Tooltip::new(tooltip.clone())
                        .overlay_anchored()
                        .build(window, cx)
                })
            });

        div()
            .id(self.id)
            .role(if self.on_click.is_some() && !self.disabled {
                Role::Link
            } else {
                Role::ListItem
            })
            .flex()
            .aria_label(aria_label)
            .when_some(self.debug_selector, |this, selector| {
                this.debug_selector(selector)
            })
            .child(label)
            .text_color(cx.theme().muted_foreground)
            .when(self.is_last, |this| this.text_color(cx.theme().foreground))
            .when(self.disabled, |this| {
                this.text_color(cx.theme().muted_foreground)
            })
            .refine_style(&self.style)
            .when(!self.disabled, |this| {
                this.when_some(self.on_click, |this, on_click| {
                    // Hover feedback lives here rather than at the call site:
                    // `BreadcrumbItem` implements `Styled` but not
                    // `InteractiveElement`, so a caller cannot supply one. Runs
                    // after `refine_style`, so a call site can still override
                    // the REST color without losing the hover.
                    this.cursor_pointer()
                        .hover(|s| s.text_color(cx.theme().foreground).underline())
                        .on_click(move |event, window, cx| {
                            on_click(event, window, cx);
                        })
                })
            })
            .a11y_disabled(self.disabled)
    }
}

impl Breadcrumb {
    /// Create a new breadcrumb.
    ///
    /// The breadcrumb's id defaults to this call site, which is unique wherever
    /// one line builds one breadcrumb. See [`Breadcrumb::id`] for breadcrumbs
    /// built in a loop.
    #[track_caller]
    pub fn new() -> Self {
        Self {
            id: ElementId::CodeLocation(*Location::caller()),
            items: Vec::new(),
            style: StyleRefinement::default(),
        }
    }

    /// Set the breadcrumb's element id, replacing the default taken from where
    /// [`Breadcrumb::new`] was called.
    ///
    /// Pass one where a single `Breadcrumb::new` renders several breadcrumbs as
    /// siblings, such as in a loop: they share the default id, so assistive
    /// technology gets only the first of them, and GPUI's debug builds panic on
    /// the duplicate while it is connected.
    pub fn id(mut self, id: impl Into<ElementId>) -> Self {
        self.id = id.into();
        self
    }

    /// Add an [`BreadcrumbItem`] to the breadcrumb.
    pub fn child(mut self, item: impl Into<BreadcrumbItem>) -> Self {
        self.items.push(item.into());
        self
    }

    /// Add multiple [`BreadcrumbItem`] items to the breadcrumb.
    pub fn children(mut self, items: impl IntoIterator<Item = impl Into<BreadcrumbItem>>) -> Self {
        self.items.extend(items.into_iter().map(Into::into));
        self
    }
}

#[derive(IntoElement)]
struct BreadcrumbSeparator;
impl RenderOnce for BreadcrumbSeparator {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        // Points from an item to the next, toward the end edge.
        Icon::new(if LayoutDirection::global(cx).is_rtl() {
            IconName::ChevronLeft
        } else {
            IconName::ChevronRight
        })
        .text_color(cx.theme().muted_foreground)
        .size_3p5()
        .into_any_element()
    }
}

impl Styled for Breadcrumb {
    fn style(&mut self) -> &mut StyleRefinement {
        &mut self.style
    }
}

impl RenderOnce for Breadcrumb {
    fn render(self, _: &mut Window, cx: &mut App) -> impl IntoElement {
        let items_count = self.items.len();

        let mut children = vec![];
        for (ix, item) in self.items.into_iter().enumerate() {
            let is_last = ix == items_count - 1;

            let item = item.id(ix);
            children.push(item.is_last(is_last).into_any_element());
            if !is_last {
                children.push(BreadcrumbSeparator.into_any_element());
            }
        }

        h_flex()
            // A breadcrumb is a navigation aid, so assistive technology
            // should reach it as a navigation landmark rather than an
            // anonymous row of links and list items. A role needs a stateful
            // element, so the row carries the breadcrumb's id.
            .id(self.id)
            .role(Role::Navigation)
            .flex_row_dir(cx)
            .gap_1p5()
            .text_ui(cx)
            .text_color(cx.theme().muted_foreground)
            .refine_style(&self.style)
            .children(children)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::Element as _;

    struct Probe {
        nodes: std::rc::Rc<std::cell::RefCell<Vec<(bool, gpui::accesskit::Node)>>>,
    }

    impl gpui::Render for Probe {
        fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
            let nodes = self.nodes.clone();
            gpui::canvas(
                move |_, window, cx| {
                    let mut nodes = nodes.borrow_mut();
                    nodes.clear();
                    for disabled in [false, true] {
                        let element = BreadcrumbItem::new("Crumb")
                            .disabled(disabled)
                            .render(window, cx)
                            .into_element();
                        let mut node = gpui::accesskit::Node::new(Role::Unknown);
                        element.write_a11y_info(&mut node);
                        nodes.push((disabled, node));
                    }
                },
                |_, _, _, _| {},
            )
        }
    }

    #[gpui::test]
    fn a_disabled_breadcrumb_item_marks_its_node_disabled(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| crate::init(cx));
        let nodes = std::rc::Rc::default();
        let (_, cx) = cx.add_window_view({
            let nodes = std::rc::Rc::clone(&nodes);
            move |_, _| Probe { nodes }
        });
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let nodes = nodes.borrow();
        assert_eq!(nodes.len(), 2);
        for (disabled, node) in nodes.iter() {
            assert_eq!(node.is_disabled(), *disabled, "disabled {disabled}");
        }
    }

    #[gpui::test]
    fn a_breadcrumb_is_a_navigation_landmark(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| crate::init(cx));
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            let element = Breadcrumb::new()
                .child("Home")
                .child("Documents")
                .render(window, cx)
                .into_element();

            assert_eq!(element.a11y_role(), Some(Role::Navigation));
        });
    }

    #[gpui::test]
    fn sibling_breadcrumbs_keep_their_accessibility_nodes(cx: &mut gpui::TestAppContext) {
        struct Harness;

        impl gpui::Render for Harness {
            fn render(&mut self, _: &mut Window, _: &mut gpui::Context<Self>) -> impl IntoElement {
                h_flex()
                    .child(Breadcrumb::new().child("Home").child("Documents"))
                    .child(Breadcrumb::new().child("Home").child("Downloads"))
            }
        }

        cx.update(crate::init);
        let (_, cx) = cx.add_window_view(|_, _| Harness);
        cx.simulate_accessibility_activation();
        cx.update(|window, cx| window.draw(cx).clear(cx));

        let tree = cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("the accessibility tree is captured");
        let tree: serde_json::Value = serde_json::from_str(&tree).expect("tree json parses");
        let landmarks = tree["nodes"]
            .as_object()
            .expect("nodes")
            .values()
            .filter(|node| node["aria"]["role"] == "Navigation")
            .count();
        assert_eq!(
            landmarks, 2,
            "each breadcrumb keeps its own navigation node"
        );
    }

    #[gpui::test]
    fn a_breadcrumb_item_exposes_its_label(cx: &mut gpui::TestAppContext) {
        cx.update(|cx| crate::init(cx));
        let window = cx.add_empty_window();
        window.update(|window, cx| {
            let mut node = gpui::accesskit::Node::new(Role::Unknown);
            BreadcrumbItem::new("Documents")
                .render(window, cx)
                .into_element()
                .write_a11y_info(&mut node);

            assert_eq!(node.label(), Some("Documents"));
        });
    }
}
