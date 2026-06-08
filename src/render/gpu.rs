use std::sync::{Arc, Condvar, Mutex, PoisonError};
use std::task::{Context as TaskContext, Poll, Wake, Waker};

use anyhow::{Context, Result, bail};
use winit::event_loop::OwnedDisplayHandle;
use winit::window::Window;

#[path = "web_present.rs"]
mod web_present;

pub(crate) const MAX_USEFUL_TEXTURE_DIM: u32 = 16_384;

pub(crate) const SHARED_MEMORY_TEXTURE_DIM: u32 = 8_192;

pub(crate) fn bounded_loop_module(
    device: &wgpu::Device,
    desc: wgpu::ShaderModuleDescriptor<'_>,
) -> wgpu::ShaderModule {
    let checks = wgpu::ShaderRuntimeChecks {
        force_loop_bounding: false,
        ..wgpu::ShaderRuntimeChecks::checked()
    };

    unsafe { device.create_shader_module_trusted(desc, checks) }
}

pub(crate) fn texture_fits(device: &wgpu::Device, size: [u32; 2]) -> bool {
    let limit = device.limits().max_texture_dimension_2d;
    size[0] <= limit && size[1] <= limit
}

pub(crate) fn shared_memory_graphics(
    backend: wgpu::Backend,
    device_type: wgpu::DeviceType,
) -> bool {
    matches!(
        device_type,
        wgpu::DeviceType::IntegratedGpu | wgpu::DeviceType::Cpu
    ) && backend != wgpu::Backend::Metal
}

pub(crate) fn requested_texture_dim(
    backend: wgpu::Backend,
    device_type: wgpu::DeviceType,
    adapter_max: u32,
) -> u32 {
    let useful = if shared_memory_graphics(backend, device_type) {
        SHARED_MEMORY_TEXTURE_DIM
    } else {
        MAX_USEFUL_TEXTURE_DIM
    };
    adapter_max.min(useful)
}

pub(crate) fn webgl_fallback(device: &wgpu::Device) -> bool {

    #[cfg(all(
        test,
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    ))]
    {
        let _ = device;
        std::env::var_os("JIMAO_TEST_WEBGL_FALLBACK").is_some_and(|value| value == "1")
    }
    #[cfg(not(all(
        test,
        not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))
    )))]
    {
        device.limits().max_storage_buffers_per_shader_stage == 0
    }
}

pub struct GpuFrame {
    pub texture: wgpu::Texture,
    surface: Option<wgpu::SurfaceTexture>,
    web_present: Option<Arc<web_present::WebPresent>>,
}

impl GpuFrame {
    fn from_surface(surface: wgpu::SurfaceTexture) -> Self {
        Self {
            texture: surface.texture.clone(),
            surface: Some(surface),
            web_present: None,
        }
    }

    pub fn present(self, queue: &wgpu::Queue) {
        if let Some(surface) = self.surface {
            if let Some(presenter) = self.web_present {
                presenter.present(&surface);
            }
            queue.present(surface);
        }
    }
}

struct CaptureTarget {
    texture: wgpu::Texture,
}

impl CaptureTarget {
    fn new(device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) -> Self {
        Self {
            texture: device.create_texture(&wgpu::TextureDescriptor {
                label: Some("Hidden Capture Frame"),
                size: wgpu::Extent3d {
                    width: config.width,
                    height: config.height,
                    depth_or_array_layers: 1,
                },
                mip_level_count: 1,
                sample_count: 1,
                dimension: wgpu::TextureDimension::D2,
                format: config.format,

                usage: config.usage | wgpu::TextureUsages::COPY_SRC | wgpu::TextureUsages::COPY_DST,
                view_formats: &config.view_formats,
            }),
        }
    }

    fn resize(&mut self, device: &wgpu::Device, config: &wgpu::SurfaceConfiguration) {
        *self = Self::new(device, config);
    }

    fn frame(&self) -> GpuFrame {
        GpuFrame {
            texture: self.texture.clone(),
            surface: None,
            web_present: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct GpuAdapterObservation<'a> {
    pub name: &'a str,
    pub vendor: u32,
    pub device: u32,
    pub device_type: wgpu::DeviceType,
    pub driver: &'a str,
    pub driver_info: &'a str,
    pub backend: wgpu::Backend,
}

impl<'a> From<&'a wgpu::AdapterInfo> for GpuAdapterObservation<'a> {
    fn from(info: &'a wgpu::AdapterInfo) -> Self {
        Self {
            name: info.name.as_str(),
            vendor: info.vendor,
            device: info.device,
            device_type: info.device_type,
            driver: info.driver.as_str(),
            driver_info: info.driver_info.as_str(),
            backend: info.backend,
        }
    }
}

pub struct GpuContext {

    handoff: super::frame_handoff::FrameHandoff,

    surface: Mutex<Option<wgpu::Surface<'static>>>,
    instance: wgpu::Instance,

    window: Option<Arc<Window>>,

    pub device: wgpu::Device,

    pub queue: super::frame_handoff::HandoffQueue,

    pub config: wgpu::SurfaceConfiguration,

    pub surface_format: wgpu::TextureFormat,

    adapter_info: wgpu::AdapterInfo,
    capture_target: Option<CaptureTarget>,

    pub(crate) timer: super::gpu_timer::GpuTimer,

    pub(crate) color_vision: super::color_vision::ColorVisionFilter,

    web_present: Option<Arc<web_present::WebPresent>>,
}

#[derive(Debug)]
pub struct GraphicsUnavailable;

impl std::fmt::Display for GraphicsUnavailable {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("No usable graphics adapter or driver")
    }
}

impl GpuContext {
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    pub(crate) async fn new_browser(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
    ) -> Result<Self> {

        Self::new_async(window, display, false, wgpu::Backends::empty(), |_| {}).await
    }

