use super::*;
use crate::{
    Root,
    group_box::GroupBoxVariant,
    setting::{SettingField, SettingGroup, SettingItem, SettingSection, SettingSubPage},
};
use gpui::{
    Context, KeyBinding, KeyDownEvent, KeyUpEvent, Keystroke, Modifiers, MouseButton, Render,
    ScrollDelta, ScrollEvent, TestAppContext, VisualTestContext, actions, point, size,
};
use std::time::Duration;

actions!(settings_test, [Dismiss]);

struct SettingsHost {
    pages: Vec<SettingPage>,
    state: Option<Entity<SettingsState>>,
    /// Escape presses that reached the host, like an enclosing dialog's.
    dismissed: usize,
}

impl Render for SettingsHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = Settings::new("search-test")
            .pages(self.pages.clone())
            .default_selected_index(SelectIndex {
                page_ix: 1,
                group_ix: None,
            })
            .render(window, cx)
            .into_any_element();
        self.state = Some(window.use_keyed_state("search-test", cx, |_, _| unreachable!()));
        div()
            .size_full()
            .key_context("SettingsHost")
            .on_action(cx.listener(|this, _: &Dismiss, _, _| this.dismissed += 1))
            .child(settings)
    }
}

fn item(keyword: &'static str) -> SettingItem {
    item_with_height(keyword, 80.)
}

fn item_with_height(keyword: &'static str, height: f32) -> SettingItem {
    SettingItem::render(move |options, _, _| {
        let selector = format!(
            "setting-{}-{}-{}",
            options.page_ix(),
            options.group_ix(),
            options.item_ix()
        );
        div()
            .h(px(height))
            .child("Setting")
            .debug_selector(move || selector)
    })
    .keywords([keyword])
}

fn setup(cx: &mut TestAppContext) -> (Entity<SettingsHost>, &mut VisualTestContext) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
        cx.bind_keys([KeyBinding::new("escape", Dismiss, Some("SettingsHost"))]);
    });
    let pages = vec![
        SettingPage::new("General").group(SettingGroup::new().item(item("language"))),
        SettingPage::new("Appearance").default_open(true).groups([
            SettingGroup::new().item(item("unrelated")),
            SettingGroup::new()
                .title("Colors")
                .item(item("theme colors")),
            SettingGroup::new()
                .title("Fonts")
                .items([item("unrelated"), item("theme font")]),
        ]),
        SettingPage::new("Editor").group(SettingGroup::new().item(item("theme editor"))),
    ];
    let mut host = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let view = cx.new(|_| SettingsHost {
            pages,
            state: None,
            dismissed: 0,
        });
        host = Some(view.clone());
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    (host.unwrap(), cx)
}

fn draw(cx: &mut VisualTestContext) {
    cx.run_until_parked();
    cx.update(|window, cx| window.draw(cx).clear(cx));
}

fn search(host: &Entity<SettingsHost>, query: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| {
        let input = host
            .read(cx)
            .state
            .as_ref()
            .unwrap()
            .read(cx)
            .search_input
            .clone();
        input.update(cx, |input, cx| input.set_value(query, window, cx));
    });
    draw(cx);
}

fn selection(host: &Entity<SettingsHost>, cx: &mut VisualTestContext) -> (usize, Option<usize>) {
    cx.update(|_, cx| {
        let selected = host
            .read(cx)
            .state
            .as_ref()
            .unwrap()
            .read(cx)
            .selected_index;
        (selected.page_ix, selected.group_ix)
    })
}

/// A point inside the second row of the fixture's sidebar.
const SECOND_SIDEBAR_ROW: f32 = 100.;

fn click_nav(y: f32, cx: &mut VisualTestContext) {
    // Fixed-size fixture with a 16px rem; click the label area, away from carets.
    cx.simulate_click(point(px(50.), px(y)), Default::default());
    draw(cx);
}

#[gpui::test]
fn search_preserves_the_page_and_clicks_use_original_indices(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    // The old numeric index is still in range, but would point to Editor.
    search(&host, "theme", cx);
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("setting-1-1-0").is_some());
    assert!(cx.debug_bounds("setting-2-0-0").is_none());

    // Only Appearance matches; the old implementation renders a blank page.
    search(&host, "font", cx);
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("setting-1-2-1").is_some());

    // Select Editor from the compressed result list, then clear the query.
    search(&host, "theme", cx);
    click_nav(156., cx);
    assert_eq!(selection(&host, cx), (2, None));
    search(&host, "", cx);
    assert_eq!(selection(&host, cx), (2, None));
    assert!(cx.debug_bounds("setting-2-0-0").is_some());

    // The current page disappears: choose the first matching page.
    search(&host, "font", cx);
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("setting-1-2-1").is_some());
    search(&host, "no matching setting", cx);
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("setting-1-2-1").is_none());
    assert!(cx.debug_bounds("settings-no-results").is_some());
    search(&host, "", cx);
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("settings-no-results").is_none());
}

#[gpui::test]
fn the_shown_pages_title_folds_and_unfolds_its_groups(cx: &mut TestAppContext) {
    // Row centers: General 68, Appearance 104, then its Colors 136 and Fonts
    // 168 and Editor 204, or Editor 140 while Appearance is folded.
    let (host, cx) = setup(cx);
    assert_eq!(selection(&host, cx), (1, None));

    // Appearance is on display, so its title folds it: Editor moves up.
    click_nav(104., cx);
    assert_eq!(selection(&host, cx), (1, None));
    click_nav(140., cx);
    assert_eq!(selection(&host, cx), (2, None));

    // Going to a folded page opens it.
    click_nav(104., cx);
    assert_eq!(selection(&host, cx), (1, None));
    click_nav(136., cx);
    assert_eq!(selection(&host, cx), (1, Some(1)));

    // Going to an open page keeps it open.
    click_nav(204., cx);
    assert_eq!(selection(&host, cx), (2, None));
    click_nav(104., cx);
    assert_eq!(selection(&host, cx), (1, None));
    click_nav(168., cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));

    // With one of its groups selected, the title folds and unfolds it too.
    click_nav(104., cx);
    click_nav(140., cx);
    assert_eq!(selection(&host, cx), (2, None));
    click_nav(104., cx);
    click_nav(104., cx);
    click_nav(104., cx);
    click_nav(136., cx);
    assert_eq!(selection(&host, cx), (1, Some(1)));
}

#[gpui::test]
fn escape_clears_the_search_and_passes_through_when_empty(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    let input = cx.update(|_, cx| {
        host.read(cx)
            .state
            .as_ref()
            .unwrap()
            .read(cx)
            .search_input
            .clone()
    });
    cx.update(|window, cx| input.update(cx, |input, cx| input.focus(window, cx)));
    draw(cx);
    cx.simulate_input("font");
    draw(cx);
    assert!(cx.debug_bounds("setting-1-1-0").is_none());

    // A query is cleared, and the host does not see the Escape.
    cx.simulate_keystrokes("escape");
    draw(cx);
    assert_eq!(cx.update(|_, cx| input.read(cx).value()), "");
    assert!(cx.debug_bounds("setting-1-1-0").is_some());
    assert_eq!(cx.update(|_, cx| host.read(cx).dismissed), 0);

    // An empty query leaves Escape to the host.
    cx.simulate_keystrokes("escape");
    assert_eq!(cx.update(|_, cx| host.read(cx).dismissed), 1);
}

#[gpui::test]
fn scrolling_marks_the_group_at_the_top(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages[1].groups[1].items = vec![item_with_height("theme colors", 900.)];
            cx.notify();
        });
    });
    draw(cx);
    assert_eq!(selection(&host, cx), (1, None));

    let scroll = |delta: f32, cx: &mut VisualTestContext| {
        cx.simulate_event(ScrollEvent {
            position: point(px(600.), px(400.)),
            delta: ScrollDelta::Pixels(point(px(0.), px(delta))),
            ..Default::default()
        });
        draw(cx);
    };
    // Past the untitled first group, Colors reaches the top.
    scroll(-200., cx);
    assert_eq!(selection(&host, cx), (1, Some(1)));
    // At the end of the list, the last group is marked.
    scroll(-2000., cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));
    // Back at the top, the untitled group marks the page itself.
    scroll(4000., cx);
    assert_eq!(selection(&host, cx), (1, None));
}

#[gpui::test]
fn empty_search_keeps_input_editable_and_restores_selected_page(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    let input = cx.update(|window, cx| {
        let input = host
            .read(cx)
            .state
            .as_ref()
            .unwrap()
            .read(cx)
            .search_input
            .clone();
        input.update(cx, |input, cx| input.focus(window, cx));
        input
    });
    draw(cx);
    assert!(cx.debug_bounds("settings-no-results").is_none());

    cx.simulate_input("no matching setting");
    draw(cx);
    assert!(cx.debug_bounds("settings-no-results").is_some());
    assert!(cx.debug_bounds("setting-1-2-1").is_none());
    assert_eq!(selection(&host, cx), (1, None));
    cx.update(|window, cx| {
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
    });

    // Continue typing without refocusing while the empty state is visible.
    cx.simulate_input("x");
    draw(cx);
    cx.update(|window, cx| {
        assert_eq!(input.read(cx).value(), "no matching settingx");
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
    });
    assert!(cx.debug_bounds("settings-no-results").is_some());

    #[cfg(target_os = "macos")]
    cx.simulate_keystrokes("cmd-a backspace");
    #[cfg(not(target_os = "macos"))]
    cx.simulate_keystrokes("ctrl-a backspace");
    draw(cx);
    cx.update(|window, cx| {
        assert!(input.read(cx).value().is_empty());
        assert!(input.read(cx).focus_handle(cx).is_focused(window));
    });
    assert!(cx.debug_bounds("settings-no-results").is_none());
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("setting-1-2-1").is_some());
}

