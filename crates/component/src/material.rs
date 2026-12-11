use gpui::{
    AnyElement, App, Bounds, Corners, Element, ElementId, GlobalElementId, Hsla,
    InspectorElementId, IntoElement, LayoutId, Pixels, Window,
};

use crate::Theme;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MaterialDepth {
    Overlay,
    Panel,
}

pub struct Material {
    id: ElementId,
    depth: MaterialDepth,
    corner_radii: Corners<Pixels>,
    frosted: bool,
    child: AnyElement,
}

#[cfg(test)]
#[derive(Clone, Debug, PartialEq)]
pub(crate) struct PaintedMaterial {
    pub(crate) id: ElementId,
    pub(crate) depth: MaterialDepth,
    pub(crate) bounds: Bounds<Pixels>,
    pub(crate) corner_radii: Corners<Pixels>,
}

#[cfg(test)]
std::thread_local! {
    static PAINTED_MATERIALS: std::cell::RefCell<Vec<PaintedMaterial>> = const {
        std::cell::RefCell::new(Vec::new())
    };
}

#[cfg(test)]
pub(crate) fn clear_painted_materials() {
    PAINTED_MATERIALS.with(|materials| materials.borrow_mut().clear());
}

#[cfg(test)]
pub(crate) fn take_painted_materials() -> Vec<PaintedMaterial> {
    PAINTED_MATERIALS.with(|materials| std::mem::take(&mut *materials.borrow_mut()))
}

impl Material {
    pub fn new(id: impl Into<ElementId>, depth: MaterialDepth, child: impl IntoElement) -> Self {
        Self {
            id: id.into(),
            depth,
            corner_radii: Corners::default(),
            frosted: false,
            child: child.into_any_element(),
        }
    }

    /// Says the child is a popover surface painted with
    /// [`crate::ThemeStyled::popover_material_style`], filling this
    /// Material's box. Where the theme frosts its overlays
    /// ([`Theme::overlay_frosted`]) the Material then puts under it the
    /// platform's blurred material, for a popup shown beyond the window on a
    /// platform that has one, and anywhere else the popover color, opaque.
    ///
    /// The backing does not follow an opacity the child animates: a surface
    /// that fades in shows its box at once.
    pub fn frosted(mut self, frosted: bool) -> Self {
        self.frosted = frosted;
        self
    }

    pub fn corner_radii(mut self, radii: Corners<Pixels>) -> Self {
        self.corner_radii = radii;
        self
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct ResolvedMaterial {
    blur_radius: Pixels,
    /// For a frosted surface: what stands under it where no blurred backdrop
    /// is shown, the popover color made opaque. Without it the surface would
    /// show what is behind it sharp, and its text would sit on that. Only a
    /// frosted surface asks for a blurred backdrop at all.
    backing: Option<Hsla>,
}

fn resolve_material(
    theme: &Theme,
    depth: MaterialDepth,
    frosted: bool,
) -> Option<ResolvedMaterial> {
    theme.glass_active().then(|| match depth {
        MaterialDepth::Overlay => ResolvedMaterial {
            blur_radius: theme.overlay_blur(),
            backing: (frosted && theme.overlay_frosted()).then(|| theme.popover.alpha(1.)),
        },
        MaterialDepth::Panel => ResolvedMaterial {
            blur_radius: theme.panel_blur(),
            backing: None,
        },
    })
}

/// Private one-to-one adapter for the four paint operations Material owns.
///
/// GPUI's test-support API exposes painted quads but not the backdrop a
/// surface is given. Keeping the seam here lets tests record the exact
/// orchestration that [`Element::paint`] delegates to, while the production
/// implementation forwards each operation directly to the same `Window`
/// method or child.
trait MaterialPaintTarget {
    fn paint_layer<R>(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self) -> R) -> R;

    /// Asks for a blurred backdrop under the box and answers whether one
    /// will be shown there.
    fn paint_backdrop_blur(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        blur_radius: Pixels,
    ) -> bool;

    fn paint_backing(&mut self, bounds: Bounds<Pixels>, corner_radii: Corners<Pixels>, color: Hsla);

    fn paint_child(&mut self, child: &mut AnyElement, cx: &mut App);
}

impl MaterialPaintTarget for Window {
    fn paint_layer<R>(&mut self, bounds: Bounds<Pixels>, paint: impl FnOnce(&mut Self) -> R) -> R {
        // GPUI Fast keeps the layer bounds to record scroll layers.
        #[cfg(feature = "gpui-fast")]
        return Window::paint_layer(self, bounds, paint);
        #[cfg(not(feature = "gpui-fast"))]
        {
            let _ = bounds;
            Window::paint_layer(self, paint)
        }
    }

