use std::collections::{BTreeMap, HashMap};

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::util::native_x87::MaskedX87Value;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct PowerHealthSample(i32);

impl PowerHealthSample {

    pub(crate) const fn get(self) -> i32 {
        self.0
    }

    pub(crate) const fn differs(self, current: i32) -> bool {
        self.0 != current
    }

    pub(crate) fn sample(&mut self, current: i32) -> bool {
        if !self.differs(current) {
            return false;
        }
        self.0 = current;
        true
    }

    pub(crate) fn reset(&mut self) {
        self.0 = 0;
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct PowerState {

    #[cfg(feature = "debug-tools")]
    #[serde(skip)]
    debug_full_power: bool,
    #[cfg(feature = "debug-tools")]
    #[serde(skip)]
    debug_power_changed: bool,

    total_output: i32,

    total_drain: i32,

    #[serde(default)]
    has_drained_power_source: bool,

    is_low_power: bool,

    blackout_timer: crate::sim::timer::CdTimer,

    power_dirty: bool,
    radar_dirty: bool,

    radar_outage_timer: crate::sim::timer::CdTimer,

    radar_available: bool,

    #[serde(default)]
    ares: AresHousePower,

    #[serde(default)]
    surplus_drain: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresHousePower {
    aux_power: i32,
    battery_count: i32,
    keep_online: Vec<String>,
    overpower: Vec<String>,
}

impl Default for PowerState {
    fn default() -> Self {
        Self {
            #[cfg(feature = "debug-tools")]
            debug_full_power: false,
            #[cfg(feature = "debug-tools")]
            debug_power_changed: false,
            total_output: 0,
            total_drain: 0,
            has_drained_power_source: false,
            is_low_power: false,

            blackout_timer: crate::sim::timer::CdTimer::started(0, 0),
            power_dirty: true,
            radar_dirty: true,
            radar_outage_timer: crate::sim::timer::CdTimer::started(0, 0),
            radar_available: false,
            ares: AresHousePower::default(),
            surplus_drain: 0,
        }
    }
}

impl PowerState {

    pub fn total_output(&self) -> i32 {
        self.total_output
    }

    pub fn total_drain(&self) -> i32 {
        self.total_drain
    }

    pub(crate) fn add_building_drain(&mut self, drain: i32) {
        self.total_drain = self.total_drain.wrapping_add(drain);
        self.is_low_power = !self.retained_full_power();
    }

    pub fn has_drained_power_source(&self) -> bool {
        self.has_drained_power_source
    }

    pub(crate) fn power_surplus(&self, rules: &RuleSet) -> i32 {
        let general = &rules.general;
        if !rules.phobos() || !general.enable_power_surplus {
            return 0;
        }
        let Some(scale) = surplus_drain_scale(rules) else {
            return general.power_surplus;
        };

        let factor = f64::from(self.surplus_drain) / f64::from(scale);
        (f64::from(general.power_surplus) * factor) as i32
    }

    pub fn is_low_power(&self) -> bool {
        self.is_low_power
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_has_drained_power_source_for_test(&mut self, value: bool) {
        self.has_drained_power_source = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_is_low_power_for_test(&mut self, value: bool) {
        self.is_low_power = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_total_drain_for_test(&mut self, value: i32) {
        self.total_drain = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_total_output_for_test(&mut self, value: i32) {
        self.total_output = value;
    }

    pub(crate) fn invalidate(&mut self, radar: bool) {
        self.power_dirty = true;
        self.radar_dirty |= radar;
    }

    pub fn blackout_remaining(&self, binary_frame: u32) -> i32 {
        self.blackout_timer.remaining(binary_frame as i32)
    }

    pub(crate) fn start_blackout(&mut self, binary_frame: u32, duration: i32) {
        self.blackout_timer.start(binary_frame as i32, duration);
        self.invalidate(false);
    }

    pub(crate) fn start_radar_outage(&mut self, binary_frame: u32, duration: i32) {
        self.radar_outage_timer.start(binary_frame as i32, duration);
        self.radar_dirty = true;
    }

    pub(crate) fn recheck_radar(&mut self) {
        self.radar_dirty = true;
    }

    pub(crate) fn radar_recheck_pending(&self) -> bool {
        self.radar_dirty
    }

    pub(crate) fn set_tactical_map_available(&mut self) {
        self.radar_available = true;
    }

    pub(crate) fn skip_radar_recheck(&mut self) {
        self.radar_dirty = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn settled_for_test() -> Self {
        Self {
            power_dirty: false,
            radar_dirty: false,
            ..Self::default()
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn radar_recheck_for_test(&self) -> bool {
        self.radar_dirty
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn power_recheck_for_test(&self) -> bool {
        self.power_dirty
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn blackout_timer_for_test(&self) -> crate::sim::timer::CdTimer {
        self.blackout_timer
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_radar_outage_for_test(&mut self, timer: crate::sim::timer::CdTimer) {
        self.radar_outage_timer = timer;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn radar_outage_for_test(&self) -> crate::sim::timer::CdTimer {
        self.radar_outage_timer
    }

    pub(crate) fn hash_assessment_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        self.blackout_timer.hash(hasher);
        self.power_dirty.hash(hasher);
        self.radar_dirty.hash(hasher);
        self.radar_available.hash(hasher);

        if self.radar_outage_timer != crate::sim::timer::CdTimer::started(0, 0) {
            b"radar-outage-v1".hash(hasher);
            self.radar_outage_timer.hash(hasher);
        }

        if self.ares != AresHousePower::default() {
            b"ares-house-power-v1".hash(hasher);
            self.ares.hash(hasher);
        }

        if self.surplus_drain != 0 {
            b"phobos-surplus-drain-v1".hash(hasher);
            self.surplus_drain.hash(hasher);
        }
    }

    pub(crate) fn activate_battery(
        &mut self,
        power: i32,
        keep_online: &[String],
        overpower: &[String],
    ) {
        self.ares.battery_count = self.ares.battery_count.wrapping_add(1);
        self.ares.aux_power = self.ares.aux_power.wrapping_add(power);
        self.ares.keep_online.extend_from_slice(keep_online);
        self.ares.overpower.extend_from_slice(overpower);
        self.invalidate(false);
    }

    pub(crate) fn add_aux_power(&mut self, power: i32) {
        self.ares.aux_power = self.ares.aux_power.wrapping_add(power);
        self.invalidate(false);
    }

    pub(crate) fn deactivate_battery(
        &mut self,
        power: i32,
        keep_online: &[String],
        overpower: &[String],
    ) {
        self.ares.battery_count = self.ares.battery_count.wrapping_sub(1);
        self.ares.aux_power = self.ares.aux_power.wrapping_sub(power);
        for (list, items) in [
            (&mut self.ares.keep_online, keep_online),
            (&mut self.ares.overpower, overpower),
        ] {
            erase_listed_copies(list, items);
        }
        self.invalidate(false);
    }

    pub(crate) fn has_battery(&self) -> bool {
        self.ares.battery_count > 0
    }

    pub(crate) fn keeps_online(&self, building_type: &str) -> bool {
        self.ares
            .keep_online
            .iter()
            .any(|id| id.eq_ignore_ascii_case(building_type))
    }

    pub(crate) fn overpowers(&self, building_type: &str) -> bool {
        self.ares
            .overpower
            .iter()
            .any(|id| id.eq_ignore_ascii_case(building_type))
    }

    pub(crate) fn has_full_power(&self) -> bool {
        #[cfg(feature = "debug-tools")]
        if self.debug_full_power {
            return true;
        }
        self.retained_full_power()
    }

    fn retained_full_power(&self) -> bool {
        self.total_output >= self.total_drain || self.total_drain <= 0
    }

    pub fn effective_totals(&self) -> (i32, i32) {
        #[cfg(feature = "debug-tools")]
        if self.debug_full_power {
            return (self.total_output.max(self.total_drain), self.total_drain);
        }
        (self.total_output, self.total_drain)
    }

    pub(crate) fn has_low_power(&self) -> bool {
        let (output, drain) = self.effective_totals();
        output < drain && drain != 0
    }

    pub fn low_power(&self) -> bool {
        #[cfg(feature = "debug-tools")]
        if self.debug_full_power {
            return false;
        }
        self.is_low_power
    }

    #[cfg(feature = "debug-tools")]
    pub(crate) fn set_debug_full_power(&mut self, enabled: bool) -> bool {
        if self.debug_full_power == enabled {
            return false;
        }
        self.debug_full_power = enabled;
        self.debug_power_changed = true;
        self.invalidate(true);
        true
    }

    #[cfg(feature = "debug-tools")]
    pub(crate) fn take_debug_power_changed(&mut self) -> bool {
        std::mem::take(&mut self.debug_power_changed)
    }

    pub(crate) fn clamp_negative_totals(&mut self) {
        self.total_output = self.total_output.max(0);
        self.total_drain = self.total_drain.max(0);
        self.is_low_power = !self.retained_full_power();
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct PowerStates {
    by_house: BTreeMap<InternedId, PowerState>,
}

impl PowerStates {
    pub(crate) fn get(&self, house: &InternedId) -> Option<&PowerState> {
        self.by_house.get(house)
    }

    pub(crate) fn get_mut(&mut self, house: &InternedId) -> Option<&mut PowerState> {
        self.by_house.get_mut(house)
    }

    pub(crate) fn house_mut(&mut self, house: InternedId) -> &mut PowerState {
        self.by_house.entry(house).or_default()
    }

    pub(crate) fn iter(&self) -> std::collections::btree_map::Iter<'_, InternedId, PowerState> {
        self.by_house.iter()
    }

    #[cfg(feature = "debug-tools")]
    pub(crate) fn iter_mut(
        &mut self,
    ) -> std::collections::btree_map::IterMut<'_, InternedId, PowerState> {
        self.by_house.iter_mut()
    }

    pub(crate) fn as_map(&self) -> &BTreeMap<InternedId, PowerState> {
        &self.by_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn map_mut_for_test(&mut self) -> &mut BTreeMap<InternedId, PowerState> {
        &mut self.by_house
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_map_for_test(by_house: BTreeMap<InternedId, PowerState>) -> Self {
        Self { by_house }
    }
}

impl std::ops::Index<&InternedId> for PowerStates {
    type Output = PowerState;

    fn index(&self, house: &InternedId) -> &PowerState {
        &self.by_house[house]
    }
}

pub(crate) fn native_power_ratio(output: i32, drain: i32) -> MaskedX87Value {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

    if output >= drain || drain == 0 {
        X87::load_f64(NativeF64Bits::ONE)
    } else if output == 0 {
        X87::load_f64(NativeF64Bits::POSITIVE_ZERO)
    } else {
        X87::div(X87::load_i32(output), X87::load_i32(drain))
    }
}

pub(crate) fn building_power_drain(
    entity: &GameEntity,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> i32 {
    if entity.is_warped_out() || !entity.building_online() {
        return 0;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let mut drain = object.power_drain();
    if entity.building.gap_generator.supercharged() {
        drain = drain.wrapping_add(object.extra_power.drain());
    }
    let upgrades = entity.building_upgrades();
    if upgrades.count() != 0 {
        for type_ref in upgrades.types().iter().flatten() {
            if let Some(upgrade) = interner.object_type(*type_ref, rules) {
                drain = drain.wrapping_add(upgrade.power_drain());
            }
        }
    }
    drain
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct OperationalFacts {

    pub online: bool,
    pub tesla_chargers: i32,

    pub charger_bypass: i32,

    pub emp_remaining: i32,
    pub health: i32,

    pub powered: bool,
    pub power_drain: i32,

    pub powered_special: bool,
    pub owner_outage: bool,

    pub needs_engineer: bool,
    pub has_engineer: bool,

    pub effective_mission: i32,
}

pub(crate) fn is_operational_for_output(
    facts: &OperationalFacts,
    power_below_full: impl FnOnce() -> bool,
) -> bool {
    if !facts.online && facts.tesla_chargers < facts.charger_bypass {
        return false;
    }
    if facts.emp_remaining > 0 || facts.health == 0 {
        return false;
    }
    if facts.powered
        && facts.power_drain > 0
        && power_below_full()
        && facts.tesla_chargers < facts.charger_bypass
    {
        return false;
    }
    if facts.powered_special && facts.owner_outage {
        return false;
    }
    (!facts.needs_engineer || facts.has_engineer)
        && facts.effective_mission != 0x12
        && facts.effective_mission != 0x13
}

fn health_scaled_output(power: i32, entity: &GameEntity, strength: i32) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    X87::ftol_i32_low_masked(X87::mul(
        entity.health.ratio(strength),
        X87::load_i32(power),
    ))
}

#[cfg(feature = "phobos")]
fn enhanced_power(
    target: &crate::rules::object_type::ObjectType,
    output: i32,
    plant: &GameEntity,
    enhancers: &[(&GameEntity, &crate::rules::object_type::ObjectType)],
) -> (i32, i32) {
    let mut factor = 1.0f32;
    let mut amount = 0i32;
    let mut applied: std::collections::HashMap<InternedId, i32> = std::collections::HashMap::with_capacity(enhancers.len());
    for (enhancer, enhancer_type) in enhancers {
        if enhancer.owner() != plant.owner()
            || !enhancer_type.power_plant_enhancer_enhances(&target.id)
        {
            continue;
        }
        let range = enhancer_type.power_plant_enhancer_range();
        if range > 0 && power_plant_enhancer_distance(enhancer, plant) > range {
            continue;
        }
        let max = enhancer_type.power_plant_enhancer_max_count();
        if max > 0 {
            let count = applied.entry(enhancer.type_ref()).or_insert(0);
            if *count >= max {
                continue;
            }
            *count += 1;
        }
        factor *= enhancer_type.power_plant_enhancer_factor();
        amount = amount.wrapping_add(enhancer_type.power_plant_enhancer_amount());
    }

    let power = if factor == 1.0 {
        output
    } else {
        (output as f32 * factor).round() as i32
    };
    (power, amount)
}

#[cfg(feature = "phobos")]
fn power_plant_enhancer_distance(enhancer: &GameEntity, plant: &GameEntity) -> i32 {
    use crate::sim::movement::ground_pose::object_center_xy;
    let (width, height) = plant.seldom.type_facts.foundation().dimensions();
    crate::util::native_x87::object_planar_distance(
        object_center_xy(enhancer),
        object_center_xy(plant),
        Some((i32::from(width), i32::from(height))),
    )
}

#[cfg(feature = "phobos")]
fn scaled_power_plant_output(
    power: i32,
    damage_factor: f64,
    entity: &GameEntity,
    strength: i32,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    if damage_factor == 1.0 {
        health_scaled_output(power, entity, strength)
    } else if damage_factor == 0.0 {
        power
    } else {
        let ratio = entity.health.ratio(strength);
        let health = f64::from_bits(X87::store_f64_masked_chop(ratio).bits());
        ((f64::from(power) * (1.0 - damage_factor + damage_factor * health)) as i32).max(0)
    }
}

fn recalculate_power_for_owner(
    state: &mut PowerState,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
    require_discovery: bool,
) {

    let ares = rules.ares_form();
    let (mut produced, mut drained): (i32, i32) = if ares {
        (
            state.ares.aux_power.max(0),
            state.ares.aux_power.wrapping_neg().max(0),
        )
    } else {
        (0, 0)
    };
    let mut has_drained_power_source = false;

    #[cfg(feature = "phobos")]
    let enhancers: Vec<(&GameEntity, &crate::rules::object_type::ObjectType)> = building_order
        .iter()
        .filter_map(|&id| {
            let entity = entities.get(id)?;
            if entity.category() != EntityCategory::Structure
                || !entity.is_power_plant_enhancer_active()
            {
                return None;
            }
            let object = interner.object_type(entity.type_ref(), rules)?;
            object.is_power_plant_enhancer().then_some((entity, object))
        })
        .collect();

    for &id in building_order {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        if entity.lifecycle.in_limbo()
            || !entity.lifecycle.cell_marked()
            || (require_discovery && !entity.seldom.discovery.discovered_by_current_house())
        {
            continue;
        }
        let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };

        if entity.is_warped_out() || !entity.building_online() {
            continue;
        }

        let mut output_contribution: i32 = obj.power.max(0);
        let extra_output = obj.extra_power.output();
        if obj.absorbs_passengers() && extra_output > 0 {
            let occupants = entity.passenger_role().cargo().map_or(0, |c| c.count()) as i32;
            if occupants > 0 {
                output_contribution =
                    output_contribution.wrapping_add(extra_output.wrapping_mul(occupants));
            }
        }

        #[cfg(feature = "phobos")]
        let (power, extra_power) = if entity.emp_remaining() > 0 {
            (0, 0)
        } else {
            let (mut power, mut extra) =
                enhanced_power(obj, output_contribution, entity, &enhancers);
            let upgrades = entity.building_upgrades();
            if upgrades.count() != 0 {
                for type_ref in upgrades.types().iter().flatten() {
                    let Some(upgrade) = interner.object_type(*type_ref, rules) else {
                        continue;
                    };
                    let (upgrade_power, upgrade_extra) =
                        enhanced_power(upgrade, upgrade.power.max(0), entity, &enhancers);
                    power = power.wrapping_add(upgrade_power);
                    extra = extra.wrapping_add(upgrade_extra);
                }
            }
            (power, extra)
        };
        #[cfg(not(feature = "phobos"))]
        let (power, extra_power) = {
            let upgrades = entity.building_upgrades();
            if upgrades.count() != 0 {
                for type_ref in upgrades.types().iter().flatten() {
                    let Some(upgrade) = interner.object_type(*type_ref, rules) else {
                        continue;
                    };
                    output_contribution = output_contribution.wrapping_add(upgrade.power.max(0));
                }
            }
            (output_contribution, 0)
        };

        #[cfg(not(feature = "phobos"))]
        let (power, extra_power) = if ares && entity.emp_remaining() > 0 {
            (0, 0)
        } else {
            (power, extra_power)
        };
        if power.wrapping_add(extra_power) > 0 {

            #[cfg(feature = "phobos")]
            let output = scaled_power_plant_output(
                power,
                obj.power_plant_damage_factor(),
                entity,
                obj.strength,
            )
            .wrapping_add(extra_power);
            #[cfg(not(feature = "phobos"))]
            let output = health_scaled_output(power, entity, obj.strength);
            produced = produced.wrapping_add(output);

            if let Some(drainer) = entity.drain.draining_me()
                && output > 0
            {

                let local: Option<i32> = if ares {
                    let drainer = entities
                        .get(drainer)
                        .filter(|drainer| interner.try_resolve(drainer.type_ref()).is_some())
                        .and_then(|drainer| interner.object_type(drainer.type_ref(), rules))
                        .map_or((false, 0), |kind| kind.techno_combat().roles().drain());
                    let plant = obj.techno_combat().roles().drain();
                    (plant.0 || drainer.0).then(|| {
                        let limit = |value: i32, limit: i32| {
                            if limit <= 0 {
                                value.max(limit.wrapping_neg())
                            } else {
                                value.min(limit)
                            }
                        };
                        limit(limit(output, drainer.1), plant.1)
                    })
                } else {
                    None
                };
                match local {
                    Some(drain) if drain > 0 => produced = produced.wrapping_sub(drain),
                    Some(_) => {}
                    None => has_drained_power_source = true,
                }
            }
        }

        drained = drained.wrapping_add(building_power_drain(entity, rules, interner));
    }

    if ares {
        produced = produced.max(0);
    }
    state.has_drained_power_source = has_drained_power_source;
    if state.blackout_remaining(binary_frame) > 0 || has_drained_power_source {
        produced = 0;
    }

    state.total_output = produced;
    state.total_drain = drained;
    state.is_low_power = !state.retained_full_power();

    if surplus_drain_scale(rules).is_some() {
        state.surplus_drain = drained;
    }
}

fn erase_listed_copies(list: &mut Vec<String>, items: &[String]) {
    if items.is_empty() || list.is_empty() {
        return;
    }
    let mut pending = HashMap::<&str, usize>::with_capacity(items.len());
    for item in items {
        *pending.entry(item.as_str()).or_default() += 1;
    }
    list.retain(|entry| match pending.get_mut(entry.as_str()) {
        Some(left) if *left > 0 => {
            *left -= 1;
            false
        }
        _ => true,
    });
}

fn surplus_drain_scale(rules: &RuleSet) -> Option<i32> {
    let general = &rules.general;
    let scale = general.power_surplus_scale_to_drain_amount;
    (rules.phobos() && general.enable_power_surplus && scale > 0).then_some(scale)
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn tick_power_states(
    power_states: &mut PowerStates,
    entities: &mut EntityStore,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) {

    let (ids, spans) = {
        let mut listed: Vec<(InternedId, u64)> = Vec::new();
        for entity in entities.values() {
            if entity.category() == EntityCategory::Structure {
                listed.push((entity.owner(), entity.stable_id()));
            }
        }
        listed.sort_by_key(|&(owner, _)| owner);
        let mut ids = Vec::with_capacity(listed.len());
        let mut spans: Vec<(InternedId, usize, usize)> = Vec::new();
        let mut index = 0;
        while index < listed.len() {
            let owner = listed[index].0;
            let start = ids.len();
            while index < listed.len() && listed[index].0 == owner {
                ids.push(listed[index].1);
                index += 1;
            }
            spans.push((owner, start, ids.len()));
        }
        (ids, spans)
    };
    let mut owners: Vec<InternedId> = power_states.as_map().keys().copied().collect();
    owners.extend(spans.iter().map(|&(owner, _, _)| owner));
    owners.sort_unstable();
    owners.dedup();

    let mut span_at = 0;
    for &owner_id in &owners {
        while span_at < spans.len() && spans[span_at].0 < owner_id {
            span_at += 1;
        }
        let buildings = if span_at < spans.len() && spans[span_at].0 == owner_id {
            let (_, start, end) = spans[span_at];
            &ids[start..end]
        } else {
            &[]
        };
        let state = power_states.house_mut(owner_id);
        state.invalidate(true);

        assess_house_power(
            state,
            entities,
            buildings,
            rules,
            interner,
            binary_frame,
            false,
        );
        assess_house_radar_projection(
            state,
            entities,
            buildings,
            rules,
            owner_id,
            interner,
            false,
            binary_frame,
            false,
        );
    }
}

pub(crate) fn assess_house_power(
    state: &mut PowerState,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
    require_discovery: bool,
) -> bool {
    if state.blackout_remaining(binary_frame) == 1 {
        state.blackout_timer.start(binary_frame as i32, 0);
        state.invalidate(false);
    }
    if state.radar_outage_timer.remaining(binary_frame as i32) == 1 {
        state.radar_outage_timer.start(binary_frame as i32, 0);
        state.radar_dirty = true;
    }
    if !state.power_dirty {
        return false;
    }

    state.power_dirty = false;
    recalculate_power_for_owner(
        state,
        entities,
        building_order,
        rules,
        interner,
        binary_frame,
        require_discovery,
    );
    state.radar_dirty = true;
    true
}

fn radar_provider_available(
    entities: &EntityStore,
    building_order: &[u64],
    state: &PowerState,
    rules: &RuleSet,
    owner: InternedId,
    interner: &crate::sim::intern::StringInterner,
    require_discovery: bool,
) -> bool {

    let ares = rules.ares_form();
    let low_power_blocks = if ares { !state.has_battery() } else { true };
    if state.low_power() && low_power_blocks {
        return false;
    }

    for &id in building_order {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        if entity.owner() != owner
            || entity.lifecycle.in_limbo()
            || !entity.lifecycle.cell_marked()

            || entity.death.is_dying()
            || !entity.building_online()
            || (require_discovery && !entity.seldom.discovery.discovered_by_current_house())
            || entity.mission.current().known() == Some(crate::sim::mission::MissionType::Selling)
            || entity.mission.queued().known() == Some(crate::sim::mission::MissionType::Selling)
            || !interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|obj| obj.radar)
        {
            continue;
        }

        if ares {
            if entity.seldom.ares.radar_jam.is_jammed() || entity.emp_remaining() > 0 {
                continue;
            }
            if entity.emp_remaining() != 0 {
                return false;
            }
        }

        return !entity.is_warped_out();
    }
    false
}

pub(crate) fn assess_house_radar_projection(
    state: &mut PowerState,
    entities: &EntityStore,
    building_order: &[u64],
    rules: &RuleSet,
    owner: InternedId,
    interner: &crate::sim::intern::StringInterner,
    free_radar: bool,
    binary_frame: u32,
    require_discovery: bool,
) -> bool {
    if state.radar_dirty {
        state.radar_dirty = false;
        state.radar_available = state.radar_outage_timer.remaining(binary_frame as i32) == 0
            && (free_radar
                || radar_provider_available(
                    entities,
                    building_order,
                    state,
                    rules,
                    owner,
                    interner,
                    require_discovery,
                ));
        return true;
    }
    false
}

pub fn is_building_powered(
    power_states: &BTreeMap<InternedId, PowerState>,
    rules: &RuleSet,
    entity: &GameEntity,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    if entity.category() != EntityCategory::Structure {
        return true;
    }
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return true;
    };

    if obj.power_drain() <= 0 {
        return true;
    }

    if !obj.powered {
        return true;
    }
    power_states
        .get(&entity.owner())
        .is_none_or(PowerState::has_full_power)
}

pub fn has_active_radar(
    power_states: &BTreeMap<InternedId, PowerState>,
    owner_id: InternedId,
) -> bool {
    power_states
        .get(&owner_id)
        .is_some_and(|state| state.radar_available)
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern;

    #[test]
    fn ares_local_drain_takes_the_drained_amount() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        for (amount, output) in [(50, 150), (0, 0), (-300, 0)] {
            let rules = rules_from_ini(&format!(
                "[BuildingTypes]\n0=B\n[B]\nPower=200\nStrength=100\n\
                 Drain.Local=yes\nDrain.Amount={amount}\n"
            ));
            let mut plant = make_building(1, "B", "A", 100);
            plant.drain.set_draining_me_for_test(Some(99));
            let owner = plant.owner();
            let interner = test_interner();
            let mut entities = EntityStore::default();
            entities.insert(plant);
            let mut states =
                PowerStates::from_map_for_test(BTreeMap::from([(owner, PowerState::default())]));
            tick_power_states(&mut states, &mut entities, &rules, &interner, 0);
            assert_eq!(states[&owner].total_output, output, "Drain.Amount={amount}");
            assert!(!states[&owner].has_drained_power_source);
        }
    }

    #[test]
    fn phobos_spare_power_scales_with_the_counted_drain() {
        let rules = rules_from_ini(
            "[BuildingTypes]\n0=C\n[C]\nPower=-100\n[AI]\nEnablePowerSurplus=yes\n\
             PowerSurplus=50\nPowerSurplus.ScaleToDrainAmount=200\n",
        );
        let consumer = make_building(1, "C", "A", 100);
        let owner = consumer.owner();
        let mut entities = EntityStore::default();
        entities.insert(consumer);
        let mut states =
            PowerStates::from_map_for_test(BTreeMap::from([(owner, PowerState::default())]));
        assert_eq!(states[&owner].power_surplus(&rules), 0);
        tick_power_states(&mut states, &mut entities, &rules, &test_interner(), 0);
        assert_eq!(states[&owner].power_surplus(&rules), 25);
        states.house_mut(owner).add_building_drain(100);
        assert_eq!(states[&owner].total_drain(), 200);
        assert_eq!(
            states[&owner].power_surplus(&rules),
            25,
            "until the next count"
        );
    }

    fn test_interner() -> intern::StringInterner {
        intern::test_interner()
    }

    fn ares_power_output(rules: &RuleSet, native: i32) -> i32 {
        if rules.ares_form() {
            native.max(0)
        } else {
            native
        }
    }

    fn rules_from_ini(text: &str) -> RuleSet {
        let ini = IniFile::from_str(text);
        RuleSet::from_ini(&ini).expect("test rules")
    }

    fn make_building(id: u64, type_ref: &str, owner: &str, hp: i32) -> GameEntity {
        let mut e = GameEntity::test_default_of_category(
            id,
            type_ref,
            owner,
            10,
            10,
            EntityCategory::Structure,
        );
        e.health = Health::new(hp);
        e.lifecycle.set_in_limbo_for_test(false);
        e.lifecycle.set_cell_marked_for_test(true);
        e
    }

    fn test_rules() -> RuleSet {
        rules_from_ini(
            "\
[BuildingTypes]
0=GAPOWR
1=NAPOWR
2=TESLA
3=GAPILE

[GAPOWR]
Power=200
Strength=600
Powered=no

[NAPOWR]
Power=150
Strength=400
Powered=no

[TESLA]
Power=-75
Strength=400
Powered=yes

[GAPILE]
Power=-10
Strength=500
Powered=yes

[General]
DamageDelay=1.0
SpyPowerBlackout=1000
MinLowPowerProductionSpeed=0.5
MaxLowPowerProductionSpeed=0.8
LowPowerPenaltyModifier=1.25
BuildSpeed=0.02
",
        )
    }

    #[test]
    fn test_spy_blackout_timer_resets_at_native_remaining_one() {
        let rules = test_rules();
        let mut store = EntityStore::new();
        store.insert(make_building(1, "GAPOWR", "Allies", 600));

        let interner = test_interner();
        let allies = intern::test_intern("Allies");
        let mut states = PowerStates::default();
        states.house_mut(allies).start_blackout(0, 5);

        for frame in 0..4 {
            tick_power_states(&mut states, &mut store, &rules, &interner, frame);
            assert_eq!(states[&allies].blackout_remaining(frame), 5 - frame as i32);
            assert_eq!(states[&allies].total_output, 0);
        }

        assert_eq!(states[&allies].blackout_remaining(4), 1);
        tick_power_states(&mut states, &mut store, &rules, &interner, 4);
        let state = states.get(&allies).expect("state should exist");
        assert_eq!(state.blackout_remaining(4), 0, "House resets the timer");
        assert_eq!(
            state.total_output, 200,
            "the reset reassesses native output"
        );
        assert!(!state.is_low_power, "power restored after blackout");
    }

    fn building_at(id: u64, type_ref: &str, owner: &str, rx: u16, ry: u16, hp: i32) -> GameEntity {
        let mut e = GameEntity::test_default_of_category(
            id,
            type_ref,
            owner,
            rx,
            ry,
            EntityCategory::Structure,
        );
        e.health = Health::new(hp);
        e.lifecycle.set_in_limbo_for_test(false);
        e.lifecycle.set_cell_marked_for_test(true);
        e.set_building_online_for_test(true);
        e
    }

    fn output_for(rules: &RuleSet, buildings: Vec<GameEntity>) -> i32 {
        let interner = test_interner();
        let owner = buildings[0].owner();
        let mut store = EntityStore::new();
        for building in buildings {
            store.insert(building);
        }
        let mut states = PowerStates::default();
        tick_power_states(&mut states, &mut store, rules, &interner, 0);
        states[&owner].total_output
    }

    #[test]
    fn ares_emp_power_plant_outputs_nothing() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = rules_from_ini("[BuildingTypes]\n0=PLANT\n[PLANT]\nPower=100\nStrength=100\n");
        let plant = || building_at(1, "PLANT", "A", 10, 10, 100);
        assert_eq!(output_for(&rules, vec![plant()]), 100);
        let mut emp = plant();
        emp.set_emp_remaining_for_test(10);
        assert_eq!(output_for(&rules, vec![emp]), 0);
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn power_plant_enhancers_apply_factor_amount_range_and_max_count() {
        let rules = |max_count: &str| {
            rules_from_ini(&format!(
                "[BuildingTypes]\n0=PLANT\n1=ENH\n\
                 [PLANT]\nPower=100\nStrength=100\n\
                 [ENH]\nStrength=100\nPowerPlantEnhancer.PowerPlants=PLANT\n\
                 PowerPlantEnhancer.Range=3\nPowerPlantEnhancer.Amount=10\n\
                 PowerPlantEnhancer.Factor=1.5\nPowerPlantEnhancer.MaxCount={max_count}\n"
            ))
        };
        let plant = |hp| building_at(1, "PLANT", "A", 10, 10, hp);
        let enhancer = |id, rx, ry| building_at(id, "ENH", "A", rx, ry, 100);

        assert_eq!(
            output_for(&rules("-1"), vec![plant(100), enhancer(2, 11, 10)]),
            160
        );

        assert_eq!(
            output_for(&rules("-1"), vec![plant(100), enhancer(2, 14, 10)]),
            100
        );

        assert_eq!(
            output_for(&rules("-1"), vec![plant(100), enhancer(2, 13, 11)]),
            160
        );

        let mut emp = plant(100);
        emp.set_emp_remaining_for_test(10);
        assert_eq!(output_for(&rules("-1"), vec![emp, enhancer(2, 11, 10)]), 0);

        let mut offline = enhancer(2, 11, 10);
        offline.set_building_online_for_test(false);
        assert_eq!(output_for(&rules("-1"), vec![plant(100), offline]), 100);

        assert_eq!(
            output_for(
                &rules("1"),
                vec![plant(100), enhancer(2, 11, 10), enhancer(3, 12, 10)]
            ),
            160
        );
        let unlimited = output_for(
            &rules("-1"),
            vec![plant(100), enhancer(2, 11, 10), enhancer(3, 12, 10)],
        );
        assert_eq!(unlimited, 245, "100*1.5*1.5 + 10 + 10");

        let amount_only = rules_from_ini(
            "[BuildingTypes]\n0=PLANT\n1=ENH\n\
             [PLANT]\nPower=100\nStrength=100\n\
             [ENH]\nStrength=100\nPowerPlantEnhancer.PowerPlants=PLANT\n\
             PowerPlantEnhancer.Range=3\nPowerPlantEnhancer.Amount=10\n",
        );
        assert_eq!(
            output_for(&amount_only, vec![plant(100), enhancer(2, 11, 10)]),
            110
        );
    }

    #[cfg(feature = "phobos")]
    #[test]
    fn power_plant_damage_factor_scales_the_health_loss() {
        let rules = |factor: &str| {
            rules_from_ini(&format!(
                "[BuildingTypes]\n0=PLANT\n\
                 [PLANT]\nPower=100\nStrength=100\nPowerPlant.DamageFactor={factor}\n"
            ))
        };
        let plant = |hp| building_at(1, "PLANT", "A", 10, 10, hp);
        assert_eq!(output_for(&rules("1.0"), vec![plant(50)]), 50);
        assert_eq!(output_for(&rules("0"), vec![plant(50)]), 100);
        assert_eq!(output_for(&rules("0.5"), vec![plant(50)]), 75);
    }
}
