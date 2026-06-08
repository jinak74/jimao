use crate::rules::ruleset::RuleSet;
use crate::sim::combat::CombatLightRequest;
use crate::sim::intern::StringInterner;
use crate::sim::projectile::ProjectileCoord;

use super::detail::DetailState;

const STAGE_STEP: u8 = 8;
const EXPIRE_STAGE: u8 = 0x50;

#[rustfmt::skip]
const STAGE_SCALE: [u8; 90] = [
     5, 10, 15, 20, 25, 30, 35, 40, 45, 50, 55, 60, 61, 62, 63, 63,
    63, 62, 61, 60, 59, 58, 57, 56, 55, 54, 53, 52, 51, 50, 49, 48,
    47, 46, 45, 44, 43, 42, 41, 40, 39, 38, 37, 36, 35, 34, 33, 32,
    31, 30, 29, 28, 27, 26, 25, 24, 23, 22, 21, 20, 19, 18, 17, 16,
    15, 14, 13, 12, 11, 10,  9,  8,  7,  6,  5,  4,  3,  2,  1,  0,
    64,65,66,67,68,69,70,71,72,73,
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CombatLight {
    pub coord: ProjectileCoord,
    pub stage: u8,
    pub base_size: i32,
    pub flags: u32,
}

impl CombatLight {

    pub(crate) fn draw_record(self, detail: &mut DetailState) -> Option<CombatLightDrawRecord> {
        if self.flags & 0xE == 0 && detail.frame_rate() < detail.minimum_frame_rate() {
            return None;
        }
        Some(CombatLightDrawRecord {
            coord: self.coord,
            surface_index: scaled_surface_index(self.base_size, self.stage),
            flags: self.flags,
        })
    }
}

pub(crate) fn particle_system_light(
    system: &crate::sim::particles::ParticleSystem,
    kind: &crate::rules::particle_system_type::ParticleSystemType,
    detail: &mut DetailState,
    ares: bool,
) -> Option<CombatLightDrawRecord> {
    let count =
        i32::try_from(system.particles().len()).expect("native particle vector count fits i32");

    let count = if !ares {
        count
    } else if kind.particle_cap == 0 {
        0
    } else {
        count.saturating_add(system.ares().map_or(0, |ext| {
            i32::try_from(ext.particles().len()).unwrap_or(i32::MAX)
        }))
    };
    if !kind.one_frame_light || kind.light_size <= 0 || count <= 0 {
        return None;
    }
    let base_size = system_light_base_size(count, kind.particle_cap, kind.light_size).ok()?;
    CombatLight {
        coord: ProjectileCoord::new(system.coords().x, system.coords().y, system.coords().z),
        stage: system.facing(),
        base_size,
        flags: 0,
    }
    .draw_record(detail)
}

fn system_light_base_size(
    count: i32,
    cap: i32,
    light_size: i32,
) -> Result<i32, crate::util::native_x87::NativeX87Error> {
    use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53 as X, X87Ordering};

    let minimum = X::load_f64(NativeF64Bits::from_bits(0x3fd9_9999_9999_999a))?;
    let maximum = X::load_f32(NativeF32Bits::from_bits(0x3f80_0000))?;

    let mut ratio = if cap == 0 {
        maximum
    } else {
        X::div(X::load_i32(count), X::load_i32(cap))?
    };
    if X::compare(ratio, minimum) == X87Ordering::Less {
        ratio = minimum;
    }
    if X::compare(ratio, maximum) == X87Ordering::Greater {
        ratio = maximum;
    }
    Ok(X::ftol_i64(X::mul(ratio, X::load_i32(light_size)))? as i32)
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct CombatLightObservation {
    coord: [i32; 3],
    stage: u8,
    base_size: i32,
    flags: u32,
    surface_index: i32,
}

pub(crate) use crate::render::combat_light::CombatLightDrawRecord;

#[derive(Debug, Default)]
pub(crate) struct CombatLightRuntime {
    entries: Vec<CombatLight>,
}

impl CombatLightRuntime {
    pub(crate) fn observations(&self) -> impl Iterator<Item = CombatLightObservation> + '_ {
        self.entries.iter().map(|entry| CombatLightObservation {
            coord: [entry.coord.x, entry.coord.y, entry.coord.z],
            stage: entry.stage,
            base_size: entry.base_size,
            flags: entry.flags,
            surface_index: scaled_surface_index(entry.base_size, entry.stage),
        })
    }

    pub(crate) fn clear(&mut self) {
        self.entries.clear();
    }

    #[cfg(test)]
    pub(crate) fn len(&self) -> usize {
        self.entries.len()
    }

    pub(crate) fn commit_frame(&mut self, new_entries: impl IntoIterator<Item = CombatLight>) {
        for entry in &mut self.entries {
            entry.stage = entry.stage.saturating_add(STAGE_STEP);
        }
        self.entries.retain(|entry| entry.stage < EXPIRE_STAGE);
        self.entries.extend(new_entries);
    }

    pub(crate) fn draw_records(&self, detail: &mut DetailState) -> Vec<CombatLightDrawRecord> {
        self.entries
            .iter()
            .rev()
            .filter_map(|entry| entry.draw_record(detail))
            .collect()
    }
}

