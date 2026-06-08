use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::credit_income::{available_money, spend_money};
use crate::sim::intern::InternedId;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

use super::production_sell::{SellOrder, sell_back, undeploys};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::building_art::refresh_building_damage_state;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::object_has_trigger_tag;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct RepairByte {
    on: bool,
}

impl RepairByte {

    pub const fn is_on(self) -> bool {
        self.on
    }

    pub(crate) fn stop_on_capture(&mut self) {
        self.on = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, on: bool) {
        self.on = on;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AiSellRepair {
    was_attacked_by_enemy: bool,
    ai_sellable: bool,
    ai_repairable: bool,
}

impl AiSellRepair {

    pub(crate) const fn was_attacked_by_enemy(self) -> bool {
        self.was_attacked_by_enemy
    }

    pub(crate) const fn ai_sellable(self) -> bool {
        self.ai_sellable
    }

    pub(crate) const fn ai_repairable(self) -> bool {
        self.ai_repairable
    }

    pub(crate) fn hit_by_enemy(&mut self) {
        self.was_attacked_by_enemy = true;
    }

    pub(crate) fn construct(&mut self, sellable: bool) {
        self.ai_sellable = sellable;
    }

    pub(crate) fn read_map_line(&mut self, sellable: bool, repairable: bool) {
        self.ai_sellable = sellable;
        self.ai_repairable = repairable;
    }

    pub(crate) fn make_repairable(&mut self) {
        self.ai_repairable = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_was_attacked_by_enemy_for_test(&mut self, value: bool) {
        self.was_attacked_by_enemy = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ai_sellable_for_test(&mut self, value: bool) {
        self.ai_sellable = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ai_repairable_for_test(&mut self, value: bool) {
        self.ai_repairable = value;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RepairControl {

    Toggle,

    Stop,

    Start,
}

pub(crate) fn toggle_repair(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
    control: RepairControl,
) -> bool {
    let Some((strength, owner_is_player)) = substrate.entities.get(id).and_then(|entity| {
        interner
            .object_type(entity.type_ref(), rules)
            .map(|object| {
                (
                    object.strength,
                    house_is_human_player(session, houses, entity.owner()),
                )
            })
    }) else {
        return false;
    };
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure {
        return false;
    }
    match control {
        RepairControl::Toggle => entity.building.repairing.on = !entity.building.repairing.on,
        RepairControl::Stop if !entity.building.repairing.on => return true,
        RepairControl::Stop => entity.building.repairing.on = false,
        RepairControl::Start if entity.building.repairing.on => return true,
        RepairControl::Start => entity.building.repairing.on = true,
    }
    let owner = entity.owner();

    let type_id = entity.type_ref();
    let position = entity.position;
    let sound = if entity.building.repairing.on && entity.health.current() == strength {
        rules.general.scold_sound.as_deref()
    } else {
        if entity.building.repairing.on {

            if owner_is_player {
                substrate.flash_building(id, 7, session.binary_frame());
            }
            sounds.emit(SimSoundEvent::Repairing { owner, type_id });
        }
        rules.general.generic_click_sound.as_deref()
    };
    if let Some(sound) = sound {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            Some([owner, owner]),
            &position,
        ));
    }
    true
}

pub(crate) fn engineer_repair(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(strength) = substrate
        .entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.strength)
    else {
        return false;
    };
    let Some(entity) = substrate.entities.get_mut(id) else {
        return false;
    };
    entity.health.set(strength);
    entity.estimated_health.reset(strength);
    if entity.category() != EntityCategory::Structure {
        return true;
    }
    toggle_repair(
        &mut *substrate,
        &*interner,
        session,
        &mut *sounds,
        houses,
        rules,
        id,
        RepairControl::Stop,
    );
    refresh_building_damage_state(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    if let Some(sound) = rules.general.building_repaired_sound.as_deref()
        && let Some(entity) = substrate.entities.get(id)
    {
        let coord =
            crate::sim::movement::ground_pose::object_get_coords(entity, resolved_terrain.as_ref());
        let mut position = entity.position;
        position.put_world_xy([coord.x, coord.y]);
        position.put_z(coord.z);
        sounds.emit(SimSoundEvent::voc_at(rules.sound_name(sound), &position));
    }
    true
}

fn wrench_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    require_damage: bool,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Structure || entity.health.current() == 0 {
        return false;
    }
    let Some(object) = entity_object_type(interner, entity, rules) else {
        return false;
    };
    object.click_repairable
        && object.repairable
        && (!require_damage || entity.health.current() != object.strength)
        && !(object.foundation.dimensions() == (1, 1) && undeploys(rules, object))
}

pub fn player_repair_type_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    wrench_admits(entities, interner, rules, id, false)
}

pub fn can_repair_building(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    wrench_admits(entities, interner, rules, id, true)
}

pub fn buildings_wanting_repair(
    entity_store: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> Vec<u64> {
    let entities = entity_store;
    let step_cost = |id: u64| {
        let entity = entities.get(id)?;
        let object = interner.object_type(entity.type_ref(), rules)?;
        Some(i64::from(repair_step_cost(rules, object)))
    };
    let owned = entities.owned_ids(owner, EntityCategory::Structure);
    let running: i64 = owned
        .iter()
        .filter(|&&id| {
            entities
                .get(id)
                .is_some_and(|entity| entity.building.repairing.on)
        })
        .filter_map(|&id| step_cost(id))
        .sum();
    let mut money = i64::from(available_money(houses, owner)) - running;
    owned
        .iter()
        .copied()
        .filter(|&id| {
            let Some(entity) = entities.get(id) else {
                return false;
            };
            if entity.building.repairing.on
                || entity.constructing_or_selling()
                || !can_repair_building(entity_store, interner, rules, id)
            {
                return false;
            }
            match step_cost(id) {
                Some(cost) if money >= cost => {
                    money -= cost;
                    true
                }
                _ => false,
            }
        })
        .collect()
}

pub fn repair_step_cost(rules: &RuleSet, object: &ObjectType) -> i32 {
    let step = rules.general.repair_step;

    let Some(steps) = object.strength.checked_div(step) else {
        return 1;
    };
    let cost = rules.type_cost(object);

    let share = cost.checked_div(steps).unwrap_or(cost);
    X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(share),
        X87::load_f64(NativeF64Bits::from_bits(
            rules.general.repair_percent.to_bits(),
        )),
    ))
    .max(1)
}

pub fn repair_remaining(
    entity: &crate::sim::game_entity::GameEntity,
    object: &ObjectType,
    rules: &RuleSet,
    frame: u32,
) -> Option<(i32, i32)> {
    let step = rules.general.repair_step;
    let period =
        crate::sim::combat::veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes);
    let missing = object.strength.saturating_sub(entity.health.current());
    if !entity.building.repairing.on || step <= 0 || period <= 0 || missing <= 0 {
        return None;
    }
    let steps = (missing - 1) / step + 1;

    let first = (period - (frame as i32).rem_euclid(period)) % period;
    let frames = first.saturating_add((steps - 1).saturating_mul(period));
    Some((
        frames,
        steps.saturating_mul(repair_step_cost(rules, object)),
    ))
}

pub(crate) fn update_repair_and_power(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let admitted = sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.current_iq() >= rules.general.iq_repair_sell)
        && !entity.constructing_or_selling()
        && can_repair_building(&sim.substrate.entities, &sim.interner, rules, id);
    if admitted {
        if available_money(&sim.houses, owner) < rules.general.credit_reserve {
            low_credit_sale(sim, rules, id, registry, effects);
        } else {
            auto_repair_start(
                &mut sim.substrate,
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.sound_events,
                &mut sim.houses,
                rules,
                id,
            );
        }
    }
    repair_step(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.building_upgrade_art_names,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.houses,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        rules,
        id,
    );
}

