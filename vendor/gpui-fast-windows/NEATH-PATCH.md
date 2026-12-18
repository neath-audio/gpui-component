# gpui-fast-windows Neath patch

Published package: `gpui-fast-windows` 0.1.23 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `990758fb623aff96f8d097d103cd41e6ad1c6538ae9399c8d3346b0b99a703ab`
- Changed files: `src/platform.rs`, `src/window.rs`, `src/fast/drop_target_helper.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

The Windows vsync worker consumes a pending frame request before checking
visibility. It still skips painting a hidden window. This lets the next
request wake the worker after a cloaked startup or a minimized interval.

The Windows half of the native file drag-out in `../gpui-fast/NEATH-PATCH.md`
(`DoDragDrop` session started outside any `App` borrow), and the quieter
logging of the Shell drag-image helper: a missing optional format is a debug
line, not a warning. GPUI Fast creates that helper lazily in
`fast/drop_target_helper.rs`, so the logging is applied there.

No longer carried: the single revoke of a closing window's drop target.
GPUI Fast 0.1.23 guards it itself (`fast::teardown::revoke_drop_target`).

GPUI Fast 0.1.23 also starts a file drag of its own on Windows
(`start_external_drag`, for a GPUI drag that leaves the window). Neath does
not use it: its drags start through `file_drag_starter` and carry the
`file_drag_session_active` flag its drop targets read.

Type-checked for `x86_64-pc-windows-msvc` from a Mac (`cargo check`).
On Windows, Neath's native startup test reproduced the stalled redraw
before this change. With the fix, a refresh after the visible window
went idle delivered a frame in four separate runs.