    fn paint_backdrop_blur(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        blur_radius: Pixels,
    ) -> bool {
        // GPUI Fast has no blur of its own scene (that was Neath's addition
        // to the vendored `gpui-pre`). A popup shown beyond the window gets
        // the system's material instead, which has one strength: the radius
        // only says that a blur is wanted.
        let _ = blur_radius;
        #[cfg(feature = "gpui-fast")]
        return Window::paint_popup_material(self, bounds, corner_radii);
        #[cfg(not(feature = "gpui-fast"))]
        {
            let _ = (bounds, corner_radii);
            false
        }
    }

    fn paint_backing(
        &mut self,
        bounds: Bounds<Pixels>,
        corner_radii: Corners<Pixels>,
        color: Hsla,
    ) {
        self.paint_quad(gpui::fill(bounds, color).corner_radii(corner_radii));
    }

    fn paint_child(&mut self, child: &mut AnyElement, cx: &mut App) {
        child.paint(self, cx);
    }
}

impl Material {
    fn paint_resolved<T: MaterialPaintTarget>(
        &mut self,
        bounds: Bounds<Pixels>,
        material: Option<ResolvedMaterial>,
        target: &mut T,
        cx: &mut App,
    ) {
        let Some(material) = material else {
            target.paint_child(&mut self.child, cx);
            return;
        };

        target.paint_layer(bounds, |target| {
            if let Some(backing) = material.backing {
                let blurred = material.blur_radius.as_f32().is_finite()
                    && material.blur_radius != Pixels::ZERO
                    && target.paint_backdrop_blur(bounds, self.corner_radii, material.blur_radius);
                if !blurred {
                    target.paint_backing(bounds, self.corner_radii, backing);
                }
            }
            target.paint_child(&mut self.child, cx);
        });
    }
}

impl Element for Material {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        Some(self.id.clone())
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        (self.child.request_layout(window, cx), ())
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) -> Self::PrepaintState {
        self.child.prepaint(window, cx);
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        #[cfg(test)]
        PAINTED_MATERIALS.with(|materials| {
            materials.borrow_mut().push(PaintedMaterial {
                id: self.id.clone(),
                depth: self.depth,
                bounds,
                corner_radii: self.corner_radii,
            });
        });

        let material = resolve_material(Theme::global(cx), self.depth, self.frosted);
        self.paint_resolved(bounds, material, window, cx);
    }
}

#[cfg(test)]
mod tests {
    use std::{cell::Cell, rc::Rc};

    use gpui::{
        AnyElement, App, Bounds, Corners, Hsla, ParentElement as _, Pixels, Styled as _,
        TestAppContext, canvas, div, hsla, point, px, size,
    };
    use gpui_base::ElementExt as _;

    use crate::{Theme, ThemeConfig, ThemeTranslucencyConfig};

    use super::{Material, MaterialDepth, MaterialPaintTarget, ResolvedMaterial, resolve_material};