pub(crate) fn materialize_combat_lights(
    impacts: Vec<CombatLightRequest>,
    rules: Option<&RuleSet>,
    interner: &StringInterner,
    detail_level: u32,
    detail: &mut DetailState,
) -> Vec<CombatLight> {
    impacts
        .into_iter()
        .filter_map(|effect| match effect {
            CombatLightRequest::Spark { coord, base_size } => {
                (detail_level == 2).then_some(CombatLight {
                    coord,
                    base_size,
                    stage: 0,
                    flags: 0,
                })
            }
            CombatLightRequest::Impact {
                damage,
                warhead_ref,
                coord,
                force_create,
                flags,
                ..
            } => {

                let fps_admitted = detail_level != 0 && {
                    let minimum = detail.minimum_frame_rate();
                    detail.frame_rate() >= minimum
                };
                if !fps_admitted && flags & 0xF == 0 {
                    return None;
                }
                let warhead = rules.and_then(|rules| rules.warhead(interner.resolve(warhead_ref)));
                if !force_create && !warhead.is_some_and(|warhead| warhead.bright) {
                    return None;
                }
                let override_size = warhead.map_or(0.0, |warhead| warhead.combat_light_size_f64);
                Some(CombatLight {
                    coord,
                    stage: 0,
                    base_size: materialize_base_size(damage, override_size),
                    flags,
                })
            }
        })
        .collect()
}

fn materialize_base_size(damage: i32, override_size: f64) -> i32 {
    if override_size > 0.0 {

        return (override_size.min(1.0) * 63.0) as i32;
    }

    (damage.wrapping_shl(6) >> 8).clamp(0x15, 0x3f)
}

fn scaled_surface_index(base_size: i32, stage: u8) -> i32 {

    let Some(&scale) = STAGE_SCALE.get(usize::from(stage)) else {
        return -1;
    };
    if scale >= 64 {
        i32::from(scale)
    } else {
        base_size.wrapping_mul(i32::from(scale)) / 64
    }
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::DetailRules;
    use crate::sim::world::Simulation;

    #[test]
    fn a_zero_particle_cap_draws_the_full_size_light() {
        assert_eq!(system_light_base_size(3, 0, 120).unwrap(), 120);
    }



    fn native_light_fields(light: &CombatLight) -> serde_json::Value {
        serde_json::json!({
            "position": [light.coord.x, light.coord.y, light.coord.z],
            "size": light.base_size,
            "flags": light.flags,
            "ramp": light.stage,
        })
    }

    fn detail_with_frame_rate(frame_rate: u32) -> DetailState {
        let mut detail = DetailState::new();
        for _ in 0..frame_rate {
            detail.record_logic_visit();
        }
        detail.throttle_tail(0);
        detail
    }

    fn creation_detail(input: &serde_json::Value) -> DetailState {
        let mut detail = DetailState::new();
        if input["reduced"] == 1 || input["reduced"] == true {
            detail.minimum_frame_rate();
        }
        detail.configure_normal(&DetailRules {
            min_frame_rate_normal: input["minimum"].as_i64().unwrap() as i32,
            buffer_zone_width: input["buffer"].as_i64().unwrap() as i32,
            ..DetailRules::default()
        });
        for _ in 0..input["fps"].as_u64().unwrap() {
            detail.record_logic_visit();
        }
        detail.throttle_tail(0);
        detail
    }

}

#[cfg(all(test, tests_app_presentation))]
mod spotlight_tests {
    use super::*;
}
