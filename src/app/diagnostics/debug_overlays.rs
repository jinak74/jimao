use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::presentation::instances::in_view;
use crate::map::resolved_terrain::ResolvedTerrainCell;
use crate::map::terrain::{self, TILE_HEIGHT, TILE_WIDTH};
use crate::render::batch::SpriteInstance;
use crate::rules::locomotor_type::SpeedType;

const OVERLAY_ALPHA: f32 = 0.35;

const DEBUG_OVERLAY_DEPTH: f32 = 0.0004;

const COST_BLOCKED_TINT: [f32; 3] = [OVERLAY_ALPHA, 0.0, 0.0];

const COST_VERY_ROUGH_TINT: [f32; 3] = [OVERLAY_ALPHA, 0.15, 0.0];

const COST_ROUGH_TINT: [f32; 3] = [OVERLAY_ALPHA, 0.25, 0.0];

const COST_SLOW_TINT: [f32; 3] = [OVERLAY_ALPHA, OVERLAY_ALPHA, 0.0];

const COST_NORMAL_TINT: [f32; 3] = [0.0, OVERLAY_ALPHA, 0.0];

fn cost_to_tint(cost: u8) -> [f32; 3] {
    match cost {
        0 => COST_BLOCKED_TINT,
        1..=65 => COST_VERY_ROUGH_TINT,
        66..=80 => COST_ROUGH_TINT,
        81..=95 => COST_SLOW_TINT,
        _ => COST_NORMAL_TINT,
    }
}

pub(crate) fn resolve_debug_speed_type(
    diag: &DiagnosticsState,
    sim_runtime: &SimHost,
) -> SpeedType {
    if let Some(st) = diag.debug_terrain_cost_speed_type {
        return st;
    }
    sim_runtime
        .home_runtime()
        .map(|rt| &rt.simulation)
        .and_then(|sim| {
            sim.entities()
                .values()
                .find(|e| e.seldom.selection.is_selected())
                .and_then(|e| e.locomotor.as_ref())
                .map(|l| l.speed_type())
        })
        .unwrap_or(SpeedType::Track)
}

pub(crate) fn land_row(cell: &ResolvedTerrainCell, speed_type: SpeedType) -> u8 {
    cell.speed_costs
        .cost_for_speed_type(speed_type)

        .map_or(0, |speed| (f32::from_bits(speed.bits()) * 100.0) as u8)
}

pub(crate) fn build_terrain_cost_overlay_instances(
    diag: &DiagnosticsState,
    match_state: &MatchState,
    sw: f32,
    sh: f32,
) -> Vec<SpriteInstance> {
    let Some(sim) = match_state
        .sim_runtime
        .home_runtime()
        .map(|rt| &rt.simulation)
    else {
        log::warn!("Terrain cost overlay: no simulation");
        return Vec::new();
    };
    let speed_type = resolve_debug_speed_type(diag, &match_state.sim_runtime);
    let Some(terrain) = sim.resolved_terrain() else {
        log::warn!("Terrain cost overlay: no resolved terrain");
        return Vec::new();
    };
    let row_at = |rx: u16, ry: u16| {
        terrain
            .cell(rx, ry)
            .map_or(0, |cell| land_row(cell, speed_type))
    };

    let width: u16 = terrain.width();
    let height: u16 = terrain.height();

    static LOGGED: std::sync::Once = std::sync::Once::new();
    LOGGED.call_once(|| {

        let sample_costs: Vec<u8> = (0..width.min(20)).map(|x| row_at(x, height / 2)).collect();
        log::info!(
            "Terrain cost overlay: {:?} grid {}x{}, cam=({:.0},{:.0}), screen=({:.0},{:.0}), sample costs={:?}",
            speed_type,
            width,
            height,
            match_state.input.camera_x,
            match_state.input.camera_y,
            sw,
            sh,
            sample_costs,
        );
    });

    let mut instances: Vec<SpriteInstance> = Vec::with_capacity(2048);
    let cam_x: f32 = match_state.input.camera_x;
    let cam_y: f32 = match_state.input.camera_y;

    for ry in 0..height {
        for rx in 0..width {
            let z: u8 = match_state
                .resolved_terrain()
                .and_then(|terrain| terrain.cell(rx, ry))
                .map_or(0, |cell| cell.level);
            let (sx, sy) = terrain::iso_to_screen(rx, ry, z);

            if !in_view(sx, sy, TILE_WIDTH, TILE_HEIGHT, cam_x, cam_y, sw, sh, 60.0) {
                continue;
            }

            let cost: u8 = row_at(rx, ry);
            let tint: [f32; 3] = cost_to_tint(cost);

            instances.push(SpriteInstance {
                position: [sx, sy],
                size: [TILE_WIDTH, TILE_HEIGHT],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: DEBUG_OVERLAY_DEPTH,
                tint,
                alpha: 1.0,
                ..Default::default()
            });
        }
    }

    instances
}

