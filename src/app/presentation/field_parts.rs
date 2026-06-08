use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::ui::field_layout::{FieldLayout, FieldPart};
use crate::ui::game_screen::GameScreen;

pub(crate) fn layout(presentation: &MatchPresentationState) -> FieldLayout {
    presentation.sidebar_layout_spec.field
}

pub(crate) fn shows(presentation: &MatchPresentationState, part: FieldPart) -> bool {
    layout(presentation).shows(part)
}

pub(crate) fn rect(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
    part: FieldPart,
) -> [i32; 4] {
    let (x, y, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        presentation,
        persistence,
    );
    layout(presentation).part_rect(part, [x as i32, y as i32, width as i32, height as i32])
}

pub(crate) fn lane_camera(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
    part: FieldPart,
) -> [f32; 2] {
    let [x, y, _, _] = rect(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
        part,
    );
    [
        match_state.input.camera_x + x as f32,
        match_state.input.camera_y + y as f32,
    ]
}
