# gpui-fast Neath patch

Published package: `gpui-fast` 0.1.22 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `0000afd34f9b52f967d3a77ccc6d9c6316b7c8478c3630e4ed6afe4df2633ad3`
- Changed files: `src/elements/div.rs`, `src/platform.rs`, `src/window.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

Neath's GPUI changes, carried from the `gpui-pre` 0.3.15 port:

- **Native file drag-out** (`platform.rs`, `window.rs`): `FileDragStarter`,
  `PlatformWindow::file_drag_starter`, `Window::file_drag_starter`, and the
  process-wide `file_drag_session_active` flag that distinguishes a
  self-originated OS drag re-entering the window from a foreign one.
- **Group drag-over hitboxes** (`elements/div.rs`): a group drag style applies
  to children without their own drag listener; regression test included.

Not carried: the backdrop blur (`BackdropBlur`, `Window::paint_backdrop_blur`).

The patched crates in `vendor/` are selected by the root `[patch.crates-io]`
and move together with the `gpui-fast` pin. Remove a piece when GPUI Fast
offers an equivalent and the consumers have moved to it.