#[gpui::test]
fn search_preserves_group_and_item_identity(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    // Make the target group require scrolling, with an unnamed group before it.
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages[1].groups[1].items = vec![item_with_height("theme colors", 450.)];
            cx.notify();
        });
    });
    draw(cx);
    click_nav(156., cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));
    search(&host, "theme", cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));
    assert!(cx.debug_bounds("setting-1-2-1").is_some());
    assert!(cx.debug_bounds("setting-1-2-0").is_none());
    // Click Fonts after the leading page/group/item have been filtered out.
    click_nav(120., cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));
    let target = cx.debug_bounds("setting-1-2-1").unwrap();
    assert!(target.top() >= px(0.) && target.bottom() <= px(700.));
    search(&host, "font", cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));
    search(&host, "", cx);
    assert_eq!(selection(&host, cx), (1, Some(2)));
    search(&host, "colors", cx);
    assert_eq!(selection(&host, cx), (1, None));
    assert!(cx.debug_bounds("setting-1-1-0").is_some());
}

#[gpui::test]
fn search_placeholder_follows_the_locale_and_keeps_the_page(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    let (state, input) = cx.update(|_, cx| {
        let state = host.read(cx).state.clone().unwrap();
        let input = state.read(cx).search_input.clone();
        (state, input)
    });

    // The locale is process-wide and tests run in parallel, so stand in for a
    // switch with a state that was created under another locale.
    cx.update(|window, cx| {
        state.update(cx, |state, _| {
            state.selected_index = SelectIndex {
                page_ix: 2,
                group_ix: None,
            };
        });
        input.update(cx, |input, cx| {
            let placeholder = t!("Settings.search_placeholder", locale = "zh-CN");
            input.set_placeholder(placeholder, window, cx);
        });
        // As an application does after `set_locale`.
        window.refresh();
    });
    draw(cx);

    cx.update(|_, cx| {
        let placeholder = input.read(cx).presentation().placeholder().clone();
        assert_eq!(placeholder, &*t!("Settings.search_placeholder"));
    });
    assert_eq!(selection(&host, cx), (2, None));
}

#[gpui::test]
fn footer_follows_group_search_visibility(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages[1].groups[2] = host.pages[1].groups[2].clone().footer(|_, _| {
                div()
                    .child("Changes apply to this device only.")
                    .debug_selector(|| "font-footer".into())
            });
            cx.notify();
        });
    });
    search(&host, "font", cx);
    assert!(cx.debug_bounds("setting-1-2-1").is_some());
    assert!(cx.debug_bounds("font-footer").is_some());

    // Footer copy does not independently make a group match the query.
    search(&host, "colors", cx);
    assert!(cx.debug_bounds("setting-1-1-0").is_some());
    assert!(cx.debug_bounds("font-footer").is_none());

    search(&host, "font", cx);
    assert!(cx.debug_bounds("font-footer").is_some());
    assert_eq!(selection(&host, cx), (1, None));
}

#[gpui::test]
fn resetting_search_results_leaves_hidden_settings_unchanged(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};

    let (_, cx) = setup(cx);
    let visible = Rc::new(Cell::new(false));
    let hidden = Rc::new(Cell::new(true));
    let resettable_item = |keyword, dirty: &Rc<Cell<bool>>| {
        let read = dirty.clone();
        let reset = dirty.clone();
        item(keyword).on_reset(move |_| read.get(), move |_, _| reset.set(false))
    };
    let group = SettingGroup::new().items([
        resettable_item("theme", &visible),
        resettable_item("hidden", &hidden),
    ]);
    cx.update(|window, cx| {
        assert!(!group.is_resettable("theme", cx));
        visible.set(true);
        assert!(group.is_resettable("theme", cx));
        group.reset("theme", window, cx);
    });
    assert!(!visible.get());
    assert!(hidden.get());
}

#[gpui::test]
fn custom_page_content_replaces_the_page_and_restores_overview_scroll(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};

    let (host, cx) = setup(cx);
    let detail = Rc::new(Cell::new(false));
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            let detail = detail.clone();
            host.pages[1] = SettingPage::new("Appearance")
                .sidebar_groups_visible({
                    let detail = detail.clone();
                    move |_| !detail.get()
                })
                .title_suffix(|_, _| {
                    div()
                        .child("Overview")
                        .debug_selector(|| "overview-title".into())
                })
                .groups([
                    SettingGroup::new().item(item_with_height("theme", 900.)),
                    SettingGroup::new()
                        .title("Colors")
                        .item(item_with_height("theme", 900.)),
                    SettingGroup::new()
                        .title("Fonts")
                        .item(item_with_height("theme", 900.)),
                ])
                .content(move |options, _, _| {
                    assert_eq!(options.page_ix(), 1);
                    detail.get().then(|| {
                        let detail = detail.clone();
                        div()
                            .size_full()
                            .debug_selector(|| "detail-page".into())
                            .child(
                                crate::button::Button::new("back")
                                    .label("Back")
                                    .on_click(move |_, window, _| {
                                        detail.set(false);
                                        window.refresh();
                                    })
                                    .debug_selector(|| "back-overview".into()),
                            )
                    })
                });
            cx.notify();
        });
    });
    draw(cx);
    click_nav(156., cx);
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(500.), px(300.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-70.))),
        ..Default::default()
    });
    draw(cx);
    let before = cx.debug_bounds("setting-1-2-0").unwrap();
    assert!(
        before.top() < px(70.),
        "fixture is scrolled inside the final group"
    );

    detail.set(true);
    cx.update(|window, _| window.refresh());
    draw(cx);
    let page = cx
        .debug_bounds("detail-page")
        .expect("custom content replaces the page");
    assert_eq!(page.top(), px(0.));
    assert!(page.left() > px(0.), "sidebar keeps its own region");
    assert!(cx.debug_bounds("overview-title").is_none());
    assert!(cx.debug_bounds("setting-1-2-0").is_none());
    // Keep the original list state alive across multiple detail frames.
    cx.update(|window, _| window.refresh());
    draw(cx);
    let back = cx.debug_bounds("back-overview").unwrap();
    cx.simulate_click(back.center(), Default::default());
    draw(cx);
    assert!(cx.debug_bounds("detail-page").is_none());
    assert_eq!(cx.debug_bounds("setting-1-2-0").unwrap(), before);
    click_nav(156., cx);
    assert_eq!(
        selection(&host, cx),
        (1, Some(2)),
        "selected group links reopen on Back"
    );
    cx.simulate_event(gpui::ScrollEvent {
        position: point(px(500.), px(300.)),
        delta: gpui::ScrollDelta::Pixels(point(px(0.), px(-70.))),
        ..Default::default()
    });
    draw(cx);

    detail.set(true);
    cx.update(|window, _| window.refresh());
    draw(cx);
    click_nav(60., cx);
    assert_eq!(selection(&host, cx), (0, None));
    assert!(cx.debug_bounds("setting-0-0-0").is_some());
    assert!(cx.debug_bounds("detail-page").is_none());
    click_nav(92., cx);
    let back = cx.debug_bounds("back-overview").unwrap();
    cx.simulate_click(back.center(), Default::default());
    draw(cx);
    assert_eq!(
        cx.debug_bounds("setting-1-2-0").unwrap(),
        before,
        "sidebar excursions retain the overview position too"
    );
}

#[gpui::test]
fn custom_content_hides_irrelevant_group_links_and_search_reveals_matching_settings(
    cx: &mut TestAppContext,
) {
    let (host, cx) = setup(cx);
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages[1] = host.pages[1]
                .clone()
                .sidebar_groups_visible(|_| false)
                .content(|_, _, _| Some(div().size_full().debug_selector(|| "detail-page".into())));
            cx.notify();
        });
    });
    draw(cx);
    assert!(cx.debug_bounds("detail-page").is_some());
    // Editor follows Appearance directly; its hidden overview groups cannot
    // change the selected group or its retained scroll behind the detail page.
    click_nav(124., cx);
    assert_eq!(selection(&host, cx), (2, None));
    click_nav(92., cx);
    assert!(cx.debug_bounds("detail-page").is_some());
    search(&host, "font", cx);
    assert!(cx.debug_bounds("detail-page").is_none());
    assert!(cx.debug_bounds("setting-1-2-1").is_some());
    search(&host, "", cx);
    assert!(cx.debug_bounds("detail-page").is_some());
}

struct VariantHost {
    pages: Vec<SettingPage>,
    outline: bool,
}

impl Render for VariantHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let mut settings = Settings::new("variant-test").pages(self.pages.clone());
        if self.outline {
            settings = settings.with_group_variant(GroupBoxVariant::Outline);
        }
        div()
            .size_full()
            .child(settings.render(window, cx).into_any_element())
    }
}

fn variant_pages(override_first_group: bool) -> Vec<SettingPage> {
    let first = if override_first_group {
        SettingGroup::new().variant(GroupBoxVariant::Normal)
    } else {
        SettingGroup::new()
    };
    vec![SettingPage::new("General").groups([
        first.item(item("plain")),
        SettingGroup::new().item(item("outlined")),
    ])]
}