pub(crate) fn build_heightmap_overlay_instances(
    match_state: &MatchState,
    sw: f32,
    sh: f32,
) -> Vec<SpriteInstance> {
    let Some(terrain) = match_state.resolved_terrain() else {
        return Vec::new();
    };
    let cam_x: f32 = match_state.input.camera_x;
    let cam_y: f32 = match_state.input.camera_y;
    let mut instances: Vec<SpriteInstance> = Vec::with_capacity(2048);

    let max_z: u8 = terrain
        .cells()
        .iter()
        .map(|cell| cell.level)
        .max()
        .unwrap_or(1)
        .max(1);

    for cell in terrain.cells() {
        let (rx, ry, z) = (cell.rx, cell.ry, cell.level);
        let deck = terrain
            .corrected_high_bridge_deck_level((rx, ry))
            .or_else(|| {
                cell.high_bridge_deck_level()
                    .map(|deck| i16::from(deck as i8))
            });
        let render_z = deck.unwrap_or_else(|| i16::from(z as i8));
        let (sx, zero_y) = terrain::iso_to_screen(rx, ry, 0);
        let sy = zero_y - f32::from(render_z) * terrain::HEIGHT_STEP;
        if !in_view(sx, sy, TILE_WIDTH, TILE_HEIGHT, cam_x, cam_y, sw, sh, 60.0) {
            continue;
        }

        let is_bridge = deck.is_some();
        let tint: [f32; 3] = if is_bridge {

            [0.0, 0.15, 0.7]
        } else {

            let intensity: f32 = (z as f32 / max_z as f32) * OVERLAY_ALPHA;
            [intensity, intensity, intensity]
        };

        let cell_depth: f32 = if is_bridge {
            0.0001
        } else {
            DEBUG_OVERLAY_DEPTH
        };
        instances.push(SpriteInstance {
            position: [sx, sy],
            size: [TILE_WIDTH, TILE_HEIGHT],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth: cell_depth,
            tint,
            alpha: 1.0,
            ..Default::default()
        });
    }
    instances
}

pub(crate) fn build_cell_grid_overlay_instances(
    match_state: &MatchState,
    sw: f32,
    sh: f32,
) -> Vec<SpriteInstance> {
    let mut instances: Vec<SpriteInstance> = Vec::with_capacity(4096);
    let cam_x: f32 = match_state.input.camera_x;
    let cam_y: f32 = match_state.input.camera_y;

    const TERRAIN_TINT: [f32; 3] = [0.0, 0.9, 0.9];

    const OVERLAY_TINT: [f32; 3] = [1.0, 1.0, 0.0];

    const GRID_DEPTH: f32 = 0.0003;

    if let Some(grid) = &match_state.match_presentation.terrain_grid {
        for cell in &grid.cells {
            if !in_view(
                cell.screen_x,
                cell.screen_y,
                TILE_WIDTH,
                TILE_HEIGHT,
                cam_x,
                cam_y,
                sw,
                sh,
                60.0,
            ) {
                continue;
            }
            instances.push(SpriteInstance {
                position: [cell.screen_x, cell.screen_y],
                size: [TILE_WIDTH, TILE_HEIGHT],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: GRID_DEPTH,
                tint: TERRAIN_TINT,
                alpha: 1.0,
                ..Default::default()
            });
        }
    }

    for entry in match_state.match_presentation.overlays.iter() {
        let z: u8 = match_state
            .resolved_terrain()
            .and_then(|terrain| terrain.cell(entry.rx, entry.ry))
            .map_or(0, |cell| cell.level);
        let (sx, sy) = terrain::iso_to_screen(entry.rx, entry.ry, z);
        if !in_view(sx, sy, TILE_WIDTH, TILE_HEIGHT, cam_x, cam_y, sw, sh, 60.0) {
            continue;
        }
        instances.push(SpriteInstance {
            position: [sx, sy],
            size: [TILE_WIDTH, TILE_HEIGHT],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth: GRID_DEPTH - 0.0001,
            tint: OVERLAY_TINT,
            alpha: 1.0,
            ..Default::default()
        });
    }

    instances
}

