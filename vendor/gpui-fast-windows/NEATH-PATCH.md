# gpui-fast-windows Neath patch

Published package: `gpui-fast-windows` 0.1.24 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `43c0ec15494d9264a6e012b932775a330b58fa58b16bcd85e4c615f3b3037e6e`
- Changed files: `src/window.rs`, `src/events.rs`, `src/fast/pointer_exit.rs`,
  `src/fast/drop_target_helper.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

The Windows half of the native file drag-out in `../gpui-fast/NEATH-PATCH.md`
(`DoDragDrop` session started outside any `App` borrow), and the quieter
logging of the Shell drag-image helper: a missing optional format is a debug
line, not a warning. GPUI Fast creates that helper lazily in
`fast/drop_target_helper.rs`, so the logging is applied there.

No longer carried: the single revoke of a closing window's drop target.
GPUI Fast 0.1.23 guards it itself (`fast::teardown::revoke_drop_target`).

No longer carried: the frame request a hidden window must not keep. GPUI Fast
0.1.24 does it itself (`fast::frame_schedule::discard_request`), and also
delivers the request once the window can be seen.

GPUI Fast 0.1.23 also starts a file drag of its own on Windows
(`start_external_drag`, for a GPUI drag that leaves the window). Neath does
not use it: its drags start through `file_drag_starter` and carry the
`file_drag_session_active` flag its drop targets read.

Type-checked for `x86_64-pc-windows-msvc` from a Mac (`cargo check`).
