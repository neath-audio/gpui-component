use crate::metal_atlas::MetalAtlas;
use anyhow::{Context as _, Result};
use block2::RcBlock;
use gpui::{
    AtlasTextureId, BackdropBlur, Bounds, ContentMask, DevicePixels, DrawOrder, PaintSurface,
    PaintedPath, PrimitiveBatch, ScaledPixels, Scene, Size, quad_depth, quad_depth_scale, size,
};
#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
use image::RgbaImage;
use objc2::{AnyThread, Message, rc::Retained, runtime::ProtocolObject};
use objc2_core_foundation::{CFRetained, CGSize};
use objc2_core_graphics::{CGColorSpace, kCGColorSpaceDisplayP3};
use objc2_core_video::{
    CVMetalTexture, CVMetalTextureCache, CVMetalTextureGetTexture, CVPixelBufferGetHeight,
    CVPixelBufferGetHeightOfPlane, CVPixelBufferGetPixelFormatType, CVPixelBufferGetWidth,
    CVPixelBufferGetWidthOfPlane, kCVPixelFormatType_420YpCbCr8BiPlanarFullRange, kCVReturnSuccess,
};
use objc2_foundation::{NSRange, NSString};
#[cfg(target_os = "macos")]
use objc2_metal::MTLCopyAllDevices;
use objc2_metal::{
    MTLBlendFactor, MTLBlendOperation, MTLBlitCommandEncoder, MTLBuffer, MTLClearColor,
    MTLCommandBuffer, MTLCommandEncoder, MTLCommandQueue, MTLCompareFunction,
    MTLCreateSystemDefaultDevice, MTLDepthStencilDescriptor, MTLDepthStencilState, MTLDevice,
    MTLDrawable, MTLGPUFamily, MTLLibrary, MTLLoadAction, MTLOrigin, MTLPixelFormat,
    MTLPrimitiveType, MTLRegion, MTLRenderCommandEncoder, MTLRenderPassDescriptor,
    MTLRenderPipelineDescriptor, MTLRenderPipelineState, MTLResourceOptions, MTLScissorRect,
    MTLSize, MTLStorageMode, MTLStoreAction, MTLTexture, MTLTextureDescriptor, MTLTextureType,
    MTLTextureUsage, MTLViewport,
};
use objc2_metal_performance_shaders::{MPSImageEdgeMode, MPSImageGaussianBlur, MPSOffset};
use objc2_quartz_core::{CAMetalDrawable, CAMetalLayer};
use parking_lot::Mutex;

use std::{cell::Cell, mem, mem::MaybeUninit, ops::Range, ptr, slice, sync::Arc};

#[cfg(not(feature = "runtime_shaders"))]
const SHADERS_METALLIB: &[u8] = include_bytes!(concat!(env!("OUT_DIR"), "/shaders.metallib"));
#[cfg(feature = "runtime_shaders")]
const SHADERS_SOURCE_FILE: &str = include_str!(concat!(env!("OUT_DIR"), "/stitched_shaders.metal"));
/// Metal requires the offset a buffer is bound at to be 256-byte aligned.
const INSTANCE_BUFFER_ALIGNMENT: usize = 256;
const MAX_INSTANCE_BUFFER_SIZE: usize = 256 * 1024 * 1024;

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct TextureRegion {
    x: usize,
    y: usize,
    width: usize,
    height: usize,
}

impl TextureRegion {
    const fn new(x: usize, y: usize, width: usize, height: usize) -> Self {
        Self {
            x,
            y,
            width,
            height,
        }
    }

    fn origin(self) -> MTLOrigin {
        MTLOrigin {
            x: self.x,
            y: self.y,
            z: 0,
        }
    }

    fn size(self) -> MTLSize {
        MTLSize {
            width: self.width,
            height: self.height,
            depth: 1,
        }
    }

    fn mtl_region(self) -> MTLRegion {
        MTLRegion {
            origin: self.origin(),
            size: self.size(),
        }
    }

    fn scissor_rect(self) -> MTLScissorRect {
        MTLScissorRect {
            x: self.x,
            y: self.y,
            width: self.width,
            height: self.height,
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct BackdropBlurRegions {
    destination: TextureRegion,
    snapshot: TextureRegion,
}

/// A backdrop blur the frame is drawn around: where it is in
/// [`Scene::backdrop_blurs`], and the pixels it replaces and reads.
#[derive(Clone, Copy)]
struct BackdropBlurPass {
    index: usize,
    order: DrawOrder,
    sigma: f32,
    regions: BackdropBlurRegions,
}

struct TwoEntryLru<T> {
    entries: Vec<(f32, T)>,
}

impl<T> Default for TwoEntryLru<T> {
    fn default() -> Self {
        Self {
            entries: Vec::new(),
        }
    }
}

impl<T> TwoEntryLru<T> {
    fn get(&mut self, key: f32) -> Option<&T> {
        let index = self
            .entries
            .iter()
            .position(|(cached, _)| (*cached - key).abs() < 0.01)?;
        let entry = self.entries.remove(index);
        self.entries.push(entry);
        self.entries.last().map(|(_, value)| value)
    }

    fn insert(&mut self, key: f32, value: T) -> Option<T> {
        let replaced = self
            .entries
            .iter()
            .position(|(cached, _)| (*cached - key).abs() < 0.01)
            .map(|index| self.entries.remove(index).1)
            .or_else(|| (self.entries.len() == 2).then(|| self.entries.remove(0).1));
        self.entries.push((key, value));
        replaced
    }
}

/// The pixels a blur replaces (`destination`) and the wider area it samples
/// (`snapshot`), both rounded outward and clamped to the viewport.
fn backdrop_blur_regions(
    blur: &BackdropBlur,
    viewport_size: Size<DevicePixels>,
) -> Option<BackdropBlurRegions> {
    let viewport_width = usize::try_from(viewport_size.width.0).ok()?;
    let viewport_height = usize::try_from(viewport_size.height.0).ok()?;
    if viewport_width == 0 || viewport_height == 0 {
        return None;
    }

    let bounds_min_x = blur.bounds.origin.x.0;
    let bounds_min_y = blur.bounds.origin.y.0;
    let bounds_max_x = bounds_min_x + blur.bounds.size.width.0;
    let bounds_max_y = bounds_min_y + blur.bounds.size.height.0;
    let mask_min_x = blur.content_mask.bounds.origin.x.0;
    let mask_min_y = blur.content_mask.bounds.origin.y.0;
    let mask_max_x = mask_min_x + blur.content_mask.bounds.size.width.0;
    let mask_max_y = mask_min_y + blur.content_mask.bounds.size.height.0;

    let min_x = bounds_min_x.max(mask_min_x).max(0.);
    let min_y = bounds_min_y.max(mask_min_y).max(0.);
    let max_x = bounds_max_x.min(mask_max_x).min(viewport_width as f32);
    let max_y = bounds_max_y.min(mask_max_y).min(viewport_height as f32);
    if !(min_x < max_x && min_y < max_y) {
        return None;
    }

    let destination_min_x = min_x.floor() as usize;
    let destination_min_y = min_y.floor() as usize;
    let destination_max_x = (max_x.ceil() as usize).min(viewport_width);
    let destination_max_y = (max_y.ceil() as usize).min(viewport_height);
    let destination = TextureRegion::new(
        destination_min_x,
        destination_min_y,
        destination_max_x - destination_min_x,
        destination_max_y - destination_min_y,
    );

    // The scene orders the blur after everything painted before it within
    // the same reach, so all of the snapshot is drawn by the time it is taken.
    let halo = blur.sample_reach().0 as usize;
    let snapshot_min_x = destination.x.saturating_sub(halo);
    let snapshot_min_y = destination.y.saturating_sub(halo);
    let snapshot_max_x = destination
        .x
        .saturating_add(destination.width)
        .saturating_add(halo)
        .min(viewport_width);
    let snapshot_max_y = destination
        .y
        .saturating_add(destination.height)
        .saturating_add(halo)
        .min(viewport_height);

    Some(BackdropBlurRegions {
        destination,
        snapshot: TextureRegion::new(
            snapshot_min_x,
            snapshot_min_y,
            snapshot_max_x - snapshot_min_x,
            snapshot_max_y - snapshot_min_y,
        ),
    })
}

/// What every render pass of one frame is opened on.
struct FrameTarget<'a> {
    command_buffer: &'a ProtocolObject<dyn MTLCommandBuffer>,
    texture: &'a ProtocolObject<dyn MTLTexture>,
    depth_texture: &'a ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
    depth_scale: f32,
}

impl FrameTarget<'_> {
    /// Opens a render pass on the frame. Without a `clear_color` the pass
    /// keeps what the frame's earlier passes drew. Depth starts cleared
    /// either way: it is only ever compared within a pass.
    fn begin_pass(
        &self,
        clear_color: Option<MTLClearColor>,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
        let command_encoder = new_command_encoder_for_texture(
            self.command_buffer,
            self.texture,
            self.depth_texture,
            self.viewport_size,
            clear_color,
        )?;
        // SAFETY: Metal copies both values, which match every vertex shader's
        // `GlobalInputIndex_ViewportSize` and `GlobalInputIndex_DepthScale` arguments.
        unsafe {
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&self.viewport_size).cast(),
                mem::size_of_val(&self.viewport_size),
                GlobalInputIndex::ViewportSize as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&self.depth_scale).cast(),
                mem::size_of_val(&self.depth_scale),
                GlobalInputIndex::DepthScale as usize,
            );
        }
        Ok(command_encoder)
    }
}

pub type Context = Arc<Mutex<InstanceBufferPool>>;
pub type Renderer = MetalRenderer;

pub fn new_renderer(
    context: self::Context,
    transparent: bool,
    use_display_p3: bool,
) -> Result<Renderer> {
    MetalRenderer::new(context, transparent, use_display_p3)
}

pub struct InstanceBufferPool {
    buffer_size: usize,
    buffers: Vec<InstanceBuffer>,
}

impl Default for InstanceBufferPool {
    fn default() -> Self {
        Self {
            buffer_size: 2 * 1024 * 1024,
            buffers: Vec::new(),
        }
    }
}

struct InstanceBuffer {
    metal_buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    size: usize,
}

// SAFETY: Each buffer has one CPU writer and returns to the mutex-protected pool only after GPU completion.
unsafe impl Send for InstanceBuffer {}

impl InstanceBufferPool {
    pub(crate) fn reset(&mut self, buffer_size: usize) {
        self.buffer_size = buffer_size;
        self.buffers.clear();
    }

    fn acquire(
        &mut self,
        device: &ProtocolObject<dyn MTLDevice>,
        unified_memory: bool,
    ) -> Result<InstanceBuffer> {
        if let Some(buffer) = self.buffers.pop() {
            return Ok(buffer);
        }
        let options = if unified_memory {
            MTLResourceOptions::StorageModeShared
                // Buffers are write only which can benefit from the combined cache
                // https://developer.apple.com/documentation/metal/mtlresourceoptions/cpucachemodewritecombined
                | MTLResourceOptions::CPUCacheModeWriteCombined
        } else {
            MTLResourceOptions::StorageModeManaged
        };
        let buffer = device
            .newBufferWithLength_options(self.buffer_size, options)
            .with_context(|| format!("allocating {}-byte instance buffer", self.buffer_size))?;
        Ok(InstanceBuffer {
            metal_buffer: buffer,
            size: self.buffer_size,
        })
    }

