# gpui-pre Neath patch

Published package: `gpui-pre` 0.3.15 from crates.io, GPUI Kit's republish of
Zed's `gpui` crate.

- Upstream repository: https://github.com/zed-industries/zed
- Upstream commit: `a36d485` (the snapshot named in the package description)
- Upstream directory: `crates/gpui`
- Published crate SHA-256: `933811cd383807da1024c6804f7edc070075d2459c36b2f6981e159f11407086`
- Changed files: `src/elements/div.rs`, `src/platform.rs`, `src/scene.rs`, `src/window.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

Neath's GPUI changes, carried from `neath-audio/zed` (`7fdb97cad..fdf4160c`)
and the earlier ports to gpui-pre 0.3.10 and 0.3.12:

- **Native file drag-out** (`platform.rs`, `window.rs`): `FileDragStarter`,
  `PlatformWindow::file_drag_starter`, `Window::file_drag_starter`, and the
  process-wide `file_drag_session_active` flag that distinguishes a
  self-originated OS drag re-entering the window from a foreign one.
- **Group drag-over hitboxes** (`elements/div.rs`): a group drag style applies
  to children without their own drag listener; regression test included.
- **Backdrop blur** (`scene.rs`, `window.rs`): the `BackdropBlur` primitive,
  `Scene::backdrop_blurs`, `Scene::batch_order` and
  `Window::paint_backdrop_blur`. Renderers without support ignore it; see
  `../gpui-pre-apple/NEATH-PATCH.md` for the Metal implementation.
  `crates/component/src/material.rs` depends on this.

  How a blur is ordered, since 0.3.15 (whose scene gives a whole layer one
  draw order and draws it by kind):
  - A blur takes the order of the topmost primitive within the pixels it
    reads (its clipped bounds grown by `BackdropBlur::sample_reach`), and is
    the last `PrimitiveKind` there. So everything painted before it within its
    reach is drawn before it, and everything painted there later gets a later
    order.
  - A blur painted in a layer parts the layer, the way a native view does:
    what the layer painted before the blur, the blur, what it painted after.
  - Blurs are not batches. `Scene::batches` ends a batch at each blur, and
    `Scene::batch_order` lets a renderer tell which side of a blur a batch is
    on. No `PrimitiveBatch` variant was added, so the unpatched renderers
    (wgpu, DirectX) compile and draw as before.

`FocusHandle::is_rendered`, carried here up to 0.3.12, is upstream as of
0.3.15 with the same body, and is no longer part of the patch.

The published package cannot build its own tests (a dev-dependency and two
font assets are not in it). To run the scene tests, copy the package, turn off
the test module in `src/style.rs`, put empty files at the two font paths
`src/svg_renderer.rs` includes, and run
`cargo test --lib --features test-support scene::tests`.

The patched crates in `vendor/` are selected by the root `[patch.crates-io]`
and move together with the `gpui-pre` pin. Remove a piece when upstream GPUI
offers an equivalent and the consumers have moved to it.