#[gpui::test]
fn group_variant_overrides_the_settings_default(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
    });

    let open_window = |pages, outline, cx: &mut TestAppContext| {
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| VariantHost { pages, outline });
            Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(700.)));
        draw(cx);
        (
            cx.debug_bounds("setting-0-0-0").unwrap(),
            cx.debug_bounds("setting-0-1-0").unwrap(),
        )
    };

    // Baseline: no global variant, so both groups present their items directly.
    let (baseline_first, baseline_second) = open_window(variant_pages(false), false, cx);
    // A global Outline default with the first group overriding back to Normal.
    let (overridden_first, inherited_second) = open_window(variant_pages(true), true, cx);

    // The override presents the group exactly like the settings-level default.
    assert_eq!(
        f64::from(overridden_first.top() - baseline_first.top()),
        0.,
        "the overridden group must lose the global Outline chrome"
    );
    // A group without the override keeps the global Outline chrome:
    // a 1px border and 16px padding above its items.
    assert_eq!(
        f64::from(inherited_second.top() - baseline_second.top()),
        17.,
        "groups without an override must keep the settings-level variant"
    );
}

/// Settings with the divider colour set apart from every other, with or
/// without a handle appearance of the caller's own.
struct HandleHost {
    own_handle: bool,
}

const TEST_DIVIDER: u32 = 0xFF0001;

impl Render for HandleHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let settings = Settings::new("handle-test")
            .page(SettingPage::new("General").group(SettingGroup::new()));
        let settings = if self.own_handle {
            settings.handle_appearance(std::rc::Rc::new(|_, _, _| {
                Some(
                    div()
                        .w(px(1.))
                        .h_full()
                        .debug_selector(|| "own-handle".into())
                        .into_any_element(),
                )
            }))
        } else {
            settings
        };
        div()
            .size_full()
            .child(settings.render(window, cx).into_any_element())
    }
}

#[gpui::test]
fn the_split_handle_is_the_callers_when_it_gives_one(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).divider = gpui::rgb(TEST_DIVIDER).into();
    });
    // Whether a full-height line in the divider colour was painted, and
    // whether the caller's own handle was drawn.
    let mut open_window = |own_handle: bool| {
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| HandleHost { own_handle });
            Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(700.)));
        draw(cx);
        let divider: gpui::Hsla = gpui::rgb(TEST_DIVIDER).into();
        let hairline = cx.update(|window, _| {
            let tall = 600. * window.scale_factor();
            window
                .painted_quads()
                .iter()
                .any(|quad| quad.background == divider.into() && quad.bounds.size.height.0 > tall)
        });
        (hairline, cx.debug_bounds("own-handle").is_some())
    };

    assert_eq!(
        open_window(false),
        (true, false),
        "the design system's divider rests as a hairline"
    );
    assert_eq!(
        open_window(true),
        (false, true),
        "the caller's handle is drawn and no hairline with it"
    );
}

struct ContainerHost {
    /// Space the page's container keeps to itself on the page's leading side.
    page_inset: Pixels,
}

impl Render for ContainerHost {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        let page_inset = self.page_inset;
        let reports_layout = SettingItem::render(|options, _, _| {
            let selector = match options.layout() {
                Axis::Vertical => "item-stacked",
                Axis::Horizontal => "item-inline",
            };
            div()
                .h(px(40.))
                .child("Setting")
                .debug_selector(move || selector.into())
        });
        let settings = Settings::new("container-test")
            .page(SettingPage::new("General").group(SettingGroup::new().item(reports_layout)))
            .sidebar_container(|sidebar, _, _| {
                div()
                    .size_full()
                    .debug_selector(|| "sidebar-container".into())
                    .child(sidebar)
                    .into_any_element()
            })
            .page_container(move |page, _, _| {
                div()
                    .size_full()
                    .pl(page_inset)
                    .debug_selector(|| "page-container".into())
                    .child(page)
                    .into_any_element()
            });
        div()
            .size_full()
            .child(settings.render(window, cx).into_any_element())
    }
}

#[gpui::test]
fn pane_containers_fill_their_panels_and_the_page_stacks_by_its_own_width(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
    });
    let open_window = |page_inset: f32, cx: &mut TestAppContext| {
        let (_, cx) = cx.add_window_view(|window, cx| {
            let view = cx.new(|_| ContainerHost {
                page_inset: px(page_inset),
            });
            Root::new(view, window, cx)
        });
        cx.simulate_resize(size(px(1000.), px(700.)));
        draw(cx);
        let sidebar = cx.debug_bounds("sidebar-container").unwrap();
        let page = cx.debug_bounds("page-container").unwrap();
        // Each container is its whole panel: together they cover the window,
        // meeting where the sidebar ends.
        assert_eq!(f64::from(sidebar.left()), 0.);
        assert!(sidebar.size.width >= px(160.) && sidebar.size.width <= px(360.));
        assert_eq!(page.left(), sidebar.right());
        assert_eq!(f64::from(page.right()), 1000.);
        assert_eq!(f64::from(sidebar.size.height), 700.);
        assert_eq!(f64::from(page.size.height), 700.);
        (
            page,
            cx.debug_bounds("item-inline"),
            cx.debug_bounds("item-stacked"),
        )
    };

    // The container leaves the page its whole panel, at least 640px wide:
    // fields sit beside their labels.
    let (_, inline, stacked) = open_window(0., cx);
    assert!(inline.is_some() && stacked.is_none());
    // The same panel, but the container keeps 400px of it: the page has at
    // most 440px, under the stacked layout's limit, so its items stack. The
    // panel alone is still wide enough for the inline layout.
    let (page, inline, stacked) = open_window(400., cx);
    assert!(page.size.width > STACKED_LAYOUT_MAX_WIDTH);
    assert!(inline.is_none());
    let stacked = stacked.expect("the item stacks");
    assert!(stacked.left() >= page.left() + px(400.));
}

#[gpui::test]
fn selecting_a_group_from_another_page_scrolls_to_it(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    // Push Fonts below the viewport.
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages[1].groups[1].items = vec![item_with_height("theme colors", 900.)];
            cx.notify();
        });
    });
    draw(cx);
    let select = |page_ix, group_ix: Option<usize>, cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let state = host.read(cx).state.clone().unwrap();
            state.update(cx, |state, cx| {
                state.set_selected_index(SelectIndex { page_ix, group_ix }, cx)
            });
        });
        draw(cx);
    };

    // Returning to a specific group must honor the jump, not the retained top.
    select(0, None, cx);
    select(1, Some(2), cx);
    let target = cx.debug_bounds("setting-1-2-1").unwrap();
    assert!(target.top() >= px(0.) && target.bottom() <= px(700.));
}

#[gpui::test]
fn retained_settings_groups_remeasure_after_typography_changes(cx: &mut TestAppContext) {
    use crate::{StyledTypography as _, TextSize, Theme, UiTypography};
    use gpui::rems;

    let (host, cx) = setup(cx);
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages[1].groups =
                vec![SettingGroup::new().item(SettingItem::render(|_, _, cx| {
                    crate::v_flex().w(px(160.)).children([
                        div()
                            .text_ui(cx)
                            .child("Retained setting text with several words 世界")
                            .debug_selector(|| "live-setting-text".into()),
                        div()
                            .text_size(px(13.))
                            .child("Explicit text with several words 世界")
                            .debug_selector(|| "explicit-setting-text".into()),
                    ])
                }))];
            cx.notify();
        });
    });
    let mut heights = Vec::new();
    for font_size in [13., 24., 13.] {
        cx.update(|window, cx| {
            Theme::update(cx, |theme| {
                theme.set_ui_typography(
                    UiTypography::default().with_size(TextSize::Default, rems(font_size / 16.)),
                )
            });
            window.refresh();
        });
        draw(cx);
        let live = cx.debug_bounds("live-setting-text").unwrap();
        let explicit = cx.debug_bounds("explicit-setting-text").unwrap();
        heights.push((live.size.height, explicit.size.height, explicit.top()));
        cx.update(|window, _| assert_eq!(window.rem_size(), px(16.)));
    }
    assert!(
        heights[1].0 > heights[0].0,
        "retained wrapped text must grow"
    );
    assert!(
        heights[1].2 > heights[0].2,
        "the following content must move with the new height"
    );
    assert_eq!(
        heights[0].1, heights[1].1,
        "explicit text size remains authoritative"
    );
    assert_eq!(heights[0], heights[2]);
}

struct SubPageHost {
    navigation: Entity<SettingsNavigation>,
    search: Entity<InputState>,
    pages: Vec<SettingPage>,
}

impl Render for SubPageHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            Settings::new("sub-page-test")
                .navigation(&self.navigation)
                .search_input(&self.search)
                .pages(self.pages.clone()),
        )
    }
}

fn marked(selector: &'static str, keyword: &'static str) -> SettingItem {
    SettingItem::render(move |_, _, _| {
        div()
            .h(px(40.))
            .child("Setting")
            .debug_selector(move || selector.to_string())
    })
    .keywords([keyword])
}

fn provider_page() -> SettingSubPage {
    SettingSubPage::new("Provider")
        .group(SettingGroup::new().item(marked("inside-sub-page", "api key")))
}

fn sub_page_setup(
    cx: &mut TestAppContext,
) -> (
    Entity<SettingsNavigation>,
    Entity<InputState>,
    &mut VisualTestContext,
) {
    let (_, navigation, search, cx) = sub_page_host(cx);
    (navigation, search, cx)
}

fn sub_page_host(
    cx: &mut TestAppContext,
) -> (
    Entity<SubPageHost>,
    Entity<SettingsNavigation>,
    Entity<InputState>,
    &mut VisualTestContext,
) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
    });
    let pages = vec![
        SettingPage::new("General").group(SettingGroup::new().title("Providers").items([
            marked("on-parent-page", "language"),
            SettingItem::sub_page("Provider", provider_page()),
        ])),
        SettingPage::new("Editor").group(SettingGroup::new().item(marked("other-page", "theme"))),
    ];
    let mut handles = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let navigation = cx.new(|_| SettingsNavigation::new());
        let search = cx.new(|cx| InputState::new(window, cx));
        let view = cx.new(|_| SubPageHost {
            navigation: navigation.clone(),
            search: search.clone(),
            pages,
        });
        handles = Some((view.clone(), navigation, search));
        Root::new(view, window, cx)
    });
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    let (host, navigation, search) = handles.unwrap();
    (host, navigation, search, cx)
}

