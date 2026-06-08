use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::map::entities::EntityCategory;
use crate::render::surface_line::{SurfaceLine, SurfaceLineBlend};
use crate::util::lepton::absolute_leptons_to_screen;
use crate::util::native_x87::adjust_for_z_standard;
use std::collections::BTreeMap;

#[derive(Debug, Default)]
pub(crate) struct BuildingBracketLines {
    pub behind: Vec<SurfaceLine>,
    pub extras: Vec<SurfaceLine>,
}

fn push_stub(
    lines: &mut Vec<SurfaceLine>,
    corner: [i32; 3],
    toward: [i32; 3],
    camera: [i32; 2],
    color: u16,
) {
    let quarter: [i32; 3] =
        std::array::from_fn(|axis| corner[axis].wrapping_mul(3).wrapping_add(toward[axis]) / 4);
    let (from, to) = if corner[2] > quarter[2] {
        (corner, quarter)
    } else {
        (quarter, corner)
    };

    let project = |coord: [i32; 3]| {
        let (x, y) = absolute_leptons_to_screen(coord[0], coord[1], coord[2]);
        [
            (x as i32).wrapping_sub(camera[0]),
            (y as i32).wrapping_sub(camera[1]),
        ]
    };
    lines.push(SurfaceLine {
        from: project(from),
        to: project(to),
        z_adjust: [
            14i32.wrapping_sub(adjust_for_z_standard(from[2])),
            14i32.wrapping_sub(adjust_for_z_standard(to[2])),
        ],
        blend: SurfaceLineBlend::Replace(color),
    });
}

fn push_corner(
    lines: &mut Vec<SurfaceLine>,
    from: [i32; 3],
    to: [i32; 3],
    camera: [i32; 2],
    color: u16,
) {
    push_stub(lines, from, to, camera, color);
    push_stub(lines, to, from, camera, color);
}

pub(super) fn building_bracket_lines(
    center: [i32; 3],
    dimensions: [i32; 3],
    camera: [i32; 2],
    color: u16,
) -> BuildingBracketLines {
    let half_width = dimensions[0] / 2;
    let half_height = dimensions[1] / 2;
    let x0 = center[0].wrapping_sub(half_width);
    let x1 = center[0].wrapping_add(half_width);
    let y0 = center[1].wrapping_sub(half_height);
    let y1 = center[1].wrapping_add(half_height);
    let ground = [
        [x0, y0, center[2]],
        [x1, y0, center[2]],
        [x0, y1, center[2]],
        [x1, y1, center[2]],
    ];
    let roof = ground.map(|p| [p[0], p[1], p[2].wrapping_add(dimensions[2])]);
    let mut out = BuildingBracketLines {
        behind: Vec::with_capacity(10),
        extras: Vec::with_capacity(11),
    };

    for (from, to) in [
        (ground[0], roof[0]),
        (ground[0], ground[1]),
        (ground[0], ground[2]),
        (roof[0], roof[2]),
        (roof[0], roof[1]),
    ] {
        push_corner(&mut out.behind, from, to, camera, color);
    }

    for (from, to) in [
        (ground[3], ground[2]),
        (ground[3], ground[1]),
        (ground[2], roof[2]),
        (ground[1], roof[1]),
    ] {
        push_corner(&mut out.extras, from, to, camera, color);
    }
    for (from, to) in [(ground[3], roof[3]), (roof[1], roof[3]), (roof[2], roof[3])] {
        push_stub(&mut out.extras, from, to, camera, color);
    }
    out
}

pub(crate) fn build_selection_bracket_lines(
    frontend: &FrontendState,
    match_state: &MatchState,
    camera: [i32; 2],
    palette: [u16; 2],
    parents: impl IntoIterator<Item = u64>,
) -> BTreeMap<u64, BuildingBracketLines> {
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return BTreeMap::new();
    };
    let Some(rules) = crate::app::state::active_rules(frontend, match_state) else {
        return BTreeMap::new();
    };
    let Some(frame) = match_state.sim_runtime.frame() else {
        return BTreeMap::new();
    };
    parents
        .into_iter()
        .filter_map(|id| frame.object(id))
        .filter(|e| e.category() == EntityCategory::Structure && e.selection.is_selected())
        .filter_map(|e| {
            let object = rules.object(sim.interner().resolve(e.type_ref()))?;

            let center = e.hud.get_coords;
            let color = palette[usize::from(e.place.flight_height < -4)];
            let correction = crate::render::locomotor_visual::building_terrain_correction(
                i32::from(e.position.z() as i8),
            );
            let mut lines = building_bracket_lines(
                [center.x, center.y, center.z],
                rules.building_dimensions(object),
                [camera[0], camera[1].wrapping_add(correction)],
                color,
            );
            for line in lines.behind.iter_mut().chain(&mut lines.extras) {
                line.z_adjust = line.z_adjust.map(|z| z.wrapping_sub(correction));
            }
            if e.sinking.is_active() {
                lines.extras.clear();
            }
            Some((e.stable_id(), lines))
        })
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::sim::components::DriveCoord;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::ground_pose::object_get_coords;
    use serde_json::Value;

    fn point<const N: usize>(v: &Value) -> [i32; N] {
        std::array::from_fn(|i| v[i].as_i64().unwrap() as i32)
    }
}
