use crate::render::foot_depth::DepthCell;
use crate::util::lepton::absolute_leptons_to_screen;
use crate::util::native_x87::adjust_for_z_standard;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum UnitShadowMask {
    None,
    Retained,
    Fresh,
}

pub(crate) struct UnitShadowContext {
    pub xyz: [i32; 3],
    pub on_bridge: bool,
    pub marked: bool,
    pub primary_facing: u16,
}

pub(crate) struct UnitShadowPose {
    pub anchor: [f32; 2],
    pub facing: u8,
    pub slope: u8,
    pub mask: UnitShadowMask,
    pub mask_offset: [i32; 2],
}

impl UnitShadowPose {

    pub(crate) fn key(&self, type_id: &str) -> crate::render::unit_atlas::UnitSpriteKey {
        use crate::render::unit_atlas::{GROUNDED_SHADOW_FRAME_FLAG, UnitSpriteKey, VxlLayer};
        UnitSpriteKey {
            type_id: type_id.into(),
            turret_index: 0,
            facing: self.facing,
            layer: VxlLayer::Shadow,
            frame: if self.mask == UnitShadowMask::Retained {
                GROUNDED_SHADOW_FRAME_FLAG
            } else {
                0
            },
            slope_type: self.slope,
            barrel_pitch: 0,
        }
    }
}

fn height_over_cell(
    xyz: [i32; 3],
    on_bridge: bool,
    lookup: impl FnOnce([i16; 2]) -> DepthCell,
) -> Option<(i32, DepthCell)> {
    let [x, y, z] = xyz;
    let cell = lookup([(x / 256) as i16, (y / 256) as i16]);
    let floor =
        crate::util::lepton::ground_height_leptons(cell.level as u8, cell.ramp, x, y).ok()?;

    let surface = if on_bridge { cell.deck_z(floor) } else { floor };
    Some((z.wrapping_sub(surface), cell))
}

pub(crate) fn shadow_point_y(
    xyz: [i32; 3],
    on_bridge: bool,
    fly: bool,
    lookup: impl FnOnce([i16; 2]) -> DepthCell,
) -> Option<i32> {
    if fly {
        return Some(0);
    }
    height_over_cell(xyz, on_bridge, lookup).map(|(height, _)| adjust_for_z_standard(height))
}

pub(crate) fn pose(
    context: UnitShadowContext,
    lookup: impl FnOnce([i16; 2]) -> DepthCell,
) -> Option<UnitShadowPose> {
    let [x, y, z] = context.xyz;
    let (height, cell) = height_over_cell(context.xyz, context.on_bridge, lookup)?;

    let (sx, sy) = absolute_leptons_to_screen(x, y, z);
    let point_y = adjust_for_z_standard(height);

    let high_flying = crate::sim::movement::air_movement::object_flight_predicate(
        context.marked,
        || height,
        true,
    );
    let mask = if high_flying {
        UnitShadowMask::None
    } else if height > 0 {
        UnitShadowMask::Fresh
    } else {
        UnitShadowMask::Retained
    };
    Some(UnitShadowPose {
        anchor: [sx, sy + point_y as f32],
        facing: crate::render::vxl_raster::voxel_facing_step_u16(context.primary_facing) * 8,
        slope: if context.on_bridge && cell.fixed_deck_z.is_some() {
            0
        } else {
            cell.ramp
        },
        mask,

        mask_offset: [0, point_y.wrapping_add(i32::from(height > 0))],
    })
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

}