pub(crate) fn build_path_overlay_instances(
    match_state: &MatchState,
    sw: f32,
    sh: f32,
) -> Vec<SpriteInstance> {
    let Some(sim) = match_state
        .sim_runtime
        .home_runtime()
        .map(|rt| &rt.simulation)
    else {
        return Vec::new();
    };
    let cam_x: f32 = match_state.input.camera_x;
    let cam_y: f32 = match_state.input.camera_y;
    let mut instances: Vec<SpriteInstance> = Vec::with_capacity(128);

    const PATH_TINT: [f32; 3] = [0.0, 0.6, 0.6];

    const NEXT_TINT: [f32; 3] = [0.7, 0.0, 0.7];

    const GOAL_TINT: [f32; 3] = [0.7, 0.7, 0.0];
    const PATH_DEPTH: f32 = 0.0002;

    for entity in sim.entities().values() {
        if !entity.seldom.selection.is_selected() {
            continue;
        }
        if crate::sim::movement::motion_query::is_moving(entity) != Some(true) {
            continue;
        }

        let path: Vec<(u16, u16)> = entity
            .navigation
            .path_replay()
            .remaining_cells_from((entity.position.rx() as i16, entity.position.ry() as i16))
            .into_iter()
            .map(|(x, y)| (x as u16, y as u16))
            .collect();
        for (i, &(px, py)) in path.iter().enumerate() {
            let z: u8 = match_state
                .resolved_terrain()
                .and_then(|terrain| terrain.cell(px, py))
                .map_or(0, |cell| cell.level);
            let (sx, sy) = terrain::iso_to_screen(px, py, z);
            if !in_view(sx, sy, TILE_WIDTH, TILE_HEIGHT, cam_x, cam_y, sw, sh, 60.0) {
                continue;
            }
            let tint: [f32; 3] = if i == 0 {
                NEXT_TINT
            } else if i == path.len() - 1 {
                GOAL_TINT
            } else {
                PATH_TINT
            };
            instances.push(SpriteInstance {
                position: [sx, sy],
                size: [TILE_WIDTH, TILE_HEIGHT],
                uv_origin: [0.0, 0.0],
                uv_size: [1.0, 1.0],
                depth: PATH_DEPTH,
                tint,
                alpha: 1.0,
                ..Default::default()
            });
        }

        if let Some(goal) = crate::sim::movement::movement_goal_cell(entity) {
            let last = path.last().copied().unwrap_or((0, 0));
            if goal != last {
                let z: u8 = match_state
                    .resolved_terrain()
                    .and_then(|terrain| terrain.cell(goal.0, goal.1))
                    .map_or(0, |cell| cell.level);
                let (sx, sy) = terrain::iso_to_screen(goal.0, goal.1, z);
                if in_view(sx, sy, TILE_WIDTH, TILE_HEIGHT, cam_x, cam_y, sw, sh, 60.0) {
                    instances.push(SpriteInstance {
                        position: [sx, sy],
                        size: [TILE_WIDTH, TILE_HEIGHT],
                        uv_origin: [0.0, 0.0],
                        uv_size: [1.0, 1.0],
                        depth: PATH_DEPTH,
                        tint: GOAL_TINT,
                        alpha: 1.0,
                        ..Default::default()
                    });
                }
            }
        }
    }

    instances
}

const PATH_LINE_TINT: [f32; 3] = [0.25, 0.44, 0.91];
const PATH_LINE_ALPHA: f32 = 0.95;

const LINE_STEP_PX: f32 = 1.0;
const LINE_PIXEL_SIZE: f32 = 2.5;

