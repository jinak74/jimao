use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::object_type::{Ability, ObjectType};
use crate::sim::flashing::Flashing;
use crate::sim::game_entity::GameEntity;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF32Bits;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum VeterancyRank {
    Rookie,
    Veteran,
    Elite,
}

pub const RANK_ROOKIE_U16: u16 = 0;

pub const RANK_VETERAN_U16: u16 = 100;

pub const RANK_ELITE_U16: u16 = 200;

const VETERAN_THRESHOLD_BITS: u32 = 0x3F80_0000;

const ELITE_THRESHOLD_BITS: u32 = 0x4000_0000;

pub const LEVEL_ELITE: i8 = 0;
pub const LEVEL_VETERAN: i8 = 1;
pub const LEVEL_ROOKIE: i8 = 2;

pub const LEVEL_UNSAMPLED: i8 = -1;

#[derive(Debug, Clone, Copy, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Veterancy {

    raw: NativeF32Bits,

    rank_cache: i8,
}

impl Default for Veterancy {
    fn default() -> Self {
        Self::new(RANK_ROOKIE_U16)
    }
}

impl Veterancy {

    pub(crate) fn new(rank_u16: u16) -> Self {
        Self {
            raw: raw_for_rank(rank_u16),
            rank_cache: LEVEL_UNSAMPLED,
        }
    }

    pub fn raw(&self) -> NativeF32Bits {
        self.raw
    }

    pub fn rank_cache(&self) -> i8 {
        self.rank_cache
    }

    pub fn rank(&self) -> u16 {
        rank_u16(self.raw)
    }

    pub fn rank_kind(&self) -> VeterancyRank {
        rank_of(self.raw)
    }

    pub(crate) fn set_from_percent(&mut self, percent: i32) {
        self.raw = raw_from_percent(percent);
    }

    pub(crate) fn inherit(&mut self, from: &Veterancy) {
        self.inherit_raw(from.raw);
    }

    pub(crate) fn inherit_raw(&mut self, raw: NativeF32Bits) {
        self.raw = raw;
    }

    pub fn set_elite(&mut self) {
        self.raw = NativeF32Bits::from_bits(ELITE_THRESHOLD_BITS);
    }

    pub fn set_veteran(&mut self) {
        self.raw = NativeF32Bits::from_bits(VETERAN_THRESHOLD_BITS);
    }

    pub(crate) fn set_rookie(&mut self) {
        self.raw = NativeF32Bits::POSITIVE_ZERO;
    }

    pub(crate) fn sample_promotion(
        &mut self,
        flashing: &mut Flashing,
        elite_flash_timer: i32,
    ) -> Option<Promotion> {
        if !self.rank_changed() {
            return None;
        }
        let prev = self.rank_cache;
        let curr = veterancy_level(self.raw);
        self.rank_cache = curr;
        if prev == LEVEL_UNSAMPLED {
            return None;
        }
        match curr {
            LEVEL_ELITE => {
                flashing.start(elite_flash_timer);
                Some(Promotion::Elite)
            }
            LEVEL_VETERAN => Some(Promotion::Veteran),
            _ => None,
        }
    }

    pub(crate) fn rank_changed(&self) -> bool {
        self.rank_cache != veterancy_level(self.raw)
    }

    pub(crate) fn award_kill(
        &mut self,
        recipient_cost: i32,
        points: i32,
        trainable: bool,
        veteran_ratio: f64,
        veteran_cap: f64,
    ) {
        if !trainable || points <= 0 || recipient_cost <= 0 {
            return;
        }
        self.raw = accumulate(self.raw, recipient_cost, points, veteran_ratio, veteran_cap);
    }

    pub(crate) fn level(&self) -> i8 {
        veterancy_level(self.raw)
    }

    pub(crate) fn store_level(&mut self, level: i8) {
        self.rank_cache = level;
    }

