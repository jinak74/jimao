use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::phobos_version;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::batch::SpriteInstance;
use crate::ui::game_screen::GameScreen;

const MARGIN_X: i32 = 10;

const BOX_PAD: i32 = 10;

const TEXT_INSET: i32 = 5;

const TEXT_RGB: [u8; 3] = [255, 0, 0];

pub(crate) fn description() -> String {
    phobos_version::version_description()
}

pub(crate) fn place(view_width: i32, text_width: i32, text_height: i32) -> ([i32; 2], [i32; 4]) {
    let box_x = view_width - text_width - MARGIN_X;
    (
        [box_x + TEXT_INSET, TEXT_INSET],
        [box_x, 0, text_width + BOX_PAD, text_height + BOX_PAD],
    )
}

pub(crate) fn build_instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    if !crate::rules::PHOBOS_ENABLED
        || !phobos_version::SHOWS_DESCRIPTION
        || *screen != GameScreen::InGame
        || (platform.capture_client_size.is_some() && platform.capture_presentation.map_picture)
    {
        return (Vec::new(), Vec::new());
    }
    let (view_width, _) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );

    let camera = crate::app::input::camera::battlefield_lane_camera(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
    );
    let font = &renderer.bit_font;
    let text = description();
    let text_width = font.text_width(&text) as i32;
    let text_height = font.cell_height() as i32;
    let (at, fill_rect) = place(view_width as i32, text_width, text_height);
    let fill = SpriteInstance {
        position: [
            fill_rect[0] as f32 + camera[0],
            fill_rect[1] as f32 + camera[1],
        ],
        size: [fill_rect[2] as f32, fill_rect[3] as f32],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        tint: [0.0; 3],
        alpha: 1.0,
        ..Default::default()
    };
    let tint: [f32; 3] = TEXT_RGB.map(|channel| f32::from(channel) / 255.0);
    let texts = font.build_text(&text, at[0] as f32, at[1] as f32, 1.0, 0.0, tint, camera);
    (vec![fill], texts)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "build_text_tests.rs"]
mod tests;