fn low_credit_sale(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let Some(house) = sim.houses.get(&entity.owner()) else {
        return;
    };
    if !((sim.session.rule_policy().uses_ai_economy()
        || entity.seldom.ai_sell_repair.ai_sellable())
        && entity.seldom.ai_sell_repair.was_attacked_by_enemy()
        && house.authored_iq() as u32 >= rules.general.iq_sell_back as u32)
    {
        return;
    }
    let tech_level = house.tech_level();
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };
    let yard = object.factory_type() == Some(FactoryType::BuildingType);

    let below_red = matches!(
        entity
            .health
            .compare_ratio(object.strength, rules.general.condition_red),
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
    );
    let roll = sim.scenario_rng.next_range_u32_inclusive(0, 0x32);

    if roll >= tech_level as u32
        || object_has_trigger_tag(&sim.trigger_runtime, id)
        || yard
        || !below_red
    {
        return;
    }
    let _ = sell_back(sim, rules, id, SellOrder::Computer, registry, effects);
}

fn auto_repair_start(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    id: u64,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if house.repair_start_latch() || entity.building.repairing.on {
        return;
    }
    let controlled = house.is_controlled_by_human(session.rule_policy());
    if !(entity.building.has_been_captured.is_set()
        || entity.seldom.ai_sell_repair.ai_repairable()
        || controlled)
    {
        return;
    }
    let delay = house.repair_delay();
    houses
        .get_mut(&owner)
        .expect("the owner was just read")
        .latch_repair_start();
    toggle_repair(
        substrate,
        interner,
        session,
        sounds,
        &*houses,
        rules,
        id,
        RepairControl::Start,
    );
    if controlled {
        return;
    }
    let scaled = |factor: i32| {
        X87::ftol_i32_low_masked(X87::mul(
            X87::load_f64(NativeF64Bits::from_bits(delay.to_bits())),
            X87::load_i32(factor),
        ))
    };
    let (longest, shortest) = (scaled(1800), scaled(225));
    let time_left = rng.next_range_i32_inclusive(shortest, longest);
    let now = session.binary_frame() as i32;
    if let Some(house) = houses.get_mut(&owner) {
        house.arm_repair_latch(now, time_left);
    }
}