fn depth(navigation: &Entity<SettingsNavigation>, cx: &mut VisualTestContext) -> usize {
    cx.update(|_, cx| navigation.read(cx).depth())
}

fn click(selector: &'static str, cx: &mut VisualTestContext) {
    let target = cx.debug_bounds(selector).unwrap();
    cx.simulate_click(target.center(), Default::default());
    draw(cx);
}

fn press_enter(cx: &mut VisualTestContext) {
    let keystroke = Keystroke::parse("enter").unwrap();
    cx.simulate_event(KeyDownEvent {
        keystroke: keystroke.clone(),
        is_held: false,
        prefer_character_input: false,
    });
    cx.simulate_event(KeyUpEvent { keystroke });
    draw(cx);
}

fn type_search(input: &Entity<InputState>, query: &str, cx: &mut VisualTestContext) {
    cx.update(|window, cx| input.update(cx, |input, cx| input.set_value(query, window, cx)));
    draw(cx);
}

#[gpui::test]
fn a_link_opens_its_sub_page_and_back_returns_to_the_page(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());

    click("setting-sub-page-link-Provider", cx);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
    assert!(cx.debug_bounds("on-parent-page").is_none());

    click("setting-sub-page-back", cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());
}

#[gpui::test]
fn going_back_returns_keyboard_focus_to_the_link_that_opened_the_page(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    let options = RenderOptions::new()
        .with_page_ix(0)
        .with_group_ix(0)
        .with_item_ix(1);
    let link = cx.update(|_, cx| navigation.update(cx, |nav, cx| nav.link_focus(&options, cx)));
    cx.update(|window, cx| window.focus(&link, cx));
    draw(cx);
    press_enter(cx);
    assert_eq!(
        depth(&navigation, cx),
        1,
        "Enter on the link opens the page"
    );
    assert!(!cx.update(|window, _| link.is_focused(window)));

    click("setting-sub-page-back", cx);
    assert!(cx.update(|window, _| link.is_focused(window)));

    // The link was not drawn while covered; it must really hold focus again.
    press_enter(cx);
    assert_eq!(depth(&navigation, cx), 1, "Enter still activates the link");
}

#[gpui::test]
fn search_finds_a_link_through_what_its_sub_page_contains(cx: &mut TestAppContext) {
    let (_, search, cx) = sub_page_setup(cx);
    type_search(&search, "api key", cx);
    assert!(cx.debug_bounds("setting-sub-page-link-Provider").is_some());
    assert!(cx.debug_bounds("on-parent-page").is_none());
    type_search(&search, "no such setting", cx);
    assert!(cx.debug_bounds("setting-sub-page-link-Provider").is_none());
}

#[gpui::test]
fn search_shows_results_over_an_open_sub_page_and_clearing_restores_it(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);

    type_search(&search, "language", cx);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());
    assert_eq!(depth(&navigation, cx), 1);

    type_search(&search, "", cx);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
}

#[gpui::test]
fn leaving_the_page_closes_its_sub_pages(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    assert_eq!(depth(&navigation, cx), 1);

    // Only Editor matches, so the selection moves there.
    type_search(&search, "theme", cx);
    assert_eq!(depth(&navigation, cx), 0);
    type_search(&search, "", cx);
    assert!(cx.debug_bounds("other-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());
}

#[gpui::test]
fn clicking_the_sidebar_closes_sub_pages(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    assert_eq!(depth(&navigation, cx), 1);

    click_nav(SECOND_SIDEBAR_ROW, cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("other-page").is_some());
}

#[gpui::test]
fn popping_to_a_depth_keeps_the_pages_below_it(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    let nested = SettingSubPage::new("Model")
        .group(SettingGroup::new().item(marked("inside-nested-page", "model")));
    cx.update(|window, cx| {
        navigation.update(cx, |nav, cx| {
            nav.push(provider_page(), window, cx);
            nav.push(nested, window, cx);
        })
    });
    draw(cx);
    assert_eq!(depth(&navigation, cx), 2);
    assert!(cx.debug_bounds("inside-nested-page").is_some());

    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.pop_to(1, window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
    assert!(cx.debug_bounds("inside-nested-page").is_none());
}

#[gpui::test]
fn opening_a_link_from_search_results_ends_the_search_and_shows_the_page(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    type_search(&search, "api key", cx);
    click("setting-sub-page-link-Provider", cx);

    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.update(|_, cx| search.read(cx).value().is_empty()));
    assert!(cx.debug_bounds("inside-sub-page").is_some());
}

#[gpui::test]
fn an_open_sub_page_follows_the_page_as_it_is_rebuilt(cx: &mut TestAppContext) {
    let (host, navigation, _, cx) = sub_page_host(cx);
    click("setting-sub-page-link-Provider", cx);
    assert!(cx.debug_bounds("inside-sub-page").is_some());

    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            let rebuilt = SettingSubPage::new("Provider")
                .group(SettingGroup::new().item(marked("rebuilt-sub-page", "api key")));
            host.pages[0] =
                SettingPage::new("General").group(SettingGroup::new().title("Providers").items([
                    marked("on-parent-page", "language"),
                    SettingItem::sub_page("Provider", rebuilt),
                ]));
            cx.notify();
        });
    });
    draw(cx);

    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("rebuilt-sub-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());
}

fn block_leaves(
    navigation: &Entity<SettingsNavigation>,
    seen: std::rc::Rc<std::cell::RefCell<Vec<usize>>>,
    cx: &mut VisualTestContext,
) {
    cx.update(|_, cx| {
        navigation.update(cx, |nav, _| {
            nav.set_leave_guard(move |target, _, _| {
                seen.borrow_mut().push(target);
                false
            })
        })
    });
}

fn has_pending_leave(navigation: &Entity<SettingsNavigation>, cx: &mut VisualTestContext) -> bool {
    cx.update(|_, cx| navigation.read(cx).has_pending_leave())
}

#[gpui::test]
fn a_named_link_row_can_be_targeted(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    assert!(cx.debug_bounds("setting-sub-page-link-Provider").is_some());
    click("setting-sub-page-link-Provider", cx);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
}

#[gpui::test]
fn a_blocking_guard_holds_back_until_resumed(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    click("setting-sub-page-back", cx);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
    assert_eq!(*seen.borrow(), vec![0]);
    assert!(has_pending_leave(&navigation, cx));

    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.resume_leave(window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());
    assert!(!has_pending_leave(&navigation, cx));
}

