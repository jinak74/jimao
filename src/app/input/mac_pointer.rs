use std::sync::atomic::{AtomicBool, Ordering};

use objc2::rc::Retained;
use objc2::{AllocAnyThread, MainThreadMarker};
use objc2_app_kit::{NSBitmapImageRep, NSCursor, NSImage, NSView};
use objc2_foundation::{NSData, NSPoint, NSSize};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use winit::window::Window;

use crate::render::cursor_atlas::OsCursorImage;

static ARROW_HIDDEN: AtomicBool = AtomicBool::new(false);

pub(crate) fn set_arrow_hidden(hidden: bool) {
    if MainThreadMarker::new().is_none() || ARROW_HIDDEN.swap(hidden, Ordering::Relaxed) == hidden {
        return;
    }
    if hidden {
        NSCursor::hide();
    } else {
        NSCursor::unhide();
    }
}

pub(crate) fn set_system_arrow() {
    if MainThreadMarker::new().is_some() {
        NSCursor::arrowCursor().set();
    }
}

pub(crate) struct MacCursor(Retained<NSCursor>);

impl MacCursor {

    pub(crate) fn new(image: &OsCursorImage, backing: f64) -> Option<Self> {
        MainThreadMarker::new()?;
        let full = image::RgbaImage::from_raw(
            u32::from(image.width),
            u32::from(image.height),
            image.rgba.clone(),
        )?;
        let points = |pixels: u16| f64::from(pixels) / backing;
        let size = NSSize::new(points(image.width), points(image.height));
        let ns_image = NSImage::initWithSize(NSImage::alloc(), size);
        let point_pixels = |pixels: u16| (points(pixels).round() as u32).max(1);
        let one_per_point = (point_pixels(image.width), point_pixels(image.height));
        if one_per_point != full.dimensions() {
            let shrunk = image::imageops::resize(
                &full,
                one_per_point.0,
                one_per_point.1,
                image::imageops::FilterType::Triangle,
            );
            let rep = bitmap(&shrunk, size)?;
            ns_image.addRepresentation(&rep);
        }
        let rep = bitmap(&full, size)?;
        ns_image.addRepresentation(&rep);
        let hotspot = NSPoint::new(points(image.hotspot.0), points(image.hotspot.1));
        Some(Self(NSCursor::initWithImage_hotSpot(
            NSCursor::alloc(),
            &ns_image,
            hotspot,
        )))
    }

    pub(crate) fn set(&self) {
        self.0.set();
    }
}

fn bitmap(pixels: &image::RgbaImage, size: NSSize) -> Option<Retained<NSBitmapImageRep>> {
    let mut png = std::io::Cursor::new(Vec::new());
    pixels.write_to(&mut png, image::ImageFormat::Png).ok()?;
    let rep = NSBitmapImageRep::imageRepWithData(&NSData::with_bytes(png.get_ref()))?;
    rep.setSize(size);
    Some(rep)
}

pub(crate) fn set_cursor_rects_enabled(window: &crate::app::state::PlatformWindow, enabled: bool) {
    let Some(ns_window) = content_view(window).and_then(|view| view.window()) else {
        return;
    };
    if enabled {
        ns_window.enableCursorRects();
    } else {
        ns_window.disableCursorRects();
    }
}

pub(crate) fn content_view(window: &crate::app::state::PlatformWindow) -> Option<&NSView> {
    winit_content_view(window.as_winit()?)
}

pub(crate) fn winit_content_view(window: &Window) -> Option<&NSView> {
    MainThreadMarker::new()?;
    let handle = window.window_handle().ok()?;
    let RawWindowHandle::AppKit(handle) = handle.as_raw() else {
        return None;
    };

    Some(unsafe { handle.ns_view.cast::<NSView>().as_ref() })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ViewPointer {
    pub(crate) x: f64,
    pub(crate) y: f64,
    pub(crate) width: f64,
    pub(crate) height: f64,
}

impl ViewPointer {
    pub(crate) fn inside(self) -> bool {
        (0.0..self.width).contains(&self.x) && (0.0..self.height).contains(&self.y)
    }

    pub(crate) fn in_strip_above(self, strip: f64) -> bool {
        (0.0..self.width).contains(&self.x) && (-strip..0.0).contains(&self.y)
    }

    pub(crate) fn nearest_inside(self) -> (f64, f64) {
        (
            self.x.clamp(0.0, (self.width - 1.0).max(0.0)),
            self.y.clamp(0.0, (self.height - 1.0).max(0.0)),
        )
    }
}

pub(crate) fn pointer_in_view(window: &crate::app::state::PlatformWindow) -> Option<ViewPointer> {
    let view = content_view(window)?;
    let ns_window = view.window()?;

    let point = view.convertPoint_fromView(ns_window.mouseLocationOutsideOfEventStream(), None);
    let size = view.frame().size;
    Some(ViewPointer {
        x: point.x,
        y: point.y,
        width: size.width,
        height: size.height,
    })
}

pub(crate) fn strip_above_full_screen(window: &crate::app::state::PlatformWindow) -> f64 {
    let (Some(_), Some(screen), Some(corner)) = (
        window.fullscreen(),
        window.current_monitor(),
        window.inner_position(),
    ) else {
        return 0.0;
    };
    f64::from(corner.y - screen.position().y) / window.scale_factor()
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    fn at(x: f64, y: f64) -> ViewPointer {
        ViewPointer {
            x,
            y,
            width: 800.0,
            height: 600.0,
        }
    }

    #[test]
    fn only_the_strip_above_the_client_area_counts() {
        assert!(at(400.0, -1.0).in_strip_above(37.0));
        assert!(
            at(400.0, -37.0).in_strip_above(37.0),
            "the screen's top row"
        );
        assert!(!at(400.0, -37.5).in_strip_above(37.0), "a screen above");
        assert!(!at(800.0, -5.0).in_strip_above(37.0), "a screen beside");
        assert!(!at(400.0, 0.0).in_strip_above(37.0), "the client area");
        assert!(!at(400.0, -1.0).in_strip_above(0.0), "no camera housing");
    }

    #[test]
    fn a_pointer_past_an_edge_comes_back_on_that_edge() {
        assert!(at(0.0, 0.0).inside());
        assert!(!at(800.0, 10.0).inside());
        assert_eq!(at(-40.0, 300.0).nearest_inside(), (0.0, 300.0));
        assert_eq!(at(900.0, -5.0).nearest_inside(), (799.0, 0.0));
        assert_eq!(at(400.0, 650.0).nearest_inside(), (400.0, 599.0));
    }
}
