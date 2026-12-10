# gpui-fast-macos Neath patch

Published package: `gpui-fast-macos` 0.1.22 from crates.io.

- Upstream repository: https://github.com/longbridge/gpui-fast
- Published crate SHA-256: `6179f1452b46e61bb81ea4d865293ff32f32b4e92b3f174864581cc56990f5bc`
- Changed files: `src/window.rs`, `src/fast/popup_host/mod.rs`
- Added files: `src/fast/popup_host/material.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

The AppKit half of the native file drag-out in `../gpui-fast/NEATH-PATCH.md`:
`start_external_drag` and `file_drag_starter` share `mac_start_external_drag`,
which builds the dragging items the way upstream does (lazy icons by content
type, pointer capture cleared before the session) and sets the file-drag
session flag when AppKit accepts the session.

The AppKit half of the popup material in `../gpui-fast/NEATH-PATCH.md`
(`fast/popup_host/material.rs`, wired in `fast/popup_host/mod.rs`): under each
box a popup asks for, the panel gets one of the blurred views a `Blurred`
window has (`window.rs` hands out the class, `blurred_view_class`), placed
below the panel's content view and rounded on its layer. The views follow the
popup every time it is presented and leave when it hides.
