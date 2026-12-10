# gpui-fast-windows Neath patch

Published package: `gpui-fast-windows` 0.1.22 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `9acec2e0b37a3f2368cec3570173e5f70d645d6ac7cd7d5aa4f9bdc88b833878`
- Changed files: `src/window.rs`, `src/fast/drop_target_helper.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

The Windows half of the native file drag-out in `../gpui-fast/NEATH-PATCH.md`
(`DoDragDrop` session started outside any `App` borrow), and the quieter
logging of the Shell drag-image helper: a missing optional format is a debug
line, not a warning. GPUI Fast creates that helper lazily in
`fast/drop_target_helper.rs`, so the logging is applied there.

A window GPUI closes itself revokes its drop target once, in the
`WM_DESTROY` handler; upstream's deferred teardown revoked it first and the
handler's call then logged `DRAGDROP_E_NOTREGISTERED` (found on Windows,
2026-12-10).

Type-checked for `x86_64-pc-windows-msvc` from a Mac (`cargo check`); to be run
on Windows.