    #[derive(Clone, Copy, Debug, PartialEq)]
    enum PaintEvent {
        LayerStarted(Bounds<Pixels>),
        BackdropBlur {
            bounds: Bounds<Pixels>,
            corner_radii: Corners<Pixels>,
            blur_radius: Pixels,
        },
        Backing {
            bounds: Bounds<Pixels>,
            corner_radii: Corners<Pixels>,
            color: Hsla,
        },
        ChildPainted,
        LayerFinished,
    }

    /// Records what a Material paints. `shows_blur` is whether a blurred
    /// backdrop is there when asked for: under a popup beyond the window on
    /// a platform with a material of its own, and nowhere else.
    #[derive(Default)]
    struct RecordingPaintTarget {
        shows_blur: bool,
        events: Vec<PaintEvent>,
    }

    impl MaterialPaintTarget for RecordingPaintTarget {
        fn paint_layer<R>(
            &mut self,
            bounds: Bounds<Pixels>,
            paint: impl FnOnce(&mut Self) -> R,
        ) -> R {
            self.events.push(PaintEvent::LayerStarted(bounds));
            let result = paint(self);
            self.events.push(PaintEvent::LayerFinished);
            result
        }

        fn paint_backdrop_blur(
            &mut self,
            bounds: Bounds<Pixels>,
            corner_radii: Corners<Pixels>,
            blur_radius: Pixels,
        ) -> bool {
            self.events.push(PaintEvent::BackdropBlur {
                bounds,
                corner_radii,
                blur_radius,
            });
            self.shows_blur
        }

        fn paint_backing(
            &mut self,
            bounds: Bounds<Pixels>,
            corner_radii: Corners<Pixels>,
            color: Hsla,
        ) {
            self.events.push(PaintEvent::Backing {
                bounds,
                corner_radii,
                color,
            });
        }

        fn paint_child(&mut self, _: &mut AnyElement, _: &mut App) {
            self.events.push(PaintEvent::ChildPainted);
        }
    }

    fn theme_with_translucency(window: bool, overlay_blur: f32, panel_blur: f32) -> Theme {
        let config = ThemeConfig {
            translucency: ThemeTranslucencyConfig {
                window,
                overlay_blur,
                panel_blur,
            },
            ..ThemeConfig::default()
        };
        let mut theme = Theme::default();
        theme.apply_config(&Rc::new(config));
        theme
    }

    #[gpui::test]
    fn opaque_theme_resolves_no_material_backdrop(_: &mut TestAppContext) {
        let theme = theme_with_translucency(false, 44., 12.);

        for frosted in [false, true] {
            assert!(resolve_material(&theme, MaterialDepth::Overlay, frosted).is_none());
            assert!(resolve_material(&theme, MaterialDepth::Panel, frosted).is_none());
        }
    }

    #[gpui::test]
    fn material_depth_resolves_the_corresponding_theme_radius(_: &mut TestAppContext) {
        let theme = theme_with_translucency(true, 44., 12.);

        assert_eq!(
            resolve_material(&theme, MaterialDepth::Overlay, false)
                .map(|material| material.blur_radius),
            Some(px(44.))
        );
        assert_eq!(
            resolve_material(&theme, MaterialDepth::Panel, false)
                .map(|material| material.blur_radius),
            Some(px(12.))
        );
    }

    #[gpui::test]
    fn active_zero_radius_remains_an_unblurred_material(_: &mut TestAppContext) {
        let theme = theme_with_translucency(true, 0., 12.);

        let material = resolve_material(&theme, MaterialDepth::Overlay, false)
            .expect("active glass must remain distinct from an opaque theme");
        assert_eq!(material.blur_radius, px(0.));
    }