    pub fn new(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hidden_capture: bool,
        backends: wgpu::Backends,
        on_adapter: impl FnOnce(&wgpu::AdapterInfo),
    ) -> Result<Self> {
        block_on(Self::new_async(
            window,
            display,
            hidden_capture,
            backends,
            on_adapter,
        ))
        .context(GraphicsUnavailable)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn new_offscreen(size: (u32, u32), backends: wgpu::Backends) -> Result<Self> {
        block_on(Self::new_offscreen_async(size, backends)).context(GraphicsUnavailable)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    async fn new_offscreen_async(size: (u32, u32), backends: wgpu::Backends) -> Result<Self> {
        let (width, height) = (size.0.max(1), size.1.max(1));
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends,
            flags: instance_flags(),
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = instance
            .request_adapter(&wgpu::RequestAdapterOptions {
                power_preference: wgpu::PowerPreference::HighPerformance,
                compatible_surface: None,
                force_fallback_adapter: false,
                apply_limit_buckets: false,
            })
            .await
            .context("No suitable GPU adapter found — is a GPU available?")?;
        let adapter_info = adapter.get_info();
        log::info!(
            "Using GPU adapter (offscreen): {} ({:?}, driver {} {})",
            adapter_info.name,
            adapter_info.backend,
            adapter_info.driver,
            adapter_info.driver_info
        );
        let texture_dim = requested_texture_dim(
            adapter_info.backend,
            adapter_info.device_type,
            adapter.limits().max_texture_dimension_2d,
        );

        let gl_fallback = adapter_info.backend == wgpu::Backend::Gl;
        let (device, queue) = request_device(&adapter, texture_dim, gl_fallback).await?;
        watch_device_loss(&device);

        let format = wgpu::TextureFormat::Rgba8UnormSrgb;
        let config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            format,
            width,
            height,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        let capture_target = CaptureTarget::new(&device, &config);
        let handoff = super::frame_handoff::FrameHandoff::new();
        let queue = super::frame_handoff::HandoffQueue::new(queue, handoff.waiter());
        Ok(Self {
            handoff,
            surface: Mutex::new(None),
            instance,
            window: None,
            device,
            queue,
            config,
            surface_format: format,
            adapter_info,
            capture_target: Some(capture_target),
            timer: super::gpu_timer::GpuTimer::default(),
            color_vision: super::color_vision::ColorVisionFilter::new(),
            web_present: None,
        })
    }

    async fn new_async(
        window: Arc<Window>,
        display: OwnedDisplayHandle,
        hidden_capture: bool,
        backends: wgpu::Backends,
        on_adapter: impl FnOnce(&wgpu::AdapterInfo),
    ) -> Result<Self> {

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (instance, surface, adapter, fxc_after_dxc) =
            choose_adapter(&window, display, backends).await?;

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let _ = backends;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let instance: wgpu::Instance = {
            let probe = wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: wgpu::Backends::BROWSER_WEBGPU,
                ..wgpu::InstanceDescriptor::new_without_display_handle()
            });
            let webgpu = probe
                .request_adapter(&wgpu::RequestAdapterOptions {
                    power_preference: wgpu::PowerPreference::HighPerformance,
                    compatible_surface: None,
                    force_fallback_adapter: false,

                    apply_limit_buckets: false,
                })
                .await
                .is_ok();
            if !webgpu {
                log::warn!("WebGPU adapter unavailable; using the WebGL2 fallback");
            }
            wgpu::Instance::new(wgpu::InstanceDescriptor {
                backends: if webgpu {
                    wgpu::Backends::BROWSER_WEBGPU
                } else {
                    wgpu::Backends::GL
                },
                flags: instance_flags(),
                ..wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display))
            })
        };

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let surface: wgpu::Surface<'static> = instance
            .create_surface(window.clone())
            .context("Failed to create wgpu surface from window")?;
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let adapter: wgpu::Adapter = instance
            .request_adapter(&adapter_options(&surface))
            .await
            .context("No suitable GPU adapter found — is a GPU available?")?;

        let adapter_info = adapter.get_info();
        log::info!(
            "Using GPU adapter: {} ({:?}, driver {} {})",
            adapter_info.name,
            adapter_info.backend,
            adapter_info.driver,
            adapter_info.driver_info
        );

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if adapter_info.backend == wgpu::Backend::Dx12 {
            log::info!(
                "DirectX 12 shaders compile with {}",
                if fxc_after_dxc {
                    "FXC: the driver has no Shader Model 6 for DXC"
                } else if dxc_beside_game() {
                    "DXC (dxcompiler.dll beside the game)"
                } else {
                    "FXC: no dxcompiler.dll beside the game"
                }
            );
        }
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        {
            *DEVICE_IDENTITY
                .lock()
                .unwrap_or_else(PoisonError::into_inner) = Some(DeviceIdentity {
                backend: adapter_info.backend,
                vendor: adapter_info.vendor,
                device: adapter_info.device,
                name: adapter_info.name.clone(),
            });
        }
        on_adapter(&adapter_info);

        let adapter_limits = adapter.limits();
        let texture_dim = requested_texture_dim(
            adapter_info.backend,
            adapter_info.device_type,
            adapter_limits.max_texture_dimension_2d,
        );
        log::info!(
            "GPU limits: max_texture_dimension_2d={} (requesting {texture_dim}{})",
            adapter_limits.max_texture_dimension_2d,
            if texture_dim
                < adapter_limits
                    .max_texture_dimension_2d
                    .min(MAX_USEFUL_TEXTURE_DIM)
            {
                ", the shared-memory graphics cap"
            } else {
                ""
            },
        );

        let gl_fallback = adapter_info.backend == wgpu::Backend::Gl;
        let (device, queue) = request_device(&adapter, texture_dim, gl_fallback).await?;

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let refusal = if gl_fallback {
            None
        } else {
            storage_array_refusal(&device).await
        };
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let (device, queue, fallback) = match refusal {
            Some(error) => {
                log::warn!(
                    "{}'s shader compiler refused storage arrays; drawing without storage \
                     buffers or compute, as in OpenGL compatibility mode: {error}",
                    adapter_info.name
                );
                drop((device, queue));
                let (device, queue) = request_device(&adapter, texture_dim, true).await?;
                (device, queue, true)
            }
            None => (device, queue, gl_fallback),
        };
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let fallback = gl_fallback;
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        watch_device_loss(&device);

        let surface_caps: wgpu::SurfaceCapabilities = surface.get_capabilities(&adapter);

        let downlevel = adapter.get_downlevel_capabilities();
        let direct_surface_usages = wgpu::TextureUsages::RENDER_ATTACHMENT
            | wgpu::TextureUsages::COPY_SRC
            | wgpu::TextureUsages::COPY_DST;
        let android_offscreen = cfg!(target_os = "android")
            && (!surface_caps.usages.contains(direct_surface_usages)
                || !downlevel.flags.contains(wgpu::DownlevelFlags::SURFACE_VIEW_FORMATS));
        let present_offscreen = cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) || gl_fallback || android_offscreen;
        let required_surface_usages = if present_offscreen {
            wgpu::TextureUsages::RENDER_ATTACHMENT
        } else {
            direct_surface_usages
        };
        if !surface_caps.usages.contains(required_surface_usages) {
            bail!(
                "exact stock-shell presentation requires surface usages \
                 {required_surface_usages:?}, adapter exposes {:?}",
                surface_caps.usages
            );
        }
        let webgl = fallback;
        if !webgl && !downlevel.flags.contains(wgpu::DownlevelFlags::VIEW_FORMATS) {
            bail!(
                "exact stock-shell presentation requires compatible sRGB/unorm \
                 texture views, adapter downlevel flags are {:?}",
                downlevel.flags
            );
        }

        if !webgl
            && !downlevel
                .flags
                .contains(wgpu::DownlevelFlags::FRAGMENT_WRITABLE_STORAGE)
        {
            bail!(
                "native sprite drawing requires fragment-writable storage, \
                 adapter downlevel flags are {:?}",
                downlevel.flags
            );
        }

        if !webgl
            && !downlevel
                .flags
                .contains(wgpu::DownlevelFlags::INDEPENDENT_BLEND)
        {
            bail!(
                "native sprite drawing requires per-attachment write masks, \
                 adapter downlevel flags are {:?}",
                downlevel.flags
            );
        }
        let surface_format: wgpu::TextureFormat = surface_caps
            .formats
            .iter()
            .find(|f| f.is_srgb())
            .copied()
            .unwrap_or(surface_caps.formats[0]);

        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        if gl_fallback && !surface_format.is_srgb() {
            bail!(
                "OpenGL presentation requires an sRGB window surface, adapter offers {:?}",
                surface_caps.formats
            );
        }

        let window_size: winit::dpi::PhysicalSize<u32> = window.inner_size();
        let (present_mode, desired_maximum_frame_latency) = present_settings(true);
        let config: wgpu::SurfaceConfiguration = wgpu::SurfaceConfiguration {
            usage: required_surface_usages,
            format: surface_format,
            width: window_size.width.max(1),
            height: window_size.height.max(1),

            present_mode,
            alpha_mode: surface_caps.alpha_modes[0],
            view_formats: vec![],
            desired_maximum_frame_latency,

            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        log::info!(
            "Configuring the surface: {}x{} {:?}, {:?}",
            config.width,
            config.height,
            config.format,
            config.present_mode
        );
        surface.configure(&device, &config);
        let web_present = present_offscreen
            .then(|| Arc::new(web_present::WebPresent::new(&device, &queue, &config)));
        let surface_format = if present_offscreen {
            surface_format.add_srgb_suffix()
        } else {
            surface_format
        };

        let capture_target = hidden_capture.then(|| CaptureTarget::new(&device, &config));

        let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
        let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
        let timer = super::gpu_timer::GpuTimer::new(&device, &queue);
        let (validation, internal) = (validation.pop(), internal.pop());
        let timer = match validation.await.or(internal.await) {
            None => timer,
            Some(error) => {
                log::warn!("GPU timer unavailable, frames go untimed: {error}");
                super::gpu_timer::GpuTimer::default()
            }
        };

        log::info!(
            "GPU initialized: {}x{}, format={:?}",
            config.width,
            config.height,
            surface_format
        );

        let handoff = super::frame_handoff::FrameHandoff::new();
        let queue = super::frame_handoff::HandoffQueue::new(queue, handoff.waiter());
        Ok(Self {
            handoff,
            surface: Mutex::new(Some(surface)),
            instance,
            window: Some(window),
            device,
            queue,
            config,
            surface_format,
            adapter_info,
            capture_target,
            timer,
            color_vision: super::color_vision::ColorVisionFilter::new(),
            web_present,
        })
    }

    pub(crate) fn set_color_vision_matrix(&self, matrix: Option<super::color_vision::Mat3>) {
        self.color_vision.set_matrix(matrix);
    }

    pub(crate) fn encode_color_vision(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        target: &wgpu::Texture,
    ) {
        self.color_vision
            .encode(&self.device, &self.queue, encoder, target);
    }

    pub(crate) fn hand_off_frame(
        &self,
        encoder: wgpu::CommandEncoder,
        frame: GpuFrame,
    ) -> super::frame_handoff::FrameSubmission {
        let queue = (*self.queue).clone();
        let index = Arc::new(std::sync::OnceLock::new());
        let submitted = Arc::clone(&index);
        self.handoff.send(move || {
            let _ = submitted.set(queue.submit(std::iter::once(encoder.finish())));
            frame.present(&queue);
        });
        super::frame_handoff::FrameSubmission::new(index, self.handoff.waiter())
    }

    pub(crate) fn take_handoff_wait(&self) -> crate::util::time::Duration {
        self.handoff.waiter().take_waited()
    }

    pub(crate) fn capture_adapter_observation(&self) -> GpuAdapterObservation<'_> {
        GpuAdapterObservation::from(&self.adapter_info)
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn software_renderer(&self) -> Option<&str> {
        (self.adapter_info.device_type == wgpu::DeviceType::Cpu)
            .then_some(self.adapter_info.name.as_str())
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn graphics_api(&self) -> wgpu::Backend {
        self.adapter_info.backend
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn device_lost(&self) -> Option<&str> {
        lost_device()
    }

    pub(crate) fn shared_memory_graphics(&self) -> bool {
        shared_memory_graphics(self.adapter_info.backend, self.adapter_info.device_type)
    }

    #[cfg(windows)]
    pub(crate) fn device_removed_reason(&self) -> Option<String> {
        use windows::Win32::Graphics::Dxgi;
        if self.adapter_info.backend != wgpu::Backend::Dx12 {
            return None;
        }

        let hal = unsafe { self.device.as_hal::<wgpu::hal::api::Dx12>() }?;

        let result = unsafe { hal.raw_device().GetDeviceRemovedReason() };
        let error = match result {
            Ok(()) => return Some("DirectX reports no removal".to_owned()),
            Err(error) => error,
        };
        let code = error.code();
        let meaning = if code == Dxgi::DXGI_ERROR_DEVICE_HUNG {
            "DXGI_ERROR_DEVICE_HUNG: the GPU stopped responding to its commands, which Windows ends after two seconds"
        } else if code == Dxgi::DXGI_ERROR_DEVICE_RESET {
            "DXGI_ERROR_DEVICE_RESET: the driver reset the GPU"
        } else if code == Dxgi::DXGI_ERROR_DEVICE_REMOVED {
            "DXGI_ERROR_DEVICE_REMOVED: the adapter was removed or its driver updated"
        } else if code == Dxgi::DXGI_ERROR_DRIVER_INTERNAL_ERROR {
            "DXGI_ERROR_DRIVER_INTERNAL_ERROR: the driver failed inside itself"
        } else if code == Dxgi::DXGI_ERROR_INVALID_CALL {
            "DXGI_ERROR_INVALID_CALL: the driver was given a call it rejects"
        } else {
            "an unlisted reason"
        };
        Some(format!("DirectX removal reason {code}: {meaning}"))
    }

    #[cfg(not(windows))]
    pub(crate) fn device_removed_reason(&self) -> Option<String> {
        None
    }

    #[cfg(target_os = "android")]
    pub(crate) fn has_surface(&self) -> bool {
        self.surface
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .is_some()
    }

    #[cfg(target_os = "android")]
    pub(crate) fn suspend_surface(&mut self) {
        self.handoff.waiter().wait();
        drop(
            self.surface
                .get_mut()
                .unwrap_or_else(PoisonError::into_inner)
                .take(),
        );
    }

    #[cfg(target_os = "android")]
    pub(crate) fn restore_surface(&mut self) -> anyhow::Result<()> {
        self.handoff.waiter().wait();
        let slot = self
            .surface
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner);
        if slot.is_some() {
            return Ok(());
        }
        let window = self
            .window
            .as_ref()
            .context("this context has no window to restore a surface from")?;
        let surface = self
            .instance
            .create_surface(window.clone())
            .context("recreate the wgpu surface after a resume")?;
        surface.configure(&self.device, &self.config);
        *slot = Some(surface);
        log::info!(
            "Surface restored at {}x{}",
            self.config.width,
            self.config.height
        );
        Ok(())
    }

    pub fn resize(&mut self, width: u32, height: u32) {
        if width == 0 || height == 0 {
            return;
        }

        self.handoff.waiter().wait();
        self.config.width = width;
        self.config.height = height;
        if let Some(surface) = self
            .surface
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
        {
            surface.configure(&self.device, &self.config);
        }
        if let Some(target) = &mut self.capture_target {
            target.resize(&self.device, &self.config);
        }
        if self.web_present.is_some() {
            self.web_present = Some(Arc::new(web_present::WebPresent::new(
                &self.device,
                &self.queue,
                &self.config,
            )));
        }
        log::debug!("Surface resized to {}x{}", width, height);
    }

    pub fn set_vsync(&mut self, vsync: bool) {
        let (mode, latency) = present_settings(vsync);
        if self.config.present_mode == mode && self.config.desired_maximum_frame_latency == latency
        {
            return;
        }

        self.handoff.waiter().wait();
        self.config.present_mode = mode;
        self.config.desired_maximum_frame_latency = latency;
        if let Some(surface) = self
            .surface
            .get_mut()
            .unwrap_or_else(PoisonError::into_inner)
        {
            surface.configure(&self.device, &self.config);
        }
        log::info!("Surface present mode: {mode:?}");
    }

    pub fn acquire_frame(&self) -> Result<Option<GpuFrame>> {

        self.handoff.waiter().wait();
        let mut surface = self.surface.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(target) = &self.capture_target {
            return Ok(Some(target.frame()));
        }
        let Some(surface) = surface.as_mut() else {
            return Ok(None);
        };
        acquire_with_recovery(|recovery| {
            if let Some(recovery) = recovery {
                log::warn!(
                    "Surface texture: {recovery:?}; recovering the surface at {}x{}",
                    self.config.width,
                    self.config.height
                );
                if recovery == SurfaceRecovery::Recreate {
                    let window = self
                        .window
                        .as_ref()
                        .context("this context has no window to recreate a surface from")?;
                    *surface = self
                        .instance
                        .create_surface(window.clone())
                        .context("recreate lost wgpu surface")?;
                }
                surface.configure(&self.device, &self.config);
            }
            Ok(surface.get_current_texture())
        })
        .map(|frame| {
            frame.map(|surface| {
                let frame = GpuFrame::from_surface(surface);
                match &self.web_present {
                    Some(present) => GpuFrame {
                        texture: present.texture.clone(),
                        web_present: Some(Arc::clone(present)),
                        ..frame
                    },
                    None => frame,
                }
            })
        })
    }

    pub fn create_depth_texture(&self) -> wgpu::TextureView {
        let texture: wgpu::Texture = self.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("Depth Texture"),
            size: wgpu::Extent3d {
                width: self.config.width.max(1),
                height: self.config.height.max(1),
                depth_or_array_layers: 1,
            },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: wgpu::TextureFormat::Depth32Float,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::TEXTURE_BINDING
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        texture.create_view(&Default::default())
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
static LOST_DEVICE: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
#[derive(Clone)]
pub(crate) struct DeviceIdentity {
    pub(crate) backend: wgpu::Backend,

    pub(crate) vendor: u32,
    pub(crate) device: u32,
    pub(crate) name: String,
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
static DEVICE_IDENTITY: Mutex<Option<DeviceIdentity>> = Mutex::new(None);

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn device_identity() -> Option<DeviceIdentity> {
    DEVICE_IDENTITY
        .lock()
        .unwrap_or_else(PoisonError::into_inner)
        .clone()
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
pub(crate) fn lost_device() -> Option<&'static str> {
    LOST_DEVICE.get().map(String::as_str)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn watch_device_loss(device: &wgpu::Device) {
    device.set_device_lost_callback(move |reason, message| {
        log::error!("Graphics device lost ({reason:?}): {message}");
        let _ = LOST_DEVICE.set(message);
    });
    let logged = std::sync::atomic::AtomicBool::new(false);
    device.on_uncaptured_error(Arc::new(move |error: wgpu::Error| {
        if lost_device().is_none() {
            log::error!("Handling wgpu errors as fatal by default");
            panic!("wgpu error: {error}\n");
        }
        if !logged.swap(true, std::sync::atomic::Ordering::Relaxed) {
            log::warn!("Ignoring wgpu errors on the lost device, the first: {error}");
        }
    }));
}

async fn request_device(
    adapter: &wgpu::Adapter,
    texture_dim: u32,
    fallback: bool,
) -> Result<(wgpu::Device, wgpu::Queue)> {
    let required_limits = if fallback {
        let webgl2 = wgpu::Limits::downlevel_webgl2_defaults();
        wgpu::Limits {
            max_texture_dimension_2d: texture_dim,
            max_storage_buffers_per_shader_stage: webgl2.max_storage_buffers_per_shader_stage,
            max_storage_textures_per_shader_stage: webgl2.max_storage_textures_per_shader_stage,
            max_dynamic_storage_buffers_per_pipeline_layout: webgl2
                .max_dynamic_storage_buffers_per_pipeline_layout,
            max_storage_buffer_binding_size: webgl2.max_storage_buffer_binding_size,
            max_compute_workgroup_storage_size: webgl2.max_compute_workgroup_storage_size,
            max_compute_invocations_per_workgroup: webgl2.max_compute_invocations_per_workgroup,
            max_compute_workgroup_size_x: webgl2.max_compute_workgroup_size_x,
            max_compute_workgroup_size_y: webgl2.max_compute_workgroup_size_y,
            max_compute_workgroup_size_z: webgl2.max_compute_workgroup_size_z,
            max_compute_workgroups_per_dimension: webgl2.max_compute_workgroups_per_dimension,
            ..adapter.limits()
        }
    } else {
        // Android GPUs can expose the Vulkan minimum of 16 KiB of uniform storage.
        // The renderer uses small uniform bindings and can use these native limits.
        let limits = if cfg!(target_os = "android") {
            adapter.limits()
        } else {
            wgpu::Limits::default()
        };
        wgpu::Limits {
            max_texture_dimension_2d: texture_dim,
            ..limits
        }
    };
    let required_features = if fallback {
        wgpu::Features::empty()
    } else {
        super::gpu_timer::GpuTimer::features(adapter)
    };

    log::info!("Requesting the graphics device");
    adapter
        .request_device(&wgpu::DeviceDescriptor {
            label: Some("JIMAO graphics device"),
            required_features,
            required_limits,
            ..Default::default()
        })
        .await
        .context("Failed to create wgpu device")
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn storage_array_refusal(device: &wgpu::Device) -> Option<wgpu::Error> {

    const PROBE: &str = "
struct Record { word: u32, signed: i32 }
@group(0) @binding(0) var<storage, read> words: array<u32>;
@group(0) @binding(1) var<storage, read> records: array<Record>;
@vertex fn vs(@builtin(vertex_index) index: u32) -> @builtin(position) vec4f {
    return vec4f(f32(index & 1u), f32(index >> 1u), 0.0, 1.0);
}
@fragment fn fs(@builtin(position) position: vec4f) -> @location(0) u32 {
    let record = records[u32(position.y)];
    return words[u32(position.x)] + record.word + bitcast<u32>(record.signed);
}";
    let internal = device.push_error_scope(wgpu::ErrorFilter::Internal);
    let validation = device.push_error_scope(wgpu::ErrorFilter::Validation);
    let module = device.create_shader_module(wgpu::ShaderModuleDescriptor {
        label: Some("Storage array probe"),
        source: wgpu::ShaderSource::Wgsl(PROBE.into()),
    });
    let _ = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
        label: Some("Storage array probe"),
        layout: None,
        vertex: wgpu::VertexState {
            module: &module,
            entry_point: Some("vs"),
            buffers: &[],
            compilation_options: Default::default(),
        },
        fragment: Some(wgpu::FragmentState {
            module: &module,
            entry_point: Some("fs"),
            targets: &[Some(wgpu::TextureFormat::R32Uint.into())],
            compilation_options: Default::default(),
        }),
        primitive: Default::default(),
        depth_stencil: None,
        multisample: Default::default(),
        multiview_mask: None,
        cache: None,
    });
    let (validation, internal) = (validation.pop(), internal.pop());
    validation.await.or(internal.await)
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum SurfaceRecovery {
    Reconfigure,
    Recreate,
}

fn acquire_with_recovery(
    mut acquire: impl FnMut(Option<SurfaceRecovery>) -> Result<wgpu::CurrentSurfaceTexture>,
) -> Result<Option<wgpu::SurfaceTexture>> {
    use wgpu::CurrentSurfaceTexture;

    let recovery = match acquire(None)? {
        CurrentSurfaceTexture::Success(frame) => return Ok(Some(frame)),
        CurrentSurfaceTexture::Suboptimal(frame) => {

            drop(frame);
            SurfaceRecovery::Reconfigure
        }
        CurrentSurfaceTexture::Timeout | CurrentSurfaceTexture::Occluded => return Ok(None),
        CurrentSurfaceTexture::Outdated => SurfaceRecovery::Reconfigure,
        CurrentSurfaceTexture::Lost => SurfaceRecovery::Recreate,
        CurrentSurfaceTexture::Validation => bail!("surface acquisition validation failed"),
    };
    match acquire(Some(recovery))? {
        CurrentSurfaceTexture::Success(frame) | CurrentSurfaceTexture::Suboptimal(frame) => {
            Ok(Some(frame))
        }
        CurrentSurfaceTexture::Timeout
        | CurrentSurfaceTexture::Occluded
        | CurrentSurfaceTexture::Outdated => Ok(None),
        CurrentSurfaceTexture::Lost => bail!("surface still lost after recovery"),
        CurrentSurfaceTexture::Validation => bail!("surface acquisition validation failed"),
    }
}

pub fn block_on<F: Future>(future: F) -> F::Output {
    struct Signal {
        woken: Mutex<bool>,
        condvar: Condvar,
    }

    impl Wake for Signal {
        fn wake(self: Arc<Self>) {
            self.wake_by_ref();
        }

        fn wake_by_ref(self: &Arc<Self>) {
            *self.woken.lock().unwrap_or_else(PoisonError::into_inner) = true;
            self.condvar.notify_one();
        }
    }

    let signal = Arc::new(Signal {
        woken: Mutex::new(false),
        condvar: Condvar::new(),
    });
    let waker = Waker::from(Arc::clone(&signal));
    let mut context = TaskContext::from_waker(&waker);
    let mut future = std::pin::pin!(future);
    loop {
        if let Poll::Ready(output) = future.as_mut().poll(&mut context) {
            return output;
        }
        let mut woken = signal.woken.lock().unwrap_or_else(PoisonError::into_inner);
        while !*woken {
            woken = signal
                .condvar
                .wait(woken)
                .unwrap_or_else(PoisonError::into_inner);
        }
        *woken = false;
    }
}

fn present_settings(vsync: bool) -> (wgpu::PresentMode, u32) {
    if vsync {
        (wgpu::PresentMode::Fifo, 2)
    } else {
        (wgpu::PresentMode::AutoNoVsync, 1)
    }
}

fn adapter_options<'a, 'b>(surface: &'a wgpu::Surface<'b>) -> wgpu::RequestAdapterOptions<'a, 'b> {
    wgpu::RequestAdapterOptions {
        power_preference: wgpu::PowerPreference::HighPerformance,
        compatible_surface: Some(surface),
        force_fallback_adapter: false,

        apply_limit_buckets: false,
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn instance_with(
    backends: wgpu::Backends,
    display: &OwnedDisplayHandle,
    compiler: wgpu::Dx12Compiler,
) -> wgpu::Instance {
    let mut descriptor =
        wgpu::InstanceDescriptor::new_with_display_handle(Box::new(display.clone()));
    descriptor.backends = backends;
    descriptor.flags = instance_flags();
    descriptor.backend_options.dx12.shader_compiler = compiler;
    wgpu::Instance::new(descriptor)
}

fn instance_flags() -> wgpu::InstanceFlags {
    wgpu::InstanceFlags::from_build_config()
        .difference(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL)
        .with_env()
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn dxc_beside_game() -> bool {
    std::env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|dir| dir.join("dxcompiler.dll")))
        .is_some_and(|dll| dll.is_file())
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn choose_adapter(
    window: &Arc<Window>,
    display: OwnedDisplayHandle,
    backends: wgpu::Backends,
) -> Result<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter, bool)> {
    let backends = backends.with_env();
    let instance = instance_with(backends, &display, wgpu::Dx12Compiler::Auto);
    let surface = instance
        .create_surface(window.clone())
        .context("Failed to create wgpu surface from window")?;
    let first = instance.request_adapter(&adapter_options(&surface)).await;
    let found = first.as_ref().ok().map(wgpu::Adapter::get_info);
    if cfg!(target_os = "windows")
        && let Some(info) = &found
        && prefer_dx12_for(info.backend, info.vendor, backends)
    {
        for compiler in [wgpu::Dx12Compiler::Auto, wgpu::Dx12Compiler::Fxc] {
            let fxc = matches!(compiler, wgpu::Dx12Compiler::Fxc);
            if let Some((dx12, dx12_surface, card)) = dx12_card(window, &display, compiler).await {
                let card_info = card.get_info();
                log::warn!(
                    "Vulkan offered {} (driver {} {}), an Intel driver that has hung in the device request; DirectX 12 offers the card as {} (driver {} {}), so the game draws through DirectX 12{}",
                    info.name,
                    info.driver,
                    info.driver_info,
                    card_info.name,
                    card_info.driver,
                    card_info.driver_info,
                    if fxc {
                        " with FXC: its driver has no Shader Model 6 for DXC"
                    } else {
                        ""
                    }
                );
                log_adapters(&instance, backends).await;
                return Ok((dx12, dx12_surface, card, fxc));
            }
        }
    }
    if cfg!(target_os = "windows")
        && retry_dx12_with_fxc(found.as_ref().map(|info| info.device_type), backends)
        && let Some((fxc, fxc_surface, adapter)) =
            dx12_card(window, &display, wgpu::Dx12Compiler::Fxc).await
    {
        let info = adapter.get_info();
        log::warn!(
            "DirectX 12 with DXC offered {}; {} (driver {} {}) answers with FXC, so its driver has no Shader Model 6 and the game draws through it with FXC. A graphics driver from late 2017 or newer would allow DXC",
            match found {
                Some(_) => "only the software renderer",
                None => "no adapter",
            },
            info.name,
            info.driver,
            info.driver_info
        );
        log_adapters(&fxc, wgpu::Backends::DX12).await;
        return Ok((fxc, fxc_surface, adapter, true));
    }
    if !first.as_ref().is_ok_and(graphics_card)
        && let Some((gl, gl_surface, adapter)) = gl_compatibility(window, &display, backends).await
    {
        log_adapters(&instance, backends).await;
        return Ok((gl, gl_surface, adapter, false));
    }
    let adapter = first.context("No suitable GPU adapter found — is a GPU available?")?;
    log_adapters(&instance, backends).await;
    Ok((instance, surface, adapter, false))
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn graphics_card(adapter: &wgpu::Adapter) -> bool {
    adapter.get_info().device_type != wgpu::DeviceType::Cpu
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn dx12_card(
    window: &Arc<Window>,
    display: &OwnedDisplayHandle,
    compiler: wgpu::Dx12Compiler,
) -> Option<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    let instance = instance_with(wgpu::Backends::DX12, display, compiler);
    let surface = instance.create_surface(window.clone()).ok()?;
    let adapter = instance
        .request_adapter(&adapter_options(&surface))
        .await
        .ok()?;
    graphics_card(&adapter).then_some((instance, surface, adapter))
}

const INTEL_VENDOR: u32 = 0x8086;

fn prefer_dx12_for(backend: wgpu::Backend, vendor: u32, backends: wgpu::Backends) -> bool {
    backend == wgpu::Backend::Vulkan
        && vendor == INTEL_VENDOR
        && backends.contains(wgpu::Backends::DX12)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn gl_compatibility(
    window: &Arc<Window>,
    display: &OwnedDisplayHandle,
    backends: wgpu::Backends,
) -> Option<(wgpu::Instance, wgpu::Surface<'static>, wgpu::Adapter)> {
    if backends.contains(wgpu::Backends::GL) {
        return None;
    }
    if backends != wgpu::Backends::PRIMARY
        && instance_with(wgpu::Backends::PRIMARY, display, wgpu::Dx12Compiler::Auto)
            .enumerate_adapters(wgpu::Backends::PRIMARY)
            .await
            .iter()
            .any(graphics_card)
    {
        return None;
    }
    let gl = instance_with(wgpu::Backends::GL, display, wgpu::Dx12Compiler::Auto);
    let surface = match gl.create_surface(window.clone()) {
        Ok(surface) => surface,
        Err(error) => {
            log::info!("OpenGL compatibility mode unavailable: {error}");
            return None;
        }
    };
    let adapter = match gl.request_adapter(&adapter_options(&surface)).await {
        Ok(adapter) => adapter,
        Err(error) => {
            log::info!("OpenGL compatibility mode unavailable: {error}");
            return None;
        }
    };
    let srgb = surface
        .get_capabilities(&adapter)
        .formats
        .iter()
        .any(|format| format.is_srgb());
    let name = adapter.get_info().name;
    if !graphics_card(&adapter) || !srgb {
        log::info!(
            "OpenGL compatibility mode unavailable: {name} is a software renderer or offers no sRGB window surface"
        );
        return None;
    }
    log::warn!(
        "No graphics card qualified for Vulkan, DirectX 12 or Metal; using {name} through OpenGL in compatibility mode"
    );
    Some((gl, surface, adapter))
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn retry_dx12_with_fxc(found: Option<wgpu::DeviceType>, backends: wgpu::Backends) -> bool {
    backends.contains(wgpu::Backends::DX12)
        && found.is_none_or(|kind| kind == wgpu::DeviceType::Cpu)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
async fn log_adapters(instance: &wgpu::Instance, backends: wgpu::Backends) {
    let offered: Vec<String> = instance
        .enumerate_adapters(backends)
        .await
        .iter()
        .map(|adapter| {
            let info = adapter.get_info();
            format!(
                "{} ({:?}, {:?}, driver {} {})",
                info.name, info.backend, info.device_type, info.driver, info.driver_info
            )
        })
        .collect();
    log::info!("Graphics adapters offered: {}", offered.join("; "));
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::task::Poll;

    use wgpu::CurrentSurfaceTexture::{Lost, Occluded, Outdated, Timeout, Validation};

    use super::{
        CaptureTarget, SurfaceRecovery, acquire_with_recovery, block_on, lost_device,
        present_settings, requested_texture_dim, watch_device_loss,
    };

    #[test]
    fn vsync_keeps_two_pictures_queued() {
        assert_eq!(present_settings(true), (wgpu::PresentMode::Fifo, 2));
        assert_eq!(present_settings(false), (wgpu::PresentMode::AutoNoVsync, 1));
    }

    #[test]
    fn only_a_start_without_a_card_asks_directx_12_again_with_fxc() {
        use super::retry_dx12_with_fxc;
        use wgpu::DeviceType::{Cpu, IntegratedGpu};
        assert!(retry_dx12_with_fxc(Some(Cpu), wgpu::Backends::DX12));
        assert!(retry_dx12_with_fxc(None, wgpu::Backends::PRIMARY));
        assert!(!retry_dx12_with_fxc(
            Some(IntegratedGpu),
            wgpu::Backends::DX12
        ));
        assert!(!retry_dx12_with_fxc(Some(Cpu), wgpu::Backends::VULKAN));
    }

    #[test]
    fn the_game_asks_wgpu_for_no_indirect_call_check() {
        assert!(!super::instance_flags().contains(wgpu::InstanceFlags::VALIDATION_INDIRECT_CALL));
    }

    #[test]
    #[ignore = "requires a wgpu adapter"]
    fn the_storage_array_probe_is_refused_only_without_storage_arrays() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("this test requires a wgpu adapter");
        let info = adapter.get_info();
        let dim = requested_texture_dim(
            info.backend,
            info.device_type,
            adapter.limits().max_texture_dimension_2d,
        );
        let (native, _queue) = block_on(super::request_device(&adapter, dim, false)).unwrap();
        assert!(block_on(super::storage_array_refusal(&native)).is_none());
        let (fallback, _queue) = block_on(super::request_device(&adapter, dim, true)).unwrap();
        assert!(block_on(super::storage_array_refusal(&fallback)).is_some());
    }

    #[test]
    fn an_intel_card_on_vulkan_is_asked_for_through_directx_12() {
        use super::{INTEL_VENDOR, prefer_dx12_for};
        use wgpu::Backend::{Dx12, Vulkan};
        assert!(prefer_dx12_for(
            Vulkan,
            INTEL_VENDOR,
            wgpu::Backends::PRIMARY
        ));
        assert!(!prefer_dx12_for(Vulkan, 0x10de, wgpu::Backends::PRIMARY));
        assert!(!prefer_dx12_for(
            Dx12,
            INTEL_VENDOR,
            wgpu::Backends::PRIMARY
        ));
        assert!(!prefer_dx12_for(
            Vulkan,
            INTEL_VENDOR,
            wgpu::Backends::VULKAN
        ));
    }

    #[test]
    #[ignore = "requires a wgpu adapter; loses a real device"]
    fn a_lost_device_reaches_the_frame_loop_without_a_panic() {
        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor::new_without_display_handle());
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .expect("this test requires a wgpu adapter");
        let (device, _queue) =
            block_on(adapter.request_device(&wgpu::DeviceDescriptor::default())).unwrap();
        watch_device_loss(&device);
        let poll = || device.poll(wgpu::PollType::wait_indefinitely());
        poll().unwrap();
        assert_eq!(lost_device(), None);
        device.destroy();
        let _ = poll();
        assert!(lost_device().is_some());

        let mut encoder = device.create_command_encoder(&Default::default());
        let mut pool = crate::render::batch::InstanceBufferPool::new();
        pool.record_uploads(&device, &mut encoder)
            .upload("units", &[crate::render::batch::SpriteInstance::default()]);
        drop(encoder.finish());
    }

    fn acquire_over(
        results: Vec<wgpu::CurrentSurfaceTexture>,
    ) -> (
        anyhow::Result<Option<wgpu::SurfaceTexture>>,
        Vec<Option<SurfaceRecovery>>,
    ) {
        let mut results = results.into_iter();
        let mut requests = Vec::new();
        let outcome = acquire_with_recovery(|recovery| {
            requests.push(recovery);
            Ok(results.next().expect("acquired more often than scripted"))
        });
        assert!(results.next().is_none(), "scripted answers left unasked");
        (outcome, requests)
    }

    #[test]
    fn timeout_and_occlusion_skip_without_recovery() {
        let (outcome, requests) = acquire_over(vec![Timeout]);
        assert!(outcome.unwrap().is_none());
        assert_eq!(requests, [None]);
        let (outcome, requests) = acquire_over(vec![Occluded]);
        assert!(outcome.unwrap().is_none());
        assert_eq!(requests, [None]);
    }

    #[test]
    fn stale_swapchain_reconfigures_once_and_skips_if_still_stale() {
        let (outcome, requests) = acquire_over(vec![Outdated, Outdated]);
        assert!(outcome.unwrap().is_none());
        assert_eq!(requests, [None, Some(SurfaceRecovery::Reconfigure)]);
    }

    #[test]
    fn shared_memory_graphics_get_smaller_texture_pages_outside_metal() {
        use wgpu::Backend::{Dx12, Metal, Vulkan};
        use wgpu::DeviceType::{Cpu, DiscreteGpu, IntegratedGpu};
        assert_eq!(requested_texture_dim(Dx12, IntegratedGpu, 16_384), 8_192);
        assert_eq!(requested_texture_dim(Vulkan, Cpu, 16_384), 8_192);
        assert_eq!(requested_texture_dim(Dx12, DiscreteGpu, 16_384), 16_384);
        assert_eq!(requested_texture_dim(Metal, IntegratedGpu, 16_384), 16_384);

        assert_eq!(requested_texture_dim(Dx12, IntegratedGpu, 4_096), 4_096);
        assert_eq!(requested_texture_dim(Dx12, DiscreteGpu, 32_768), 16_384);
    }

    #[test]
    fn lost_surface_recreates_once_and_validation_stays_an_error() {
        let (outcome, requests) = acquire_over(vec![Lost, Lost]);
        assert!(outcome.unwrap_err().to_string().contains("still lost"));
        assert_eq!(requests, [None, Some(SurfaceRecovery::Recreate)]);
        let (outcome, requests) = acquire_over(vec![Validation]);
        assert!(outcome.unwrap_err().to_string().contains("validation"));
        assert_eq!(requests, [None]);
    }

    #[test]
    #[ignore = "requires a wgpu adapter for hidden capture frame readback"]
    fn hidden_capture_frame_renders_reads_back_and_resizes_without_a_swapchain() {
        use crate::render::frame_readback::PendingTextureReadback;

        let instance = wgpu::Instance::new(wgpu::InstanceDescriptor {
            backends: wgpu::Backends::PRIMARY,
            ..wgpu::InstanceDescriptor::new_without_display_handle()
        });
        let adapter = block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: None,
            ..Default::default()
        }))
        .expect("hidden capture regression requires a GPU adapter");
        let (device, queue) = block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .expect("request hidden capture regression device");
        let mut config = wgpu::SurfaceConfiguration {
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::COPY_DST,
            format: wgpu::TextureFormat::Bgra8UnormSrgb,
            width: 2,
            height: 1,
            present_mode: wgpu::PresentMode::Fifo,
            alpha_mode: wgpu::CompositeAlphaMode::Opaque,
            view_formats: vec![],
            desired_maximum_frame_latency: 2,
            color_space: wgpu::SurfaceColorSpace::Auto,
        };
        let mut target = CaptureTarget::new(&device, &config);
        let render =
            |target: &CaptureTarget, config: &wgpu::SurfaceConfiguration, color: wgpu::Color| {
                let frame = target.frame();
                assert!(frame.surface.is_none());
                assert_eq!(frame.texture.format(), config.format);
                assert_eq!(frame.texture.usage(), config.usage);
                assert_eq!(frame.texture.width(), config.width);
                assert_eq!(frame.texture.height(), config.height);
                let view = frame.texture.create_view(&Default::default());
                let mut encoder = device.create_command_encoder(&Default::default());
                {
                    let _pass = encoder.begin_render_pass(&wgpu::RenderPassDescriptor {
                        label: Some("Hidden capture production frame regression"),
                        color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                            view: &view,
                            resolve_target: None,
                            depth_slice: None,
                            ops: wgpu::Operations {
                                load: wgpu::LoadOp::Clear(color),
                                store: wgpu::StoreOp::Store,
                            },
                        })],
                        depth_stencil_attachment: None,
                        timestamp_writes: None,
                        occlusion_query_set: None,
                        multiview_mask: None,
                    });
                }
                let pending = PendingTextureReadback::encode(
                    &device,
                    &mut encoder,
                    &frame.texture,
                    config.format,
                    config.width,
                    config.height,
                )
                .expect("read back the actual capture frame");
                let submission = queue.submit([encoder.finish()]);
                frame.present(&queue);
                pending
                    .finish(&device, submission, std::time::Duration::from_secs(10))
                    .expect("finish hidden frame readback")
            };
        assert_eq!(
            render(&target, &config, wgpu::Color::RED),
            [0, 0, 255, 255, 0, 0, 255, 255]
        );
        (config.width, config.height) = (1, 2);
        target.resize(&device, &config);
        assert_eq!(
            render(&target, &config, wgpu::Color::BLUE),
            [255, 0, 0, 255, 255, 0, 0, 255]
        );
    }

    #[test]
    fn block_on_sleeps_until_another_thread_wakes_the_future() {
        let ready = Arc::new(AtomicBool::new(false));
        let mut spawned = false;
        let output = block_on(std::future::poll_fn(|context| {
            if ready.load(Ordering::Acquire) {
                return Poll::Ready(7);
            }
            if !spawned {
                spawned = true;
                let (ready, waker) = (Arc::clone(&ready), context.waker().clone());
                std::thread::spawn(move || {
                    std::thread::sleep(std::time::Duration::from_millis(20));
                    ready.store(true, Ordering::Release);
                    waker.wake();
                });
            }
            Poll::Pending
        }));
        assert_eq!(output, 7);
    }
}
