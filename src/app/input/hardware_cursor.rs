use std::cell::Cell;
use std::collections::HashMap;

use winit::event_loop::ActiveEventLoop;

use crate::app::PlatformState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::state::MatchInputState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::renderer_state::RendererState;
use crate::app::types::CursorId;
use crate::render::cursor_atlas::OsCursorImage;
use crate::ui::game_screen::GameScreen;

const WINDOW_SYSTEM_DRAWS_CURSORS: bool =
    cfg!(not(any(target_os = "android", target_arch = "wasm32")));

#[cfg(target_os = "macos")]
type Image = super::mac_pointer::MacCursor;
#[cfg(not(target_os = "macos"))]
type Image = winit::window::CustomCursor;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
struct Shape {
    id: CursorId,
    frame: usize,

    art: u64,

    scale: u32,

    backing: u64,
}

impl Shape {
    fn same_art_and_size(self, other: Self) -> bool {
        (self.art, self.scale, self.backing) == (other.art, other.scale, other.backing)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum Shown {
    #[default]
    Hidden,

    Arrow,
    Game(Shape),
}

#[derive(Default)]
pub(crate) struct HardwareCursor {

    frames_read_back: bool,

    offered: Cell<Option<(CursorId, usize)>>,
    shown: Shown,

    images: HashMap<Shape, Image>,

    failed: bool,
}

impl HardwareCursor {

    pub(crate) fn set_frames_read_back(&mut self, read_back: bool) {
        self.frames_read_back = read_back;
    }

    pub(crate) fn on_cursor_plane(&self) -> bool {
        self.shown != Shown::Hidden
    }
}

pub(crate) fn takes_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    input: &MatchInputState,
    id: CursorId,
    frame: usize,
) -> bool {
    let cursor = &platform.hardware_cursor;
    let takes = WINDOW_SYSTEM_DRAWS_CURSORS
        && !cursor.frames_read_back
        && !cursor.failed
        && !input.cursor_from_touch
        && input.pointer_in_window().is_none_or(|pointer| {
            pointer_is_on_cursor(
                pointer,
                input.window_cursor_position(renderer.tactical_zoom(screen)),
                zoom_scale(renderer, screen),
            )
        });
    if takes {
        cursor.offered.set(Some((id, frame)));
    }
    takes
}

fn pointer_is_on_cursor(pointer: (f32, f32), cursor: (f32, f32), scale: f32) -> bool {
    let slack = scale + 0.5;
    (pointer.0 - cursor.0).abs() <= slack && (pointer.1 - cursor.1).abs() <= slack
}

fn zoom_scale(renderer: &RendererState, screen: &GameScreen) -> f32 {
    renderer
        .tactical_zoom(screen)
        .map_or(1.0, |zoom| zoom.scale())
}

pub(crate) fn show(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    run: &dyn crate::app::RunHost,
    arrow: bool,
) {
    let offered = platform.hardware_cursor.offered.take();
    let next = match offered.filter(|_| !arrow).and_then(|(id, frame)| {
        prepare_image(
            platform,
            renderer,
            frontend,
            match_state,
            persistence,
            run,
            id,
            frame,
        )
    }) {
        Some(shape) => Shown::Game(shape),
        None if arrow => Shown::Arrow,
        None => Shown::Hidden,
    };
    apply(platform, next);
}

pub(crate) fn give_back_arrow(platform: &mut PlatformState) {
    apply(platform, Shown::Arrow);
}

pub(crate) fn hide_game_cursor(platform: &mut PlatformState) {
    if matches!(platform.hardware_cursor.shown, Shown::Game(_)) {
        apply(platform, Shown::Hidden);
    }
}

fn prepare_image(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
    run: &dyn crate::app::RunHost,
    id: CursorId,
    frame: usize,
) -> Option<Shape> {
    let scale = crate::app::frontend::shell_layout::menu_cursor_scale(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) * zoom_scale(renderer, &frontend.screen);
    let backing = platform.window.scale_factor();
    let art = match_state.match_presentation.software_cursor.as_ref()?;
    let shape = Shape {
        id,
        frame,
        art: art.art_id(),
        scale: scale.to_bits(),
        backing: backing.to_bits(),
    };
    let cursor = &mut platform.hardware_cursor;
    if cursor.images.contains_key(&shape) {
        return Some(shape);
    }
    let Some(image) = art
        .os_image(id, frame, scale)
        .and_then(|image| make_image(run.event_loop(), &image, backing))
    else {
        log::warn!("No window-system cursor image for {id:?}; drawing the cursor in the frame");
        cursor.failed = true;
        return None;
    };
    cursor
        .images
        .retain(|made, _| made.same_art_and_size(shape));
    cursor.images.insert(shape, image);
    Some(shape)
}

#[cfg(target_os = "macos")]
fn make_image(
    _event_loop: Option<&ActiveEventLoop>,
    image: &OsCursorImage,
    backing: f64,
) -> Option<Image> {
    Image::new(image, backing)
}

#[cfg(not(target_os = "macos"))]
fn make_image(
    event_loop: Option<&ActiveEventLoop>,
    image: &OsCursorImage,
    _backing: f64,
) -> Option<Image> {
    let source = Image::from_rgba(
        image.rgba.clone(),
        image.width,
        image.height,
        image.hotspot.0,
        image.hotspot.1,
    )
    .ok()?;
    Some(event_loop?.create_custom_cursor(source))
}

fn apply(platform: &mut PlatformState, next: Shown) {
    let cursor = &mut platform.hardware_cursor;
    let previous = std::mem::replace(&mut cursor.shown, next);
    #[cfg(target_os = "macos")]
    {
        let game = matches!(next, Shown::Game(_));
        if game != matches!(previous, Shown::Game(_)) {
            super::mac_pointer::set_cursor_rects_enabled(&platform.window, !game);
        }
        match next {

            Shown::Game(shape) => cursor.images[&shape].set(),
            Shown::Arrow if previous != next => super::mac_pointer::set_system_arrow(),
            _ => {}
        }
    }
    #[cfg(not(target_os = "macos"))]
    match next {
        Shown::Game(shape) if previous != next => {
            platform.window.set_cursor(cursor.images[&shape].clone());
        }
        Shown::Arrow | Shown::Hidden if matches!(previous, Shown::Game(_)) => {
            platform
                .window
                .set_cursor(winit::window::CursorIcon::Default);
        }
        _ => {}
    }

    let window_visible = if cfg!(target_os = "macos") {
        next == Shown::Arrow
    } else {
        next != Shown::Hidden
    };

    if platform.os_cursor_visible != Some(window_visible) {
        crate::app::input::cursor::set_os_cursor_visible(platform, window_visible);
        crate::app::input::cursor::reassert_cursor_confinement(platform);
    }
    #[cfg(target_os = "macos")]
    super::mac_pointer::set_arrow_hidden(next == Shown::Hidden);
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;
    use crate::ui::main_menu_dialogs::options::{FrameShape, ZoomGeometry};

    #[test]
    fn a_pointer_in_the_zoom_border_is_off_the_cursor() {
        let zoom = ZoomGeometry::new(1600, 900, 200, FrameShape::Original);
        let on = |x: f32| {
            let source = zoom.window_to_source(x, 450.0);
            pointer_is_on_cursor((x, 450.0), zoom.source_to_window(source.0, source.1), 2.0)
        };
        let (frame_width, _) = zoom.frame_size();
        let last_column = (zoom.origin.0 + frame_width - 1) as f32;
        assert!(on(800.0));
        assert!(
            on(last_column),
            "the frame's last column keeps the OS image"
        );
        assert!(!on(last_column + 20.0), "the side bar is off the cursor");
    }
}