    #[gpui::test]
    fn nonzero_material_paints_expected_blur_before_child(cx: &mut TestAppContext) {
        let bounds = Bounds::new(point(px(13.), px(17.)), size(px(123.), px(47.)));
        let corner_radii = Corners {
            top_left: px(3.),
            top_right: px(5.),
            bottom_right: px(7.),
            bottom_left: px(11.),
        };
        let mut material = Material::new("recorded", MaterialDepth::Overlay, gpui::Empty)
            .corner_radii(corner_radii);
        // A blur that is shown stands under the frosted surface alone: no
        // backing is put between the two.
        let mut target = RecordingPaintTarget {
            shows_blur: true,
            ..Default::default()
        };

        cx.update(|cx| {
            material.paint_resolved(
                bounds,
                Some(ResolvedMaterial {
                    blur_radius: px(44.),
                    backing: Some(backing()),
                }),
                &mut target,
                cx,
            );
        });

        assert_eq!(
            target.events,
            vec![
                PaintEvent::LayerStarted(bounds),
                PaintEvent::BackdropBlur {
                    bounds,
                    corner_radii,
                    blur_radius: px(44.),
                },
                PaintEvent::ChildPainted,
                PaintEvent::LayerFinished,
            ]
        );
    }

    /// Where the blur a frosted surface asks for is not shown, the surface
    /// gets the popover color under it, opaque, in its own shape, before it
    /// paints.
    #[gpui::test]
    fn a_frosted_surface_without_a_blur_gets_an_opaque_backing(cx: &mut TestAppContext) {
        let corner_radii = Corners::all(px(6.));
        let mut material = Material::new("recorded", MaterialDepth::Overlay, gpui::Empty)
            .corner_radii(corner_radii);
        let mut target = RecordingPaintTarget::default();

        cx.update(|cx| {
            material.paint_resolved(
                bounds(),
                Some(ResolvedMaterial {
                    blur_radius: px(44.),
                    backing: Some(backing()),
                }),
                &mut target,
                cx,
            );
        });

        assert_eq!(
            target.events,
            vec![
                PaintEvent::LayerStarted(bounds()),
                PaintEvent::BackdropBlur {
                    bounds: bounds(),
                    corner_radii,
                    blur_radius: px(44.),
                },
                PaintEvent::Backing {
                    bounds: bounds(),
                    corner_radii,
                    color: backing(),
                },
                PaintEvent::ChildPainted,
                PaintEvent::LayerFinished,
            ]
        );
    }

    /// A Material whose child is not a frosted surface (a dialog, a popover
    /// that draws its own shape) asks for no backdrop, whatever the theme's
    /// blur: a blur or a backing in its box would show around the child.
    #[gpui::test]
    fn a_material_that_is_not_frosted_asks_for_no_backdrop(cx: &mut TestAppContext) {
        let mut material = Material::new("recorded", MaterialDepth::Overlay, gpui::Empty);
        let mut target = RecordingPaintTarget {
            shows_blur: true,
            ..Default::default()
        };

        cx.update(|cx| {
            material.paint_resolved(
                bounds(),
                Some(ResolvedMaterial {
                    blur_radius: px(44.),
                    backing: None,
                }),
                &mut target,
                cx,
            );
        });

        assert_eq!(
            target.events,
            vec![
                PaintEvent::LayerStarted(bounds()),
                PaintEvent::ChildPainted,
                PaintEvent::LayerFinished,
            ]
        );
    }

    /// The backing is the popover color made opaque. Only a frosted overlay
    /// surface in a theme that frosts its overlays has one.
    #[gpui::test]
    fn only_a_frosted_surface_in_a_frosted_theme_resolves_a_backing(_: &mut TestAppContext) {
        let backing = |theme: &Theme, depth, frosted| {
            resolve_material(theme, depth, frosted).unwrap().backing
        };

        let frosting = theme_with_translucency(true, 30., 12.);
        assert_eq!(
            backing(&frosting, MaterialDepth::Overlay, true),
            Some(frosting.popover.alpha(1.))
        );
        assert_eq!(backing(&frosting, MaterialDepth::Overlay, false), None);
        assert_eq!(backing(&frosting, MaterialDepth::Panel, true), None);

        let clear = theme_with_translucency(true, 0., 12.);
        assert_eq!(backing(&clear, MaterialDepth::Overlay, true), None);
    }

