use crate::app::presentation::frame::ObjectRecord;
use crate::map::entities::EntityCategory;
use crate::map::houses::HouseColorMap;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::render::surface_line::{StoreGate, SurfaceStroke};
use crate::rules::house_colors::{HouseColorRamps, NO_REMAP};
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::timer::CdTimer;
use crate::sim::world::Simulation;

const DURATION_TICKS: i32 = 25;

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct ScreenPoint {
    x: f32,
    y: f32,
}

impl From<(f32, f32)> for ScreenPoint {
    fn from((x, y): (f32, f32)) -> Self {
        Self { x, y }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum SelectedLineKind {
    Move,
    Attack,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct SelectedActionLine {
    start: ScreenPoint,
    end: ScreenPoint,
    kind: SelectedLineKind,

    target: Option<u64>,
}

impl SelectedActionLine {
    fn at_draw(mut self, source: u64, motion: Option<&super::unit_motion::UnitMotion>) -> Self {
        if let Some(motion) = motion {
            let [dx, dy] = motion.offset(source);
            self.start.x += dx;
            self.start.y += dy;
            if let Some(target) = self.target {
                let [dx, dy] = motion.offset(target);
                self.end.x += dx;
                self.end.y += dy;
            }
        }
        self
    }
}

#[derive(Debug, Clone, Copy)]
struct ProjectedActionLine {
    start: [i32; 2],
    end: [i32; 2],
    kind: SelectedLineKind,
}

#[derive(Debug, Clone)]
pub(crate) struct TargetLineState {
    timer: CdTimer,
    unit_action_lines_enabled: bool,
}

impl Default for TargetLineState {
    fn default() -> Self {
        Self {
            timer: CdTimer::default(),
            unit_action_lines_enabled: true,
        }
    }
}

impl TargetLineState {

    pub(crate) fn is_selected_action_active(&self, binary_frame: u32) -> bool {
        self.unit_action_lines_enabled && self.remaining_frames(binary_frame) > 0
    }

    pub(crate) fn remaining_frames(&self, binary_frame: u32) -> i32 {
        self.timer.remaining(binary_frame as i32)
    }

    pub(crate) fn set_unit_action_lines_enabled(&mut self, enabled: bool) {
        self.unit_action_lines_enabled = enabled;
    }

    pub(crate) fn unit_action_lines_enabled(&self) -> bool {
        self.unit_action_lines_enabled
    }

    pub(crate) fn start_timer(&mut self, binary_frame: u32) {

        self.timer.start(binary_frame as i32, DURATION_TICKS);
    }

    pub(crate) fn reanchor_after_load(&mut self, binary_frame: u32) {
        let frame = binary_frame as i32;
        self.timer.start(frame, self.timer.remaining(frame));
    }
}

pub(crate) fn build_target_line_strokes(
    motion: Option<&super::unit_motion::UnitMotion>,
    line_state: &TargetLineState,
    planning_active: bool,
    sim: Option<&Simulation>,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
    rules: Option<&RuleSet>,
    palette: Option<&crate::assets::pal_file::Palette>,
    house_colors: &HouseColorMap,
    wall_ms: u32,
    viewport: TacticalViewport,
    mut after_entity: Option<&mut dyn FnMut(u64, &mut Vec<SurfaceStroke>)>,
) -> Vec<SurfaceStroke> {
    let (Some(sim), Some(frame)) = (sim, frame) else {
        return Vec::new();
    };

    let psychic = rules.filter(|_| frame.psychic_detection);
    let project = |p: ScreenPoint| {
        [
            p.x as i32 - viewport.camera[0],
            p.y as i32 - viewport.camera[1] + viewport.clip[1],
        ]
    };
    let psychic_line_for = |entity: &ObjectRecord, strokes: &mut Vec<SurfaceStroke>| {
        let Some(rules) = psychic else {
            return;
        };
        if sim.house_is_human_player(entity.owner())
            || !matches!(
                entity.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            )
            || entity.lifecycle.in_limbo()
            || !entity.place.psychically_detected
        {
            return;
        }
        let Some(line) = entity.place.action_line else {
            return;
        };
        let line = line.at_draw(entity.stable_id(), motion);
        let owner = sim.interner().resolve(entity.owner());
        let color = house_colors.get(owner).copied().unwrap_or(NO_REMAP);
        let rgb = crate::render::palette_light::house_color_rgb(&rules.house_color_ramps, color);
        emit_psychic_detection_line(
            strokes,
            project(line.start),
            project(line.end),
            rgb,
            wall_ms,
            viewport,
        );
    };

    if planning_active {
        let mut strokes = Vec::new();
        if psychic.is_some() {
            for entity in frame.line_sources() {
                psychic_line_for(entity, &mut strokes);
            }
        }
        return strokes;
    }
    let [left, top, width, height] = viewport.clip;
    let clip_usable = width > 0
        && height > 0
        && left.checked_add(width).is_some()
        && top.checked_add(height).is_some();
    let words = (clip_usable && line_state.is_selected_action_active(sim.session().binary_frame()))
        .then_some(palette)
        .flatten()
        .map(|palette| [action_line_word(palette, 3), action_line_word(palette, 8)]);
    let mut control = rules
        .map(|rules| {
            super::control_links::prepare(sim, frame, rules, house_colors, wall_ms, viewport)
        })
        .unwrap_or_default();
    if words.is_none() && control.is_empty() && after_entity.is_none() && psychic.is_none() {
        return Vec::new();
    }
    let line_for = |entity: &ObjectRecord| {
        selected_action_line_for_entity(entity, sim)
            .map(|line| line.at_draw(entity.stable_id(), motion))
            .map(|line| ProjectedActionLine {
                start: project(line.start),
                end: project(line.end),
                kind: line.kind,
            })
    };

    let mut strokes = Vec::new();
    for entity in frame.line_sources() {
        if let Some(words) = words
            && let Some(line) = line_for(entity)
        {
            push_selected_action_line(&mut strokes, line, words, viewport);
        }
        psychic_line_for(entity, &mut strokes);
        if let Some(lines) = control.remove(&entity.stable_id()) {
            strokes.extend(lines);
        }
        if let Some(callback) = after_entity.as_mut() {
            callback(entity.stable_id(), &mut strokes);
        }
    }
    strokes
}

fn emit_psychic_detection_line(
    strokes: &mut Vec<SurfaceStroke>,
    start: [i32; 2],
    end: [i32; 2],
    rgb: [u8; 3],
    time: u32,
    view: TacticalViewport,
) {
    use crate::render::native_surface_format::{RGB565, interpolate_rgb8};
    use crate::render::surface_line::clip_line;
    push_endpoint_boxes(strokes, [start, end], RGB565.pack_rgb8(rgb), view);
    let (mut start, mut end) = (start, end);
    if !clip_line(&mut start, &mut end, view.clip) {
        return;
    }
    let mut color = rgb;
    if time & 0x200 == 0 {
        let mut amount = time & 0x3FF;
        if time & 0x100 != 0 {
            amount ^= 0xFF;
        }
        color = interpolate_rgb8(rgb, [255; 3], amount & 0xFF);
    }
    let phase = ((time.wrapping_neg() as i32) >> 5) & 0xF;
    strokes.push(SurfaceStroke::patterned(
        start,
        end,
        &RALLY_PATTERN,
        phase,
        RGB565.pack_rgb8(color),
        StoreGate::ANonzero,
        view.camera,
    ));
}

#[derive(Clone, Copy)]
pub(crate) struct TacticalViewport {
    pub camera: [i32; 2],
    pub clip: [i32; 4],
}

pub(crate) fn build_factory_rally_line_strokes(
    sim: Option<&Simulation>,
    frame: Option<&crate::app::presentation::frame::PresentationFrame>,
    rules: Option<&RuleSet>,
    selected_ids: &[u64],
    house_color_map: &HouseColorMap,
    local_owner: Option<&str>,
    viewport: TacticalViewport,
) -> [Vec<SurfaceStroke>; 2] {
    let mut strokes = [Vec::new(), Vec::new()];
    let (Some(sim), Some(frame), Some(rules), Some(local_owner)) = (sim, frame, rules, local_owner)
    else {
        return strokes;
    };
    let project = |coord: crate::sim::components::DriveCoord| {
        let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
        [
            x as i32 - viewport.camera[0] + viewport.clip[0],
            y as i32 - viewport.camera[1] + viewport.clip[1],
        ]
    };
    for &id in selected_ids.iter().rev() {
        let Some(entity) = frame.object(id) else {
            continue;
        };
        if !entity.selection.is_selected()
            || !entity.is_object_alive()
            || entity.category() != EntityCategory::Structure
        {
            continue;
        }
        let owner = sim.interner().resolve(entity.owner());
        if owner != local_owner {
            continue;
        }
        let Some(obj) = sim.interner().object_type(entity.type_ref(), rules) else {
            continue;
        };
        if !obj.has_rally_line() {
            continue;
        }
        let Some(target) = entity.hud.rally_target() else {
            continue;
        };
        let start = project(entity.hud.get_coords);
        let end = project(target);
        let word = rally_word_for_owner(owner, house_color_map, &rules.house_color_ramps);
        emit_rally_line(
            &mut strokes,
            start,
            end,
            word,
            sim.session().binary_frame(),
            viewport,
        );
    }
    strokes
}

fn selected_action_line_for_entity(
    entity: &ObjectRecord,
    sim: &Simulation,
) -> Option<SelectedActionLine> {
    if !entity.selection.is_selected()
        || entity.category() == EntityCategory::Structure
        || !sim.house_is_human_player(entity.owner())
    {
        return None;
    }
    entity.place.action_line
}

pub(crate) fn rally_target(
    entity: &crate::sim::game_entity::GameEntity,
    sim: &Simulation,
    cells: &NativeCellQuery<'_>,
) -> Option<crate::sim::components::DriveCoord> {
    use crate::sim::movement::ground_pose::{query_surface_z, target_get_coords};
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let mut target = target_get_coords(
        entity.archive_target()?,
        sim.entities(),
        sim.voxel_anims(),
        sim.terrain_objects(),
        Some(cells),
    )?;
    let on_bridge = cells.flags(cells.lookup_world(target.x, target.y)) & 0x100 != 0;
    target.z = query_surface_z(cells, target, on_bridge).ok()?;
    Some(target)
}

pub(crate) fn action_line_endpoints(
    entity: &crate::sim::game_entity::GameEntity,
    sim: &Simulation,
    rules: Option<&RuleSet>,
    cells: Option<&NativeCellQuery<'_>>,
) -> Option<SelectedActionLine> {
    let project = |x, y, z| crate::util::lepton::absolute_leptons_to_screen(x, y, z).into();
    if let Some(target) = entity.attack_target.target() {
        let [start, end] = attack_line_points(entity, sim, rules?)?;
        return Some(SelectedActionLine {
            start,
            end,
            kind: SelectedLineKind::Attack,
            target: match target {
                TargetKind::Entity(id) => Some(id),
                TargetKind::Cell(..) => None,
            },
        });
    }

    let _nav_com = entity.navigation.nav_com()?;
    let nav_target = entity
        .navigation
        .nav_queue()
        .last()
        .copied()
        .or(entity.navigation.nav_com())?;
    use crate::sim::movement::ground_pose::{object_location, query_surface_z, target_get_coords};
    let terrain = sim.resolved_terrain();
    let mut end = target_get_coords(
        TargetKind::from(nav_target),
        sim.entities(),
        sim.voxel_anims(),
        sim.terrain_objects(),
        cells,
    )?;
    let end_cell = (
        crate::util::lepton::lepton_to_cell_packed(end.x),
        crate::util::lepton::lepton_to_cell_packed(end.y),
    );

    if sim.map_cell_in_bounds(end_cell)
        && let Some(cells) = cells
        && cells.flags(cells.lookup_world(end.x, end.y)) & 0x100 != 0
    {
        end.z = query_surface_z(cells, end, true).ok()?;
    }
    let start = object_location(entity, terrain);
    Some(SelectedActionLine {
        start: project(start.x, start.y, start.z),
        end: project(end.x, end.y, end.z),
        kind: SelectedLineKind::Move,
        target: match TargetKind::from(nav_target) {
            TargetKind::Entity(id) => Some(id),
            TargetKind::Cell(..) => None,
        },
    })
}

fn attack_line_points(
    entity: &crate::sim::game_entity::GameEntity,
    sim: &Simulation,
    rules: &RuleSet,
) -> Option<[ScreenPoint; 2]> {
    let attack = entity.attack_target.target()?;
    let start = crate::sim::combat::fire_coord::turret_pivot_coordinate(
        sim.entities(),
        sim.interner(),
        sim.terrain_objects(),
        sim.resolved_terrain(),
        sim.session().binary_frame(),
        rules,
        entity,
        0,
    )?;
    let end = crate::sim::combat::aim_coord::led_target_coordinate(
        sim.entities(),
        sim.voxel_anims(),
        sim.interner(),
        sim.terrain_objects(),
        sim.houses(),
        sim.resolved_terrain(),
        sim.session().binary_frame(),
        rules,
        entity.stable_id(),
        Some(attack),
    );
    Some(
        [start, end].map(|p| crate::util::lepton::absolute_leptons_to_screen(p.x, p.y, p.z).into()),
    )
}

fn rally_word_for_owner(
    owner: &str,
    house_color_map: &HouseColorMap,
    ramps: &HouseColorRamps,
) -> u16 {

    let index = house_color_map.get(owner).copied().unwrap_or(NO_REMAP);
    crate::render::native_surface_format::RGB565
        .pack_rgb8(crate::render::palette_light::house_color_rgb(ramps, index))
}

pub(crate) fn move_action_line_color(palette: &crate::assets::pal_file::Palette) -> [f32; 3] {
    use crate::render::native_surface_format::{ACTIVE_RETAIL_RGB565_PRESENTATION, RGB565};
    let [r, g, b] = RGB565.unpack_rgb8(action_line_word(palette, 3));
    let rgba = ACTIVE_RETAIL_RGB565_PRESENTATION.quantize_rgba8([r, g, b, 255]);
    [rgba[0], rgba[1], rgba[2]].map(|v| f32::from(v) / 255.)
}

fn action_line_word(palette: &crate::assets::pal_file::Palette, index: u8) -> u16 {
    let color = palette.color(index);
    crate::render::palette_light::PaletteLight::plain(53, 1000).rgb565(
        [color.r, color.g, color.b],
        index,
        127,
    )
}

const TARGET_LASER_PATTERN: [u8; 16] = [1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0, 1, 0];

pub(crate) fn target_laser_draws<'a>(
    motion: Option<&super::unit_motion::UnitMotion>,
    entity: &ObjectRecord,
    sim: &Simulation,
    rules: &RuleSet,
    palette: impl FnOnce() -> Option<&'a crate::assets::pal_file::Palette>,
    view: crate::render::surface_line::SurfaceLineViewport,
) -> Vec<crate::render::surface_line::SurfaceDraw> {
    let frame = sim.session().binary_frame();
    target_laser_draws_at(motion, entity, sim, rules, palette, view, frame)
}

fn target_laser_draws_at<'a>(
    motion: Option<&super::unit_motion::UnitMotion>,
    entity: &ObjectRecord,
    sim: &Simulation,
    rules: &RuleSet,
    palette: impl FnOnce() -> Option<&'a crate::assets::pal_file::Palette>,
    view: crate::render::surface_line::SurfaceLineViewport,
    frame: u32,
) -> Vec<crate::render::surface_line::SurfaceDraw> {
    use crate::render::surface_line::SurfaceDraw;
    let mut draws = Vec::new();

    if entity.category() != EntityCategory::Unit
        || (frame as i32).wrapping_sub(entity.last_fire_frame.frame() as i32) >= 15
        || !sim
            .interner()
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.target_laser)
        || !sim.house_is_human_player(entity.owner())
    {
        return draws;
    }
    let points = entity
        .place
        .action_line
        .filter(|line| line.kind == SelectedLineKind::Attack)
        .map(|line| line.at_draw(entity.stable_id(), motion))
        .map(|line| [line.start, line.end]);
    let (Some(points), Some(palette)) = (points, palette()) else {
        return draws;
    };