#[gpui::test]
fn cancelling_a_held_leave_keeps_the_page(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    block_leaves(&navigation, Default::default(), cx);

    click("setting-sub-page-back", cx);
    assert!(has_pending_leave(&navigation, cx));
    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.cancel_leave(window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
    assert!(!has_pending_leave(&navigation, cx));
}

#[gpui::test]
fn a_breadcrumb_asks_with_its_target_depth(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    let nested = SettingSubPage::new("Model")
        .group(SettingGroup::new().item(marked("inside-nested-page", "model")));
    cx.update(|window, cx| {
        navigation.update(cx, |nav, cx| {
            nav.push(provider_page(), window, cx);
            nav.push(nested, window, cx);
        })
    });
    draw(cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    click("setting-sub-page-crumb-0", cx);
    assert_eq!(*seen.borrow(), vec![0]);
    assert_eq!(depth(&navigation, cx), 2);
    assert!(cx.debug_bounds("inside-nested-page").is_some());

    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.resume_leave(window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("on-parent-page").is_some());
}

#[gpui::test]
fn an_allowing_guard_and_no_guard_leave_at_once(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen: std::rc::Rc<std::cell::RefCell<Vec<usize>>> = Default::default();
    cx.update(|_, cx| {
        navigation.update(cx, |nav, _| {
            let seen = std::rc::Rc::clone(&seen);
            nav.set_leave_guard(move |target, _, _| {
                seen.borrow_mut().push(target);
                true
            })
        })
    });
    click("setting-sub-page-back", cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert_eq!(*seen.borrow(), vec![0]);
    assert!(!has_pending_leave(&navigation, cx));

    cx.update(|_, cx| navigation.update(cx, |nav, _| nav.clear_leave_guard()));
    click("setting-sub-page-link-Provider", cx);
    click("setting-sub-page-back", cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert_eq!(seen.borrow().len(), 1);
}

#[gpui::test]
fn app_pops_are_not_guarded(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.pop_to(0, window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert!(seen.borrow().is_empty());
}

#[gpui::test]
fn a_page_pushed_in_a_section_shows_that_crumb(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    cx.update(|window, cx| {
        navigation.update(cx, |nav, cx| {
            nav.push_in_section(provider_page(), "Providers", window, cx)
        })
    });
    draw(cx);
    // General, Providers, Provider.
    assert!(cx.debug_bounds("setting-sub-page-crumb-0").is_some());
    assert!(cx.debug_bounds("setting-sub-page-crumb-1").is_some());
    assert!(cx.debug_bounds("setting-sub-page-crumb-2").is_some());
    assert!(cx.debug_bounds("setting-sub-page-crumb-3").is_none());

    click("setting-sub-page-crumb-1", cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("on-parent-page").is_some());
}

fn search_value(input: &Entity<InputState>, cx: &mut VisualTestContext) -> String {
    cx.update(|_, cx| input.read(cx).value().to_string())
}

#[gpui::test]
fn a_blocked_sidebar_click_keeps_the_sub_page_until_resumed(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    click_nav(SECOND_SIDEBAR_ROW, cx);
    assert_eq!(*seen.borrow(), vec![0]);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
    assert!(cx.debug_bounds("other-page").is_none());

    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.resume_leave(window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("other-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());
}

#[gpui::test]
fn a_blocked_search_that_changes_page_reverts_the_query(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    type_search(&search, "theme", cx);
    draw(cx);
    assert_eq!(depth(&navigation, cx), 1);
    assert_eq!(search_value(&search, cx), "");
    assert!(cx.debug_bounds("inside-sub-page").is_some());
    assert!(cx.debug_bounds("other-page").is_none());
    assert_eq!(*seen.borrow(), vec![0]);

    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.resume_leave(window, cx)));
    draw(cx);
    draw(cx);
    assert_eq!(search_value(&search, cx), "theme");
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("other-page").is_some());
    // Resuming does not ask again.
    assert_eq!(*seen.borrow(), vec![0]);
}

#[gpui::test]
fn search_results_over_an_open_page_do_not_ask(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    type_search(&search, "language", cx);
    draw(cx);
    assert!(seen.borrow().is_empty());
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("on-parent-page").is_some());
    assert!(cx.debug_bounds("inside-sub-page").is_none());

    type_search(&search, "", cx);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
}

/// Installs a guard that records the depth each leave would drop to and allows it.
fn allow_leaves(
    navigation: &Entity<SettingsNavigation>,
    seen: std::rc::Rc<std::cell::RefCell<Vec<usize>>>,
    cx: &mut VisualTestContext,
) {
    cx.update(|_, cx| {
        navigation.update(cx, |nav, _| {
            nav.set_leave_guard(move |target, _, _| {
                seen.borrow_mut().push(target);
                true
            })
        })
    });
}

/// A point inside the first row of the sub-page fixture's sidebar.
const FIRST_SIDEBAR_ROW: f32 = 60.;

/// Selects General again and opens its sub-page, from wherever the fixture is.
fn reopen_sub_page(navigation: &Entity<SettingsNavigation>, cx: &mut VisualTestContext) {
    click_nav(FIRST_SIDEBAR_ROW, cx);
    click("setting-sub-page-link-Provider", cx);
    assert_eq!(depth(navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());
}

#[gpui::test]
fn an_allowed_search_keeps_the_caret_and_the_undo_history(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    allow_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    // Nothing matches, so the page stays open and nothing is asked.
    type_search(&search, "thexme", cx);
    assert_eq!(depth(&navigation, cx), 1);
    cx.update(|window, cx| search.update(cx, |input, cx| input.focus(window, cx)));
    draw(cx);

    // Deleting the stray letter makes the query match only Editor.
    cx.simulate_keystrokes("left left backspace");
    draw(cx);
    draw(cx);
    assert_eq!(*seen.borrow(), vec![0]);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("other-page").is_some());
    assert_eq!(search_value(&search, cx), "theme");
    assert_eq!(
        cx.update(|_, cx| search.read(cx).selected_range()),
        3..3,
        "the caret stays where the deletion left it"
    );

    cx.simulate_keystrokes(if cfg!(target_os = "macos") {
        "cmd-z"
    } else {
        "ctrl-z"
    });
    draw(cx);
    assert_eq!(
        search_value(&search, cx),
        "thexme",
        "undo restores the text from before the allowed search"
    );
}

#[gpui::test]
fn an_allowing_guard_and_no_guard_follow_a_breadcrumb_at_once(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    let push_nested = |cx: &mut VisualTestContext| {
        let nested = SettingSubPage::new("Model")
            .group(SettingGroup::new().item(marked("inside-nested-page", "model")));
        cx.update(|window, cx| {
            navigation.update(cx, |nav, cx| {
                nav.pop_to(0, window, cx);
                nav.push(provider_page(), window, cx);
                nav.push(nested, window, cx);
            })
        });
        draw(cx);
        assert_eq!(depth(&navigation, cx), 2);
        assert!(cx.debug_bounds("inside-nested-page").is_some());
    };
    let seen: std::rc::Rc<std::cell::RefCell<Vec<usize>>> = Default::default();
    allow_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    for guarded in [true, false] {
        push_nested(cx);
        // General, Provider, Model: the Provider crumb drops to depth 1.
        click("setting-sub-page-crumb-1", cx);
        assert_eq!(depth(&navigation, cx), 1);
        assert!(cx.debug_bounds("inside-sub-page").is_some());
        assert!(cx.debug_bounds("inside-nested-page").is_none());
        assert!(!has_pending_leave(&navigation, cx));
        assert_eq!(*seen.borrow(), vec![1], "guarded: {guarded}");

        cx.update(|_, cx| navigation.update(cx, |nav, _| nav.clear_leave_guard()));
    }
}

#[gpui::test]
fn an_allowing_guard_and_no_guard_follow_a_sidebar_click_at_once(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen: std::rc::Rc<std::cell::RefCell<Vec<usize>>> = Default::default();
    allow_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    for guarded in [true, false] {
        click_nav(SECOND_SIDEBAR_ROW, cx);
        assert_eq!(depth(&navigation, cx), 0);
        assert!(cx.debug_bounds("other-page").is_some());
        assert!(cx.debug_bounds("inside-sub-page").is_none());
        assert!(!has_pending_leave(&navigation, cx));
        assert_eq!(*seen.borrow(), vec![0], "guarded: {guarded}");

        cx.update(|_, cx| navigation.update(cx, |nav, _| nav.clear_leave_guard()));
        reopen_sub_page(&navigation, cx);
    }
}

#[gpui::test]
fn an_allowing_guard_and_no_guard_follow_a_page_changing_search_at_once(cx: &mut TestAppContext) {
    let (navigation, search, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen: std::rc::Rc<std::cell::RefCell<Vec<usize>>> = Default::default();
    allow_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    for guarded in [true, false] {
        // Only Editor matches, so the selection moves there.
        type_search(&search, "theme", cx);
        draw(cx);
        assert_eq!(search_value(&search, cx), "theme");
        assert_eq!(depth(&navigation, cx), 0);
        assert!(cx.debug_bounds("other-page").is_some());
        assert!(cx.debug_bounds("inside-sub-page").is_none());
        assert!(!has_pending_leave(&navigation, cx));
        assert_eq!(*seen.borrow(), vec![0], "guarded: {guarded}");

        cx.update(|_, cx| navigation.update(cx, |nav, _| nav.clear_leave_guard()));
        type_search(&search, "", cx);
        reopen_sub_page(&navigation, cx);
    }
}

#[gpui::test]
fn a_second_held_leave_replaces_the_first(cx: &mut TestAppContext) {
    let (navigation, _, cx) = sub_page_setup(cx);
    click("setting-sub-page-link-Provider", cx);
    let seen = Default::default();
    block_leaves(&navigation, std::rc::Rc::clone(&seen), cx);

    click("setting-sub-page-back", cx);
    assert!(has_pending_leave(&navigation, cx));
    click_nav(SECOND_SIDEBAR_ROW, cx);
    assert_eq!(*seen.borrow(), vec![0, 0]);
    assert_eq!(depth(&navigation, cx), 1);
    assert!(cx.debug_bounds("inside-sub-page").is_some());

    // Back alone would show General; the held sidebar click shows Editor.
    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.resume_leave(window, cx)));
    draw(cx);
    assert_eq!(depth(&navigation, cx), 0);
    assert!(cx.debug_bounds("other-page").is_some());
    assert!(cx.debug_bounds("on-parent-page").is_none());
    assert!(!has_pending_leave(&navigation, cx));

    // Only one leave was held: resuming again does nothing.
    cx.update(|window, cx| navigation.update(cx, |nav, cx| nav.resume_leave(window, cx)));
    draw(cx);
    assert!(cx.debug_bounds("other-page").is_some());
}

/// Settings driven by a state the host owns, as an application would.
struct StateHost {
    pages: Vec<SettingPage>,
    state: Entity<SettingsState>,
}

impl Render for StateHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        div().size_full().child(
            Settings::new("state-test")
                .state(&self.state)
                .pages(self.pages.clone()),
        )
    }
}

#[gpui::test]
fn an_application_state_selects_searches_and_reads_the_page(cx: &mut TestAppContext) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
    });
    let pages = vec![
        SettingPage::new("General").group(SettingGroup::new().item(item("language"))),
        SettingPage::new("Appearance").groups([
            SettingGroup::new().item(item_with_height("unrelated", 900.)),
            SettingGroup::new().title("Fonts").item(item("theme font")),
        ]),
        SettingPage::new("Editor").group(SettingGroup::new().item(item("theme editor"))),
    ];
    let mut state = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let settings = cx.new(|cx| SettingsState::new(window, cx));
        state = Some(settings.clone());
        let view = cx.new(|_| StateHost {
            pages,
            state: settings,
        });
        Root::new(view, window, cx)
    });
    let state = state.unwrap();
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    let selected = |cx: &mut VisualTestContext| cx.update(|_, cx| state.read(cx).selected_index());
    assert_eq!(selected(cx), SelectIndex::default());
    assert!(cx.debug_bounds("setting-0-0-0").is_some());

    // Open a page at a group below the fold, after the settings were shown.
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_selected_index(
                SelectIndex {
                    page_ix: 1,
                    group_ix: Some(1),
                },
                cx,
            )
        })
    });
    draw(cx);
    let fonts = cx.debug_bounds("setting-1-1-0").unwrap();
    assert!(fonts.top() >= px(0.) && fonts.bottom() <= px(700.));

    // A search from outside filters as typing would, and the page on display
    // is read back from the state.
    cx.update(|window, cx| state.update(cx, |state, cx| state.set_query("editor", window, cx)));
    draw(cx);
    assert!(cx.debug_bounds("setting-2-0-0").is_some());
    assert_eq!(
        selected(cx),
        SelectIndex {
            page_ix: 2,
            group_ix: None,
        }
    );
    let query = cx.update(|_, cx| state.read(cx).search_input.read(cx).value());
    assert_eq!(query, "editor");

    // Its focus handle is the search box's, to type in it at once.
    cx.update(|window, cx| {
        let handle = state.focus_handle(cx);
        window.focus(&handle, cx);
        let input = state.read(cx).search_input.read(cx).focus_handle(cx);
        assert!(input.is_focused(window));
    });
}