    pub(crate) fn add_ares_kill_experience(
        &mut self,
        recipient_cost: i32,
        weighted: i32,
        veteran_ratio: f64,
        veteran_cap: f64,
    ) {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
        if recipient_cost == 0 || weighted <= 0 {
            return;
        }
        let quotient = X87::div(
            X87::load_i32(weighted),
            X87::mul(
                X87::load_i32(recipient_cost),
                X87::load_f64(NativeF64Bits::from_bits(veteran_ratio.to_bits())),
            ),
        );
        let sum = X87::add(quotient, X87::load_f32(self.raw));
        let cap = X87::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let stored = if X87::compare(sum, cap) == MaskedX87Ordering::Greater {
            cap
        } else {
            sum
        };
        self.raw = X87::store_f32_masked_chop(stored);
        if X87::compare(
            X87::load_f32(self.raw),
            X87::load_f64(NativeF64Bits::POSITIVE_ZERO),
        ) == MaskedX87Ordering::Less
        {
            self.raw = NativeF32Bits::POSITIVE_ZERO;
        }
    }

    pub(crate) fn apply_academy_bonus(
        &mut self,
        bonus: crate::util::native_x87::NativeF64Bits,
        veteran_cap: f64,
    ) {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
        let bonus = X87::load_f64(bonus);
        if X87::compare(bonus, X87::load_f32(self.raw)) != MaskedX87Ordering::Greater {
            return;
        }
        let cap = X87::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let stored = if X87::compare(bonus, cap) == MaskedX87Ordering::Greater {
            cap
        } else {
            bonus
        };
        self.raw = X87::store_f32_masked_chop(stored);
    }

    pub(crate) fn add_promotion_experience(
        &mut self,
        experience: crate::util::native_x87::NativeF64Bits,
        veteran_cap: f64,
    ) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
        let zero = X87::load_f64(NativeF64Bits::POSITIVE_ZERO);
        let experience = X87::load_f64(experience);

        if X87::compare(experience, zero) == MaskedX87Ordering::Equal {
            return false;
        }
        let sum = X87::add(experience, X87::load_f32(self.raw));
        let floored = if X87::compare(zero, sum) == MaskedX87Ordering::Greater {
            zero
        } else {
            sum
        };
        let cap = X87::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
        let stored = if X87::compare(floored, cap) == MaskedX87Ordering::Greater {
            cap
        } else {
            floored
        };
        self.raw = X87::store_f32_masked_chop(stored);
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
impl Veterancy {

    pub(crate) fn set_rank_for_test(&mut self, rank_u16: u16) {
        self.raw = raw_for_rank(rank_u16);
    }

    pub fn set_raw_for_test(&mut self, raw: NativeF32Bits) {
        self.raw = raw;
    }

