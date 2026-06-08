#[cfg(test)]
use crate::sim::world::FrameEffects;
#[cfg(test)]
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::rules::overlay_types::TiberiumImageError;
#[cfg(test)]
use crate::rules::ruleset::RuleSet;
#[cfg(test)]
use crate::sim::bounce::BounceState;
#[cfg(test)]
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{RawCellKey, RawCellOccupationGrid};
#[cfg(test)]
use crate::sim::touch_log::Touched;
#[cfg(test)]
use crate::sim::world::SimSoundEvent;
#[cfg(test)]
use crate::sim::world::Simulation;
#[cfg(test)]
use crate::util::fixed_math::SimFixed;
#[cfg(test)]
use crate::util::native_x87::NativeF64Bits;
use crate::util::native_x87::NativeX87Error;

pub type AnimId = u64;

mod ai;
mod bounce;
mod damage_fire;
mod flaming_guy;
mod follow_ups;
mod lifecycle;
mod object;
pub(crate) mod spawn;
mod store;

#[cfg(test)]
pub(crate) use ai::ANIM_MIDDLE_MAX_HEIGHT;
pub(crate) use bounce::bounce_landing_deck_z;
pub(crate) use damage_fire::DamageFires;
pub(crate) use damage_fire::clear_building_damage_fire_slots;
pub(crate) use damage_fire::update_building_damage_fire;
pub(crate) use follow_ups::AnimFollowUp;
pub(crate) use lifecycle::anim_absolute_coord;
#[cfg(test)]
pub(crate) use lifecycle::anim_display_layer;
pub(crate) use lifecycle::anim_owner_coords;
pub(crate) use lifecycle::destroy_anim;
pub(crate) use lifecycle::destroy_anim_with_context;
pub(crate) use lifecycle::presentation_anim_orphaned;
#[cfg(test)]
pub(crate) use lifecycle::presentation_anims;
pub(crate) use lifecycle::scalar_delete_anim;
pub(crate) use lifecycle::set_anim_owner_object;
pub(crate) use lifecycle::submit_anim_display;
#[cfg(test)]
pub(crate) use object::anim_own_sort_term;
pub(crate) use object::{AnimDisplayState, anim_display_sort_key, anim_world_coords};
pub use object::{AnimDrawRuntime, AnimObject, AnimRemap, AnimRuntime};
pub use spawn::AnimConstructorDraws;
pub(crate) use spawn::anim_stage_and_frames;
pub(crate) use spawn::effect_anim_constructor;
#[cfg(test)]
pub(crate) use spawn::psi_warning_detected_by;
pub(crate) use spawn::refresh_animated_tiberium_after_load;
pub(crate) use spawn::scalar_delete_load_terrain_anims;
pub(crate) use spawn::spawn_anim_at_world;
pub(crate) use spawn::spawn_anim_at_world_with_constructor;
#[cfg(any(test, feature = "test-support"))]
pub(crate) use spawn::spawn_anim_object;
pub(crate) use spawn::spawn_bullet_warning;
pub(crate) use spawn::spawn_combat_explosion_anim;
pub(crate) use spawn::spawn_combat_explosion_anim_with_z_adjust;
pub(crate) use spawn::spawn_move_flash;
pub(crate) use spawn::spawn_named_anim;
pub(crate) use spawn::trigger_drop_zone_flare;
pub(crate) use spawn::trigger_meteor_shower;
pub(crate) use spawn::trigger_play_anim_at_waypoint;
pub(crate) use spawn::{AnimConstructorInput, anim_constructor_draws};
pub use store::AnimStore;
pub(crate) use store::effect_anims_presented;
#[cfg(test)]
pub(crate) use store::present_effect_anims;
pub(crate) use store::{AnimTouchReader, EffectAnims, is_local_anim_id};

#[cfg(all(test, tests_sim_a_b))]
#[path = "anim_animated_tiberium_tests.rs"]
mod animated_tiberium_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct AnimWorldCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

impl From<crate::sim::components::DriveCoord> for AnimWorldCoord {
    fn from(coord: crate::sim::components::DriveCoord) -> Self {
        Self {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        }
    }
}

impl From<crate::sim::projectile::ProjectileCoord> for AnimWorldCoord {
    fn from(coord: crate::sim::projectile::ProjectileCoord) -> Self {
        Self {
            x: coord.x,
            y: coord.y,
            z: coord.z,
        }
    }
}

impl AnimWorldCoord {

    pub fn to_cell_sub_z(
        self,
    ) -> (
        u16,
        u16,
        crate::util::fixed_math::SimFixed,
        crate::util::fixed_math::SimFixed,
        u8,
    ) {
        let (rx, sub_x) = crate::util::lepton::split_lepton_axis(self.x);
        let (ry, sub_y) = crate::util::lepton::split_lepton_axis(self.y);
        let z = self
            .z
            .div_euclid(LEVEL_HEIGHT_LEPTONS)
            .clamp(0, i32::from(u8::MAX)) as u8;
        (rx, ry, sub_x, sub_y, z)
    }

    pub(crate) fn from_cell_sub_z(
        rx: u16,
        ry: u16,
        sub_x: crate::util::fixed_math::SimFixed,
        sub_y: crate::util::fixed_math::SimFixed,
        z: u8,
    ) -> Self {
        Self {
            x: crate::util::lepton::absolute_lepton_axis(rx, sub_x),
            y: crate::util::lepton::absolute_lepton_axis(ry, sub_y),
            z: i32::from(z).wrapping_mul(LEVEL_HEIGHT_LEPTONS),
        }
    }
}

pub const COMBAT_EXPLOSION_DRAW_FLAGS: u32 = 0x2600;