    let [start, end] = points.map(|p| {
        [
            p.x as i32 - view.camera[0] + view.clip[0],
            p.y as i32 - view.camera[1] + view.clip[1],
        ]
    });
    emit_target_laser(
        start,
        end,
        action_line_word(palette, 8),
        frame,
        view.clip,
        |rect, word| draws.push(SurfaceDraw::OpaqueRect { rect, word }),
    );
    draws
}

fn emit_target_laser(
    start: [i32; 2],
    end: [i32; 2],
    word: u16,
    frame: u32,
    clip: [i32; 4],
    mut draw: impl FnMut([i32; 4], u16),
) {
    use crate::render::surface_line::{clip_line, patterned_line};
    endpoint_boxes([start, end], clip, |rect| draw(rect, word));
    let (mut start, mut end) = (start, end);
    if !clip_line(&mut start, &mut end, clip) {
        return;
    }
    let phase = (frame as i32).wrapping_mul(7) % 16;
    patterned_line(start, end, &TARGET_LASER_PATTERN, phase, |point| {
        draw([point[0], point[1], 1, 1], word)
    });
}

fn push_selected_action_line(
    strokes: &mut Vec<SurfaceStroke>,
    line: ProjectedActionLine,
    words: [u16; 2],
    view: TacticalViewport,
) {
    let word = match line.kind {
        SelectedLineKind::Move => words[0],
        SelectedLineKind::Attack => words[1],
    };
    push_endpoint_boxes(strokes, [line.start, line.end], word, view);
    let (mut start, mut end) = (line.start, line.end);
    if crate::render::surface_line::clip_line(&mut start, &mut end, view.clip) {
        strokes.push(SurfaceStroke::solid(start, end, word, view.camera));
    }
}