    pub fn set_rank_cache_for_test(&mut self, rank_cache: i8) {
        self.rank_cache = rank_cache;
    }
}

pub fn rank_of(raw: NativeF32Bits) -> VeterancyRank {
    let value = f32::from_bits(raw.bits());
    if value >= f32::from_bits(ELITE_THRESHOLD_BITS) {
        VeterancyRank::Elite
    } else if value >= f32::from_bits(VETERAN_THRESHOLD_BITS) {
        VeterancyRank::Veteran
    } else {
        VeterancyRank::Rookie
    }
}

fn rank_u16(raw: NativeF32Bits) -> u16 {
    match rank_of(raw) {
        VeterancyRank::Rookie => RANK_ROOKIE_U16,
        VeterancyRank::Veteran => RANK_VETERAN_U16,
        VeterancyRank::Elite => RANK_ELITE_U16,
    }
}

pub fn rank_from_u16(rank_u16: u16) -> VeterancyRank {
    if rank_u16 >= RANK_ELITE_U16 {
        VeterancyRank::Elite
    } else if rank_u16 >= RANK_VETERAN_U16 {
        VeterancyRank::Veteran
    } else {
        VeterancyRank::Rookie
    }
}

pub fn veterancy_level(raw: NativeF32Bits) -> i8 {
    match rank_of(raw) {
        VeterancyRank::Elite => LEVEL_ELITE,
        VeterancyRank::Veteran => LEVEL_VETERAN,
        VeterancyRank::Rookie => LEVEL_ROOKIE,
    }
}

fn raw_for_rank(rank_u16: u16) -> NativeF32Bits {
    if rank_u16 >= RANK_ELITE_U16 {
        NativeF32Bits::from_bits(ELITE_THRESHOLD_BITS)
    } else if rank_u16 >= RANK_VETERAN_U16 {
        NativeF32Bits::from_bits(VETERAN_THRESHOLD_BITS)
    } else {
        NativeF32Bits::POSITIVE_ZERO
    }
}

fn raw_from_percent(percent: i32) -> NativeF32Bits {
    use crate::util::native_x87::{NativeF64Bits, X87Chop53};

    let scale = X87Chop53::load_f64(NativeF64Bits::from_bits(0x3F84_7AE1_47AE_147B))
        .expect("the native percent scale is finite");
    X87Chop53::store_f32(X87Chop53::mul(X87Chop53::load_i32(percent), scale))
        .expect("every signed i32 percentage fits in a finite single")
}

pub fn raw_is_veteran(raw: NativeF32Bits) -> bool {
    let value = f32::from_bits(raw.bits());
    (1.0..2.0).contains(&value)
}

pub fn raw_is_rookie(raw: NativeF32Bits) -> bool {
    let value = f32::from_bits(raw.bits());
    (0.0..1.0).contains(&value)
}

pub fn raw_is_negative(raw: NativeF32Bits) -> bool {
    f32::from_bits(raw.bits()) < 0.0
}

pub fn raw_is_elite(raw: NativeF32Bits) -> bool {
    f32::from_bits(raw.bits()) >= 2.0
}

pub fn has_weapon_ability(rank: VeterancyRank, object: &ObjectType, ability: Ability) -> bool {
    match rank {
        VeterancyRank::Rookie => false,
        VeterancyRank::Veteran => object.veteran_abilities.has(ability),
        VeterancyRank::Elite => {
            object.veteran_abilities.has(ability) || object.elite_abilities.has(ability)
        }
    }
}

pub fn is_crusher(rank: VeterancyRank, object: &ObjectType) -> bool {
    object.crusher || has_weapon_ability(rank, object, Ability::Crusher)
}

pub fn holds_c4(rank: VeterancyRank, object: &ObjectType) -> bool {
    object.c4 || has_weapon_ability(rank, object, Ability::C4)
}

pub fn ftol_scale(value: i32, multiplier: f64) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF64Bits};
    X::ftol_i32_low_masked(X::mul(
        X::load_i32(value),
        X::load_f64(NativeF64Bits::from_bits(multiplier.to_bits())),
    ))
}

pub(crate) fn current_type_speed(
    type_speed: i32,
    house_bonus: crate::util::native_x87::NativeF32Bits,
    speed_multiplier: crate::util::native_x87::NativeF64Bits,
    veteran_speed: Option<f64>,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};

    let speed = if house_bonus == NativeF32Bits::ONE && speed_multiplier == NativeF64Bits::ONE {
        type_speed
    } else {
        X::ftol_i32_low_masked(X::mul(
            X::mul(X::load_i32(type_speed), X::load_f32(house_bonus)),
            X::load_f64(speed_multiplier),
        ))
    };
    veteran_speed.map_or(speed, |veteran_speed| ftol_scale(speed, veteran_speed))
}

pub fn locomotor_consults_current_speed(kind: Option<LocomotorKind>) -> bool {
    !matches!(
        kind,
        Some(LocomotorKind::Fly | LocomotorKind::Jumpjet | LocomotorKind::Rocket)
    )
}

fn mover_speed_leptons_per_second(
    raw_type_speed: i32,
    loco_kind: Option<LocomotorKind>,
    rank: VeterancyRank,
    object: Option<&ObjectType>,
    veteran_speed: f64,
    house_bonus: crate::util::native_x87::NativeF32Bits,
    speed_multiplier: crate::util::native_x87::NativeF64Bits,
    max_speed: impl FnOnce(i32) -> i32,
) -> SimFixed {
    let type_speed = crate::util::fixed_math::ra2_speed_to_leptons_per_frame(raw_type_speed);
    let speed = match object {
        Some(object) if locomotor_consults_current_speed(loco_kind) => current_type_speed(
            max_speed(type_speed),
            house_bonus,
            speed_multiplier,
            has_weapon_ability(rank, object, Ability::Faster).then_some(veteran_speed),
        ),
        _ => type_speed,
    };

    SimFixed::saturating_from_num(i64::from(speed) * 15)
}

pub fn entity_mover_speed_leptons_per_second(
    entity: &GameEntity,
    object: Option<&ObjectType>,
    raw_type_speed: i32,
    veteran_speed: f64,
    house_bonus: crate::util::native_x87::NativeF32Bits,
) -> SimFixed {
    mover_speed_leptons_per_second(
        raw_type_speed,
        entity.locomotor.as_ref().map(|loco| loco.active_kind()),
        entity.veterancy.rank_kind(),
        object,
        veteran_speed,
        house_bonus,
        entity.speed_multiplier(),
        |type_speed| crate::sim::limpet::max_speed(entity, type_speed),
    )
}