    /// A frosted surface keeps four fifths of the popover color in a theme
    /// that frosts its overlays, and the popover token as it is anywhere
    /// else; the popover color itself is the theme's in both.
    #[gpui::test]
    fn only_a_frosted_theme_lets_a_popover_surface_through(_: &mut TestAppContext) {
        let solid = theme_with_translucency(false, 30., 0.);
        assert!(!solid.overlay_frosted());
        assert_eq!(solid.overlay_surface(), solid.tokens.popover);

        let glass_without_blur = theme_with_translucency(true, 0., 0.);
        assert!(!glass_without_blur.overlay_frosted());
        assert_eq!(
            glass_without_blur.overlay_surface(),
            glass_without_blur.tokens.popover
        );

        let frosting = theme_with_translucency(true, 30., 0.);
        assert!(frosting.overlay_frosted());
        assert_eq!(frosting.popover, solid.popover);
        assert_eq!(frosting.popover.a, 1.);
        assert_eq!(
            frosting.overlay_surface(),
            frosting.popover.opacity(0.8).into()
        );
    }

    #[gpui::test]
    fn opaque_material_bypasses_the_layer(cx: &mut TestAppContext) {
        let mut material = Material::new("recorded", MaterialDepth::Panel, gpui::Empty);
        let mut target = RecordingPaintTarget::default();

        cx.update(|cx| material.paint_resolved(bounds(), None, &mut target, cx));

        assert_eq!(target.events, vec![PaintEvent::ChildPainted]);
    }

    #[gpui::test]
    fn zero_and_nonfinite_materials_keep_the_layer_without_blur(cx: &mut TestAppContext) {
        for resolved in [
            Some(ResolvedMaterial {
                blur_radius: Pixels::ZERO,
                backing: None,
            }),
            Some(ResolvedMaterial {
                blur_radius: px(f32::NAN),
                backing: None,
            }),
        ] {
            let mut material = Material::new("recorded", MaterialDepth::Panel, gpui::Empty);
            let mut target = RecordingPaintTarget::default();

            cx.update(|cx| material.paint_resolved(bounds(), resolved, &mut target, cx));

            assert_eq!(
                target.events,
                vec![
                    PaintEvent::LayerStarted(bounds()),
                    PaintEvent::ChildPainted,
                    PaintEvent::LayerFinished,
                ]
            );
        }
    }

    fn bounds() -> Bounds<Pixels> {
        Bounds::new(point(px(2.), px(3.)), size(px(80.), px(50.)))
    }

    fn backing() -> Hsla {
        hsla(0.6, 0.1, 0.2, 1.)
    }

    #[gpui::test]
    fn material_preserves_child_bounds_and_paints_it_once(cx: &mut TestAppContext) {
        cx.update(crate::init);
        let window = cx.add_empty_window();
        let child_bounds = Rc::new(Cell::new(Bounds::default()));
        let paint_count = Rc::new(Cell::new(0));
        let expected_bounds = Bounds::new(point(px(13.), px(17.)), size(px(123.), px(47.)));

        window.draw(expected_bounds.origin, size(px(300.), px(200.)), {
            let child_bounds = child_bounds.clone();
            let paint_count = paint_count.clone();
            move |_, _| {
                Material::new(
                    "material-test",
                    MaterialDepth::Panel,
                    div()
                        .w(expected_bounds.size.width)
                        .h(expected_bounds.size.height)
                        .on_prepaint(move |bounds, _, _| child_bounds.set(bounds))
                        .child(canvas(
                            |_, _, _| {},
                            move |_, _, _, _| paint_count.set(paint_count.get() + 1),
                        )),
                )
            }
        });

        assert_eq!(child_bounds.get(), expected_bounds);
        assert_eq!(paint_count.get(), 1);
    }

