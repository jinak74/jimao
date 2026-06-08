use crate::sim::projectile::ProjectileCoord;
use crate::util::native_x87::adjust_for_z_standard;

#[derive(Debug, Clone, Copy)]
pub(crate) struct LineTrailSegment {
    pub from: ProjectileCoord,
    pub to: ProjectileCoord,
    pub color: [u8; 3],
    pub strength: i32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct ProjectedLine {
    pub from: [i32; 2],
    pub to: [i32; 2],
    pub z_adjust: [i32; 2],
    pub strength: i32,
}

impl LineTrailSegment {

    pub(crate) fn project(self, camera: [i32; 2]) -> ProjectedLine {
        let project = |coord: ProjectileCoord| {
            let (x, y) = crate::util::lepton::absolute_leptons_to_screen(coord.x, coord.y, coord.z);
            [x as i32 - camera[0], y as i32 - camera[1]]
        };
        ProjectedLine {
            from: project(self.from),
            to: project(self.to),
            z_adjust: [
                (-2i32).wrapping_sub(adjust_for_z_standard(self.from.z)),
                (-2i32).wrapping_sub(adjust_for_z_standard(self.to.z)),
            ],
            strength: self.strength,
        }
    }
}

use super::surface_line::LinePixel;

pub(crate) fn rasterize(
    line: ProjectedLine,
    clip: [i32; 4],
    z_origin_y: i32,
    emit: impl FnMut(LinePixel),
) {
    if line.strength >= 8 {
        super::surface_line::rasterize_z_clipped(
            line.from,
            line.to,
            line.z_adjust,
            clip,
            z_origin_y,
            emit,
        );
    }
}

#[cfg(all(test, tests_render_a_r))]
#[path = "line_trail_tests.rs"]
mod tests;