    fn release(&mut self, buffer: InstanceBuffer) {
        if buffer.size == self.buffer_size {
            self.buffers.push(buffer)
        }
    }
}

pub struct MetalRenderer {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    layer: Option<Retained<CAMetalLayer>>,
    is_apple_gpu: bool,
    is_unified_memory: bool,
    presents_with_transaction: bool,
    /// For headless rendering, tracks whether output should be opaque
    opaque: bool,
    /// Whether the last scene drawn to the layer let native views show through it.
    shows_native_views: bool,
    /// Whether the layer's drawables have been made readable for backdrop blur.
    drawable_sampling_enabled: bool,
    command_queue: Retained<ProtocolObject<dyn MTLCommandQueue>>,
    path_tiles_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    shadows_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    backdrop_blur_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    /// The copy of the frame a blur reads, and its blurred result.
    backdrop_scratch: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    backdrop_blurred: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    /// The two most recently used `MPSImageGaussianBlur` kernels, keyed by
    /// sigma in device pixels. Panel and Overlay materials normally alternate.
    backdrop_kernels: TwoEntryLru<Retained<MPSImageGaussianBlur>>,
    quads_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    opaque_quads_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    underlines_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    monochrome_sprites_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    polychrome_sprites_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    surfaces_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    native_views_pipeline_state: Retained<ProtocolObject<dyn MTLRenderPipelineState>>,
    depth_write_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    depth_test_state: Retained<ProtocolObject<dyn MTLDepthStencilState>>,
    depth_texture: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
    instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    sprite_atlas: Arc<MetalAtlas>,
    core_video_texture_cache: CFRetained<CVMetalTextureCache>,
    /// Offscreen render target reused across `render_scene` calls when
    /// rendering headlessly without reading pixels back.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    headless_render_target: Option<Retained<ProtocolObject<dyn MTLTexture>>>,
}

impl MetalRenderer {
    /// Creates a new MetalRenderer with a CAMetalLayer for window-based rendering.
    pub fn new(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        transparent: bool,
        use_display_p3: bool,
    ) -> Result<Self> {
        let device = Self::create_device()?;
        let layer = CAMetalLayer::new();
        Self::configure_layer(&layer, &device, transparent, use_display_p3);
        Self::new_internal(device, Some(layer), !transparent, instance_buffer_pool)
    }

    /// Creates a renderer for a CAMetalLayer owned by a platform view, such as
    /// the backing layer UIKit creates for a view whose `layerClass` is
    /// `CAMetalLayer`. The renderer retains the layer.
    pub fn from_layer(
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
        layer: &CAMetalLayer,
        transparent: bool,
    ) -> Result<Self> {
        let device = Self::create_device()?;
        let layer = layer.retain();
        Self::configure_layer(&layer, &device, transparent, false);
        Self::new_internal(device, Some(layer), !transparent, instance_buffer_pool)
    }

    fn configure_layer(
        layer: &CAMetalLayer,
        device: &ProtocolObject<dyn MTLDevice>,
        transparent: bool,
        use_display_p3: bool,
    ) {
        layer.setDevice(Some(device));
        layer.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        if use_display_p3 {
            // SAFETY: The constant is extern, from Core Graphics
            let display_p3_name = unsafe { kCGColorSpaceDisplayP3 };
            if let Some(display_p3_color_space) = CGColorSpace::with_name(Some(display_p3_name)) {
                layer.setColorspace(Some(&display_p3_color_space));
            } else {
                log::error!("unable to create the Display P3 color space");
            }
        }
        // Support direct-to-display rendering if the window is not transparent
        // https://developer.apple.com/documentation/metal/managing-your-game-window-for-metal-in-macos
        layer.setOpaque(!transparent);
        layer.setMaximumDrawableCount(3);
        // Allow texture reading for visual tests and UI automation screenshots
        // (captures without ScreenCaptureKit). Only debug builds pay the
        // presentation cost, even when `test-support` is compiled in.
        #[cfg(all(feature = "test-support", debug_assertions))]
        layer.setFramebufferOnly(false);
        layer.setNeedsDisplayOnBoundsChange(true);
        // UIKit sizes a view's backing layer itself; only AppKit-hosted
        // layers need to track their superlayer's bounds.
        #[cfg(target_os = "macos")]
        layer.setAutoresizingMask(
            objc2_quartz_core::CAAutoresizingMask::LayerWidthSizable
                | objc2_quartz_core::CAAutoresizingMask::LayerHeightSizable,
        );
    }

