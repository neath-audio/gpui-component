# gpui-pre-macos Neath patch

Published package: `gpui-pre-macos` 0.3.15 from crates.io, GPUI Kit's republish of
Zed's `gpui_macos` crate.

- Upstream repository: https://github.com/zed-industries/zed
- Upstream commit: `a36d485` (the snapshot named in the package description)
- Upstream directory: `crates/gpui_macos`
- Published crate SHA-256: `2549aa2c7e494f6ddf9338c2773756aab7dc1770b3c13cb7e017a48c9e240d70`
- Changed files: `src/window.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

The AppKit half of the native file drag-out in `../gpui-pre/NEATH-PATCH.md`:
`start_external_drag` and `file_drag_starter` share `mac_start_external_drag`,
which builds the dragging items the way upstream does (lazy icons by content
type) and sets the file-drag session flag when AppKit accepts the session.
