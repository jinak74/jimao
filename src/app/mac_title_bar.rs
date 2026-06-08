use objc2::rc::Retained;
use objc2::{AllocAnyThread, MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{
    NSAutoresizingMaskOptions, NSBitmapImageRep, NSColor, NSFont, NSImage, NSImageView,
    NSTextField, NSView, NSWindowButton, NSWindowTitleVisibility,
};
use objc2_foundation::{NSData, NSPoint, NSRect, NSSize, NSString};
use winit::window::Window;

const BAR_RGB: [f64; 3] = [6.0, 6.0, 6.0];

const TITLE_RGB: [f64; 3] = [194.0, 218.0, 203.0];

const LOGO_1X_PNG: &[u8] = include_bytes!("jimao-title-icon.png");
const LOGO_2X_PNG: &[u8] = include_bytes!("jimao-title-icon@2x.png");

const BUTTONS_GAP: f64 = 14.0;
const TITLE_GAP: f64 = 4.0;

pub(super) fn style(window: &Window) {
    let Some(mtm) = MainThreadMarker::new() else {
        return;
    };
    let Some(ns_window) =
        super::input::mac_pointer::winit_content_view(window).and_then(|view| view.window())
    else {
        return;
    };
    ns_window.setBackgroundColor(Some(&srgb(BAR_RGB)));

    let Some(zoom) = ns_window.standardWindowButton(NSWindowButton::ZoomButton) else {
        return;
    };

    let Some(bar) = (unsafe { zoom.superview() }) else {
        return;
    };
    let Some(logo_1x) =
        NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(LOGO_1X_PNG))
    else {
        return;
    };
    let logo_size = NSSize::new(logo_1x.pixelsWide() as f64, logo_1x.pixelsHigh() as f64);
    let logo = NSImage::initWithSize(NSImage::alloc(), logo_size);
    logo.addRepresentation(&logo_1x);
    if let Some(logo_2x) =
        NSBitmapImageRep::initWithData(NSBitmapImageRep::alloc(), &NSData::with_bytes(LOGO_2X_PNG))
    {
        logo_2x.setSize(logo_size);
        logo.addRepresentation(&logo_2x);
    }
    let logo_view = NSImageView::imageViewWithImage(&logo, mtm);

    let current_title = ns_window.title().to_string();
    let title = if current_title.is_empty() {
        "JIMAO"
    } else {
        &current_title
    };
    let title = NSTextField::labelWithString(&NSString::from_str(title), mtm);
    title.setFont(Some(&NSFont::titleBarFontOfSize(0.0)));
    title.setTextColor(Some(&srgb(TITLE_RGB)));
    title.sizeToFit();

    let title_size = title.frame().size;
    let title_x = logo_size.width + TITLE_GAP;
    let size = NSSize::new(
        title_x + title_size.width,
        logo_size.height.max(title_size.height),
    );

    let buttons = zoom.frame();
    let group = NSView::initWithFrame(
        NSView::alloc(mtm),
        NSRect::new(
            NSPoint::new(
                (buttons.origin.x + buttons.size.width + BUTTONS_GAP).round(),
                (buttons.origin.y + (buttons.size.height - size.height) / 2.0).round(),
            ),
            size,
        ),
    );

    group.setAutoresizingMask(
        NSAutoresizingMaskOptions::ViewMaxXMargin
            | NSAutoresizingMaskOptions::ViewMinYMargin
            | NSAutoresizingMaskOptions::ViewMaxYMargin,
    );
    logo_view.setFrame(NSRect::new(
        NSPoint::new(0.0, ((size.height - logo_size.height) / 2.0).round()),
        logo_size,
    ));
    group.addSubview(&logo_view);
    title.setFrameOrigin(NSPoint::new(
        title_x,
        ((size.height - title_size.height) / 2.0).round(),
    ));
    group.addSubview(&title);
    bar.addSubview(&group);
    ns_window.setTitleVisibility(NSWindowTitleVisibility::Hidden);
}

fn srgb(rgb: [f64; 3]) -> Retained<NSColor> {
    let [red, green, blue] = rgb.map(|channel| channel / 255.0);
    NSColor::colorWithSRGBRed_green_blue_alpha(red, green, blue, 1.0)
}