    /// Creates a new headless MetalRenderer for offscreen rendering without a window.
    ///
    /// This renderer can render scenes to images without requiring a CAMetalLayer,
    /// window, or AppKit. Use `render_scene_to_image()` to render scenes.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn new_headless(instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>) -> Result<Self> {
        let device = Self::create_device()?;
        Self::new_internal(device, None, true, instance_buffer_pool)
    }

    #[cfg(target_os = "macos")]
    fn create_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        // Prefer low‐power integrated GPUs on Intel Mac. On Apple
        // Silicon, there is only ever one GPU, so this is equivalent to
        // `metal::Device::system_default()`.
        if let Some(device) = MTLCopyAllDevices()
            .iter()
            .min_by_key(|device| (device.isRemovable(), !device.isLowPower()))
        {
            Ok(device)
        } else {
            // For some reason `all()` can return an empty list, see https://github.com/zed-industries/zed/issues/37689
            // In that case, we fall back to the system default device.
            log::error!(
                "Unable to enumerate Metal devices; attempting to use system default device"
            );
            Self::system_default_device()
        }
    }

    #[cfg(target_os = "ios")]
    fn create_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        Self::system_default_device()
    }

    fn system_default_device() -> Result<Retained<ProtocolObject<dyn MTLDevice>>> {
        MTLCreateSystemDefaultDevice().context("accessing a compatible Metal device")
    }

    fn new_internal(
        device: Retained<ProtocolObject<dyn MTLDevice>>,
        layer: Option<Retained<CAMetalLayer>>,
        opaque: bool,
        instance_buffer_pool: Arc<Mutex<InstanceBufferPool>>,
    ) -> Result<Self> {
        #[cfg(feature = "runtime_shaders")]
        let library = device
            .newLibraryWithSource_options_error(
                &NSString::from_str(SHADERS_SOURCE_FILE),
                Some(&objc2_metal::MTLCompileOptions::new()),
            )
            .context("building Metal library")?;
        #[cfg(not(feature = "runtime_shaders"))]
        let library = device
            .newLibraryWithData_error(&dispatch2::DispatchData::from_static_bytes(
                SHADERS_METALLIB,
            ))
            .context("loading Metal library")?;

        // Shared memory can be used only if CPU and GPU share the same memory space.
        // https://developer.apple.com/documentation/metal/setting-resource-storage-modes
        // iOS does not support managed resources. Its simulator may report a
        // non-unified host GPU even though resources must still use shared storage.
        let is_unified_memory = cfg!(target_os = "ios") || device.hasUnifiedMemory();
        // Only Apple GPUs can create shared-storage textures on macOS.
        // https://developer.apple.com/documentation/metal/mtlgpufamily
        let is_apple_gpu = device.supportsFamily(MTLGPUFamily::Apple1);

        let path_tiles_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "path_tiles",
            "path_tile_vertex",
            "path_tile_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let shadows_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "shadows",
            "shadow_vertex",
            "shadow_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        // Blending is off so that the blurred pixels replace the ones they were read from.
        let backdrop_blur_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "backdrop_blur",
            "backdrop_blur_vertex",
            "backdrop_blur_fragment",
            MTLPixelFormat::BGRA8Unorm,
            false,
        )?;
        let quads_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "quads",
            "quad_vertex",
            "quad_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let opaque_quads_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "opaque_quads",
            "opaque_quad_vertex",
            "opaque_quad_fragment",
            MTLPixelFormat::BGRA8Unorm,
            false,
        )?;
        let underlines_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "underlines",
            "underline_vertex",
            "underline_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let monochrome_sprites_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "monochrome_sprites",
            "monochrome_sprite_vertex",
            "monochrome_sprite_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let polychrome_sprites_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "polychrome_sprites",
            "polychrome_sprite_vertex",
            "polychrome_sprite_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        let surfaces_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "surfaces",
            "surface_vertex",
            "surface_fragment",
            MTLPixelFormat::BGRA8Unorm,
            true,
        )?;
        // Blending is off so that the transparent output replaces what was drawn beneath it.
        let native_views_pipeline_state = build_pipeline_state(
            &device,
            &library,
            "native_views",
            "native_view_vertex",
            "native_view_fragment",
            MTLPixelFormat::BGRA8Unorm,
            false,
        )?;

        let depth_write_state = build_depth_stencil_state(&device, true)?;
        let depth_test_state = build_depth_stencil_state(&device, false)?;

        let command_queue = device.newCommandQueue().context("creating command queue")?;
        let supports_shared_storage = cfg!(target_os = "ios") || is_apple_gpu;
        #[expect(
            clippy::arc_with_non_send_sync,
            reason = "PlatformWindow::sprite_atlas requires Arc, not Send or Sync"
        )]
        let sprite_atlas = Arc::new(MetalAtlas::new(device.clone(), supports_shared_storage));
        let mut cache = ptr::null_mut();
        // SAFETY: The output pointer is writable and both optional attribute dictionaries are absent.
        let status = unsafe {
            CVMetalTextureCache::create(None, None, &device, None, ptr::NonNull::from(&mut cache))
        };
        anyhow::ensure!(
            status == kCVReturnSuccess,
            "creating CoreVideo Metal texture cache: status {status}"
        );
        let cache = ptr::NonNull::new(cache).context("retrieving CoreVideo Metal texture cache")?;
        // SAFETY: The successful create call transfers ownership of this non-null cache.
        let core_video_texture_cache = unsafe { CFRetained::from_raw(cache) };

        Ok(Self {
            device,
            layer,
            presents_with_transaction: false,
            is_apple_gpu,
            is_unified_memory,
            opaque,
            shows_native_views: false,
            drawable_sampling_enabled: false,
            command_queue,
            path_tiles_pipeline_state,
            shadows_pipeline_state,
            backdrop_blur_pipeline_state,
            backdrop_scratch: None,
            backdrop_blurred: None,
            backdrop_kernels: TwoEntryLru::default(),
            quads_pipeline_state,
            opaque_quads_pipeline_state,
            underlines_pipeline_state,
            monochrome_sprites_pipeline_state,
            polychrome_sprites_pipeline_state,
            surfaces_pipeline_state,
            native_views_pipeline_state,
            depth_write_state,
            depth_test_state,
            depth_texture: None,
            instance_buffer_pool,
            sprite_atlas,
            core_video_texture_cache,
            #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
            headless_render_target: None,
        })
    }

    pub fn layer(&self) -> Option<&CAMetalLayer> {
        self.layer.as_deref()
    }

    pub fn layer_ptr(&self) -> *mut CAMetalLayer {
        self.layer
            .as_ref()
            .map(|layer| Retained::as_ptr(layer).cast_mut())
            .unwrap_or(ptr::null_mut())
    }

    pub fn sprite_atlas(&self) -> &Arc<MetalAtlas> {
        &self.sprite_atlas
    }

    pub fn presents_with_transaction(&self) -> bool {
        self.presents_with_transaction
    }

    pub fn set_presents_with_transaction(&mut self, presents_with_transaction: bool) {
        self.presents_with_transaction = presents_with_transaction;
        if let Some(layer) = &self.layer {
            layer.setPresentsWithTransaction(presents_with_transaction);
        }
    }

    pub fn update_drawable_size(&mut self, size: Size<DevicePixels>) {
        if let Some(layer) = &self.layer {
            layer.setDrawableSize(CGSize::new(size.width.0 as f64, size.height.0 as f64));
        }
    }

    pub fn update_transparency(&mut self, transparent: bool) {
        self.opaque = !transparent;
        if let Some(layer) = &self.layer {
            layer.setOpaque(self.opaque && !self.shows_native_views);
        }
    }

    pub fn destroy(&self) {
        // nothing to do
    }

    pub fn draw(&mut self, scene: &Scene) {
        if !scene.backdrop_blurs.is_empty() {
            self.enable_drawable_sampling();
        }
        let layer = match &self.layer {
            Some(l) => l.clone(),
            None => {
                log::error!(
                    "draw() called on headless renderer - use render_scene_to_image() instead"
                );
                return;
            }
        };
        // Native views sit beneath the layer, so it can only be opaque, and
        // eligible for direct-to-display presentation, while none are showing.
        let shows_native_views = !scene.native_views.is_empty();
        if shows_native_views != self.shows_native_views {
            self.shows_native_views = shows_native_views;
            layer.setOpaque(self.opaque && !shows_native_views);
        }
        let Some(drawable) = layer.nextDrawable() else {
            log::error!(
                "failed to retrieve next drawable, drawable size: {:?}",
                layer.drawableSize()
            );
            return;
        };
        // The drawable was sized when the layer handed it out, which can be
        // before a resize the layer has since taken.
        let texture = drawable.texture();
        let viewport_size: Size<DevicePixels> = size(
            (texture.width() as i32).into(),
            (texture.height() as i32).into(),
        );

        let command_buffer = match self.render_frame(scene, &drawable.texture(), viewport_size) {
            Ok(command_buffer) => command_buffer,
            Err(error) => {
                log::error!("failed to render: {error:#}");
                return;
            }
        };

        if self.presents_with_transaction {
            command_buffer.commit();
            command_buffer.waitUntilScheduled();
            drawable.present();
        } else {
            command_buffer.presentDrawable(ProtocolObject::from_ref(&*drawable));
            command_buffer.commit();
        }
    }

    fn render_frame(
        &mut self,
        scene: &Scene,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let mut writer = InstanceBufferWriter::new(
            &self.device,
            &self.instance_buffer_pool,
            self.is_unified_memory,
        )?;
        let instance_bindings = write_instances(scene, &mut writer).with_context(|| {
            format!(
                "writing instance data: {} paths, {} shadows, {} quads, {} underlines, {} mono, {} poly, {} surfaces, {} blurs",
                scene.paths.len(),
                scene.shadows.len(),
                scene.quads.len(),
                scene.underlines.len(),
                scene.monochrome_sprites.len(),
                scene.polychrome_sprites.len(),
                scene.surfaces.len(),
                scene.backdrop_blurs.len(),
            )
        })?;
        let mut surface_textures = Vec::new();
        let command_buffer = self.draw_primitives_to_texture(
            scene,
            &instance_bindings,
            texture,
            viewport_size,
            &mut surface_textures,
        )?;

        let instance_buffer_pool = self.instance_buffer_pool.clone();
        let frame_resources = Cell::new(Some((writer.finish(), surface_textures)));
        let block = RcBlock::new(
            move |_: ptr::NonNull<ProtocolObject<dyn MTLCommandBuffer>>| {
                if let Some((instance_buffer, _surface_textures)) = frame_resources.take() {
                    instance_buffer_pool.lock().release(instance_buffer);
                }
            },
        );
        // SAFETY: Metal copies the live block and invokes it once after this frame completes.
        // Its captures own the frame resources and use the pool mutex when returning the buffer.
        unsafe {
            command_buffer.addCompletedHandler(RcBlock::as_ptr(&block));
        }

        Ok(command_buffer)
    }

    /// Renders the scene to a texture and returns the pixel data as an RGBA image.
    /// This does not present the frame to screen - useful for visual testing
    /// where we want to capture what would be rendered without displaying it.
    ///
    /// Note: This requires a layer-backed renderer. For headless rendering,
    /// use `render_scene_to_image()` instead.
    #[cfg(any(test, feature = "test-support"))]
    pub fn render_to_image(&mut self, scene: &Scene) -> Result<RgbaImage> {
        let layer = self
            .layer
            .clone()
            .ok_or_else(|| anyhow::anyhow!("render_to_image requires a layer-backed renderer"))?;
        let viewport_size = layer.drawableSize();
        let viewport_size: Size<DevicePixels> = size(
            (viewport_size.width.ceil() as i32).into(),
            (viewport_size.height.ceil() as i32).into(),
        );
        // Taking a drawable would cost the window one of its few drawables,
        // so render into a texture we own.
        self.render_offscreen(scene, viewport_size)
    }

    /// Renders a scene to an image without requiring a window or CAMetalLayer.
    ///
    /// This is the primary method for headless rendering. It creates an offscreen
    /// texture, renders the scene to it, and returns the pixel data as an RGBA image.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> Result<RgbaImage> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene_to_image: {:?}", size);
        }

        // Headless callers do not have a Cocoa event-loop pool to release
        // autoreleased command buffers and render-pass descriptors.
        objc2::rc::autoreleasepool(|_| self.render_offscreen(scene, size))
    }

    /// Renders a scene into a new offscreen texture of `size` and reads it
    /// back, without presenting anything.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    fn render_offscreen(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<RgbaImage> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_offscreen: {:?}", size);
        }

        let texture_descriptor = MTLTextureDescriptor::new();
        // SAFETY: The dimensions are positive and this descriptor creates a 2D texture.
        unsafe {
            texture_descriptor.setWidth(size.width.0 as usize);
            texture_descriptor.setHeight(size.height.0 as usize);
        }
        texture_descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        texture_descriptor.setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
        // Like the atlas, only Apple GPUs can create shared textures on macOS;
        // Intel Macs cannot, even with unified memory. iOS has no managed storage.
        let uses_shared_storage = cfg!(target_os = "ios") || self.is_apple_gpu;
        texture_descriptor.setStorageMode(if uses_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let target_texture = self
            .device
            .newTextureWithDescriptor(&texture_descriptor)
            .context("allocating offscreen render target")?;

        let command_buffer = self.render_frame(scene, &target_texture, size)?;

        // Managed textures require an explicit blit synchronize before the CPU
        // can read back the rendered data. Without this, get_bytes returns
        // stale zeros.
        if !uses_shared_storage {
            let blit = command_buffer
                .blitCommandEncoder()
                .context("creating blit command encoder")?;
            blit.synchronizeResource(ProtocolObject::from_ref(&*target_texture));
            blit.endEncoding();
        }

        command_buffer.commit();
        command_buffer.waitUntilCompleted();
        ensure_command_buffer_completed(&command_buffer)?;

        read_texture_to_image(&target_texture)
    }

    /// Renders a scene to a reused offscreen texture without reading pixels
    /// back or blocking on GPU completion.
    ///
    /// This mirrors the CPU cost of presenting a frame to a window (scene
    /// encoding, instance buffer writes, command submission) and is used by
    /// headless benchmark rendering, where the produced pixels are never
    /// inspected.
    #[cfg(any(test, feature = "bench-support", feature = "test-support"))]
    pub fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> Result<()> {
        if size.width.0 <= 0 || size.height.0 <= 0 {
            anyhow::bail!("Invalid size for render_scene: {:?}", size);
        }

        objc2::rc::autoreleasepool(|_| {
            let needs_new_target = self.headless_render_target.as_ref().is_none_or(|texture| {
                texture.width() != size.width.0 as usize
                    || texture.height() != size.height.0 as usize
            });
            if needs_new_target {
                let texture_descriptor = MTLTextureDescriptor::new();
                unsafe {
                    texture_descriptor.setWidth(size.width.0 as usize);
                    texture_descriptor.setHeight(size.height.0 as usize);
                }
                texture_descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
                texture_descriptor
                    .setUsage(MTLTextureUsage::RenderTarget | MTLTextureUsage::ShaderRead);
                texture_descriptor.setStorageMode(MTLStorageMode::Private);
                self.headless_render_target = Some(
                    self.device
                        .newTextureWithDescriptor(&texture_descriptor)
                        .context("allocating headless render target")?,
                );
            }
            let target_texture = self
                .headless_render_target
                .clone()
                .context("retrieving headless render target")?;

            let command_buffer = self.render_frame(scene, &target_texture, size)?;

            // Commit without waiting, mirroring presentation to a real window where
            // the CPU doesn't block on the GPU.
            command_buffer.commit();
            Ok(())
        })
    }

    fn draw_primitives_to_texture(
        &mut self,
        scene: &Scene,
        instance_bindings: &InstanceBindings,
        texture: &ProtocolObject<dyn MTLTexture>,
        viewport_size: Size<DevicePixels>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<Retained<ProtocolObject<dyn MTLCommandBuffer>>> {
        let command_queue = self.command_queue.clone();
        let command_buffer = command_queue
            .commandBuffer()
            .context("creating command buffer")?;
        let alpha = if self.opaque { 1. } else { 0. };
        let depth_texture = self.depth_texture_matching(texture)?;
        let frame = FrameTarget {
            command_buffer: &command_buffer,
            texture,
            depth_texture: &depth_texture,
            viewport_size,
            depth_scale: quad_depth_scale(scene.quads.len()),
        };
        let depth_scale = frame.depth_scale;

        // A frame is one render pass, unless it has backdrop blurs. A pass
        // can't read its own target, so the pass that is open ends at each
        // blur, and the rest of the frame is drawn in a new one.
        let backdrop_blurs = backdrop_blur_passes(scene, texture, viewport_size);
        if backdrop_blurs.is_empty() {
            self.backdrop_scratch = None;
            self.backdrop_blurred = None;
        }
        let mut pending_blurs = backdrop_blurs.iter().peekable();

        let mut command_encoder = frame.begin_pass(Some(MTLClearColor {
            red: 0.,
            green: 0.,
            blue: 0.,
            alpha,
        }))?;

        // Opaque quads are drawn ahead of everything else in their pass. A
        // blur has to read the frame without what is painted over it, so a
        // pass only draws ahead the quads that come before the next blur.
        let quads_end = quads_end_before(scene, pending_blurs.peek().copied());
        self.draw_opaque_quads(0..quads_end, instance_bindings, &command_encoder);
        command_encoder.setDepthStencilState(Some(&self.depth_test_state));

        let mut quad_cursor: u32 = 0;
        let mut path_tile_cursor = 0;
        for batch in scene.batches() {
            // The scene ends its batches at each blur, so everything up to a
            // blur's order is drawn once a batch after it comes up.
            let batch_order = scene.batch_order(&batch);
            let mut pass_restarted = false;
            while let Some(blur) = pending_blurs.next_if(|blur| blur.order < batch_order) {
                command_encoder =
                    self.encode_backdrop_blur(blur, instance_bindings, &frame, command_encoder)?;
                pass_restarted = true;
            }
            if pass_restarted {
                let quads_end = quads_end_before(scene, pending_blurs.peek().copied());
                self.draw_opaque_quads(
                    quad_cursor as usize..quads_end,
                    instance_bindings,
                    &command_encoder,
                );
                command_encoder.setDepthStencilState(Some(&self.depth_test_state));
            }

            // Quad shaders assign each quad its own depth.
            // In every other batch type, the depth is fixed to the position of the quad cursor.
            let (znear, zfar) = if matches!(&batch, PrimitiveBatch::Quads(_)) {
                (0.0, 1.0)
            } else {
                let depth = quad_depth(quad_cursor, depth_scale) as f64;
                (depth, depth)
            };
            command_encoder.setViewport(MTLViewport {
                originX: 0.0,
                originY: 0.0,
                width: i32::from(viewport_size.width) as f64,
                height: i32::from(viewport_size.height) as f64,
                znear,
                zfar,
            });

            match batch {
                PrimitiveBatch::Shadows(range) => {
                    self.draw_shadows(range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::Quads(range) => {
                    quad_cursor += range.len() as u32;
                    self.draw_quads(range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::Paths(range) => {
                    let tiles_start = path_tile_cursor;
                    path_tile_cursor += scene.paths[range]
                        .iter()
                        .map(PaintedPath::tile_count)
                        .sum::<usize>();
                    self.draw_path_tiles(
                        tiles_start..path_tile_cursor,
                        instance_bindings,
                        &command_encoder,
                    )
                }
                PrimitiveBatch::Underlines(range) => {
                    self.draw_underlines(range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::MonochromeSprites { texture_id, range } => self
                    .draw_monochrome_sprites(
                        texture_id,
                        range,
                        instance_bindings,
                        &command_encoder,
                    ),
                PrimitiveBatch::PolychromeSprites { texture_id, range } => self
                    .draw_polychrome_sprites(
                        texture_id,
                        range,
                        instance_bindings,
                        &command_encoder,
                    ),
                PrimitiveBatch::Surfaces(range) => {
                    if let Err(error) = self.draw_surfaces(
                        &scene.surfaces[range.clone()],
                        range.start,
                        instance_bindings,
                        &command_encoder,
                        surface_textures,
                    ) {
                        command_encoder.endEncoding();
                        return Err(error);
                    }
                }
                PrimitiveBatch::NativeViews(range) => {
                    self.draw_native_views(range, instance_bindings, &command_encoder)
                }
                PrimitiveBatch::SubpixelSprites { .. } => unreachable!(),
            }
        }

        // Blurs that nothing is painted over.
        for blur in pending_blurs {
            command_encoder =
                self.encode_backdrop_blur(blur, instance_bindings, &frame, command_encoder)?;
        }

        command_encoder.endEncoding();

        Ok(command_buffer)
    }

    /// Replaces the pixels beneath a blur with a Gaussian blur of the frame
    /// drawn so far.
    ///
    /// The open render pass ends so that a blit can copy the pixels the blur
    /// reads, an `MPSImageGaussianBlur` kernel blurs the copy, and a new pass
    /// draws the blurred pixels back inside the rounded bounds. Returns the
    /// new pass's encoder, which has drawn no opaque quads and has no depth
    /// state yet.
    fn encode_backdrop_blur(
        &mut self,
        blur: &BackdropBlurPass,
        instance_bindings: &InstanceBindings,
        frame: &FrameTarget,
        command_encoder: Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>,
    ) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
        command_encoder.endEncoding();

        let (scratch, blurred) = self.ensure_backdrop_scratch(frame.texture)?;
        let snapshot = blur.regions.snapshot;
        let blit = frame
            .command_buffer
            .blitCommandEncoder()
            .context("creating backdrop blit command encoder")?;
        // SAFETY: The snapshot region lies within the viewport, which both textures span.
        // Metal retains the textures until the command buffer completes.
        unsafe {
            blit.copyFromTexture_sourceSlice_sourceLevel_sourceOrigin_sourceSize_toTexture_destinationSlice_destinationLevel_destinationOrigin(
                frame.texture,
                0,
                0,
                snapshot.origin(),
                snapshot.size(),
                &scratch,
                0,
                0,
                snapshot.origin(),
            );
        }
        blit.endEncoding();

        let kernel = self.ensure_gaussian_kernel(blur.sigma);
        let destination = blur.regions.destination;
        // SAFETY: The clip rect lies within both same-sized textures, and Metal
        // retains the textures and encoded kernel work until the command buffer completes.
        unsafe {
            kernel.setClipRect(destination.mtl_region());
            kernel.setOffset(MPSOffset {
                x: destination.x as isize,
                y: destination.y as isize,
                z: 0,
            });
            kernel.encodeToCommandBuffer_sourceTexture_destinationTexture(
                frame.command_buffer,
                &scratch,
                &blurred,
            );
        }

        let command_encoder = frame.begin_pass(None)?;
        self.draw_backdrop_blur(
            blur.index,
            instance_bindings,
            frame.viewport_size,
            &scratch,
            &blurred,
            destination,
            &command_encoder,
        );
        Ok(command_encoder)
    }

    /// Returns the snapshot and blurred textures, sized and formatted like `drawable`.
    fn ensure_backdrop_scratch(
        &mut self,
        drawable: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<(
        Retained<ProtocolObject<dyn MTLTexture>>,
        Retained<ProtocolObject<dyn MTLTexture>>,
    )> {
        let (width, height, format) = (drawable.width(), drawable.height(), drawable.pixelFormat());
        if let (Some(scratch), Some(blurred)) = (&self.backdrop_scratch, &self.backdrop_blurred)
            && scratch.width() == width
            && scratch.height() == height
            && scratch.pixelFormat() == format
        {
            return Ok((scratch.clone(), blurred.clone()));
        }

        let descriptor = MTLTextureDescriptor::new();
        descriptor.setTextureType(MTLTextureType::Type2D);
        descriptor.setPixelFormat(format);
        // SAFETY: The drawable's dimensions are positive and this descriptor creates a 2D texture.
        unsafe {
            descriptor.setWidth(width);
            descriptor.setHeight(height);
        }
        descriptor.setUsage(MTLTextureUsage::ShaderRead);
        descriptor.setStorageMode(MTLStorageMode::Private);
        let scratch = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating backdrop snapshot texture")?;

        descriptor.setUsage(MTLTextureUsage::ShaderRead | MTLTextureUsage::ShaderWrite);
        let blurred = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating backdrop blur texture")?;

        self.backdrop_scratch = Some(scratch.clone());
        self.backdrop_blurred = Some(blurred.clone());
        Ok((scratch, blurred))
    }

    fn enable_drawable_sampling(&mut self) {
        if self.drawable_sampling_enabled {
            return;
        }
        if let Some(layer) = &self.layer {
            layer.setFramebufferOnly(false);
            self.drawable_sampling_enabled = true;
        }
    }

    fn ensure_gaussian_kernel(&mut self, sigma: f32) -> Retained<MPSImageGaussianBlur> {
        if let Some(kernel) = self.backdrop_kernels.get(sigma) {
            return kernel.clone();
        }

        // SAFETY: The device outlives the kernel and sigma is a finite, positive pixel count.
        let kernel = unsafe {
            let kernel = MPSImageGaussianBlur::initWithDevice_sigma(
                MPSImageGaussianBlur::alloc(),
                &self.device,
                sigma,
            );
            // `MPSImageEdgeModeClamp` avoids transparent-black bleed at window edges.
            kernel.setEdgeMode(MPSImageEdgeMode::Clamp);
            kernel
        };
        // Dropping the evicted entry releases that kernel.
        self.backdrop_kernels.insert(sigma, kernel.clone());
        kernel
    }

    /// Draws the blurred copy of the frame over `destination`, in a pass that
    /// has no depth state set, so nothing is tested or written.
    fn draw_backdrop_blur(
        &self,
        blur_index: usize,
        instance_bindings: &InstanceBindings,
        viewport_size: Size<DevicePixels>,
        original_texture: &ProtocolObject<dyn MTLTexture>,
        blurred_texture: &ProtocolObject<dyn MTLTexture>,
        destination: TextureRegion,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        command_encoder.setScissorRect(destination.scissor_rect());
        command_encoder.setRenderPipelineState(&self.backdrop_blur_pipeline_state);
        // SAFETY: The scene's blur at `blur_index` matches the uploaded shader layout and slot.
        // Metal retains the buffer and textures, and writer.finish publishes the buffer's writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.backdrop_blurs.buffer),
                instance_bindings.backdrop_blurs.offset,
                BackdropBlurInputIndex::Blurs as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.backdrop_blurs.buffer),
                instance_bindings.backdrop_blurs.offset,
                BackdropBlurInputIndex::Blurs as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(blurred_texture),
                BackdropBlurInputIndex::BlurredTexture as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(original_texture),
                BackdropBlurInputIndex::OriginalTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                1,
                blur_index,
            );
        }
        command_encoder.setScissorRect(MTLScissorRect {
            x: 0,
            y: 0,
            width: viewport_size.width.0 as usize,
            height: viewport_size.height.0 as usize,
        });
    }

    fn depth_texture_matching(
        &mut self,
        target: &ProtocolObject<dyn MTLTexture>,
    ) -> Result<Retained<ProtocolObject<dyn MTLTexture>>> {
        if let Some(depth_texture) = &self.depth_texture
            && depth_texture.width() == target.width()
            && depth_texture.height() == target.height()
        {
            return Ok(depth_texture.clone());
        }
        let descriptor = MTLTextureDescriptor::new();
        // SAFETY: The size is the size of an existing render target, which the device supports.
        unsafe {
            descriptor.setWidth(target.width());
            descriptor.setHeight(target.height());
        }
        descriptor.setPixelFormat(MTLPixelFormat::Depth32Float);
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        // The depth buffer never leaves its render pass, so Apple GPUs can keep
        // it in tile memory without allocating any backing store.
        descriptor.setStorageMode(if self.is_apple_gpu {
            MTLStorageMode::Memoryless
        } else {
            MTLStorageMode::Private
        });
        let depth_texture = self
            .device
            .newTextureWithDescriptor(&descriptor)
            .context("allocating depth texture")?;
        self.depth_texture = Some(depth_texture.clone());
        Ok(depth_texture)
    }

    /// Draws the opaque quads in `quads` front to back, writing their depth.
    fn draw_opaque_quads(
        &self,
        quads: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quads.is_empty() {
            return;
        }
        // The shader counts instances down from the last quad, so the range's
        // end stands in for the count and its length for the instances.
        let quad_count_value = quads.end as u32;

        command_encoder.setRenderPipelineState(&self.opaque_quads_pipeline_state);
        command_encoder.setDepthStencilState(Some(&self.depth_write_state));
        // SAFETY: The scene's quads and the copied count match the shader layouts and slots.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&quad_count_value).cast(),
                mem::size_of_val(&quad_count_value),
                QuadInputIndex::QuadCount as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quads.len(),
                0,
            );
        }
    }

    fn draw_native_views(
        &self,
        native_views: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if native_views.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.native_views_pipeline_state);
        // SAFETY: The SurfaceBounds instances match the shader layout and slot.
        // Metal retains the buffer, and writer.finish publishes its writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.native_views.buffer),
                instance_bindings.native_views.offset,
                SurfaceInputIndex::Surfaces as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                native_views.len(),
                native_views.start,
            );
        }
    }

    fn draw_path_tiles(
        &self,
        tiles: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if tiles.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.path_tiles_pipeline_state);
        // SAFETY: The scene's tile range and its curves and paints match the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.path_tiles.buffer),
                instance_bindings.path_tiles.offset,
                PathTileInputIndex::Tiles as usize,
            );
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.path_paints.buffer),
                instance_bindings.path_paints.offset,
                PathTileInputIndex::Paints as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_tiles.buffer),
                instance_bindings.path_tiles.offset,
                PathTileInputIndex::Tiles as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_curves.buffer),
                instance_bindings.path_curves.offset,
                PathTileInputIndex::Curves as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.path_paints.buffer),
                instance_bindings.path_paints.offset,
                PathTileInputIndex::Paints as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                tiles.len(),
                tiles.start,
            );
        }
    }

    fn draw_shadows(
        &self,
        shadows: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if shadows.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.shadows_pipeline_state);
        // SAFETY: The scene's shadow range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.shadows.buffer),
                instance_bindings.shadows.offset,
                ShadowInputIndex::Shadows as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.shadows.buffer),
                instance_bindings.shadows.offset,
                ShadowInputIndex::Shadows as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                shadows.len(),
                shadows.start,
            );
        }
    }

    fn draw_quads(
        &self,
        quads: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if quads.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.quads_pipeline_state);
        // SAFETY: The scene's quad range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.quads.buffer),
                instance_bindings.quads.offset,
                QuadInputIndex::Quads as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                quads.len(),
                quads.start,
            );
        }
    }

    fn draw_underlines(
        &self,
        underlines: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if underlines.is_empty() {
            return;
        }

        command_encoder.setRenderPipelineState(&self.underlines_pipeline_state);
        // SAFETY: The scene's underline range matches the uploaded shader layouts and slots.
        // Metal retains the buffers, and writer.finish publishes their writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.underlines.buffer),
                instance_bindings.underlines.offset,
                UnderlineInputIndex::Underlines as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.underlines.buffer),
                instance_bindings.underlines.offset,
                UnderlineInputIndex::Underlines as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                underlines.len(),
                underlines.start,
            );
        }
    }

    fn draw_monochrome_sprites(
        &self,
        texture_id: AtlasTextureId,
        sprites: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if sprites.is_empty() {
            return;
        }

        let Some(texture) = self.sprite_atlas.metal_texture(texture_id) else {
            return;
        };
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder.setRenderPipelineState(&self.monochrome_sprites_pipeline_state);
        // SAFETY: The scene's sprite range and copied sizes match the shader layouts and slots.
        // Metal retains the buffers and texture, and writer.finish publishes the instance writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.monochrome_sprites.buffer),
                instance_bindings.monochrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&texture_size).cast(),
                mem::size_of_val(&texture_size),
                SpriteInputIndex::AtlasTextureSize as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.monochrome_sprites.buffer),
                instance_bindings.monochrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(&texture),
                SpriteInputIndex::AtlasTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                sprites.len(),
                sprites.start,
            );
        }
    }

    fn draw_polychrome_sprites(
        &self,
        texture_id: AtlasTextureId,
        sprites: Range<usize>,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
    ) {
        if sprites.is_empty() {
            return;
        }

        let Some(texture) = self.sprite_atlas.metal_texture(texture_id) else {
            return;
        };
        let texture_size = size(
            DevicePixels(texture.width() as i32),
            DevicePixels(texture.height() as i32),
        );
        command_encoder.setRenderPipelineState(&self.polychrome_sprites_pipeline_state);
        // SAFETY: The scene's sprite range and copied sizes match the shader layouts and slots.
        // Metal retains the buffers and texture, and writer.finish publishes the instance writes.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.polychrome_sprites.buffer),
                instance_bindings.polychrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setVertexBytes_length_atIndex(
                ptr::NonNull::from(&texture_size).cast(),
                mem::size_of_val(&texture_size),
                SpriteInputIndex::AtlasTextureSize as usize,
            );
            command_encoder.setFragmentBuffer_offset_atIndex(
                Some(&instance_bindings.polychrome_sprites.buffer),
                instance_bindings.polychrome_sprites.offset,
                SpriteInputIndex::Sprites as usize,
            );
            command_encoder.setFragmentTexture_atIndex(
                Some(&texture),
                SpriteInputIndex::AtlasTexture as usize,
            );
            command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                MTLPrimitiveType::TriangleStrip,
                0,
                4,
                sprites.len(),
                sprites.start,
            );
        }
    }

    fn draw_surfaces(
        &mut self,
        surfaces: &[PaintSurface],
        first_surface: usize,
        instance_bindings: &InstanceBindings,
        command_encoder: &ProtocolObject<dyn MTLRenderCommandEncoder>,
        surface_textures: &mut Vec<CFRetained<CVMetalTexture>>,
    ) -> Result<()> {
        if surfaces.is_empty() {
            return Ok(());
        }

        command_encoder.setRenderPipelineState(&self.surfaces_pipeline_state);
        // SAFETY: The SurfaceBounds instances match the shader layout and slot.
        // Metal retains the buffers, and writer.finish publishes CPU writes before submission.
        unsafe {
            command_encoder.setVertexBuffer_offset_atIndex(
                Some(&instance_bindings.surfaces.buffer),
                instance_bindings.surfaces.offset,
                SurfaceInputIndex::Surfaces as usize,
            );
        }

        for (index, surface) in surfaces.iter().enumerate() {
            let image_buffer = &surface.image_buffer;
            let texture_size = size(
                DevicePixels::from(CVPixelBufferGetWidth(image_buffer) as i32),
                DevicePixels::from(CVPixelBufferGetHeight(image_buffer) as i32),
            );

            let pixel_format = CVPixelBufferGetPixelFormatType(image_buffer);
            anyhow::ensure!(
                pixel_format == kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                "unsupported surface pixel format: {pixel_format:#x}"
            );

            let plane_texture = |plane, format| -> Result<CFRetained<CVMetalTexture>> {
                let width = CVPixelBufferGetWidthOfPlane(image_buffer, plane);
                let height = CVPixelBufferGetHeightOfPlane(image_buffer, plane);
                let mut texture = ptr::null_mut();
                // SAFETY: The buffer has two planes matching these formats and dimensions, and the output pointer is writable.
                let status = unsafe {
                    CVMetalTextureCache::create_texture_from_image(
                        None,
                        &self.core_video_texture_cache,
                        image_buffer,
                        None,
                        format,
                        width,
                        height,
                        plane,
                        ptr::NonNull::from(&mut texture),
                    )
                };
                anyhow::ensure!(
                    status == kCVReturnSuccess,
                    "creating CoreVideo Metal texture for plane {plane}: status {status}"
                );
                let texture =
                    ptr::NonNull::new(texture).context("retrieving CoreVideo Metal texture")?;
                // SAFETY: The successful create call transfers ownership of this non-null texture.
                Ok(unsafe { CFRetained::from_raw(texture) })
            };
            let y_texture = plane_texture(0, MTLPixelFormat::R8Unorm)?;
            let cb_cr_texture = plane_texture(1, MTLPixelFormat::RG8Unorm)?;
            let y_metal_texture =
                CVMetalTextureGetTexture(&y_texture).context("retrieving luma Metal texture")?;
            let cb_cr_metal_texture = CVMetalTextureGetTexture(&cb_cr_texture)
                .context("retrieving chroma Metal texture")?;

            // SAFETY: The size is copied from a live value, and both planes match their shader texture slots.
            // The frame completion handler retains the CoreVideo wrappers until GPU reads finish.
            unsafe {
                command_encoder.setVertexBytes_length_atIndex(
                    ptr::NonNull::from(&texture_size).cast(),
                    mem::size_of_val(&texture_size),
                    SurfaceInputIndex::TextureSize as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&y_metal_texture),
                    SurfaceInputIndex::YTexture as usize,
                );
                command_encoder.setFragmentTexture_atIndex(
                    Some(&cb_cr_metal_texture),
                    SurfaceInputIndex::CbCrTexture as usize,
                );
            }
            surface_textures.extend([y_texture, cb_cr_texture]);

            // SAFETY: This draws one instance within the uploaded scene's surface range.
            unsafe {
                command_encoder.drawPrimitives_vertexStart_vertexCount_instanceCount_baseInstance(
                    MTLPrimitiveType::TriangleStrip,
                    0,
                    4,
                    1,
                    first_surface + index,
                );
            }
        }
        Ok(())
    }
}