const NODE_SIZE: f32 = 8.0;

const PATH_NEXT_TINT: [f32; 3] = [0.91, 0.20, 0.91];

const PATH_GOAL_TINT: [f32; 3] = [0.98, 0.80, 0.08];

const PATH_LABEL_TINT: [f32; 3] = [0.90, 0.96, 1.0];
const PATH_LABEL_HALO_TINT: [f32; 3] = [0.01, 0.02, 0.09];

const FOOT_PATH_DEPTH: f32 = 0.00025;

const PATH_LABEL_SCALE: f32 = 1.0;

const MAX_PATH_LABELS: usize = 32;

const NO_CAMERA_OFFSET: [f32; 2] = [0.0, 0.0];

fn cell_center(sx: f32, sy: f32) -> [f32; 2] {
    [sx + TILE_WIDTH / 2.0, sy + TILE_HEIGHT / 2.0]
}

const LABEL_PASSES: [(f32, f32, [f32; 3]); 5] = [
    (-1.0, 0.0, PATH_LABEL_HALO_TINT),
    (1.0, 0.0, PATH_LABEL_HALO_TINT),
    (0.0, -1.0, PATH_LABEL_HALO_TINT),
    (0.0, 1.0, PATH_LABEL_HALO_TINT),
    (0.0, 0.0, PATH_LABEL_TINT),
];

struct FootPathView {
    cam_x: f32,
    cam_y: f32,
    sw: f32,
    sh: f32,
}

fn push_stroke_along(
    a: [f32; 2],
    b: [f32; 2],
    tint: [f32; 3],
    view: &FootPathView,
    instances: &mut Vec<SpriteInstance>,
) {
    let delta = [b[0] - a[0], b[1] - a[1]];
    let dist = (delta[0] * delta[0] + delta[1] * delta[1]).sqrt();
    if dist <= 0.0 {
        return;
    }
    if !in_view(
        a[0].min(b[0]) - LINE_PIXEL_SIZE,
        a[1].min(b[1]) - LINE_PIXEL_SIZE,
        delta[0].abs() + 2.0 * LINE_PIXEL_SIZE,
        delta[1].abs() + 2.0 * LINE_PIXEL_SIZE,
        view.cam_x,
        view.cam_y,
        view.sw,
        view.sh,
        0.0,
    ) {
        return;
    }

    let steps = ((dist / LINE_STEP_PX).ceil() as usize).max(1);
    for i in 0..steps {
        let t = i as f32 / steps as f32;
        let p = [a[0] + delta[0] * t, a[1] + delta[1] * t];
        let origin = [p[0] - LINE_PIXEL_SIZE / 2.0, p[1] - LINE_PIXEL_SIZE / 2.0];
        if !in_view(
            origin[0],
            origin[1],
            LINE_PIXEL_SIZE,
            LINE_PIXEL_SIZE,
            view.cam_x,
            view.cam_y,
            view.sw,
            view.sh,
            0.0,
        ) {
            continue;
        }
        instances.push(SpriteInstance {
            position: origin,
            size: [LINE_PIXEL_SIZE, LINE_PIXEL_SIZE],
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            depth: FOOT_PATH_DEPTH,
            tint,
            alpha: PATH_LINE_ALPHA,
            ..Default::default()
        });
    }
}

fn push_node(p: [f32; 2], tint: [f32; 3], instances: &mut Vec<SpriteInstance>) {
    instances.push(SpriteInstance {
        position: [p[0] - NODE_SIZE / 2.0, p[1] - NODE_SIZE / 2.0],
        size: [NODE_SIZE, NODE_SIZE],
        uv_origin: [0.0, 0.0],
        uv_size: [1.0, 1.0],
        depth: FOOT_PATH_DEPTH,
        tint,
        alpha: 1.0,
        ..Default::default()
    });
}

fn path_label_stride(len: usize) -> usize {
    if len <= MAX_PATH_LABELS {
        1
    } else {
        len.div_ceil(MAX_PATH_LABELS)
    }
}

pub(crate) struct FootPathInstances {

    pub stroke: Vec<SpriteInstance>,

    pub nodes: Vec<SpriteInstance>,

    pub text: Vec<SpriteInstance>,
}

