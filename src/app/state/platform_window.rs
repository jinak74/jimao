use std::sync::Arc;

use winit::dpi::{PhysicalSize, Position, Size};
use winit::monitor::MonitorHandle;
use winit::window::{Fullscreen, Window, WindowId};

pub(crate) enum PlatformWindow {

    Winit(Arc<Window>),

    Headless(PhysicalSize<u32>),
}

impl Clone for PlatformWindow {
    fn clone(&self) -> Self {
        match self {
            Self::Winit(window) => Self::Winit(window.clone()),
            Self::Headless(size) => Self::Headless(*size),
        }
    }
}

impl PlatformWindow {
    pub(crate) fn headless(size: PhysicalSize<u32>) -> Self {
        Self::Headless(size)
    }

    fn winit(&self) -> Option<&Arc<Window>> {
        match self {
            Self::Winit(window) => Some(window),
            Self::Headless(_) => None,
        }
    }

    #[cfg(any(windows, target_os = "macos"))]
    pub(crate) fn as_winit(&self) -> Option<&Arc<Window>> {
        self.winit()
    }

    pub(crate) fn request_redraw(&self) {
        if let Some(window) = self.winit() {
            window.request_redraw();
        }
    }

    pub(crate) fn is_visible(&self) -> Option<bool> {
        self.winit().and_then(|window| window.is_visible())
    }

    pub(crate) fn has_focus(&self) -> bool {
        self.winit().is_some_and(|window| window.has_focus())
    }

    pub(crate) fn scale_factor(&self) -> f64 {
        self.winit().map_or(1.0, |window| window.scale_factor())
    }

    pub(crate) fn fullscreen(&self) -> Option<Fullscreen> {
        self.winit().and_then(|window| window.fullscreen())
    }

    pub(crate) fn inner_size(&self) -> PhysicalSize<u32> {
        match self {
            Self::Winit(window) => window.inner_size(),
            Self::Headless(size) => *size,
        }
    }

    pub(crate) fn id(&self) -> WindowId {
        match self {
            Self::Winit(window) => window.id(),
            Self::Headless(_) => WindowId::dummy(),
        }
    }

    pub(crate) fn set_cursor_visible(&self, visible: bool) {
        if let Some(window) = self.winit() {
            window.set_cursor_visible(visible);
        }
    }

    pub(crate) fn set_ime_cursor_area(&self, position: impl Into<Position>, size: impl Into<Size>) {
        if let Some(window) = self.winit() {
            window.set_ime_cursor_area(position.into(), size.into());
        }
    }

    pub(crate) fn set_ime_allowed(&self, allowed: bool) {
        if let Some(window) = self.winit() {
            window.set_ime_allowed(allowed);
        }
    }

    pub(crate) fn set_fullscreen(&self, fullscreen: Option<Fullscreen>) {
        if let Some(window) = self.winit() {
            window.set_fullscreen(fullscreen);
        }
    }

    #[cfg(not(target_os = "macos"))]
    pub(crate) fn set_cursor(&self, cursor: impl Into<winit::window::Cursor>) {
        if let Some(window) = self.winit() {
            window.set_cursor(cursor);
        }
    }

    pub(crate) fn request_user_attention(&self, request: Option<winit::window::UserAttentionType>) {
        if let Some(window) = self.winit() {
            window.request_user_attention(request);
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn set_cursor_position(
        &self,
        position: impl Into<Position>,
    ) -> Result<(), winit::error::ExternalError> {
        match self.winit() {
            Some(window) => window.set_cursor_position(position),

            None => Ok(()),
        }
    }

    #[cfg(not(any(
        target_os = "windows",
        all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
    )))]
    pub(crate) fn set_cursor_grab(
        &self,
        mode: winit::window::CursorGrabMode,
    ) -> Result<(), winit::error::ExternalError> {
        match self.winit() {
            Some(window) => window.set_cursor_grab(mode),
            None => Ok(()),
        }
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    pub(crate) fn set_visible(&self, visible: bool) {
        if let Some(window) = self.winit() {
            window.set_visible(visible);
        }
    }

    pub(crate) fn is_minimized(&self) -> Option<bool> {
        self.winit().and_then(|window| window.is_minimized())
    }

    pub(crate) fn current_monitor(&self) -> Option<MonitorHandle> {
        self.winit().and_then(|window| window.current_monitor())
    }

    pub(crate) fn primary_monitor(&self) -> Option<MonitorHandle> {
        self.winit().and_then(|window| window.primary_monitor())
    }

    pub(crate) fn available_monitors(&self) -> impl Iterator<Item = MonitorHandle> {
        self.winit()
            .into_iter()
            .flat_map(|window| window.available_monitors())
    }

    pub(crate) fn outer_size(&self) -> PhysicalSize<u32> {
        match self {
            Self::Winit(window) => window.outer_size(),
            Self::Headless(size) => *size,
        }
    }

    #[cfg(target_os = "macos")]
    pub(crate) fn inner_position(&self) -> Option<winit::dpi::PhysicalPosition<i32>> {
        self.winit().and_then(|window| window.inner_position().ok())
    }

    pub(crate) fn request_inner_size(&self, size: impl Into<Size>) -> Option<PhysicalSize<u32>> {
        self.winit()
            .and_then(|window| window.request_inner_size(size))
    }

    pub(crate) fn set_maximized(&self, maximized: bool) {
        if let Some(window) = self.winit() {
            window.set_maximized(maximized);
        }
    }

    pub(crate) fn set_outer_position(&self, position: impl Into<Position>) {
        if let Some(window) = self.winit() {
            window.set_outer_position(position);
        }
    }

    #[cfg(windows)]
    pub(crate) fn window_handle(
        &self,
    ) -> Result<winit::raw_window_handle::WindowHandle<'_>, winit::raw_window_handle::HandleError>
    {
        use winit::raw_window_handle::{HandleError, HasWindowHandle};

        match self.winit() {
            Some(window) => window.window_handle(),
            None => Err(HandleError::NotSupported),
        }
    }
}