#[gpui::test]
fn sections_head_the_pages_after_them_and_hide_without_results(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let page = |keyword| SettingPage::new(keyword).group(SettingGroup::new().item(item(keyword)));
    let settings = Settings::new("sections-test")
        .page(page("general"))
        .section(SettingSection::new("Editor").pages([page("font"), page("theme")]))
        .section(SettingSection::new("Empty"))
        .section(SettingSection::new("Network").page(page("proxy")))
        .page(page("about"));
    let sections = |query: &str, cx: &mut TestAppContext| {
        cx.update(|cx| settings.sidebar_sections(&SettingsFilter::new(&settings.pages, query, cx)))
    };

    // Pages outside a section have no heading; an empty section is never
    // shown.
    assert_eq!(
        sections("", cx),
        vec![
            (None, vec![0]),
            (Some(0), vec![1, 2]),
            (Some(2), vec![3]),
            (None, vec![4])
        ]
    );
    // A heading stays while one of its pages matches, by its original index.
    assert_eq!(sections("theme", cx), vec![(Some(0), vec![2])]);
    assert_eq!(sections("proxy", cx), vec![(Some(2), vec![3])]);
}

/// Settings with sections, as [`StateHost`] without them.
struct SectionsHost {
    state: Entity<SettingsState>,
}

impl Render for SectionsHost {
    fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
        let page =
            |keyword| SettingPage::new(keyword).group(SettingGroup::new().item(item(keyword)));
        div().size_full().child(
            Settings::new("sections-keyboard-test")
                .state(&self.state)
                .page(page("general"))
                .section(SettingSection::new("Editor").pages([page("font"), page("theme")])),
        )
    }
}

#[gpui::test]
fn the_arrow_keys_move_across_the_sidebar_sections(cx: &mut TestAppContext) {
    cx.update(crate::init);
    let mut state = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|cx| SectionsHost {
            state: cx.new(|cx| SettingsState::new(window, cx)),
        });
        state = Some(host.read(cx).state.clone());
        Root::new(host, window, cx)
    });
    let state = state.unwrap();
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);
    cx.update(|window, cx| {
        let handle = state.focus_handle(cx);
        window.focus(&handle, cx);
    });
    draw(cx);

    // From the search box, one Tab reaches the pages, and the arrow keys
    // move on from the page outside a section to the pages in it.
    let page_after = |keys: &[&str], cx: &mut VisualTestContext| {
        for keys in keys {
            cx.simulate_keystrokes(keys);
            draw(cx);
        }
        cx.update(|_, cx| state.read(cx).selected_index().page_ix)
    };
    assert_eq!(page_after(&["tab", "down", "enter"], cx), 1);
    assert_eq!(page_after(&["end", "enter"], cx), 2);
    assert_eq!(page_after(&["home", "enter"], cx), 0);
}

#[gpui::test]
fn the_state_observer_follows_the_search_box(cx: &mut TestAppContext) {
    use std::{cell::Cell, rc::Rc};

    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
    });
    let pages = vec![
        SettingPage::new("General").group(SettingGroup::new().item(item("language"))),
        SettingPage::new("Editor").group(SettingGroup::new().item(item("theme editor"))),
    ];
    let mut state = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let settings = cx.new(|cx| SettingsState::new(window, cx));
        state = Some(settings.clone());
        let view = cx.new(|_| StateHost {
            pages,
            state: settings,
        });
        Root::new(view, window, cx)
    });
    let state = state.unwrap();
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);

    let notified = Rc::new(Cell::new(0));
    let _observation = cx.update(|_, cx| {
        let notified = notified.clone();
        cx.observe(&state, move |_, _| notified.set(notified.get() + 1))
    });

    // Typing notifies the state, and the state reads back what was typed. The
    // query keeps the General page, so the frame that follows does not move the
    // selection and cannot be the source of the notification.
    cx.update(|window, cx| {
        let handle = state.read(cx).search_input.read(cx).focus_handle(cx);
        window.focus(&handle, cx);
    });
    notified.set(0);
    cx.simulate_input("language");
    assert!(notified.get() > 0);
    assert_eq!(cx.update(|_, cx| state.read(cx).query(cx)), "language");

    // A query set from outside notifies the observer too, as `set_value` emits
    // no change event of its own.
    notified.set(0);
    cx.update(|window, cx| state.update(cx, |state, cx| state.set_query("theme", window, cx)));
    assert!(notified.get() > 0);
    assert_eq!(cx.update(|_, cx| state.read(cx).query(cx)), "theme");
}

/// Settings sized from their first frame, so a reveal asked for before it
/// is laid out at the size the test measures.
fn open_state_host(
    pages: Vec<SettingPage>,
    reveal_at_creation: Option<&'static str>,
    cx: &mut TestAppContext,
) -> (
    Entity<StateHost>,
    Entity<SettingsState>,
    &'static mut VisualTestContext,
) {
    cx.update(|cx| {
        crate::init(cx);
        crate::Theme::global_mut(cx).font_size = px(16.);
    });
    let mut host = None;
    let window = cx.open_window(size(px(1000.), px(700.)), |window, cx| {
        let state = cx.new(|cx| SettingsState::new(window, cx));
        if let Some(id) = reveal_at_creation {
            state.update(cx, |state, cx| state.reveal_item(id, cx));
        }
        let view = cx.new(|_| StateHost { pages, state });
        host = Some(view.clone());
        Root::new(view, window, cx)
    });
    let host = host.unwrap();
    let cx = VisualTestContext::from_window(window.into(), cx).into_mut();
    let state = cx.update(|_, cx| host.read(cx).state.clone());
    // The hold of a revealed item's tint counts only while it is active.
    cx.update(|window, _| window.activate_window());
    draw(cx);
    (host, state, cx)
}

/// Delivers the frame the window asked for, if any, and returns how many
/// requests it carried.
fn next_frame(cx: &mut VisualTestContext) -> usize {
    let requests = cx.update(|window, cx| window.simulate_next_frame(cx));
    draw(cx);
    requests
}

fn reveal(state: &Entity<SettingsState>, id: &'static str, cx: &mut VisualTestContext) {
    cx.update(|_, cx| state.update(cx, |state, cx| state.reveal_item(id, cx)));
    draw(cx);
    next_frame(cx);
}

fn is_in_view(selector: &'static str, cx: &mut VisualTestContext) -> bool {
    cx.debug_bounds(selector)
        .is_some_and(|bounds| bounds.top() >= px(0.) && bounds.bottom() <= px(700.))
}

fn reveal_pages() -> Vec<SettingPage> {
    vec![
        SettingPage::new("General")
            .group(SettingGroup::new().item(item("language").id("language"))),
        SettingPage::new("Appearance").groups([
            SettingGroup::new().item(item("intro")),
            // Scrolling to the group leaves the font size below the fold.
            SettingGroup::new().title("Fonts").items([
                item_with_height("font family", 900.).id("font-family"),
                item("font size").id("font-size"),
            ]),
        ]),
        SettingPage::new("Editor")
            .group(SettingGroup::new().item(item("theme editor").id("editor-theme"))),
    ]
}

#[gpui::test]
fn revealing_an_item_shows_its_page_and_scrolls_it_into_view(cx: &mut TestAppContext) {
    // Asked for before the settings were ever drawn.
    let (_, state, cx) = open_state_host(reveal_pages(), Some("font-size"), cx);
    next_frame(cx);
    let selected = |cx: &mut VisualTestContext| {
        let selected = cx.update(|_, cx| state.read(cx).selected_index());
        (selected.page_ix, selected.group_ix)
    };
    assert_eq!(selected(cx), (1, Some(1)));
    assert!(is_in_view("setting-1-1-1", cx));

    // An item in an untitled group marks its page.
    reveal(&state, "language", cx);
    assert_eq!(selected(cx), (0, None));
    assert!(is_in_view("setting-0-0-0", cx));

    // A search that hides the item is cleared.
    cx.update(|window, cx| state.update(cx, |state, cx| state.set_query("editor", window, cx)));
    draw(cx);
    assert_eq!(selected(cx), (2, None));
    reveal(&state, "font-size", cx);
    assert_eq!(cx.update(|_, cx| state.read(cx).query(cx)), "");
    assert_eq!(selected(cx), (1, Some(1)));
    assert!(is_in_view("setting-1-1-1", cx));

    // One it leaves shown is kept.
    cx.update(|window, cx| state.update(cx, |state, cx| state.set_query("editor", window, cx)));
    draw(cx);
    reveal(&state, "editor-theme", cx);
    assert_eq!(cx.update(|_, cx| state.read(cx).query(cx)), "editor");
    assert_eq!(selected(cx), (2, None));
}

#[gpui::test]
fn revealing_an_unknown_id_changes_nothing(cx: &mut TestAppContext) {
    let (_, state, cx) = open_state_host(reveal_pages(), None, cx);
    cx.update(|window, cx| state.update(cx, |state, cx| state.set_query("font", window, cx)));
    draw(cx);
    let before = cx.update(|_, cx| state.read(cx).selected_index());

    cx.update(|_, cx| state.update(cx, |state, cx| state.reveal_item("missing", cx)));
    draw(cx);
    assert_eq!(cx.update(|_, cx| state.read(cx).selected_index()), before);
    assert_eq!(cx.update(|_, cx| state.read(cx).query(cx)), "font");
    assert!(cx.update(|_, cx| state.read(cx).revealed.is_none()));
    assert_eq!(next_frame(cx), 0);
}