type FootPathLabel = ((u16, u16), usize, [f32; 2]);

fn plan_foot_path_labels(mut labels: Vec<FootPathLabel>) -> Vec<(Vec<usize>, [f32; 2])> {
    labels.sort_unstable_by_key(|(cell, step, _)| (*cell, *step));
    labels.dedup_by(|a, b| a.0 == b.0 && a.1 == b.1);

    let mut planned: Vec<(Vec<usize>, [f32; 2])> = Vec::new();
    let mut previous_cell: Option<(u16, u16)> = None;
    for (cell, step, point) in labels {
        if previous_cell != Some(cell) {

            planned.push((
                Vec::new(),
                [point[0] + NODE_SIZE / 2.0, point[1] - NODE_SIZE / 2.0],
            ));
            previous_cell = Some(cell);
        }
        planned.last_mut().expect("one group per cell").0.push(step);
    }
    planned
}

fn foot_path_label_text(steps: &[usize]) -> String {
    steps
        .iter()
        .map(|step| step.to_string())
        .collect::<Vec<_>>()
        .join(",")
}

pub(crate) fn build_foot_path_overlay_instances(
    match_state: &MatchState,
    bit_font: &crate::render::bit_font::BitFont,
    sw: f32,
    sh: f32,
) -> FootPathInstances {
    let mut stroke: Vec<SpriteInstance> = Vec::with_capacity(1024);
    let mut nodes: Vec<SpriteInstance> = Vec::with_capacity(64);
    let mut text: Vec<SpriteInstance> = Vec::with_capacity(128);
    let mut labels: Vec<FootPathLabel> = Vec::new();
    let view = FootPathView {
        cam_x: match_state.input.camera_x,
        cam_y: match_state.input.camera_y,
        sw,
        sh,
    };
    let Some(sim) = match_state
        .sim_runtime
        .home_runtime()
        .map(|rt| &rt.simulation)
    else {
        return FootPathInstances {
            stroke,
            nodes,
            text,
        };
    };

    for entity in sim.entities().values() {
        if !entity.seldom.selection.is_selected() {
            continue;
        }
        if crate::sim::movement::motion_query::is_moving(entity) != Some(true) {
            continue;
        }

        let mut path: Vec<(u16, u16)> = entity
            .navigation
            .path_replay()
            .remaining_cells_from((entity.position.rx() as i16, entity.position.ry() as i16))
            .into_iter()
            .map(|(x, y)| (x as u16, y as u16))
            .collect();
        if let Some(goal) = crate::sim::movement::movement_goal_cell(entity)
            .filter(|goal| path.last() != Some(goal))
        {
            path.push(goal);
        }
        if path.is_empty() {
            continue;
        }

        let mut points: Vec<((u16, u16), [f32; 2])> = Vec::with_capacity(path.len());
        for &(px, py) in &path {
            let z: u8 = match_state
                .resolved_terrain()
                .and_then(|terrain| terrain.cell(px, py))
                .map_or(0, |cell| cell.level);
            let (sx, sy) = terrain::iso_to_screen(px, py, z);
            points.push(((px, py), cell_center(sx, sy)));
        }

        for pair in points.windows(2) {
            push_stroke_along(pair[0].1, pair[1].1, PATH_LINE_TINT, &view, &mut stroke);
        }

        let len = points.len();
        let stride = path_label_stride(len);
        for (i, (cell, p)) in points.iter().enumerate() {
            let is_next = i == 0;
            let is_goal = i + 1 == len;
            push_node(
                *p,
                if is_goal {
                    PATH_GOAL_TINT
                } else if is_next {
                    PATH_NEXT_TINT
                } else {
                    PATH_LINE_TINT
                },
                &mut nodes,
            );

            if !(is_next || is_goal || (i + 1) % stride == 0) {
                continue;
            }
            labels.push((*cell, i + 1, *p));
        }
    }

    for (steps, origin) in plan_foot_path_labels(labels) {
        let label = foot_path_label_text(&steps);

        for (dx, dy, tint) in LABEL_PASSES {
            text.extend(bit_font.build_text(
                &label,
                origin[0] + dx,
                origin[1] + dy,
                PATH_LABEL_SCALE,
                FOOT_PATH_DEPTH,
                tint,
                NO_CAMERA_OFFSET,
            ));
        }
    }

    FootPathInstances {
        stroke,
        nodes,
        text,
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn wide_view() -> FootPathView {
        FootPathView {
            cam_x: -100_000.0,
            cam_y: -100_000.0,
            sw: 200_000.0,
            sh: 200_000.0,
        }
    }

    #[test]
    fn stroke_rasterises_one_quad_per_pixel_and_stops_short_of_the_endpoint() {

        let mut out = Vec::new();
        push_stroke_along(
            [0.0, 0.0],
            [30.0, 0.0],
            PATH_LINE_TINT,
            &wide_view(),
            &mut out,
        );
        assert_eq!(out.len(), 30);
        let last = out.last().unwrap();
        assert!(last.position[0] < 30.0 - LINE_PIXEL_SIZE / 2.0);
        assert_eq!(out[0].tint, PATH_LINE_TINT);
        assert_eq!(out[0].alpha, PATH_LINE_ALPHA);
    }

    #[test]
    fn stroke_ignores_a_degenerate_zero_length_segment() {

        let mut out = Vec::new();
        push_stroke_along(
            [5.0, 5.0],
            [5.0, 5.0],
            PATH_LINE_TINT,
            &wide_view(),
            &mut out,
        );
        assert!(out.is_empty());
    }

    #[test]
    fn stroke_covers_a_diagonal_without_gaps() {

        let mut out = Vec::new();
        push_stroke_along(
            [0.0, 0.0],
            [30.0, 40.0],
            PATH_LINE_TINT,
            &wide_view(),
            &mut out,
        );
        let len = (30.0f32 * 30.0 + 40.0 * 40.0).sqrt();
        assert_eq!(out.len(), len.ceil() as usize);
    }

    #[test]
    fn stroke_drops_a_segment_whose_box_misses_the_viewport() {

        let view = FootPathView {
            cam_x: 0.0,
            cam_y: 0.0,
            sw: 640.0,
            sh: 480.0,
        };
        let mut out = Vec::new();
        push_stroke_along(
            [5_000.0, 5_000.0],
            [5_400.0, 5_000.0],
            PATH_LINE_TINT,
            &view,
            &mut out,
        );
        assert!(out.is_empty(), "a segment far outside adds no instances");
    }

    #[test]
    fn label_digit_is_submitted_after_every_halo_copy() {

        let digit = LABEL_PASSES
            .iter()
            .position(|(_, _, tint)| *tint == PATH_LABEL_TINT)
            .expect("digit pass present");
        assert_eq!(digit, LABEL_PASSES.len() - 1, "digit must be last");
        for tint in LABEL_PASSES.iter().take(digit).map(|(_, _, tint)| tint) {
            assert_eq!(
                *tint, PATH_LABEL_HALO_TINT,
                "every pass before the digit must be halo"
            );
        }
    }

    fn plan(labels: Vec<FootPathLabel>) -> Vec<(Vec<usize>, [f32; 2])> {
        plan_foot_path_labels(labels)
    }

    fn anchor(point: [f32; 2]) -> [f32; 2] {
        [point[0] + NODE_SIZE / 2.0, point[1] - NODE_SIZE / 2.0]
    }

    #[test]
    fn two_units_sharing_a_waypoint_print_the_step_once() {

        let out = plan(vec![
            ((5, 5), 3, [100.0, 200.0]),
            ((5, 5), 3, [100.0, 200.0]),
            ((5, 5), 3, [100.0, 200.0]),
        ]);
        assert_eq!(out, vec![(vec![3], anchor([100.0, 200.0]))]);
    }

    #[test]
    fn label_plan_does_not_depend_on_entity_iteration_order() {
        let a = plan(vec![
            ((9, 9), 1, [10.0, 10.0]),
            ((9, 9), 4, [10.0, 10.0]),
            ((2, 3), 1, [70.0, 70.0]),
        ]);
        let b = plan(vec![
            ((2, 3), 1, [70.0, 70.0]),
            ((9, 9), 4, [10.0, 10.0]),
            ((9, 9), 1, [10.0, 10.0]),
        ]);
        assert_eq!(a, b);
    }
}