pub const COMBAT_EXPLOSION_Z_ADJUST: i32 = -15;

#[cfg(any(test, feature = "test-support"))]
const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

const LEVEL_HEIGHT_LEPTONS: i32 = crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;
const TRAILER_DRAW_FLAGS: u32 = 0x600;
const DAMAGE_FIRE_SLOT_COUNT: usize = 8;

pub(crate) fn bounce_spawn_count(
    has_spawns: bool,
    spawn_count: i32,
    roll_a: i32,
    roll_b: i32,
) -> i32 {
    if !has_spawns || spawn_count <= 0 {
        return 0;
    }
    assert!((0..=spawn_count).contains(&roll_a));
    assert!((0..=spawn_count).contains(&roll_b));
    roll_a.wrapping_add(roll_b)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimDrawDetailInput {
    pub frame_rate_below_minimum: bool,
    pub type_detail_level: i32,
    pub game_detail_level: i32,
    pub hidden: bool,
    pub special_hidden: bool,
    pub type_special_hide: bool,
}

pub fn anim_draw_detail_visible(input: AnimDrawDetailInput) -> bool {
    !(input.frame_rate_below_minimum && input.type_detail_level > 1)
        && !input.hidden
        && input.type_detail_level <= input.game_detail_level
        && !(input.special_hidden && input.type_special_hide)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimTranslucencyInput {
    pub base_flags: u32,
    pub forced_translucent: bool,

    pub double_thick: bool,
    pub translucency_detail_level: i32,
    pub game_detail_level: i32,
    pub translucent_ramp: bool,
    pub current_frame: i32,

    pub end_frame: i32,
    pub explicit_translucency: i32,
    pub instance_ramp: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimTranslucencyResult {
    pub draw: bool,
    pub flags: u32,
}

fn translucency_flag(level: i32) -> u32 {
    match level {
        25 => 2,
        50 => 4,
        75 => 6,
        _ => 0,
    }
}

pub fn anim_translucency_selection(input: AnimTranslucencyInput) -> AnimTranslucencyResult {
    let mut flags = input.base_flags;

    if input.forced_translucent {
        flags |= if input.double_thick { 6 } else { 4 };
    }
    if input.translucency_detail_level > input.game_detail_level {
        return AnimTranslucencyResult { draw: true, flags };
    }
    if input.translucent_ramp {
        if input.instance_ramp >= 15 {
            return AnimTranslucencyResult { draw: false, flags };
        }

        use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering};
        let stage = X87Chop53::load_i32(input.current_frame);
        let end = X87Chop53::load_i32(input.end_frame);
        let above = |factor: u64| {
            X87Chop53::load_f64(NativeF64Bits::from_bits(factor)).is_ok_and(|factor| {
                X87Chop53::compare(stage, X87Chop53::mul(end, factor)) == X87Ordering::Greater
            })
        };
        flags |= if above(0x3FE3_3333_3333_3333) {
            6
        } else if above(0x3FD9_9999_9999_999A) {
            4
        } else if above(0x3FC9_9999_9999_999A) {
            2
        } else {
            0
        };
        return AnimTranslucencyResult { draw: true, flags };
    }
    if input.explicit_translucency > 0 {
        return AnimTranslucencyResult {
            draw: input.instance_ramp < 15,
            flags: flags | translucency_flag(input.explicit_translucency),
        };
    }

    match input.instance_ramp {
        16.. => return AnimTranslucencyResult { draw: false, flags },
        6..=15 => flags |= 4,
        1..=5 => flags |= 2,
        _ => {}
    }
    AnimTranslucencyResult { draw: true, flags }
}

#[derive(Debug, Error)]
pub enum AnimSpawnError {
    #[error(transparent)]
    Tiberium(#[from] TiberiumImageError),
    #[error("animation type id {0} does not resolve to bound runtime metadata")]
    MissingType(InternedId),
    #[error("animation type [{0}] has no bound SHP frame count")]
    UnboundType(String),
    #[error("animation stable id {0} collided with an existing object")]
    DuplicateId(AnimId),
    #[error("bouncing animation [{0}] launched outside the verified x87 domain: {1}")]
    LaunchOutOfDomain(String, NativeX87Error),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AnimOccupationOperation {
    Mark,
    Clear,
}

fn apply_anim_raw_occupation(
    grid: &mut RawCellOccupationGrid,
    key: RawCellKey,
    mask: u8,
    world_z: i32,
    deck_z: i32,
    live_structural_bridge: bool,
    operation: AnimOccupationOperation,
) {
    let reaches_deck = world_z >= deck_z;
    let use_deck = match operation {
        AnimOccupationOperation::Mark => reaches_deck && live_structural_bridge,

        AnimOccupationOperation::Clear => reaches_deck,
    };
    let layer = if use_deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let put = operation == AnimOccupationOperation::Mark;
    grid.write_occupant(key, layer, mask, None, put);
}

#[cfg(all(test, tests_sim_a_b))]
mod long_tail_contract_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "anim_debris_tests.rs"]
mod debris_tests;

#[cfg(all(test, any(tests_sim_a_b, tests_sim_c_g)))]
#[path = "anim_trigger_tests.rs"]
pub(in crate::sim) mod trigger_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "anim_mineral_start_tests.rs"]
mod mineral_start_tests;

#[cfg(all(test, tests_sim_a_b))]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "anim_move_flash_tests.rs"]
mod move_flash_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "anim_ts_sound_tests.rs"]
mod ts_sound_tests;

#[cfg(all(test, any(tests_sim_a_b, tests_sim_trigger, tests_sim_world_t_z)))]
#[path = "anim_meteor_tests.rs"]
pub(in crate::sim) mod meteor_tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "anim_damage_tests.rs"]
mod damage_tests;
