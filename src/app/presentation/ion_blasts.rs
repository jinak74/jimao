use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::render::terrain_draw::IonBlastDraw;
use crate::sim::ion_blast_ripple::{FRAME_HEIGHT, FRAME_WIDTH};
use crate::ui::game_screen::GameScreen;

const RIPPLE_DETAIL_LEVEL: u32 = 2;

const CLIP_BOTTOM_ROWS: i32 = 7;

pub(super) fn ion_blast_draws(
    blasts: impl DoubleEndedIterator<Item = ([i32; 3], i32)>,
    camera: [f32; 2],

    origin: [f32; 2],
    viewport: [f32; 2],
    detail_level: u32,
    seed: i32,
) -> Vec<IonBlastDraw> {
    if detail_level != RIPPLE_DETAIL_LEVEL {
        return Vec::new();
    }
    let clip = [
        origin[0] as i32,
        origin[1] as i32,
        viewport[0] as i32,
        viewport[1] as i32 - CLIP_BOTTOM_ROWS,
    ];
    let admission = super::instances::TacticalAdmission::at(camera, origin, viewport);
    blasts
        .rev()
        .filter_map(|([x, y, z], frame)| {
            let (px, py) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
            if !super::instances::projection_admitted([px, py], admission) {
                return None;
            }
            let point = [
                px as i32 - camera[0].floor() as i32,
                py as i32 - camera[1].floor() as i32,
            ];
            Some(IonBlastDraw {
                origin: [
                    point[0] - FRAME_WIDTH as i32 / 2,
                    point[1] - FRAME_HEIGHT as i32 / 2,
                ],
                clip,
                frame: frame as u32,
                z_seed: seed.wrapping_sub(crate::util::native_x87::adjust_for_z_standard(z)) as u16,
            })
        })
        .collect()
}

pub(super) fn draws(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Vec<IonBlastDraw> {
    let Some(runtime) = match_state.sim_runtime.presentation() else {
        return Vec::new();
    };
    let input = &match_state.input;
    let (_, _, width, height) = crate::app::input::camera::tactical_viewport_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );
    let origin = crate::app::input::camera::tactical_origin_world(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
    );
    ion_blast_draws(
        runtime.view().simulation().ion_blasts(),
        [input.camera_x, input.camera_y],
        [origin.0, origin.1],
        [
            width as f32 / input.zoom_level,
            height as f32 / input.zoom_level,
        ],
        match_state.match_presentation.in_game_options.detail_level,
        renderer.native_z_seed.seed(),
    )
}

#[cfg(all(test, tests_app_presentation))]
#[path = "ion_blasts_tests.rs"]
mod tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "ion_blasts_gpu_tests.rs"]
mod gpu_tests;