fn new_command_encoder_for_texture(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
    texture: &ProtocolObject<dyn MTLTexture>,
    depth_texture: &ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
    clear_color: Option<MTLClearColor>,
) -> Result<Retained<ProtocolObject<dyn MTLRenderCommandEncoder>>> {
    let render_pass_descriptor = MTLRenderPassDescriptor::new();
    // SAFETY: Index zero is within the render pass's color attachment array.
    let color_attachment = unsafe {
        render_pass_descriptor
            .colorAttachments()
            .objectAtIndexedSubscript(0)
    };
    color_attachment.setTexture(Some(texture));
    color_attachment.setStoreAction(MTLStoreAction::Store);
    match clear_color {
        Some(clear_color) => {
            color_attachment.setLoadAction(MTLLoadAction::Clear);
            color_attachment.setClearColor(clear_color);
        }
        None => color_attachment.setLoadAction(MTLLoadAction::Load),
    }

    let depth_attachment = render_pass_descriptor.depthAttachment();
    depth_attachment.setTexture(Some(depth_texture));
    depth_attachment.setLoadAction(MTLLoadAction::Clear);
    depth_attachment.setClearDepth(0.0);
    // The depth buffer is only needed within this pass.
    depth_attachment.setStoreAction(MTLStoreAction::DontCare);

    let command_encoder = command_buffer
        .renderCommandEncoderWithDescriptor(&render_pass_descriptor)
        .context("creating render command encoder")?;
    command_encoder.setViewport(MTLViewport {
        originX: 0.0,
        originY: 0.0,
        width: i32::from(viewport_size.width) as f64,
        height: i32::from(viewport_size.height) as f64,
        znear: 0.0,
        zfar: 1.0,
    });
    Ok(command_encoder)
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn read_texture_to_image(texture: &ProtocolObject<dyn MTLTexture>) -> Result<RgbaImage> {
    let width = texture.width() as u32;
    let height = texture.height() as u32;
    let bytes_per_row = width as usize * 4;
    let mut pixels = vec![0u8; height as usize * bytes_per_row];

    let region = MTLRegion {
        origin: MTLOrigin { x: 0, y: 0, z: 0 },
        size: MTLSize {
            width: width as usize,
            height: height as usize,
            depth: 1,
        },
    };
    unsafe {
        texture.getBytes_bytesPerRow_fromRegion_mipmapLevel(
            ptr::NonNull::from(pixels.as_mut_slice()).cast(),
            bytes_per_row,
            region,
            0,
        );
    }

    // Convert BGRA to RGBA (swap B and R channels)
    for chunk in pixels.chunks_exact_mut(4) {
        chunk.swap(0, 2);
    }

    RgbaImage::from_raw(width, height, pixels).context("creating RGBA image from pixel data")
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
fn ensure_command_buffer_completed(
    command_buffer: &ProtocolObject<dyn MTLCommandBuffer>,
) -> Result<()> {
    let status = command_buffer.status();
    anyhow::ensure!(
        status == objc2_metal::MTLCommandBufferStatus::Completed,
        "Metal command buffer completed with status {status:?}: {}",
        command_buffer
            .error()
            .map(|error| error.localizedDescription().to_string())
            .as_deref()
            .unwrap_or("no error description")
    );
    Ok(())
}

/// The blurs of a scene that this frame can draw, in drawing order.
///
/// A blur clipped out of the viewport has nothing to replace. A drawable the
/// layer handed out before its drawables were made readable can't be copied,
/// so that frame draws no blur and shows the caller's translucent tint.
fn backdrop_blur_passes(
    scene: &Scene,
    texture: &ProtocolObject<dyn MTLTexture>,
    viewport_size: Size<DevicePixels>,
) -> Vec<BackdropBlurPass> {
    if scene.backdrop_blurs.is_empty() || texture.isFramebufferOnly() {
        return Vec::new();
    }
    scene
        .backdrop_blurs
        .iter()
        .enumerate()
        .filter_map(|(index, blur)| {
            Some(BackdropBlurPass {
                index,
                order: blur.order,
                sigma: blur.blur_radius.0.max(1.),
                regions: backdrop_blur_regions(blur, viewport_size)?,
            })
        })
        .collect()
}

/// Where the quads drawn before `next_blur` end in the scene's quads, which
/// are sorted by order. A blur is drawn after everything at its own order.
fn quads_end_before(scene: &Scene, next_blur: Option<&BackdropBlurPass>) -> usize {
    match next_blur {
        Some(blur) => scene.quads.partition_point(|quad| quad.order <= blur.order),
        None => scene.quads.len(),
    }
}

fn build_pipeline_state(
    device: &ProtocolObject<dyn MTLDevice>,
    library: &ProtocolObject<dyn MTLLibrary>,
    label: &str,
    vertex_fn_name: &str,
    fragment_fn_name: &str,
    pixel_format: MTLPixelFormat,
    blending: bool,
) -> Result<Retained<ProtocolObject<dyn MTLRenderPipelineState>>> {
    let vertex_fn = library
        .newFunctionWithName(&NSString::from_str(vertex_fn_name))
        .with_context(|| format!("locating vertex function {vertex_fn_name}"))?;
    let fragment_fn = library
        .newFunctionWithName(&NSString::from_str(fragment_fn_name))
        .with_context(|| format!("locating fragment function {fragment_fn_name}"))?;

    let descriptor = MTLRenderPipelineDescriptor::new();
    descriptor.setLabel(Some(&NSString::from_str(label)));
    descriptor.setVertexFunction(Some(vertex_fn.as_ref()));
    descriptor.setFragmentFunction(Some(fragment_fn.as_ref()));
    // SAFETY: Index zero is within the pipeline's color attachment array.
    let color_attachment = unsafe { descriptor.colorAttachments().objectAtIndexedSubscript(0) };
    color_attachment.setPixelFormat(pixel_format);
    color_attachment.setBlendingEnabled(blending);
    color_attachment.setRgbBlendOperation(MTLBlendOperation::Add);
    color_attachment.setAlphaBlendOperation(MTLBlendOperation::Add);
    color_attachment.setSourceRGBBlendFactor(MTLBlendFactor::SourceAlpha);
    color_attachment.setSourceAlphaBlendFactor(MTLBlendFactor::One);
    color_attachment.setDestinationRGBBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    color_attachment.setDestinationAlphaBlendFactor(MTLBlendFactor::OneMinusSourceAlpha);
    descriptor.setDepthAttachmentPixelFormat(MTLPixelFormat::Depth32Float);

    device
        .newRenderPipelineStateWithDescriptor_error(&descriptor)
        .with_context(|| format!("creating {label} render pipeline"))
}

fn build_depth_stencil_state(
    device: &ProtocolObject<dyn MTLDevice>,
    write_depth: bool,
) -> Result<Retained<ProtocolObject<dyn MTLDepthStencilState>>> {
    let descriptor = MTLDepthStencilDescriptor::new();
    descriptor.setDepthCompareFunction(MTLCompareFunction::Greater);
    descriptor.setDepthWriteEnabled(write_depth);
    device
        .newDepthStencilStateWithDescriptor(&descriptor)
        .context("creating depth stencil state")
}

#[derive(Clone)]
struct InstanceBinding {
    buffer: Retained<ProtocolObject<dyn MTLBuffer>>,
    offset: usize,
}

struct InstanceBindings {
    quads: InstanceBinding,
    path_tiles: InstanceBinding,
    path_curves: InstanceBinding,
    path_paints: InstanceBinding,
    shadows: InstanceBinding,
    backdrop_blurs: InstanceBinding,
    underlines: InstanceBinding,
    monochrome_sprites: InstanceBinding,
    polychrome_sprites: InstanceBinding,
    surfaces: InstanceBinding,
    native_views: InstanceBinding,
}

fn write_instances(scene: &Scene, writer: &mut InstanceBufferWriter) -> Result<InstanceBindings> {
    let mut path_paints = Vec::with_capacity(scene.paths.len());
    let mut path_curves = Vec::new();
    let mut path_tiles = Vec::new();
    for path in &scene.paths {
        path.append_to(&mut path_paints, &mut path_curves, &mut path_tiles);
    }
    Ok(InstanceBindings {
        quads: writer.write(&scene.quads)?,
        path_tiles: writer.write(&path_tiles)?,
        path_curves: writer.write(&path_curves)?,
        path_paints: writer.write(&path_paints)?,
        shadows: writer.write(&scene.shadows)?,
        backdrop_blurs: writer.write(&scene.backdrop_blurs)?,
        underlines: writer.write(&scene.underlines)?,
        monochrome_sprites: writer.write(&scene.monochrome_sprites)?,
        polychrome_sprites: writer.write(&scene.polychrome_sprites)?,
        surfaces: writer.write_iter(scene.surfaces.iter().map(|surface| SurfaceBounds {
            bounds: surface.bounds,
            content_mask: surface.content_mask,
        }))?,
        native_views: writer.write_iter(scene.native_views.iter().map(|native_view| {
            SurfaceBounds {
                bounds: native_view.bounds,
                content_mask: native_view.content_mask,
            }
        }))?,
    })
}

struct InstanceBufferWriter {
    device: Retained<ProtocolObject<dyn MTLDevice>>,
    pool: Arc<Mutex<InstanceBufferPool>>,
    unified_memory: bool,
    filled: Vec<(InstanceBuffer, usize)>,
    current: InstanceBuffer,
    offset: usize,
}

impl InstanceBufferWriter {
    fn new(
        device: &ProtocolObject<dyn MTLDevice>,
        pool: &Arc<Mutex<InstanceBufferPool>>,
        unified_memory: bool,
    ) -> Result<Self> {
        let current = pool.lock().acquire(device, unified_memory)?;
        Ok(Self {
            device: device.retain(),
            pool: pool.clone(),
            unified_memory,
            filled: Vec::new(),
            current,
            offset: 0,
        })
    }

    fn allocate<T>(&mut self, count: usize) -> Result<(InstanceBinding, &mut [MaybeUninit<T>])> {
        let size = mem::size_of::<T>() * count;
        let mut offset = self.offset.next_multiple_of(INSTANCE_BUFFER_ALIGNMENT);
        if offset + size > self.current.size {
            self.grow(size)?;
            offset = 0;
        }
        self.offset = offset + size;

        let binding = InstanceBinding {
            buffer: self.current.metal_buffer.clone(),
            offset,
        };
        // SAFETY: The aligned reservation lies within this frame's exclusively owned buffer and does not overlap prior writes.
        let values = unsafe {
            let start = self
                .current
                .metal_buffer
                .contents()
                .as_ptr()
                .cast::<u8>()
                .add(offset);
            slice::from_raw_parts_mut(start.cast::<MaybeUninit<T>>(), count)
        };
        Ok((binding, values))
    }

    fn write<T>(&mut self, values: &[T]) -> Result<InstanceBinding> {
        let (binding, destination) = self.allocate::<T>(values.len())?;
        // SAFETY: The disjoint source and destination hold the same number of T values, and the destination stays MaybeUninit.
        unsafe {
            ptr::copy_nonoverlapping(
                values.as_ptr(),
                destination.as_mut_ptr().cast::<T>(),
                values.len(),
            );
        }
        Ok(binding)
    }

    fn write_iter<T>(
        &mut self,
        values: impl ExactSizeIterator<Item = T>,
    ) -> Result<InstanceBinding> {
        let (binding, destination) = self.allocate::<T>(values.len())?;
        for (slot, value) in destination.iter_mut().zip(values) {
            slot.write(value);
        }
        Ok(binding)
    }

    fn grow(&mut self, required: usize) -> Result<()> {
        let mut pool = self.pool.lock();
        let buffer_size = (pool.buffer_size * 2)
            .max(required.next_power_of_two())
            .min(MAX_INSTANCE_BUFFER_SIZE);
        anyhow::ensure!(
            buffer_size >= required,
            "instance buffer needs {required} bytes, above the maximum of {MAX_INSTANCE_BUFFER_SIZE}"
        );
        anyhow::ensure!(
            buffer_size > self.current.size,
            "frame instance data exceeds the {MAX_INSTANCE_BUFFER_SIZE}-byte maximum"
        );
        if buffer_size != pool.buffer_size {
            log::info!("increased instance buffer size to {buffer_size}");
            pool.reset(buffer_size);
        }
        let buffer = pool.acquire(&self.device, self.unified_memory)?;
        drop(pool);

        let filled = mem::replace(&mut self.current, buffer);
        self.filled.push((filled, self.offset));
        self.offset = 0;
        Ok(())
    }

    fn finish(self) -> InstanceBuffer {
        let Self {
            unified_memory,
            filled,
            current,
            offset,
            ..
        } = self;

        if !unified_memory {
            for (buffer, written) in &filled {
                if *written == 0 {
                    continue;
                }
                buffer.metal_buffer.didModifyRange(NSRange {
                    location: 0,
                    length: *written,
                });
            }
            if offset > 0 {
                current.metal_buffer.didModifyRange(NSRange {
                    location: 0,
                    length: offset,
                });
            }
        }

        // Metal retains encoded resources until the command buffer completes.
        // Only the final, largest buffer is worth keeping in the pool.
        drop(filled);
        current
    }
}

/// Vertex buffer slots bound once per render pass and shared by every
/// pipeline. Each primitive's own slots start after these.
#[repr(C)]
enum GlobalInputIndex {
    ViewportSize = 0,
    DepthScale = 1,
}

#[repr(C)]
enum ShadowInputIndex {
    Shadows = 2,
}

#[repr(C)]
enum BackdropBlurInputIndex {
    Blurs = 2,
    BlurredTexture = 3,
    OriginalTexture = 4,
}

#[repr(C)]
enum QuadInputIndex {
    Quads = 2,
    QuadCount = 3,
}

#[repr(C)]
enum UnderlineInputIndex {
    Underlines = 2,
}

#[repr(C)]
enum SpriteInputIndex {
    Sprites = 2,
    AtlasTextureSize = 3,
    AtlasTexture = 4,
}

#[repr(C)]
enum SurfaceInputIndex {
    Surfaces = 2,
    TextureSize = 3,
    YTexture = 4,
    CbCrTexture = 5,
}

#[repr(C)]
enum PathTileInputIndex {
    Tiles = 2,
    Curves = 3,
    Paints = 4,
}

#[derive(Clone, Debug, Eq, PartialEq)]
#[repr(C)]
pub struct SurfaceBounds {
    pub bounds: Bounds<ScaledPixels>,
    pub content_mask: ContentMask<ScaledPixels>,
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
pub struct MetalHeadlessRenderer {
    renderer: MetalRenderer,
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
impl MetalHeadlessRenderer {
    pub fn new() -> Result<Self> {
        let instance_buffer_pool = Arc::new(Mutex::new(InstanceBufferPool::default()));
        let renderer = MetalRenderer::new_headless(instance_buffer_pool)?;
        Ok(Self { renderer })
    }
}

#[cfg(any(test, feature = "bench-support", feature = "test-support"))]
impl gpui::PlatformHeadlessRenderer for MetalHeadlessRenderer {
    fn render_scene_to_image(
        &mut self,
        scene: &Scene,
        size: Size<DevicePixels>,
    ) -> anyhow::Result<image::RgbaImage> {
        self.renderer.render_scene_to_image(scene, size)
    }

    fn render_scene(&mut self, scene: &Scene, size: Size<DevicePixels>) -> anyhow::Result<()> {
        self.renderer.render_scene(scene, size)
    }

    fn sprite_atlas(&self) -> Arc<dyn gpui::PlatformAtlas> {
        self.renderer.sprite_atlas().clone()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use gpui::{Corners, Point, Quad, point, rgba};
    use objc2_core_foundation::{CFDictionary, CFType};
    use objc2_core_video::{
        CVPixelBufferCreate, CVPixelBufferGetBaseAddressOfPlane,
        CVPixelBufferGetBytesPerRowOfPlane, CVPixelBufferLockBaseAddress, CVPixelBufferLockFlags,
        CVPixelBufferUnlockBaseAddress, kCVPixelBufferIOSurfacePropertiesKey,
    };
    use objc2_metal::MTLCommandBufferStatus;

    #[test]
    fn render_to_image_rejects_zero_sized_layer() -> Result<()> {
        let mut renderer = MetalRenderer::new(Default::default(), false, false)?;
        for (width, height) in [(0, 0), (0, 64), (64, 0)] {
            renderer.update_drawable_size(size(DevicePixels(width), DevicePixels(height)));
            assert!(renderer.render_to_image(&Scene::default()).is_err());
        }
        Ok(())
    }

    #[test]
    fn render_core_video_surface() {
        let surface_properties_key = unsafe { kCVPixelBufferIOSurfacePropertiesKey };
        let attributes = CFDictionary::from_slices(
            &[surface_properties_key],
            &[&*CFDictionary::<CFType, CFType>::empty()],
        );
        let mut image_buffer = ptr::null_mut();
        assert_eq!(
            unsafe {
                CVPixelBufferCreate(
                    None,
                    16,
                    16,
                    kCVPixelFormatType_420YpCbCr8BiPlanarFullRange,
                    Some(attributes.as_opaque()),
                    ptr::NonNull::from(&mut image_buffer),
                )
            },
            kCVReturnSuccess
        );
        let image_buffer = ptr::NonNull::new(image_buffer).unwrap();
        let image_buffer = unsafe { CFRetained::from_raw(image_buffer) };
        unsafe {
            assert_eq!(
                CVPixelBufferLockBaseAddress(&image_buffer, CVPixelBufferLockFlags::empty()),
                kCVReturnSuccess
            );
            for plane in 0..2 {
                let bytes = CVPixelBufferGetBaseAddressOfPlane(&image_buffer, plane).cast::<u8>();
                let length = CVPixelBufferGetBytesPerRowOfPlane(&image_buffer, plane)
                    * CVPixelBufferGetHeightOfPlane(&image_buffer, plane);
                slice::from_raw_parts_mut(bytes, length).fill(128);
            }
            assert_eq!(
                CVPixelBufferUnlockBaseAddress(&image_buffer, CVPixelBufferLockFlags::empty()),
                kCVReturnSuccess
            );
        }

        let bounds = Bounds {
            origin: Point::default(),
            size: size(ScaledPixels(16.0), ScaledPixels(16.0)),
        };
        let mut scene = Scene::default();
        scene.insert_primitive(PaintSurface {
            order: 0,
            bounds,
            content_mask: ContentMask { bounds },
            image_buffer: image_buffer.clone(),
        });
        drop(image_buffer);
        scene.finish();

        let mut renderer =
            MetalRenderer::new_headless(Arc::new(Mutex::new(InstanceBufferPool::default())))
                .unwrap();
        let image = renderer
            .render_scene_to_image(&scene, size(DevicePixels(16), DevicePixels(16)))
            .unwrap();
        for image::Rgba([red, green, blue, alpha]) in image.pixels() {
            assert!(red.abs_diff(128) <= 2);
            assert!(green.abs_diff(128) <= 2);
            assert!(blue.abs_diff(128) <= 2);
            assert_eq!(*alpha, 255);
        }

        let descriptor = MTLTextureDescriptor::new();
        unsafe {
            descriptor.setWidth(16);
            descriptor.setHeight(16);
        }
        descriptor.setPixelFormat(MTLPixelFormat::BGRA8Unorm);
        descriptor.setUsage(MTLTextureUsage::RenderTarget);
        let uses_shared_storage = cfg!(target_os = "ios") || renderer.is_apple_gpu;
        descriptor.setStorageMode(if uses_shared_storage {
            MTLStorageMode::Shared
        } else {
            MTLStorageMode::Managed
        });
        let target_texture = renderer
            .device
            .newTextureWithDescriptor(&descriptor)
            .unwrap();
        let command_buffer = renderer
            .render_frame(
                &scene,
                &target_texture,
                size(DevicePixels(16), DevicePixels(16)),
            )
            .unwrap();
        if !uses_shared_storage {
            let blit = command_buffer.blitCommandEncoder().unwrap();
            blit.synchronizeResource(ProtocolObject::from_ref(&*target_texture));
            blit.endEncoding();
        }
        drop(scene);
        drop(renderer);
        command_buffer.commit();
        command_buffer.waitUntilCompleted();
        assert_eq!(command_buffer.status(), MTLCommandBufferStatus::Completed);
        assert_eq!(read_texture_to_image(&target_texture).unwrap(), image);
    }

    const BLUR_SCENE_WIDTH: i32 = 64;
    const BLUR_SCENE_HEIGHT: i32 = 64;

    fn rect(x: f32, y: f32, width: f32, height: f32) -> Bounds<ScaledPixels> {
        Bounds {
            origin: point(ScaledPixels(x), ScaledPixels(y)),
            size: Size::new(ScaledPixels(width), ScaledPixels(height)),
        }
    }

    fn insert_quad(scene: &mut Scene, bounds: Bounds<ScaledPixels>, color: u32) {
        scene.insert_primitive(Quad {
            bounds,
            content_mask: ContentMask {
                bounds: rect(0., 0., BLUR_SCENE_WIDTH as f32, BLUR_SCENE_HEIGHT as f32),
            },
            background: rgba(color).into(),
            ..Default::default()
        });
    }

    fn insert_blur(
        scene: &mut Scene,
        bounds: Bounds<ScaledPixels>,
        content_mask: Bounds<ScaledPixels>,
        corner_radius: f32,
        blur_radius: f32,
    ) {
        scene.insert_backdrop_blur(BackdropBlur {
            order: 0,
            blur_radius: ScaledPixels(blur_radius),
            bounds,
            content_mask: ContentMask {
                bounds: content_mask,
            },
            corner_radii: Corners::all(ScaledPixels(corner_radius)),
        });
    }

    fn blur_scene(with_blurs: bool) -> Scene {
        let mut scene = Scene::default();
        insert_quad(&mut scene, rect(0., 0., 32., 64.), 0xff000080);
        insert_quad(&mut scene, rect(32., 0., 32., 64.), 0x0000ff80);

        if with_blurs {
            insert_blur(
                &mut scene,
                rect(8., 4., 48., 16.),
                rect(8., 4., 48., 16.),
                4.,
                2.,
            );
        }

        // Foreground after the first blur and before the second establishes a
        // distinct second blur order without affecting the sampled lower area.
        insert_quad(&mut scene, rect(4., 4., 4., 4.), 0x00ff00ff);

        if with_blurs {
            insert_blur(
                &mut scene,
                rect(24., 16., 36., 44.),
                rect(26., 18., 32., 40.),
                12.,
                8.,
            );
        }

        // This must stay sharp because it is painted after both blur orders.
        insert_quad(&mut scene, rect(42., 42., 4., 4.), 0xffff00ff);
        scene.finish();
        scene
    }

    fn transparent_renderer() -> Result<MetalRenderer> {
        MetalRenderer::new_internal(
            MetalRenderer::create_device()?,
            None,
            false,
            Default::default(),
        )
    }

    fn blur_scene_size() -> Size<DevicePixels> {
        size(
            DevicePixels(BLUR_SCENE_WIDTH),
            DevicePixels(BLUR_SCENE_HEIGHT),
        )
    }

    fn pixel(image: &RgbaImage, x: u32, y: u32) -> [u8; 4] {
        image.get_pixel(x, y).0
    }

    fn assert_pixel_close(actual: [u8; 4], expected: [u8; 4], tolerance: u8) {
        for (actual, expected) in actual.into_iter().zip(expected) {
            assert!(
                actual.abs_diff(expected) <= tolerance,
                "pixel channel {actual} differs from {expected} by more than {tolerance}"
            );
        }
    }

    fn backdrop_blur(
        bounds: Bounds<ScaledPixels>,
        content_mask: Bounds<ScaledPixels>,
        blur_radius: f32,
    ) -> BackdropBlur {
        BackdropBlur {
            order: 0,
            blur_radius: ScaledPixels(blur_radius),
            bounds,
            content_mask: ContentMask {
                bounds: content_mask,
            },
            corner_radii: Corners::default(),
        }
    }

    #[test]
    fn backdrop_blur_regions_round_outward_and_expand_the_snapshot() {
        let blur = backdrop_blur(rect(10.25, 20.5, 30., 12.), rect(12., 18., 20., 20.), 2.);

        assert_eq!(
            backdrop_blur_regions(&blur, size(DevicePixels(100), DevicePixels(80))),
            Some(BackdropBlurRegions {
                destination: TextureRegion::new(12, 20, 20, 13),
                snapshot: TextureRegion::new(4, 12, 36, 29),
            }),
        );
    }

    #[test]
    fn backdrop_blur_regions_clamp_the_snapshot_to_viewport_edges() {
        let blur = backdrop_blur(
            rect(-3.2, -4.4, 20., 15.),
            rect(-100., -100., 300., 300.),
            4.,
        );

        assert_eq!(
            backdrop_blur_regions(&blur, size(DevicePixels(40), DevicePixels(30))),
            Some(BackdropBlurRegions {
                destination: TextureRegion::new(0, 0, 17, 11),
                snapshot: TextureRegion::new(0, 0, 33, 27),
            }),
        );
    }

    #[test]
    fn backdrop_blur_regions_skip_fully_clipped_materials() {
        let blur = backdrop_blur(rect(120., 5., 10., 10.), rect(0., 0., 100., 80.), 8.);

        assert_eq!(
            backdrop_blur_regions(&blur, size(DevicePixels(100), DevicePixels(80))),
            None,
        );
    }

    #[test]
    fn backdrop_kernel_cache_keeps_two_alternating_sigmas() {
        let mut cache = TwoEntryLru::default();
        assert_eq!(cache.insert(12., "panel"), None);
        assert_eq!(cache.insert(44., "overlay"), None);

        assert_eq!(cache.get(12.), Some(&"panel"));
        assert_eq!(cache.insert(24., "replacement"), Some("overlay"));
        assert_eq!(cache.get(12.), Some(&"panel"));
        assert_eq!(cache.get(24.), Some(&"replacement"));
        assert_eq!(cache.get(44.), None);
    }

    #[test]
    fn composites_translucent_quads_with_source_over_alpha_on_transparent_target() -> Result<()> {
        let mut scene = Scene::default();
        let bounds = rect(0., 0., BLUR_SCENE_WIDTH as f32, BLUR_SCENE_HEIGHT as f32);
        insert_quad(&mut scene, bounds, 0xffffff66);
        insert_quad(&mut scene, bounds, 0xffffffcc);
        scene.finish();

        let mut renderer = transparent_renderer()?;
        let image = renderer.render_scene_to_image(&scene, blur_scene_size())?;
        let overlap = pixel(
            &image,
            BLUR_SCENE_WIDTH as u32 / 2,
            BLUR_SCENE_HEIGHT as u32 / 2,
        );

        // Premultiplied source-over alpha: 0.8 + 0.4 * (1 - 0.8) = 0.88.
        // Additive destination alpha instead saturates this ordinary stack to
        // 255, making a nominally translucent window fully opaque to AppKit.
        assert_pixel_close(overlap, [224, 224, 224, 224], 2);
        Ok(())
    }

    #[test]
    fn renders_ordered_clipped_blurs_on_transparent_target() -> Result<()> {
        let baseline_scene = blur_scene(false);
        let blurred_scene = blur_scene(true);
        assert_eq!(blurred_scene.backdrop_blurs.len(), 2);
        assert_eq!(blurred_scene.backdrop_blurs[0].blur_radius.0, 2.);
        assert_eq!(blurred_scene.backdrop_blurs[1].blur_radius.0, 8.);
        assert!(blurred_scene.backdrop_blurs[0].order < blurred_scene.backdrop_blurs[1].order);

        let mut renderer = transparent_renderer()?;
        let baseline = renderer.render_scene_to_image(&baseline_scene, blur_scene_size())?;
        let blurred = renderer.render_scene_to_image(&blurred_scene, blur_scene_size())?;

        // Regions outside both materials are byte-identical.
        assert_eq!(pixel(&blurred, 4, 24), pixel(&baseline, 4, 24));

        let small = pixel(&blurred, 27, 12);
        let large = pixel(&blurred, 27, 44);
        let unblurred = pixel(&baseline, 27, 12);
        assert!(small[2] > unblurred[2]);
        assert!(large[2] > small[2].saturating_add(12));

        // Uniform half-alpha backdrops remain half-alpha after replacement;
        // source-over would raise these values toward opaque.
        assert!(small[3].abs_diff(128) <= 2, "small blur pixel: {small:?}");
        assert!(large[3].abs_diff(128) <= 2, "large blur pixel: {large:?}");

        // Pixel (25, 44) is inside the blur bounds but outside the rectangular
        // content mask, so mask coverage alone must preserve the original.
        assert_pixel_close(pixel(&blurred, 25, 44), pixel(&baseline, 25, 44), 1);

        // Pixel (26, 57) has fragment center (26.5, 57.5), strictly inside the
        // content mask [26, 58] x [18, 58]. For the 12 px bottom-left radius,
        // its corner-center distance is sqrt(9.5^2 + 9.5^2) = 13.44 px, so it
        // is robustly outside the rounded corner while mask coverage is 1.
        assert_pixel_close(pixel(&blurred, 26, 57), pixel(&baseline, 26, 57), 1);

        // Foreground inserted after the second blur remains sharp and opaque.
        assert_pixel_close(pixel(&blurred, 44, 44), [255, 255, 0, 255], 1);

        // Scratch textures live only while frames contain blurs.
        assert!(renderer.backdrop_scratch.is_some());
        renderer.render_scene_to_image(&baseline_scene, blur_scene_size())?;
        assert!(renderer.backdrop_scratch.is_none());
        Ok(())
    }

    /// A white frame with a black square, a blur over the middle of it, and
    /// a red square that is painted over the blur. Every quad is opaque, so
    /// all of them are drawn ahead of the rest of their pass.
    fn opaque_blur_scene(with_blur: bool) -> Scene {
        let mut scene = Scene::default();
        insert_quad(&mut scene, rect(0., 0., 64., 64.), 0xffffffff);
        insert_quad(&mut scene, rect(28., 28., 8., 8.), 0x000000ff);
        if with_blur {
            insert_blur(
                &mut scene,
                rect(16., 16., 32., 32.),
                rect(16., 16., 32., 32.),
                0.,
                4.,
            );
        }
        insert_quad(&mut scene, rect(20., 20., 4., 4.), 0xff0000ff);
        scene.finish();
        scene
    }

    #[test]
    fn a_backdrop_blur_reads_the_opaque_quads_beneath_it_and_none_of_those_above() -> Result<()> {
        let mut renderer = transparent_renderer()?;
        let baseline =
            renderer.render_scene_to_image(&opaque_blur_scene(false), blur_scene_size())?;
        let blurred = renderer.render_scene_to_image(&opaque_blur_scene(true), blur_scene_size())?;

        // The square beneath the blur is blurred: grey at its center, where
        // it was black, and grey beside it, where the frame was white.
        assert_eq!(pixel(&baseline, 31, 31), [0, 0, 0, 255]);
        let center = pixel(&blurred, 31, 31);
        assert!((60..200).contains(&center[0]), "center: {center:?}");
        assert_eq!(pixel(&baseline, 26, 31), [255, 255, 255, 255]);
        let beside = pixel(&blurred, 26, 31);
        assert!(beside[0] < 250, "beside the square: {beside:?}");

        // The square painted over the blur is drawn after it. It stays sharp,
        // and none of its red is in what the blur read: the pixels next to it
        // are the grey of the white frame and the black square alone.
        assert_eq!(pixel(&blurred, 21, 21), [255, 0, 0, 255]);
        for (x, y) in [(25, 21), (21, 25), (19, 21), (21, 19)] {
            let [red, green, blue, alpha] = pixel(&blurred, x, y);
            assert!(
                red.abs_diff(green) <= 1 && red.abs_diff(blue) <= 1 && alpha == 255,
                "pixel ({x}, {y}) took color from the quad above the blur: {:?}",
                [red, green, blue, alpha]
            );
        }

        // Outside the blur the frame is untouched.
        assert_eq!(pixel(&blurred, 4, 4), pixel(&baseline, 4, 4));
        assert_eq!(pixel(&blurred, 60, 60), pixel(&baseline, 60, 60));
        Ok(())
    }

    #[test]
    fn a_tint_painted_over_a_backdrop_blur_in_its_layer_is_drawn_once()
    -> Result<()> {
        // A translucent tint over the blur, as a material paints one, is
        // drawn once, over the blurred pixels, and is not blurred into them.
        let scene_with = |with_blur: bool| {
            let mut scene = Scene::default();
            insert_quad(&mut scene, rect(0., 0., 64., 64.), 0xffffffff);
            scene.push_layer();
            if with_blur {
                insert_blur(
                    &mut scene,
                    rect(16., 16., 32., 32.),
                    rect(16., 16., 32., 32.),
                    0.,
                    4.,
                );
            }
            insert_quad(&mut scene, rect(16., 16., 32., 32.), 0x00000080);
            scene.pop_layer();
            scene.finish();
            scene
        };

        let mut renderer = transparent_renderer()?;
        let baseline = renderer.render_scene_to_image(&scene_with(false), blur_scene_size())?;
        let blurred = renderer.render_scene_to_image(&scene_with(true), blur_scene_size())?;

        // A blur of a plain white frame is the same white, so the tinted
        // result has to match the frame without the blur. A tint that was
        // read by the blur and then drawn again would be darker.
        assert_pixel_close(pixel(&baseline, 32, 32), [127, 127, 127, 255], 2);
        assert_pixel_close(pixel(&blurred, 32, 32), pixel(&baseline, 32, 32), 1);
        assert_pixel_close(pixel(&blurred, 17, 17), pixel(&baseline, 17, 17), 1);
        Ok(())
    }
}