#[cfg(debug_assertions)]
#[gpui::test]
#[should_panic(expected = "more than one setting item has the id")]
fn a_duplicate_id_is_caught_in_debug_builds(cx: &mut TestAppContext) {
    let mut pages = reveal_pages();
    pages.push(
        SettingPage::new("Advanced").group(SettingGroup::new().item(item("dup").id("language"))),
    );
    let (_, state, cx) = open_state_host(pages, None, cx);
    reveal(&state, "language", cx);
}

/// Records the identity of the keyed state an item's element holds.
#[derive(IntoElement)]
struct IdentityProbe {
    name: &'static str,
    seen: std::rc::Rc<std::cell::RefCell<Vec<(&'static str, gpui::EntityId)>>>,
}

impl RenderOnce for IdentityProbe {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let state = window.use_keyed_state("identity", cx, |_, _| ());
        self.seen.borrow_mut().push((self.name, state.entity_id()));
        div()
            .h(px(80.))
            .child(self.name)
            .debug_selector(move || self.name.into())
    }
}

#[gpui::test]
fn an_id_follows_its_item_when_a_sibling_is_added_before_it(cx: &mut TestAppContext) {
    use std::{cell::RefCell, rc::Rc};

    let seen = Rc::new(RefCell::new(Vec::new()));
    let probe = |name: &'static str| {
        let seen = seen.clone();
        SettingItem::render(move |_, _, _| IdentityProbe {
            name,
            seen: seen.clone(),
        })
    };
    let pages = |extra: bool| {
        let items = extra
            .then(|| probe("added").keywords(["added"]))
            .into_iter()
            .chain([
                probe("plain"),
                probe("keyed").id("keyed"),
                // Long enough to push a later item below the fold.
                item_with_height("tall", 900.),
                probe("target").id("target"),
            ]);
        vec![SettingPage::new("General").group(SettingGroup::new().items(items))]
    };
    let identity = |name: &str| {
        seen.borrow()
            .iter()
            .rev()
            .find(|(seen, _)| *seen == name)
            .map(|(_, id)| *id)
            .unwrap()
    };

    let (host, state, cx) = open_state_host(pages(false), None, cx);
    let (plain, keyed) = (identity("plain"), identity("keyed"));

    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages = pages(true);
            cx.notify();
        })
    });
    draw(cx);
    // Without an id, an item is still keyed by its position: the added item
    // takes the state the first item had.
    assert_eq!(identity("added"), plain);
    assert_ne!(identity("plain"), plain);
    assert_eq!(identity("keyed"), keyed);

    reveal(&state, "target", cx);
    assert!(is_in_view("target", cx));
}

/// The tints painted at full strength. A rounded quad is painted in pieces
/// that share its bounds, so count the bounds.
fn painted_tints(cx: &mut VisualTestContext) -> usize {
    cx.update(|window, cx| {
        let tint: gpui::Background = cx.theme().selection.into();
        let mut bounds = window
            .painted_quads()
            .into_iter()
            .filter(|quad| quad.background == tint)
            .map(|quad| quad.bounds)
            .collect::<Vec<_>>();
        bounds.dedup();
        bounds.len()
    })
}

fn reveal_state(state: &Entity<SettingsState>, cx: &mut VisualTestContext) -> Option<bool> {
    cx.update(|_, cx| state.read(cx).revealed.as_ref().map(|item| item.fading))
}

/// Plays the tint's fade-in to its end.
fn fade_in(cx: &mut VisualTestContext) {
    let duration = cx.update(|_, cx| cx.theme().motion.duration_normal);
    cx.executor().advance_clock(duration);
    draw(cx);
    next_frame(cx);
}

#[gpui::test]
fn the_tint_fades_in_holds_without_frames_and_fades_out(cx: &mut TestAppContext) {
    let (_, state, cx) = open_state_host(reveal_pages(), None, cx);
    // Settles the scrollbar the reveal shows. The fade moves nothing, so it
    // still plays.
    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert_eq!(painted_tints(cx), 0);

    reveal(&state, "font-size", cx);
    assert_eq!(painted_tints(cx), 0, "the tint fades in");
    fade_in(cx);
    assert_eq!(painted_tints(cx), 1);
    // The tint holds without drawing.
    assert_eq!(next_frame(cx), 0);

    // Counted from the reveal, which the fade-in follows.
    let hold = crate::setting::reveal::HIGHLIGHT_MAX_HOLD
        - cx.update(|_, cx| cx.theme().motion.duration_normal);
    cx.executor().advance_clock(hold - Duration::from_millis(1));
    draw(cx);
    assert_eq!(reveal_state(&state, cx), Some(false));
    assert_eq!(next_frame(cx), 0);

    cx.executor().advance_clock(Duration::from_millis(1));
    draw(cx);
    assert_eq!(reveal_state(&state, cx), Some(true));
    let fade = cx.update(|_, cx| cx.theme().motion.duration_slow);
    cx.executor().advance_clock(fade / 2);
    assert!(next_frame(cx) > 0, "the tint fades");
    assert_eq!(painted_tints(cx), 0);

    // Revealed again while it fades, the tint turns back.
    reveal(&state, "font-size", cx);
    assert_eq!(reveal_state(&state, cx), Some(false));
    fade_in(cx);
    assert_eq!(painted_tints(cx), 1);

    cx.update(|_, cx| state.update(cx, |state, cx| state.fade_highlight(cx)));
    cx.executor().advance_clock(fade);
    draw(cx);
    next_frame(cx);
    assert_eq!(reveal_state(&state, cx), None);
    assert_eq!(next_frame(cx), 0);
}

#[gpui::test]
fn the_hold_starts_when_the_window_is_active(cx: &mut TestAppContext) {
    let (_, state, cx) = open_state_host(reveal_pages(), None, cx);
    cx.update(|_, cx| cx.set_reduce_motion(true));
    assert!(cx.update(|window, _| window.is_window_active()));
    cx.deactivate_window();
    assert!(!cx.update(|window, _| window.is_window_active()));

    reveal(&state, "font-size", cx);
    fade_in(cx);
    cx.executor()
        .advance_clock(crate::setting::reveal::HIGHLIGHT_MAX_HOLD * 3);
    draw(cx);
    assert_eq!(reveal_state(&state, cx), Some(false));
    assert_eq!(painted_tints(cx), 1);
    assert_eq!(next_frame(cx), 0);

    cx.update(|window, _| window.activate_window());
    draw(cx);
    cx.executor()
        .advance_clock(crate::setting::reveal::HIGHLIGHT_MAX_HOLD - Duration::from_millis(1));
    draw(cx);
    assert_eq!(reveal_state(&state, cx), Some(false));
    cx.executor().advance_clock(Duration::from_millis(1));
    draw(cx);
    assert_eq!(reveal_state(&state, cx), Some(true));
}

#[gpui::test]
fn working_in_the_settings_ends_the_hold(cx: &mut TestAppContext) {
    let (_, state, cx) = open_state_host(reveal_pages(), None, cx);
    let at = point(px(600.), px(300.));
    let interactions: [Box<dyn Fn(&mut VisualTestContext)>; 3] = [
        Box::new(move |cx| cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none())),
        Box::new(move |cx| {
            cx.simulate_event(ScrollEvent {
                position: at,
                delta: ScrollDelta::Pixels(point(px(0.), px(-20.))),
                ..Default::default()
            })
        }),
        Box::new({
            let state = state.clone();
            move |cx| {
                cx.update(|window, cx| window.focus(&state.focus_handle(cx), cx));
                cx.simulate_keystrokes("a");
            }
        }),
    ];
    for interact in interactions {
        reveal(&state, "font-size", cx);
        fade_in(cx);
        assert_eq!(reveal_state(&state, cx), Some(false));
        interact(cx);
        draw(cx);
        assert_eq!(reveal_state(&state, cx), Some(true));
        let fade = cx.update(|_, cx| cx.theme().motion.duration_slow);
        cx.executor().advance_clock(fade);
        draw(cx);
        assert_eq!(reveal_state(&state, cx), None);
    }
}

#[gpui::test]
fn a_reveal_is_announced(cx: &mut TestAppContext) {
    let titled = |title: &'static str, id: &'static str| {
        SettingItem::new(title, SettingField::switch(|_| false, |_, _| {})).id(id)
    };
    let pages = vec![
        SettingPage::new("General").group(SettingGroup::new().item(titled("Language", "language"))),
        SettingPage::new("Appearance").group(SettingGroup::new().title("Fonts").items([
            titled("Line Height", "line-height"),
            item("custom").id("custom"),
        ])),
    ];
    let (_, state, cx) = open_state_host(pages, None, cx);
    // The announcement is drawn for assistive technology, so connect one:
    // without it the element is skipped and there is nothing to read.
    cx.simulate_accessibility_activation();
    draw(cx);
    let announcement = |cx: &mut VisualTestContext| {
        cx.debug_bounds("settings-reveal-announcement").map(|_| {
            cx.update(|_, cx| {
                state
                    .read(cx)
                    .revealed
                    .as_ref()
                    .unwrap()
                    .announcement
                    .clone()
            })
        })
    };
    assert_eq!(announcement(cx), None);

    reveal(&state, "line-height", cx);
    assert_eq!(announcement(cx).as_deref(), Some("Line Height"));
    // A custom item has no title of its own.
    reveal(&state, "custom", cx);
    assert_eq!(announcement(cx).as_deref(), Some("Fonts"));
}