    /// A frosted popover surface in a theme that frosts its overlays: shown
    /// beyond the window it asks the platform for its material under its own
    /// rounded box and paints no backing; kept in the window it gets the
    /// opaque backing instead and asks for nothing.
    #[cfg(feature = "gpui-fast")]
    #[gpui::test]
    fn a_popup_beyond_the_window_takes_the_platform_material_and_one_inside_a_backing(
        cx: &mut TestAppContext,
    ) {
        use gpui::{
            Context, InteractiveElement as _, IntoElement, PopupMaterial, Render, Window, anchored,
            deferred,
        };

        use crate::{ActiveTheme as _, beyond_window::ExtendBeyondWindow as _};

        /// An 80px high surface opened 100px down a 150px high window.
        struct Harness;

        impl Render for Harness {
            fn render(&mut self, _: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
                let radius = cx.theme().radius;
                let fill = cx.theme().overlay_surface();
                div().size_full().child(
                    deferred(
                        anchored().position(point(px(40.), px(100.))).child(
                            Material::new(
                                "surface-material",
                                MaterialDepth::Overlay,
                                div()
                                    .debug_selector(|| "surface".into())
                                    .w(px(120.))
                                    .h(px(80.))
                                    .rounded(radius)
                                    .bg(fill),
                            )
                            .corner_radii(Corners::all(radius))
                            .frosted(true),
                        ),
                    )
                    .extend_beyond_window(cx),
                )
            }
        }

        cx.update(crate::init);
        cx.update(|cx| {
            Theme::global_mut(cx).apply_config(&Rc::new(ThemeConfig {
                translucency: ThemeTranslucencyConfig {
                    window: true,
                    overlay_blur: 30.,
                    panel_blur: 0.,
                },
                ..ThemeConfig::default()
            }));
        });
        let (view, window) = cx.add_window_view(|_, _| Harness);
        window.simulate_resize(size(px(300.), px(150.)));
        let backing = window.update(|_, cx| cx.theme().popover);
        let fill = window.update(|_, cx| cx.theme().popover.opacity(0.8));
        let radius = window.update(|_, cx| cx.theme().radius);
        // The surface's box, what the platform was asked to put a material
        // under, and whether the surface's fill and a backing were painted.
        let painted = |window: &mut gpui::VisualTestContext| {
            for _ in 0..2 {
                view.update(window, |_, cx| cx.notify());
                window.update(|window, cx| window.draw(cx).clear(cx));
            }
            let surface = window.debug_bounds("surface").unwrap();
            window.update(|window, _| {
                let quads = window.painted_quads();
                let scaled = surface.scale(window.scale_factor());
                let has = |color: Hsla| {
                    quads
                        .iter()
                        .any(|quad| quad.bounds == scaled && quad.background == color.into())
                };
                (
                    surface,
                    window.simulated_popup_materials(),
                    has(fill),
                    has(backing),
                )
            })
        };

        let (surface, materials, fill, backed) = painted(window);
        assert!(
            surface.bottom() <= px(150.),
            "kept in the window: {surface:?}"
        );
        assert_eq!(materials, Vec::new());
        assert!(fill, "the surface paints its own fill");
        assert!(backed, "a see-through surface in the window is backed");

        window.update(|window, _| {
            window.simulate_popup_room(Some(Bounds::new(
                point(px(-200.), px(-200.)),
                size(px(1000.), px(1000.)),
            )))
        });
        let (surface, materials, fill, backed) = painted(window);
        assert_eq!(surface.top(), px(100.), "opened past the window's bottom");
        assert_eq!(
            materials,
            vec![PopupMaterial {
                bounds: surface,
                corner_radii: Corners::all(radius),
            }]
        );
        assert!(fill, "the surface paints its own fill");
        assert!(!backed, "the material stands under the surface alone");
    }
}
