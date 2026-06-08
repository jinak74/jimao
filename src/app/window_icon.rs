use winit::window::{Icon, WindowAttributes};

const JIMAO_ICON_PNG: &[u8] = include_bytes!("jimao-icon.png");

pub(super) struct WindowIcon {
    rgba: image::RgbaImage,
}

impl WindowIcon {
    pub(super) fn bundled() -> Option<Self> {
        if cfg!(all(
            feature = "wasm",
            target_arch = "wasm32",
            target_os = "unknown"
        )) {
            return None;
        }

        image::load_from_memory_with_format(JIMAO_ICON_PNG, image::ImageFormat::Png)
            .map(|image| Self {
                rgba: image.into_rgba8(),
            })
            .inspect_err(|err| log::warn!("JIMAO icon unreadable: {err}"))
            .ok()
    }

    pub(super) fn apply(&self, attributes: WindowAttributes) -> WindowAttributes {
        let result = Icon::from_rgba(
            self.rgba.as_raw().clone(),
            self.rgba.width(),
            self.rgba.height(),
        );
        let Ok(icon) = result.inspect_err(|err| log::warn!("Window icon rejected: {err}")) else {
            return attributes;
        };
        #[cfg(windows)]
        let attributes = {
            use winit::platform::windows::WindowAttributesExtWindows;
            attributes.with_taskbar_icon(Some(icon.clone()))
        };
        attributes.with_window_icon(Some(icon))
    }

    #[cfg(target_os = "macos")]
    pub(super) fn set_dock_icon(&self) {
        use objc2::{AllocAnyThread, MainThreadMarker};
        use objc2_app_kit::{NSApplication, NSImage};
        use objc2_foundation::NSData;

        let Some(mtm) = MainThreadMarker::new() else {
            log::warn!("Dock icon not set: not on the main thread");
            return;
        };
        let data = NSData::with_bytes(JIMAO_ICON_PNG);
        let Some(image) = NSImage::initWithData(NSImage::alloc(), &data) else {
            log::warn!("Dock icon not set: AppKit could not read the icon");
            return;
        };

        unsafe { NSApplication::sharedApplication(mtm).setApplicationIconImage(Some(&image)) };
    }
}

#[cfg(all(test, tests_app, not(target_arch = "wasm32")))]
mod tests {
    use super::WindowIcon;

    #[test]
    fn the_native_application_uses_a_bundled_icon_without_installed_assets() {
        let icon = WindowIcon::bundled().expect("bundled JIMAO icon decodes");
        assert_eq!(icon.rgba.dimensions(), (256, 256));
    }
}