pub fn veteran_sight_cells(sight: i32, sight_ability: bool, veteran_sight: f64) -> i32 {
    if sight_ability && veteran_sight != 0.0 {
        ftol_scale(sight, veteran_sight)
    } else {
        sight
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Promotion {
    Veteran,
    Elite,
}

pub fn self_heal_interval_frames(repair_rate_minutes: f64) -> i32 {
    crate::rules::ruleset::native_minutes_to_frames(repair_rate_minutes)
}

pub fn holds_self_heal(entity: &GameEntity, object: &ObjectType) -> bool {
    object.self_healing
        || has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::SelfHeal)
}

pub fn self_heal_eligible(
    entity: &GameEntity,
    object: &ObjectType,
    frame: u32,
    interval_frames: i32,
) -> bool {
    if !holds_self_heal(entity, object) {
        return false;
    }
    if (frame as i32).checked_rem(interval_frames) != Some(0) {
        return false;
    }
    let health = entity.health.current();
    health != object.strength && health != 0
}

pub fn ares_self_heal_amount(
    entity: &GameEntity,
    object: &ObjectType,
    frame: i32,
    repair_rate_minutes: f64,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X;
    let combat = entity.seldom.ares.ares_self_heal_combat;
    if combat.start_frame() != crate::sim::timer::PAUSED_START_FRAME && combat.remaining(frame) > 0
    {
        return 0;
    }
    let rank = entity.veterancy.rank_kind();
    if !holds_self_heal(entity, object) {
        return 0;
    }
    let ext = object.techno_combat().self_healing();
    let rate = ext.rate(repair_rate_minutes);
    let period = X::fistp_i32_masked(X::mul(X::load_f64(rate), X::load_i32(900))).max(1);
    if frame % period != 0 {
        return 0;
    }
    let (amount, max) = ext.amount_and_max(match rank {
        VeterancyRank::Rookie => 0,
        VeterancyRank::Veteran => 1,
        VeterancyRank::Elite => 2,
    });
    let strength = object.strength;
    let cap = X::fistp_i32_masked(X::mul(X::load_i32(strength), X::load_f64(max))).wrapping_add(1);
    let cap = if cap < 1 { 1 } else { cap.min(strength) };
    let health = entity.health.current();
    if health == 0 || health >= cap || amount < 0 {
        return 0;
    }
    amount.min(cap.wrapping_sub(health))
}

pub fn kill_award_points(
    victim_cost: i32,
    victim_rank: VeterancyRank,
    killer_is_ally: bool,
) -> i32 {
    if killer_is_ally || victim_cost <= 0 {
        return 0;
    }
    match victim_rank {
        VeterancyRank::Rookie => victim_cost,
        VeterancyRank::Veteran => victim_cost.saturating_mul(2),
        VeterancyRank::Elite => victim_cost.saturating_mul(3),
    }
}

pub fn accumulate(
    raw: NativeF32Bits,
    recipient_cost: i32,
    points: i32,
    veteran_ratio: f64,
    veteran_cap: f64,
) -> NativeF32Bits {
    use crate::util::native_x87::{MaskedX87Chop53 as M, MaskedX87Ordering, NativeF64Bits};
    if points <= 0 {
        return raw;
    }
    let cap = M::load_f64(NativeF64Bits::from_bits(veteran_cap.to_bits()));
    let denominator = M::mul(
        M::load_i32(recipient_cost),
        M::load_f64(NativeF64Bits::from_bits(veteran_ratio.to_bits())),
    );

    let delta = M::div(M::load_i32(points), denominator);
    let sum = M::add(delta, M::load_f32(raw));
    let stored = if M::compare(sum, cap) == MaskedX87Ordering::Less {
        sum
    } else {
        cap
    };
    M::store_f32_masked_chop(stored)
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::object_type::AbilityFlags;
    use crate::sim::combat::Health;
    use crate::sim::intern;

    const RATIO: f64 = 3.0;
    const CAP: f64 = 2.0;

    fn run(cost: i32, points: i32, kills: usize) -> Vec<NativeF32Bits> {
        let mut raw = NativeF32Bits::POSITIVE_ZERO;
        (0..kills)
            .map(|_| {
                raw = accumulate(raw, cost, points, RATIO, CAP);
                raw
            })
            .collect()
    }

    fn object_with(veteran: &[Ability], elite: &[Ability]) -> ObjectType {
        let ini = crate::rules::ini_parser::IniFile::from_str("[X]\nStrength=300\n");
        let mut object = ObjectType::from_ini_section(
            "X",
            ini.section("X").expect("section"),
            crate::rules::object_type::ObjectCategory::Vehicle,
        );
        object.veteran_abilities = AbilityFlags::from_abilities(veteran);
        object.elite_abilities = AbilityFlags::from_abilities(elite);
        object
    }

    fn entity(veterancy: u16, health: i32, _strength: i32) -> GameEntity {
        GameEntity::new_at_frame_zero_for_test(
            1,
            5,
            5,
            0,
            0,
            intern::test_intern("Americans"),
            Health::new(health),
            intern::test_intern("MTNK"),
            EntityCategory::Unit,
            veterancy,
            5,
            true,
        )
    }

    #[test]
    fn gsi_08_12_gi_promotes_on_the_fourth_and_seventh_gi() {
        let steps = run(200, 200, 7);
        assert_eq!(steps[0].bits(), 0x3EAA_AAAA);
        assert_eq!(steps[2].bits(), 0x3F7F_FFFF);
        assert_eq!(steps[5].bits(), 0x3FFF_FFFE);
        let ranks: Vec<u16> = steps.iter().map(|raw| rank_u16(*raw)).collect();
        assert_eq!(ranks, vec![0, 0, 0, 100, 100, 100, 200]);
    }

    #[test]
    fn gsi_08_12_victim_rank_multiplies_the_award() {
        assert_eq!(kill_award_points(900, VeterancyRank::Rookie, false), 900);
        assert_eq!(kill_award_points(900, VeterancyRank::Veteran, false), 1800);
        assert_eq!(kill_award_points(900, VeterancyRank::Elite, false), 2700);
        assert_eq!(kill_award_points(900, VeterancyRank::Elite, true), 0);
    }

    #[test]
    fn gsi_08_12_zero_award_does_not_move_the_accumulator() {
        let start = accumulate(NativeF32Bits::POSITIVE_ZERO, 700, 900, RATIO, CAP);
        assert_eq!(accumulate(start, 700, 0, RATIO, CAP).bits(), start.bits());
    }

    #[test]
    fn an_infinite_ratio_or_cap_plays_as_native() {
        let start = accumulate(NativeF32Bits::POSITIVE_ZERO, 700, 900, RATIO, CAP);
        assert_eq!(accumulate(start, 700, 900, f64::INFINITY, CAP), start);

        let uncapped = accumulate(start, 700, 21000, RATIO, f64::INFINITY);
        assert!(f32::from_bits(uncapped.bits()) > CAP as f32);
    }

    #[test]
    fn gsi_08_12_has_weapon_ability_inherits_the_veteran_list_at_elite() {
        let object = object_with(&[Ability::Rof], &[Ability::Firepower]);
        assert!(!has_weapon_ability(
            VeterancyRank::Rookie,
            &object,
            Ability::Rof
        ));
        assert!(has_weapon_ability(
            VeterancyRank::Veteran,
            &object,
            Ability::Rof
        ));
        assert!(!has_weapon_ability(
            VeterancyRank::Veteran,
            &object,
            Ability::Firepower
        ));
        assert!(has_weapon_ability(
            VeterancyRank::Elite,
            &object,
            Ability::Rof
        ));
        assert!(has_weapon_ability(
            VeterancyRank::Elite,
            &object,
            Ability::Firepower
        ));
        assert!(!has_weapon_ability(
            VeterancyRank::Elite,
            &object,
            Ability::Sight
        ));
    }

    #[test]
    fn gsi_08_05_veteran_rof_truncates_the_jittered_reload() {
        assert_eq!(ftol_scale(50, 0.6), 29);
        assert_eq!(ftol_scale(50, f64::from(0.6f32)), 30);
        assert_eq!(ftol_scale(51, 0.6), 30);
        assert_eq!(ftol_scale(52, 0.6), 31);
    }

    #[test]
    fn gsi_08_12_veteran_speed_scales_the_per_frame_integer() {
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
        let object = object_with(&[Ability::Faster], &[]);
        let speed = |raw, rank| {
            mover_speed_leptons_per_second(
                raw,
                None,
                rank,
                Some(&object),
                1.2,
                NativeF32Bits::ONE,
                NativeF64Bits::ONE,
                |speed| speed,
            )
        };

        assert_eq!(speed(6, VeterancyRank::Rookie), SimFixed::from_num(15 * 15));
        assert_eq!(
            speed(6, VeterancyRank::Veteran),
            SimFixed::from_num(17 * 15)
        );
        assert_eq!(speed(7, VeterancyRank::Elite), SimFixed::from_num(20 * 15));
    }

    #[test]
    fn gsi_08_12_veteran_sight_is_multiplicative_and_zero_gated() {
        assert_eq!(veteran_sight_cells(8, true, 0.0), 8);
        assert_eq!(veteran_sight_cells(8, false, 1.5), 8);
        assert_eq!(veteran_sight_cells(8, true, 1.5), 12);
        assert_eq!(veteran_sight_cells(7, true, 1.5), 10);
    }

    #[test]
    fn gsi_08_12_promotion_is_announced_once_per_crossing() {
        let mut e = entity(0, 300, 300);
        assert_eq!(e.veterancy.rank_cache(), LEVEL_UNSAMPLED);
        assert_eq!(e.veterancy.sample_promotion(&mut e.flashing, 150), None);
        assert_eq!(e.veterancy.rank_cache(), LEVEL_ROOKIE);
        assert_eq!(e.veterancy.sample_promotion(&mut e.flashing, 150), None);

        e.veterancy.set_veteran();
        assert_eq!(
            e.veterancy.sample_promotion(&mut e.flashing, 150),
            Some(Promotion::Veteran)
        );
        assert_eq!(e.flashing.frames(), 0);
        assert_eq!(e.veterancy.sample_promotion(&mut e.flashing, 150), None);

        e.veterancy.set_elite();
        assert_eq!(
            e.veterancy.sample_promotion(&mut e.flashing, 150),
            Some(Promotion::Elite)
        );
        assert_eq!(e.flashing.frames(), 150);
        assert_eq!(e.veterancy.rank_cache(), LEVEL_ELITE);
    }

    #[test]
    fn gsi_08_12_first_sample_is_silent_and_direct_elite_announces_elite() {
        let mut placed = entity(200, 300, 300);
        assert_eq!(
            placed.veterancy.sample_promotion(&mut placed.flashing, 150),
            None
        );
        assert_eq!(placed.flashing.frames(), 0);

        let mut rookie = entity(0, 300, 300);
        rookie.veterancy.sample_promotion(&mut rookie.flashing, 150);
        rookie.veterancy.set_elite();
        assert_eq!(
            rookie.veterancy.sample_promotion(&mut rookie.flashing, 150),
            Some(Promotion::Elite)
        );
    }

    #[test]
    fn gsi_08_12_self_heal_eligibility_matches_the_native_gates() {
        let interval = self_heal_interval_frames(0.016);
        assert_eq!(interval, 14);
        let ability = object_with(&[], &[Ability::SelfHeal]);
        let rookie = entity(0, 100, 300);
        assert!(!self_heal_eligible(&rookie, &ability, 14, interval));
        let veteran = entity(100, 100, 300);
        assert!(!self_heal_eligible(&veteran, &ability, 14, interval));
        let elite = entity(200, 100, 300);
        assert!(self_heal_eligible(&elite, &ability, 14, interval));
        assert!(self_heal_eligible(&elite, &ability, 0, interval));
        assert!(!self_heal_eligible(&elite, &ability, 15, interval));
        assert!(!self_heal_eligible(
            &entity(200, 300, 300),
            &ability,
            14,
            interval
        ));
        assert!(!self_heal_eligible(
            &entity(200, 0, 300),
            &ability,
            14,
            interval
        ));

        let mut per_type = object_with(&[], &[]);
        per_type.self_healing = true;
        assert!(self_heal_eligible(&rookie, &per_type, 28, interval));

        assert!(!self_heal_eligible(&rookie, &per_type, 28, 0));
    }
}
