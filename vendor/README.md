# Vendored GPUI patches

GPUI comes from crates.io `gpui-fast` (Longbridge's fork of Zed's GPUI with
retained rendering and popups past the window). The three packages here are the
published crates plus Neath's changes: native file drag-out and group drag-over
hitboxes. The root `[patch.crates-io]` selects them for this workspace;
applications select the same three from this repository's git rev, so the UI
library and its GPUI always move together.

Each package's `NEATH-PATCH.md` records the published source and checksum, the
changed files, what the change does and when it can go. When the `gpui-fast`
pin moves, re-vendor the published package, re-apply the changed files, update
the notes, and run the application's acceptance checks (drag-out on macOS and
Windows).

The backdrop blur Neath carried on `gpui-pre` (scene primitive plus the Metal
passes) is not ported: `crates/component/src/material.rs` paints its tint
without a blur on this engine.
