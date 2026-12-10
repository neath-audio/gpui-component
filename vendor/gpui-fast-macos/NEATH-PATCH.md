# gpui-fast-macos Neath patch

Published package: `gpui-fast-macos` 0.1.22 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `6179f1452b46e61bb81ea4d865293ff32f32b4e92b3f174864581cc56990f5bc`
- Changed files: `src/window.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

The AppKit half of the native file drag-out in `../gpui-fast/NEATH-PATCH.md`:
`start_external_drag` and `file_drag_starter` share `mac_start_external_drag`,
which builds the dragging items the way upstream does (lazy icons by content
type, pointer capture cleared before the session) and sets the file-drag
session flag when AppKit accepts the session.
