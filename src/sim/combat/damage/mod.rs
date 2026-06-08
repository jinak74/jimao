use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};

pub(crate) mod attacker;
pub(crate) mod estimate;
pub(crate) mod gates;
pub(crate) mod kernel;
pub(crate) mod receive;

#[derive(Debug, Clone, Copy)]
pub(crate) struct DefenceDivisors {

    pub house_type_armor: NativeF32Bits,

    pub unit_armor: NativeF64Bits,

    pub ae_armor: f64,

    pub rank_armor: Option<NativeF64Bits>,
}

impl Default for DefenceDivisors {
    fn default() -> Self {
        Self {
            house_type_armor: NativeF32Bits::from_bits(1.0_f32.to_bits()),
            unit_armor: NativeF64Bits::ONE,
            ae_armor: 1.0,
            rank_armor: None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct ImmunityInputs {

    pub ignore_defenses: bool,
    pub attacker_present: bool,

    pub type_immune: bool,

    pub warping_out: bool,

    pub invulnerable: bool,

    pub bunker_blocked: bool,

    pub radiation_immune: bool,

    pub psychic_immune: bool,

    pub poison_immune: bool,

    pub affects_allies: bool,

    pub attacker_is_allied: bool,

    pub ares_house_damage_allowed: Option<bool>,

    pub source_house_is_allied: bool,

    pub psychedelic: bool,

    pub psionics_immune: bool,
    pub target_is_building: bool,

    pub skip_low_damage_check: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct TargetDamageView {
    pub current_hp: i32,

    pub object_immune: bool,

    pub relative_damage: Option<i32>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DamageGate {
    Pass,

    Nullified {
        clear_damage: bool,
    },

    Invulnerable,

    MindControlled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageState {
    Unaffected,
    Damaged,
    Yellow,
    Red,
    Dead,

    AlreadyDead,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DamageOutcome {

    pub readiness_damage: Option<i32>,

    pub apply_object_damage: bool,

    pub hp_delta: i32,

    pub post_object_damage: Option<i32>,

    pub psychedelic_value: Option<i32>,

    pub invulnerability_impact_damage: Option<i32>,

    pub reached_survivor_postlude: bool,
}
