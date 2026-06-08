use super::{RightDragPoll, TacticalMouseState, right_drag_pan_step};
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_tick::{RuntimePassInputs, decide_runtime_pass};
use serde::Deserialize;

#[derive(Deserialize)]
struct Expected {
    crossed: bool,
    engaged: bool,
    motion: [i32; 2],
    band_box_cancel_points: Vec<[i32; 2]>,
}

#[derive(Deserialize)]
struct DragCase {
    name: String,
    anchor: [f32; 2],
    cursor: [f32; 2],
    viewport: [f32; 2],
    drag_metrics: [i32; 2],
    scroll_rate: u32,
    scroll_method: i32,
    crossed_before: bool,
    engaged_before: bool,
    band_box: bool,
    game_active: bool,
    tactical_active: bool,
    map_editor: bool,
    expected: Expected,
}

fn mouse_for(case: &DragCase) -> TacticalMouseState {
    TacticalMouseState {
        captured: true,
        right_held: true,
        right_anchor: case.anchor.into(),
        right_threshold_crossed: case.crossed_before,
        right_pan_engaged: case.engaged_before,
        ..Default::default()
    }
}

fn check_poll(mouse: &mut TacticalMouseState, case: &DragCase) {
    let poll = mouse.poll_right_drag(
        case.cursor.into(),
        case.drag_metrics.into(),
        case.band_box,
        1.0,
    );
    let motion = if poll == RightDragPoll::Pan {
        right_drag_pan_step(
            mouse.right_anchor,
            case.cursor.into(),
            case.viewport[0],
            case.viewport[1],
            case.scroll_rate,
        )
    } else {
        (0.0, 0.0)
    };
    assert_eq!(
        motion,
        (
            case.expected.motion[0] as f32,
            case.expected.motion[1] as f32
        ),
        "{}",
        case.name
    );
    assert_eq!(
        mouse.right_threshold_crossed, case.expected.crossed,
        "{}",
        case.name
    );
    assert_eq!(
        mouse.right_pan_engaged, case.expected.engaged,
        "{}",
        case.name
    );
    assert_eq!(
        poll == RightDragPoll::CancelBandBox,
        !case.expected.band_box_cancel_points.is_empty(),
        "{}",
        case.name
    );
}

#[derive(Clone, Deserialize)]
struct CameraSequence {
    name: String,
    viewport: [f32; 2],
    map_rect_width: i32,
    local_size: [i32; 4],
    initial_center_seed: [f32; 2],
    initial_center: [f32; 2],
    drag_anchor: [f32; 2],
    scroll_rate: u32,
    drag_metrics: [i32; 2],
    steps: Vec<serde_json::Value>,
}

fn camera_fixture_clamp(sequence: &CameraSequence) -> impl Fn((f32, f32)) -> (f32, f32) + use<> {
    fixture_clamp(
        sequence.map_rect_width,
        sequence.local_size,
        sequence.viewport,
    )
}

fn fixture_clamp(
    map_rect_width: i32,
    local_size: [i32; 4],
    viewport: [f32; 2],
) -> impl Fn((f32, f32)) -> (f32, f32) + use<> {
    let [left, top, width, height] = local_size;
    let bounds = crate::map::playfield::PlayfieldBounds::from_normalized_local_size(
        map_rect_width,
        left,
        top,
        width,
        height,
    );
    let viewport = viewport.into();
    move |point| super::clamp_camera_point_to_local_bounds(point, bounds, viewport, 1.0)
}

fn native_camera_to_world(center: [f32; 2], viewport: [f32; 2]) -> (f32, f32) {
    let bias = crate::util::lepton::absolute_leptons_to_screen(0, 0, 0);
    super::tactical_camera_top_left(
        (center[0] + bias.0, center[1] + bias.1),
        viewport[0],
        viewport[1],
        1.0,
    )
}
