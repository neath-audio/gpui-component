# gpui-fast Neath patch

Published package: `gpui-fast` 0.1.24 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `f7124dfc2d1ac20f672de5723b8bbe9d13e25e7c099854c80f9e8f9a86324c69`
- Changed files: `src/elements/div.rs`, `src/platform.rs`, `src/window.rs`,
  `src/gpui.rs`, `src/fast/composition.rs`, `src/fast/beyond_window/mod.rs`,
  `src/fast/beyond_window/present.rs`, `src/fast/beyond_window/test_host.rs`
- Added files: `src/fast/beyond_window/material.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

Neath's GPUI changes, carried from the `gpui-pre` 0.3.15 port:

- **Native file drag-out** (`platform.rs`, `window.rs`): `FileDragStarter`,
  `PlatformWindow::file_drag_starter`, `Window::file_drag_starter`, and the
  process-wide `file_drag_session_active` flag that distinguishes a
  self-originated OS drag re-entering the window from a foreign one.
- **Group drag-over hitboxes** (`elements/div.rs`): a group drag style applies
  to children without their own drag listener; regression test included.
  Merged upstream as zed-industries/gpui#933 on 2026-12-24: drop it once a
  GPUI Fast release contains that commit.

- **Drops and cancelled presses** (`platform.rs`, `window.rs`,
  `fast/composition.rs`): `PlatformWindow::accept_file_drop` tells Windows that
  a handler took the files, a file drop ends on the left button only, a drag
  from another window carries its modifiers in, and `cancel_mouse_press`
  clears a press the system took over (with `cancel_mouse_capture` for the
  composed layers) without a click or a drop.
- **`Window::background_appearance`** in test builds.

Added for the GPUI Fast trial:

- **A system material under a popup beyond the window**
  (`fast/beyond_window/material.rs`, and the lines marked `Neath` in
  `mod.rs`, `present.rs`, `test_host.rs` and `gpui.rs`):
  `Window::paint_popup_material(bounds, corner_radii)` asks the platform to
  put its own blurred material under a rounded box of a popup shown beyond
  the window, and answers whether one will be there. The request is a quad
  that draws nothing and carries a mark, so it is copied, moved and replayed
  with the popup; presenting reads the marks back into
  `PopupFrame::materials()`. A host says it shows them with
  `PlatformPopupHost::shows_popup_materials` (default `false`: macOS does,
  Windows does not yet). The test host takes them, read back with
  `Window::simulated_popup_materials`.

Not carried: the backdrop blur of the window's own scene (`BackdropBlur`,
`Window::paint_backdrop_blur`). A popup kept in the window has no blur.

The patched crates in `vendor/` are selected by the root `[patch.crates-io]`
and move together with the `gpui-fast` pin. Remove a piece when GPUI Fast
offers an equivalent and the consumers have moved to it.