#[cfg(feature = "test-support")]
fn folded_page_pages() -> Vec<SettingPage> {
    vec![
        SettingPage::new("General").group(SettingGroup::new().item(item("language"))),
        SettingPage::new("Appearance").group(SettingGroup::new().item(item("theme"))),
        SettingPage::new("Editor").groups([
            SettingGroup::new().title("Fonts").item(item("font")),
            SettingGroup::new().title("Tabs").item(item("tab size")),
            SettingGroup::new()
                .title("Cursor")
                .item(item("cursor style").id("cursor-style")),
        ]),
    ]
}

/// A sidebar row by its label: whether it is expanded and selected, or
/// `None` while it is not drawn.
#[cfg(feature = "test-support")]
fn sidebar_row(
    label: &str,
    cx: &mut VisualTestContext,
) -> Option<(Option<bool>, Option<bool>, gpui::Bounds<Pixels>)> {
    cx.update(|window, _| {
        gpui_base::test_support::find_all(window, &[], &"sidebar-item".into())
            .into_iter()
            .find(|row| row.label() == Some(label))
            .map(|row| (row.expanded(), row.selected(), row.bounds()))
    })
}

#[cfg(feature = "test-support")]
#[gpui::test]
fn the_sidebar_unfolds_the_page_the_state_goes_to(cx: &mut TestAppContext) {
    let (host, state, cx) = open_state_host(folded_page_pages(), None, cx);
    let expanded = |label, cx: &mut VisualTestContext| sidebar_row(label, cx).map(|row| row.0);
    let selected = |label, cx: &mut VisualTestContext| sidebar_row(label, cx).map(|row| row.1);
    assert_eq!(expanded("Editor", cx), Some(Some(false)));
    assert_eq!(selected("Tabs", cx), None);

    // Going to a group of a folded page shows the group as selected.
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_selected_index(
                SelectIndex {
                    page_ix: 2,
                    group_ix: Some(1),
                },
                cx,
            )
        })
    });
    draw(cx);
    assert_eq!(expanded("Editor", cx), Some(Some(true)));
    assert_eq!(selected("Tabs", cx), Some(Some(true)));

    // The user folds the page on display, and it stays folded.
    let (_, _, bounds) = sidebar_row("Editor", cx).unwrap();
    cx.simulate_click(
        point(bounds.left() + px(16.), bounds.center().y),
        Default::default(),
    );
    draw(cx);
    assert_eq!(expanded("Editor", cx), Some(Some(false)));
    for _ in 0..2 {
        cx.update(|_, cx| host.update(cx, |_, cx| cx.notify()));
        draw(cx);
    }
    assert_eq!(expanded("Editor", cx), Some(Some(false)));
    assert_eq!(selected("Editor", cx), Some(Some(true)));

    // Revealing an item on it from another page unfolds it again.
    cx.update(|_, cx| {
        state.update(cx, |state, cx| {
            state.set_selected_index(SelectIndex::default(), cx)
        })
    });
    draw(cx);
    reveal(&state, "cursor-style", cx);
    assert_eq!(
        cx.update(|_, cx| state.read(cx).selected_index()),
        SelectIndex {
            page_ix: 2,
            group_ix: Some(2),
        }
    );
    assert_eq!(expanded("Editor", cx), Some(Some(true)));
    assert_eq!(selected("Cursor", cx), Some(Some(true)));
}

#[cfg(feature = "test-support")]
#[gpui::test]
fn a_reveal_before_the_first_frame_unfolds_its_page(cx: &mut TestAppContext) {
    let (_, _, cx) = open_state_host(folded_page_pages(), Some("cursor-style"), cx);
    next_frame(cx);
    assert_eq!(sidebar_row("Editor", cx).map(|row| row.0), Some(Some(true)));
    assert_eq!(sidebar_row("Cursor", cx).map(|row| row.1), Some(Some(true)));
}

#[gpui::test]
fn searchable_false_leaves_out_the_search_field(cx: &mut TestAppContext) {
    struct Host(bool);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            Settings::new("settings").searchable(self.0).pages([
                SettingPage::new("General").group(SettingGroup::new().item(item("language"))),
                SettingPage::new("Appearance").group(SettingGroup::new().item(item("theme"))),
            ])
        }
    }

    fn text_inputs(searchable: bool, cx: &mut TestAppContext) -> usize {
        let (_, cx) = cx.add_window_view(move |_, _| Host(searchable));
        cx.simulate_accessibility_activation();
        draw(cx);
        let tree = cx
            .update(|window, _| window.debug_a11y_tree_json())
            .expect("the accessibility tree is captured");
        let tree: serde_json::Value = serde_json::from_str(&tree).expect("tree json parses");
        tree["nodes"]
            .as_object()
            .expect("nodes")
            .values()
            .filter(|node| node["aria"]["role"] == "TextInput")
            .count()
    }

    cx.update(crate::init);
    assert_eq!(text_inputs(true, cx), 1);
    assert_eq!(text_inputs(false, cx), 0);
}

#[gpui::test]
fn without_the_search_field_the_state_focuses_the_pages(cx: &mut TestAppContext) {
    struct Host(Entity<SettingsState>);

    impl Render for Host {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            let page =
                |keyword| SettingPage::new(keyword).group(SettingGroup::new().item(item(keyword)));
            div().size_full().child(
                Settings::new("settings")
                    .state(&self.0)
                    .searchable(false)
                    .page(page("general"))
                    .section(SettingSection::new("Editor").pages([page("font"), page("theme")])),
            )
        }
    }

    cx.update(crate::init);
    let mut state = None;
    let (_, cx) = cx.add_window_view(|window, cx| {
        let host = cx.new(|cx| Host(cx.new(|cx| SettingsState::new(window, cx))));
        state = Some(host.read(cx).0.clone());
        Root::new(host, window, cx)
    });
    let state = state.unwrap();
    cx.simulate_resize(size(px(1000.), px(700.)));
    draw(cx);

    // Focusing the state puts the arrow keys on the pages at once, and on the
    // section with the page on display.
    let page_after = |keys: &str, cx: &mut VisualTestContext| {
        cx.update(|window, cx| window.focus(&state.focus_handle(cx), cx));
        draw(cx);
        cx.simulate_keystrokes(keys);
        draw(cx);
        cx.update(|_, cx| state.read(cx).selected_index().page_ix)
    };
    assert_eq!(page_after("down enter", cx), 1);
    assert_eq!(page_after("down enter", cx), 2);
}

#[gpui::test]
fn search_ignores_spaces_around_the_query(cx: &mut TestAppContext) {
    let (host, cx) = setup(cx);
    // A space typed after the word still finds the setting the word finds.
    search(&host, "font ", cx);
    assert!(cx.debug_bounds("setting-1-2-1").is_some());
    assert!(cx.debug_bounds("settings-no-results").is_none());

    search(&host, "  theme", cx);
    assert!(cx.debug_bounds("setting-1-1-0").is_some());
    assert!(cx.debug_bounds("setting-1-2-1").is_some());

    // Spaces alone are no query: every setting shows.
    search(&host, "   ", cx);
    assert!(cx.debug_bounds("setting-1-0-0").is_some());
    assert!(cx.debug_bounds("settings-no-results").is_none());
}

/// The text and number fields at one position keep their input between
/// renders, but write to the setting they show, within its current limits.
#[gpui::test]
fn a_field_writes_to_the_setting_it_shows(cx: &mut TestAppContext) {
    use crate::setting::NumberFieldOptions;

    #[derive(Default)]
    struct Values(std::collections::BTreeMap<&'static str, String>);
    impl gpui::Global for Values {}

    fn value(key: &'static str, cx: &App) -> String {
        cx.global::<Values>()
            .0
            .get(key)
            .cloned()
            .unwrap_or_default()
    }

    let pages = |name: &'static str, size: &'static str, max: f64| {
        let options = NumberFieldOptions {
            min: 0.,
            max,
            ..Default::default()
        };
        vec![
            SettingPage::new("General").group(SettingGroup::new().items([
                SettingItem::new(
                    "Name",
                    SettingField::input(
                        move |cx| value(name, cx).into(),
                        move |value, cx| {
                            cx.global_mut::<Values>().0.insert(name, value.to_string());
                        },
                    ),
                ),
                SettingItem::new(
                    "Size",
                    SettingField::number_input(
                        options,
                        move |cx| value(size, cx).parse().unwrap_or(0.),
                        move |value, cx| {
                            cx.global_mut::<Values>().0.insert(size, value.to_string());
                        },
                    ),
                ),
            ])),
        ]
    };

    cx.update(|cx| cx.set_global(Values::default()));
    let (host, _, cx) = open_state_host(pages("name-a", "size-a", 10.), None, cx);
    cx.update(|_, cx| {
        host.update(cx, |host, cx| {
            host.pages = pages("name-b", "size-b", 100.);
            cx.notify();
        })
    });
    draw(cx);

    for (item, text) in [("item-0", "Ada"), ("item-1", "50")] {
        // The editor is the innermost element of the item.
        let editor = cx.update(|window, _| {
            gpui_base::test_support::snapshots(window)
                .into_iter()
                .filter(|element| element.path().contains(&item.into()))
                .max_by_key(|element| element.path().len())
                .unwrap()
        });
        // The end of the field, so the caret lands after the number shown.
        let bounds = editor.bounds();
        let end = gpui::point(bounds.right() - px(2.), bounds.center().y);
        cx.simulate_click(end, Modifiers::default());
        cx.simulate_input(text);
        draw(cx);
    }
    let values = cx.update(|_, cx| cx.global::<Values>().0.clone());
    assert_eq!(
        values.into_iter().collect::<Vec<_>>(),
        [("name-b", "Ada".to_string()), ("size-b", "50".to_string())]
    );
}