fn repair_step(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    id: u64,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if !entity.building.repairing.on {
        return;
    }
    let period =
        crate::sim::combat::veterancy::self_heal_interval_frames(rules.general.repair_rate_minutes);
    let frame = session.binary_frame() as i32;

    if frame.checked_rem(period) != Some(0) {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };

    if rules.general.repair_step == 0 {
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.building.repairing.on = false;
        }
        return;
    }
    let (strength, cost) = (object.strength, repair_step_cost(rules, object));
    let owner = entity.owner();
    if available_money(&*houses, owner) < cost {

        let keeps_repairing = rules.ares_form()
            && !rules.ares_repair_stop_on_insufficient_funds()
            && houses
                .get(&owner)
                .is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));
        if !keeps_repairing && let Some(entity) = substrate.entities.get_mut(id) {
            entity.building.repairing.on = false;
        }
        return;
    }
    spend_money(&mut *houses, owner, cost);
    let step = rules.general.repair_step;
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    entity.health.heal(step);
    entity.estimated_health.add_repair(step);
    if entity.health.current() >= strength {
        entity.health.set(strength);
        entity.estimated_health.reset(strength);
        entity.building.repairing.on = false;
    }
    refresh_building_damage_state(
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        fog,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        expiry_listeners,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        alpha_shapes,
        id,
        rules,
    );
    Simulation::retire_damage_smoke_after_heal(&*interner, &mut *substrate, id, rules);
}

#[cfg(all(test, tests_sim_production))]
mod invalid_rule_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn cost(general: &str) -> i32 {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nRepairPercent=15%\n{general}[BuildingTypes]\n0=B\n[B]\nStrength=5\nCost=100\n"
        )))
        .unwrap();
        repair_step_cost(&rules, rules.object("B").unwrap())
    }

    #[test]
    fn repair_step_cost_survives_zero_divisors() {
        assert_eq!(cost("RepairStep=0\n"), 1);
        assert_eq!(cost("RepairStep=8\n"), 14);
    }

    #[test]
    fn a_zero_repair_period_is_never_due() {
        let (mut sim, mut rules, id) = crate::sim::building_art::slot_test_fixture_with("");
        rules.general.repair_rate_minutes = 0.001;
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.health.set_for_test(50);
        entity.building.repairing.set_for_test(true);
        repair_step(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            id,
        );
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.health.current(), 50);
        assert!(entity.building.repairing.is_on());
    }

    #[test]
    fn repair_remaining_counts_whole_steps_from_the_next_due_frame() {
        let (mut sim, mut rules, id) = crate::sim::building_art::slot_test_fixture_with("");
        rules.general.repair_step = 10;
        let period = crate::sim::combat::veterancy::self_heal_interval_frames(
            rules.general.repair_rate_minutes,
        );
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        let object = sim.interner.object_type(entity.type_ref(), &rules).unwrap();
        entity.health.set_for_test(object.strength - 25);
        let estimate = |entity: &crate::sim::game_entity::GameEntity, frame| {
            repair_remaining(entity, object, &rules, frame)
        };
        assert_eq!(estimate(entity, 0), None, "not repairing");
        entity.building.repairing.set_for_test(true);
        let cost = repair_step_cost(&rules, object);
        assert_eq!(
            estimate(entity, period as u32 - 1),
            Some((1 + 2 * period, 3 * cost))
        );
        entity.health.set_for_test(object.strength);
        assert_eq!(estimate(entity, 0), None, "at Strength");
    }

    #[test]
    fn a_zero_repair_step_switches_the_repair_off_unpaid() {
        let (mut sim, mut rules, id) = crate::sim::building_art::slot_test_fixture_with("");
        rules.general.repair_step = 0;
        let owner = sim.substrate.entities.get(id).unwrap().owner();
        let money = available_money(&sim.houses, owner);
        let entity = sim.substrate.entities.get_mut(id).unwrap();
        entity.health.set_for_test(50);
        entity.building.repairing.set_for_test(true);
        repair_step(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.houses,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            &rules,
            id,
        );
        let entity = sim.substrate.entities.get(id).unwrap();
        assert_eq!(entity.health.current(), 50);
        assert!(!entity.building.repairing.is_on());
        assert_eq!(available_money(&sim.houses, owner), money);
    }
}