pub(crate) fn endpoint_boxes(
    points: [[i32; 2]; 2],
    clip: [i32; 4],
    mut emit: impl FnMut([i32; 4]),
) {
    for point in points {
        emit(crate::util::rect::clip_rect(
            [point[0].wrapping_sub(2), point[1].wrapping_sub(2), 3, 3],
            clip,
        ));
    }
}

pub(crate) fn push_endpoint_boxes(
    strokes: &mut Vec<SurfaceStroke>,
    points: [[i32; 2]; 2],
    word: u16,
    view: TacticalViewport,
) {
    endpoint_boxes(points, view.clip, |rect| {
        push_rect(strokes, rect, word, view)
    });
}

pub(crate) fn push_rect(
    strokes: &mut Vec<SurfaceStroke>,
    rect: [i32; 4],
    word: u16,
    view: TacticalViewport,
) {
    if let Some(stroke) = SurfaceStroke::rect(rect, word, StoreGate::All, view.camera) {
        SurfaceStroke::push(strokes, stroke);
    }
}

const RALLY_PATTERN: [u8; 16] = [1, 1, 1, 1, 1, 0, 0, 0, 1, 1, 1, 1, 1, 0, 0, 0];

fn emit_rally_line(
    strokes: &mut [Vec<SurfaceStroke>; 2],
    mut from: [i32; 2],
    mut to: [i32; 2],
    word: u16,
    frame: u32,
    viewport: TacticalViewport,
) {
    use crate::render::surface_line::clip_line;
    let phase = i32::MAX.wrapping_sub(frame as i32) % 15;
    from[1] += 2;
    to[1] += 2;
    for word in [0, word, word] {

        if clip_line(&mut from, &mut to, viewport.clip) {
            for (pass, gate) in [StoreGate::ANonzero, StoreGate::AZero]
                .into_iter()
                .enumerate()
            {
                strokes[pass].push(SurfaceStroke::patterned(
                    from,
                    to,
                    &RALLY_PATTERN,
                    phase,
                    word,
                    gate,
                    viewport.camera,
                ));
            }
        }
        from[1] -= 1;
        to[1] -= 1;
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::sim::combat::TargetKind;
    use crate::sim::components::NavTargetRef;
    use crate::sim::game_entity::GameEntity;

    fn sim_with_selected_unit_that_has_attack_and_move() -> Simulation {
        let mut sim = Simulation::new();
        let mut unit = GameEntity::test_default(1, "MTNK", "Americans", 10, 10);
        unit.set_owner_for_test(sim.intern("Americans"));
        unit.set_type_ref_for_test(sim.intern("MTNK"));
        unit.seldom.selection.set_selected_for_test(true);
        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(unit.owner()));
        unit.navigation
            .set_nav_com_for_test(Some(NavTargetRef::cell(25, 25)));
        unit.attack_target.set_for_test(Some(TargetKind::Entity(2)));
        let mut target = GameEntity::test_default(2, "HTNK", "Soviet", 14, 10);
        target.set_owner_for_test(sim.intern("Soviet"));
        target.set_type_ref_for_test(sim.intern("HTNK"));
        sim.entities_mut_for_test().insert(unit);
        sim.entities_mut_for_test().insert(target);
        sim
    }

    fn test_viewport() -> TacticalViewport {
        TacticalViewport {
            camera: [-320, 0],
            clip: [0, 0, 1000, 1000],
        }
    }

    #[test]
    fn relationship_interleave_visits_technos_when_action_lines_are_disabled_but_not_planning() {
        let sim = sim_with_selected_unit_that_has_attack_and_move();
        let frame = crate::app::presentation::frame::PresentationFrame::of_test(
            &sim,
            crate::rules::ruleset::RuleSet::empty_for_test(),
        );
        let mut state = TargetLineState::default();
        state.set_unit_action_lines_enabled(false);
        let mut visits = Vec::new();
        let mut callback = |id, strokes: &mut Vec<SurfaceStroke>| {
            assert!(strokes.is_empty());
            visits.push(id);
        };
        assert!(
            build_target_line_strokes(
                None,
                &state,
                false,
                Some(&sim),
                Some(&frame),
                None,
                None,
                &HouseColorMap::new(),
                0,
                test_viewport(),
                Some(&mut callback),
            )
            .is_empty()
        );

        let sources: Vec<u64> = frame.line_sources().map(|r| r.stable_id()).collect();
        assert_eq!(sources.len(), 1);
        assert_eq!(visits, sources);
        visits.clear();
        let mut callback = |id, _: &mut Vec<SurfaceStroke>| visits.push(id);
        assert!(
            build_target_line_strokes(
                None,
                &state,
                true,
                Some(&sim),
                Some(&frame),
                None,
                None,
                &HouseColorMap::new(),
                0,
                test_viewport(),
                Some(&mut callback),
            )
            .is_empty()
        );
        assert!(visits.is_empty());
    }

}

#[cfg(all(test, tests_app_presentation))]
#[path = "rally_line_tests.rs"]
mod rally_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "action_line_tests.rs"]
mod action_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "target_laser_tests.rs"]
mod target_laser_tests;

#[cfg(all(test, tests_app_presentation))]
#[path = "psychic_line_tests.rs"]
mod psychic_tests;
