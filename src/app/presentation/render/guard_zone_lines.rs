use super::planning_lines::{emit_solid_segment, project};
use crate::app::input::guard_zone::GuardRingKind;
use crate::app::match_runtime::state::MatchState;
use crate::app::presentation::target_lines::TacticalViewport;
use crate::render::surface_line::SurfaceStroke;

const GROUND_GUARD_RGB: [u8; 3] = [76, 224, 130];
const AIR_PATROL_RGB: [u8; 3] = [82, 196, 255];
const SUPPORT_GUARD_RGB: [u8; 3] = [255, 196, 56];
const REFUSED_RGB: [u8; 3] = [255, 64, 51];

pub(super) fn build_rings(match_state: &MatchState, view: TacticalViewport) -> Vec<SurfaceStroke> {
    let mut out = Vec::new();
    for ring in crate::app::input::guard_zone::marks(match_state) {
        let rgb = if ring.refused {
            REFUSED_RGB
        } else {
            match ring.kind {
                GuardRingKind::Ground => GROUND_GUARD_RGB,
                GuardRingKind::Air => AIR_PATROL_RGB,
                GuardRingKind::Support => SUPPORT_GUARD_RGB,
            }
        };
        let points: Vec<[i32; 2]> = ring
            .points
            .iter()
            .map(|&coord| project(coord, view))
            .collect();
        for (index, &from) in points.iter().enumerate() {
            let to = points[(index + 1) % points.len()];
            emit_solid_segment(&mut out, from, to, rgb, 1, view);
        }
    }
    out
}
