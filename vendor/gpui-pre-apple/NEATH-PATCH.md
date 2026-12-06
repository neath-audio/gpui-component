# gpui-pre-apple Neath patch

Published package: `gpui-pre-apple` 0.3.15 from crates.io, GPUI Kit's republish of
Zed's `gpui_apple` crate.

- Upstream repository: https://github.com/zed-industries/zed
- Upstream commit: `a36d485` (the snapshot named in the package description)
- Upstream directory: `crates/gpui_apple`
- Published crate SHA-256: `37ade52bf2059ba94ee7f28717c7ebf08a826aca63c9a0590bd40564ed9fce09`
- Changed files: `Cargo.toml`, `build.rs`, `src/metal_renderer.rs`, `src/shaders.metal`, `vendor/gpui/src/scene.rs`
- License: Apache-2.0 (upstream's); the published license file is kept.

Metal implementation of the backdrop blur declared in `../gpui-pre/src/scene.rs`,
ported from `neath-audio/zed` `fdf4160c` (metal-rs) onto this snapshot's
`objc2-metal` renderer, and rebuilt for the 0.3.15 renderer:

- 0.3.15 draws a frame in one render pass, with every opaque quad drawn ahead
  of the rest and a depth buffer that hides what they cover. A blur has to
  read the frame without what is painted over it, so a frame with blurs is
  drawn in several passes. Each pass draws ahead only the opaque quads that
  come before the next blur (`quads_end_before`), and ends at that blur.
- For each `BackdropBlur`, in draw order: end the render encoder, blit the
  region under the (outward-rounded, viewport-clamped) bounds into a scratch
  texture, run `MPSImageGaussianBlur` (sigma in device pixels, two-entry LRU of
  kernels), then open a pass that keeps the frame's color and draw the blurred
  result back inside the rounded bounds with the no-blend `backdrop_blur`
  pipeline (`shaders.metal`), before any depth state is set. Depth is cleared
  in every pass: it is only compared within one, and what a later pass draws
  is above everything before it.
- A frame without blurs is drawn exactly as upstream draws it, in one pass.
- Sampling the drawable needs `framebufferOnly = false`, enabled lazily on the
  first blurred frame. A drawable vended before that stays framebuffer-only and
  is skipped for that frame (tint fallback) rather than violating the Metal API.
- Scratch textures follow the viewport and are dropped on a blur-free frame.
- `ensure_command_buffer_completed` surfaces command-buffer errors in the
  offscreen (test) path.
- `Cargo.toml` adds `objc2-metal-performance-shaders` 0.3.2 with the MPS image
  kernel features. `build.rs` generates `scene.h` from the package's own
  `vendor/gpui/src/scene.rs`, so that snapshot carries the same scene change.

Unit tests cover region rounding, clamping, clipping, the kernel cache and four
pixel-readback renders on a transparent target, two of them for the split
frame: an opaque quad painted over a blur is not in what the blur reads, and a
tint painted over a blur in its layer is drawn once. The published package
cannot build its own tests as is; run them with
`cargo test -p gpui-pre-apple --lib --features "test-support,objc2-core-video/CVBase"`.
