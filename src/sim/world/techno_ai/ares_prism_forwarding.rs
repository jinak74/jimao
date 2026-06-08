use super::{
    ACTIVE_ANIM_SLOT, DelayedFire, ObjectAiCtx, SPECIAL_ANIM_SLOT, fire_error_at, is_elite,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ares_prism_forwarding::PrismForwardingRules;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_art::building_has_anim;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::requested_damage_state;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::combat::BuildingShot;
use crate::sim::combat::combat_weapon::{self, WeaponSlot};
use crate::sim::combat::fire_coord;
use crate::sim::combat::fire_error::FireError;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::powered_by::ares_is_powered;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::LifecycleOutput;
use crate::sim::world::gap_generator::building_operational_state;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{ObjectSubstrate, Simulation};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresPrismForwarding {

    senders: Vec<u64>,

    support_target: Option<u64>,

    charge_delay: i32,

    damage_reserve: i32,

    modifier_reserve: i64,
}

impl AresPrismForwarding {

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if *self != Self::default() {
            std::hash::Hash::hash(b"ares-prism-forwarding-v1", hasher);
            std::hash::Hash::hash(self, hasher);
        }
    }

    #[cfg(test)]
    pub(crate) fn senders(&self) -> &[u64] {
        &self.senders
    }

    #[cfg(test)]
    pub(crate) fn support_target(&self) -> Option<u64> {
        self.support_target
    }

    #[cfg(test)]
    pub(crate) fn charge_delay(&self) -> i32 {
        self.charge_delay
    }

    #[cfg(test)]
    pub(crate) fn set_modifier_reserve_for_test(&mut self, reserve: i32) {
        self.modifier_reserve = i64::from(reserve);
    }
}

fn tower_type<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &'r RuleSet,
    id: u64,
) -> Option<(&'r ObjectType, &'r PrismForwardingRules)> {
    let entity = entities.get(id)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let object = interner.object_type(entity.type_ref(), rules)?;
    Some((object, object.building_type_ext().prism_forwarding()))
}

fn delayed_fire_delay(rules: &RuleSet, object: &ObjectType) -> i32 {
    rules
        .art()
        .resolve_metadata_entry(&object.id, &object.image)
        .map_or(0, |art| art.delayed_fire_delay)
}

fn location(entities: &EntityStore, id: u64) -> Option<[i32; 3]> {
    let entity = entities.get(id)?;
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    Some([coord.x, coord.y, coord.z])
}

fn distance(from: [i32; 3], to: [i32; 3]) -> i32 {
    let squared = (0..3)
        .map(|axis| {
            let delta = f64::from(to[axis].wrapping_sub(from[axis]));
            delta * delta
        })
        .fold(0.0, |sum, square| sum + square);
    squared.sqrt() as i32
}

fn weapon0_flh(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
) -> Option<ProjectileCoord> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    Some(
        fire_coord::fire_coordinate(
            entities,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            &fire_coord::FireSource::of_entity(entity),
            object,
            0,
            (entity.seldom.weapon_burst.index() & 1) as u8,
            crate::rules::flh::Flh::default(),
        )
        .coord,
    )
}

fn sender_at(entities: &EntityStore, id: u64, index: usize) -> Option<u64> {
    entities
        .get(id)
        .and_then(|entity| entity.seldom.ares.ares_prism.senders.get(index).copied())
}

fn remove_sender(entities: &mut EntityStore, tower: u64, sender: u64) {
    if let Some(entity) = entities.get_mut(tower)
        && let Some(index) = entity
            .seldom
            .ares
            .ares_prism
            .senders
            .iter()
            .position(|&id| id == sender)
    {
        entity.seldom.ares.ares_prism.senders.remove(index);
    }
}

fn set_support_target(entities: &mut EntityStore, id: u64, target: Option<u64>) {
    let Some(current) = entities
        .get(id)
        .map(|entity| entity.seldom.ares.ares_prism.support_target)
    else {
        return;
    };
    if current == target {
        return;
    }
    if let Some(old) = current {
        remove_sender(entities, old, id);
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.ares.ares_prism.support_target = target;
    }
    if let Some(new) = target
        && let Some(entity) = entities.get_mut(new)
        && !entity.seldom.ares.ares_prism.senders.contains(&id)
    {
        entity.seldom.ares.ares_prism.senders.push(id);
    }
}

fn remove_all_senders(entities: &mut EntityStore, id: u64) {
    let count = entities
        .get(id)
        .map_or(0, |entity| entity.seldom.ares.ares_prism.senders.len());
    for index in (0..count).rev() {
        let Some(sender) = sender_at(entities, id, index) else {
            continue;
        };
        let Some(target) = entities
            .get(sender)
            .and_then(|entity| entity.seldom.ares.ares_prism.support_target)
        else {
            continue;
        };
        remove_sender(entities, target, sender);
        if let Some(entity) = entities.get_mut(sender) {
            entity.seldom.ares.ares_prism.support_target = None;
        }
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.ares.ares_prism.senders.clear();
    }
}

fn remove_from_network(entities: &mut EntityStore, id: u64, cease: bool) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    if entity.category() != EntityCategory::Structure {
        return;
    }
    if entity.seldom.ares.ares_prism.charge_delay != 0 || cease {
        entity.seldom.ares.ares_prism.charge_delay = 0;
        entity.seldom.ares.ares_prism.modifier_reserve = 0;
        entity.seldom.ares.ares_prism.damage_reserve = 0;
        entity.building.pending_building_fire.pending = None;
    }
    set_support_target(entities, id, None);
    let count = entities
        .get(id)
        .map_or(0, |entity| entity.seldom.ares.ares_prism.senders.len());
    for index in (0..count).rev() {
        if let Some(sender) = sender_at(entities, id, index) {
            remove_from_network(entities, sender, false);
        }
    }
}

impl ObjectSubstrate {

    pub(crate) fn ares_prism_remove_from_network(&mut self, id: u64, cease: bool) {
        remove_from_network(&mut self.entities, id, cease);
    }

    pub(super) fn ares_prism_shot_multiplier(&self, id: u64) -> i32 {
        let reserve = self
            .entities
            .get(id)
            .map_or(0, |entity| entity.seldom.ares.ares_prism.modifier_reserve);
        let product = (reserve as f64 + 100.0) * 256.0;
        let scaled = if (-2_147_483_648.0..2_147_483_648.0).contains(&product) {
            product as i32
        } else {
            i32::MIN
        };
        scaled / 100
    }
}

pub(crate) fn ares_prism_shot_damage_add(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> i32 {
    let Some((_, prism)) = tower_type(entities, interner, rules, id) else {
        return 0;
    };
    let reserve = entities
        .get(id)
        .map_or(0, |entity| entity.seldom.ares.ares_prism.damage_reserve);
    prism.damage_add().wrapping_add(reserve)
}

pub(crate) fn ares_prism_breaks_support(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some((_, prism)) = tower_type(entities, interner, rules, id) else {
        return false;
    };
    prism.can_attack()
        && prism.break_support()
        && entities.get(id).is_some_and(|entity| {
            matches!(
                entity
                    .building
                    .pending_building_fire
                    .pending()
                    .map(|pending| pending.fire()),
                Some(DelayedFire::SupportBeam { .. })
            )
        })
}

pub(crate) fn ares_prism_change_owner(
    entity_store: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    id: u64,
    new_owner: crate::sim::intern::InternedId,
    rules: &RuleSet,
) -> bool {
    if let Some((_, prism)) = tower_type(&*entity_store, interner, rules, id)
        && prism.to_allies()
    {
        let entities = &*entity_store;
        let Some(first) = entities
            .get(id)
            .and_then(|entity| entity.seldom.ares.ares_prism.support_target)
        else {
            return false;
        };
        let allied = |tower: u64| {
            entities.get(tower).is_some_and(|tower| {
                combat_weapon::is_ally_by_object(
                    Some(alliances),
                    interner,
                    new_owner,
                    tower.owner(),
                )
            })
        };
        if allied(first) {

            let mut last = first;
            for _ in 0..entities.building_registry_len() {
                match entities
                    .get(last)
                    .and_then(|entity| entity.seldom.ares.ares_prism.support_target)
                {
                    Some(next) => last = next,
                    None => break,
                }
            }
            if allied(last) {
                return false;
            }
        }
    }
    remove_from_network(&mut *entity_store, id, false);
    true
}

pub(super) fn mission_attack_prism(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    object: &ObjectType,
) -> bool {
    if !object.building_type_ext().prism_forwarding().can_attack() {
        return false;
    }
    let Some(entity) = sim.substrate.entities.get(id) else {
        return true;
    };
    let slot = if object.weapon_at(1).is_some() && entity.building.tesla_charge.is_overpowered() {
        WeaponSlot::Secondary
    } else {
        WeaponSlot::Primary
    };
    match entity
        .building
        .pending_building_fire
        .pending()
        .map(|pending| pending.fire())
    {
        None => {
            let delay = delayed_fire_delay(rules, object);
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                entity
                    .building
                    .pending_building_fire
                    .arm(delay, DelayedFire::Weapon(slot));
                entity.seldom.ares.ares_prism.modifier_reserve = 0;
                entity.seldom.ares.ares_prism.damage_reserve = 0;
            }
            let mut longest_chain = 0;
            let mut network_size = 0;
            let mut stage = 0;
            while acquire_slaves_multi_stage(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.power_states,
                sim.session.binary_frame(),
                rules,
                id,
                id,
                stage,
                0,
                &mut network_size,
                &mut longest_chain,
            ) != 0
            {
                stage += 1;
            }
            set_charge_delay(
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
                longest_chain,
            );
        }
        Some(DelayedFire::SupportBeam { .. }) => {
            if let Some(entity) = sim.substrate.entities.get_mut(id) {
                if let Some(pending) = entity.building.pending_building_fire.pending.as_mut() {
                    pending.fire = DelayedFire::Weapon(slot);
                }
                entity.seldom.ares.ares_prism.modifier_reserve = 0;
                entity.seldom.ares.ares_prism.damage_reserve = 0;
            }
            set_support_target(&mut sim.substrate.entities, id, None);
        }
        Some(DelayedFire::Weapon(_)) => {}
    }
    true
}

fn acquire_slaves_multi_stage(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    rules: &RuleSet,
    master: u64,
    target: u64,
    stage: i32,
    chain: i32,
    network_size: &mut i32,
    longest_chain: &mut i32,
) -> i32 {
    if stage == 0 {
        return acquire_slaves_single_stage(
            entities,
            interner,
            terrain_objects,
            alliances,
            houses,
            terrain,
            power_states,
            binary_frame,
            rules,
            master,
            target,
            chain + 1,
            network_size,
            longest_chain,
        );
    }
    let mut count = 0i32;
    let mut index = 0;
    while let Some(sender) = sender_at(&*entities, target, index) {
        count = count.wrapping_add(acquire_slaves_multi_stage(
            entities,
            interner,
            terrain_objects,
            alliances,
            houses,
            terrain,
            power_states,
            binary_frame,
            rules,
            master,
            sender,
            stage - 1,
            chain + 1,
            network_size,
            longest_chain,
        ));
        index += 1;
    }
    count
}

fn acquire_slaves_single_stage(
    entity_store: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &PowerStates,
    binary_frame: u32,
    rules: &RuleSet,
    master: u64,
    target: u64,
    chain: i32,
    network_size: &mut i32,
    longest_chain: &mut i32,
) -> i32 {
    let support_max = rules.general.prism_support.max;
    let (Some((_, master_prism)), Some((_, target_prism))) = (
        tower_type(&*entity_store, interner, rules, master),
        tower_type(&*entity_store, interner, rules, target),
    ) else {
        return 0;
    };
    let max_feeds = target_prism.max_feeds(support_max);
    let max_network_size = master_prism.max_network_size(support_max);
    let max_chain_length = master_prism.max_chain_length();
    if max_feeds == 0
        || (max_chain_length >= 0 && max_chain_length < chain)
        || (max_network_size >= 0 && max_network_size <= *network_size)
    {
        return 0;
    }
    let Some(origin) = location(&*entity_store, target) else {
        return 0;
    };

    let entities = &*entity_store;
    let mut eligible: Vec<(u64, i32)> = (0..entities.building_registry_len())
        .filter_map(|index| entities.building_registry_at(index))
        .filter(|&slave| {
            validate_support_tower(
                &*entity_store,
                interner,
                alliances,
                houses,
                power_states,
                binary_frame,
                rules,
                master,
                target,
                slave,
            )
        })
        .filter_map(|slave| Some((slave, distance(origin, location(&*entity_store, slave)?))))
        .collect();
    eligible.sort_by_key(|&(_, distance)| distance);
    let mut feeds = 0i32;
    for (slave, _) in eligible {
        if max_feeds >= 0 && feeds >= max_feeds {
            break;
        }
        if max_network_size >= 0 && *network_size >= max_network_size {
            break;
        }
        feeds += 1;
        *network_size = network_size.wrapping_add(1);
        let Some(to) = weapon0_flh(
            &*entity_store,
            interner,
            terrain_objects,
            terrain,
            binary_frame,
            rules,
            target,
        ) else {
            continue;
        };
        let delay = tower_type(&*entity_store, interner, rules, slave)
            .map_or(0, |(object, _)| delayed_fire_delay(rules, object));
        if let Some(entity) = entity_store.get_mut(slave) {
            entity
                .building
                .pending_building_fire
                .arm(delay, DelayedFire::SupportBeam { to });
        }
        set_support_target(&mut *entity_store, slave, Some(target));
    }
    if feeds != 0 && chain > *longest_chain {
        *longest_chain += 1;
    }
    feeds
}

fn validate_support_tower(
    entity_store: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    power_states: &PowerStates,
    binary_frame: u32,
    rules: &RuleSet,
    master: u64,
    target: u64,
    slave: u64,
) -> bool {
    let entities = entity_store;
    let Some(entity) = entities.get(slave) else {
        return false;
    };
    if !entity.lifecycle.object_alive() {
        return false;
    }
    let Some((object, prism)) = tower_type(entity_store, interner, rules, slave) else {
        return false;
    };
    if !prism.can_forward() {
        return false;
    }
    let now = binary_frame as i32;
    let mission = entity.mission.effective();
    let busy = [
        MissionType::Attack,
        MissionType::Construction,
        MissionType::Selling,
    ]
    .into_iter()
    .any(|busy| mission == MissionId::from_known(busy));

    let reload = entity.ammo_reload_timer();
    let reloading =
        reload.start_frame() != crate::sim::timer::PAUSED_START_FRAME && reload.remaining(now) != 0;
    if reloading
        || slave == target
        || entity.building.pending_building_fire.remaining_ticks() >= 1
        || entity.drain.draining_me().is_some()
        || entity.is_warped_out()
        || busy
        || !ares_is_powered(entity_store, interner, houses, slave, rules)
        || !ares_is_operated(entity_store, interner, slave, rules)
        || building_operational_state(
            entity_store,
            interner,
            power_states,
            binary_frame,
            slave,
            rules,
        ) != Some(true)
    {
        return false;
    }
    let (Some(target_entity), Some(master_entity)) = (entities.get(target), entities.get(master))
    else {
        return false;
    };
    let Some(target_object) = interner.object_type(target_entity.type_ref(), rules) else {
        return false;
    };
    if !prism.targets(&target_object.id) {
        return false;
    }
    let (slave_house, target_house, master_house) =
        (entity.owner(), target_entity.owner(), master_entity.owner());
    let allied =
        |other| combat_weapon::is_ally_by_object(Some(alliances), interner, slave_house, other);
    if !((slave_house == target_house && slave_house == master_house)
        || (prism.to_allies() && allied(target_house) && allied(master_house)))
    {
        return false;
    }
    let (Some(from), Some(to)) = (
        location(entity_store, target),
        location(entity_store, slave),
    ) else {
        return false;
    };
    let distance = distance(from, to);
    let weapon = |index: i32| {
        usize::try_from(index)
            .ok()
            .and_then(|index| object.weapon_at(index))
            .and_then(|name| rules.weapon(name))
    };
    let mut support_range = 0;
    if let Some(support) = weapon(prism.support_weapon_index(is_elite(entity))) {
        if distance < support.minimum_range_leptons {
            return false;
        }
        support_range = support.range_leptons;
    }
    if support_range == 0
        && let Some(primary) = weapon(0)
    {
        support_range = primary.range_leptons.wrapping_add(256);
    }
    support_range < 0 || distance <= support_range
}

fn set_charge_delay(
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
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    master: u64,
    longest_chain: i32,
) {

    let len = usize::try_from(longest_chain.wrapping_add(1)).unwrap_or(0);
    let mut charge = vec![0i32; len];
    let mut fire = vec![0i32; len];
    for end in (0..=longest_chain).rev() {
        charge_delay_get(
            &substrate.entities,
            &*interner,
            rules,
            master,
            0,
            end,
            longest_chain,
            &mut charge,
            &mut fire,
        );
    }
    charge_delay_set(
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
        rules,
        master,
        0,
        &charge,
        &fire,
        longest_chain,
    );
}

fn charge_delay_get(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    tower: u64,
    chain: i32,
    end: i32,
    longest_chain: i32,
    charge: &mut [i32],
    fire: &mut [i32],
) {
    if chain != end {
        let senders = entities
            .get(tower)
            .map_or(&[][..], |entity| &entity.seldom.ares.ares_prism.senders);
        for &sender in senders {
            charge_delay_get(
                entities,
                interner,
                rules,
                sender,
                chain + 1,
                end,
                longest_chain,
                charge,
                fire,
            );
        }
        return;
    }
    let link = chain as usize;
    if chain != longest_chain {
        let delay = tower_type(entities, interner, rules, tower)
            .map_or(1, |(_, prism)| prism.charge_delay())
            .wrapping_add(charge[link + 1]);
        if charge[link] < delay {
            charge[link] = delay;
        }
    }
    let countdown = entities.get(tower).map_or(0, |entity| {
        entity.building.pending_building_fire.remaining_ticks()
    });
    if fire[link] < countdown {
        fire[link] = countdown;
    }
}

fn charge_delay_set(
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
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    tower: u64,
    chain: i32,
    charge: &[i32],
    fire: &[i32],
    longest_chain: i32,
) {
    let link = usize::try_from(chain).ok();
    let (Some(&link_charge), Some(&link_fire)) = (
        link.and_then(|link| charge.get(link)),
        link.and_then(|link| fire.get(link)),
    ) else {
        return;
    };
    let Some(entity) = substrate.entities.get_mut(tower) else {
        return;
    };
    let delay = link_charge
        .wrapping_add(link_fire)
        .wrapping_sub(entity.building.pending_building_fire.remaining_ticks());
    entity.seldom.ares.ares_prism.charge_delay = delay;
    entity.building.prism_support_count.count = longest_chain.wrapping_sub(chain);
    if delay == 0 {
        start_charge_anim(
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
            tower,
            rules,
        );
    }

    let mut index = 0;
    while let Some(sender) = sender_at(&substrate.entities, tower, index) {
        charge_delay_set(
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
            rules,
            sender,
            chain + 1,
            charge,
            fire,
            longest_chain,
        );
        index += 1;
    }
}

fn start_charge_anim(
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
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    if !building_has_anim(
        &substrate.entities,
        &*interner,
        building_upgrade_art_names,
        id,
        SPECIAL_ANIM_SLOT,
        rules,
    ) {
        return;
    }
    clear_building_anim_slot(
        &mut *substrate,
        &mut *terrain_objects,
        &mut *fog,
        &mut *sounds,
        &mut *projectiles,
        &mut *waves,
        &mut *expiry_listeners,
        smudge_grid_slot.as_ref(),
        &mut *alpha_shapes,
        id,
        ACTIVE_ANIM_SLOT,
    );
    let Some((entity, object)) = substrate
        .entities
        .get(id)
        .and_then(|entity| Some((entity, interner.object_type(entity.type_ref(), rules)?)))
    else {
        return;
    };
    let damaged = requested_damage_state(
        entity.health,
        object.strength,
        rules.general.condition_yellow,
    );
    let garrisoned = !entity.passenger_role().occupants().is_empty();
    let _ = set_building_anim_slot(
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
        SPECIAL_ANIM_SLOT,
        damaged,
        garrisoned,
        0,
        rules,
    );
}

pub(super) fn update_prism(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    ctx: &mut ObjectAiCtx<'_>,
    bridge_state_changed: &mut bool,
) {
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return;
    };
    if entity.building.pending_building_fire.pending().is_none() {
        return;
    }
    if entity.seldom.ares.ares_prism.charge_delay >= 1 {
        entity.seldom.ares.ares_prism.charge_delay -= 1;
        if entity.seldom.ares.ares_prism.charge_delay < 1 {
            start_charge_anim(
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
                &mut sim.expiry_listeners,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &sim.power_states,
                &mut sim.alpha_shapes,
                id,
                rules,
            );
        }
        return;
    }
    let Some(fire) = entity.building.pending_building_fire.count_down() else {
        return;
    };
    let support_target = entity.seldom.ares.ares_prism.support_target;
    match fire {
        DelayedFire::SupportBeam { to } => {
            if let Some(target) = support_target
                && sim.substrate.entities.contains(target)
            {
                let (modifier, damage_add) =
                    tower_type(&sim.substrate.entities, &sim.interner, rules, id).map_or(
                        (0, 0),
                        |(_, prism)| {
                            (
                                prism.support_modifier(rules.prism_support_modifier()),
                                prism.damage_add(),
                            )
                        },
                    );
                let entities = &mut sim.substrate.entities;
                let (own_modifier, own_damage) = entities.get(id).map_or((0, 0), |entity| {
                    (
                        entity.seldom.ares.ares_prism.modifier_reserve,
                        entity.seldom.ares.ares_prism.damage_reserve,
                    )
                });
                if let Some(target) = entities.get_mut(target) {
                    let reserve = &mut target.seldom.ares.ares_prism;
                    reserve.modifier_reserve = i64::from(modifier)
                        .wrapping_add(own_modifier)
                        .wrapping_add(reserve.modifier_reserve);
                    reserve.damage_reserve = reserve
                        .damage_reserve
                        .wrapping_add(damage_add.wrapping_add(own_damage));
                }
                fire_laser(
                    &mut sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.lifecycle_outputs,
                    &mut sim.sound_events,
                    sim.resolved_terrain.as_ref(),
                    rules,
                    id,
                    to,
                );
            }
        }
        DelayedFire::Weapon(slot) => {
            let weapon = match slot {
                WeaponSlot::Primary => 0,
                WeaponSlot::Secondary => 1,
            };
            if let Some(target) = sim
                .substrate
                .entities
                .get(id)
                .and_then(|entity| entity.attack_target.target())
                && fire_error_at(
                    &sim.substrate.occupancy,
                    &sim.substrate.entities,
                    &sim.substrate.voxel_anims,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &sim.active_wave_links,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    &sim.power_states,
                    rules,
                    id,
                    Some(target),
                    weapon,
                    true,
                ) == FireError::Ok
            {
                *bridge_state_changed |= sim
                    .commit_fire_visit(
                        crate::sim::combat::world_fire::FireVisit::Building {
                            id,
                            shot: BuildingShot::Delayed { slot, target },
                        },
                        rules,
                        ctx.overlay_registry,
                        &mut ctx.effects,
                    )
                    .bridge_state_changed;
            }
        }
    }
    let entities = &mut sim.substrate.entities;
    if let Some(entity) = entities.get_mut(id) {
        entity.seldom.ares.ares_prism.modifier_reserve = 0;
        entity.seldom.ares.ares_prism.damage_reserve = 0;
    }
    remove_all_senders(entities, id);
    if let Some(entity) = entities.get_mut(id) {
        entity.building.prism_support_count.count = 0;
    }
    set_support_target(entities, id, None);
}

fn fire_laser(
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    lifecycle_outputs: &mut FrameChannel<LifecycleOutput>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
    to: ProjectileCoord,
) {
    let Some((object, prism)) = tower_type(&*entities, interner, rules, id) else {
        return;
    };
    let Some(entity) = entities.get(id) else {
        return;
    };
    let owner = entity.owner();
    let supporting = entity.building.prism_support_count.count();
    let weapon = usize::try_from(prism.support_weapon_index(is_elite(entity)))
        .ok()
        .and_then(|index| object.weapon_at(index))
        .and_then(|name| rules.weapon(name));
    let Some(from) = crate::sim::combat::laser::support_source(
        &*entities,
        interner,
        terrain_objects,
        terrain,
        session.binary_frame(),
        rules,
        id,
    ) else {
        return;
    };
    if weapon.is_none_or(|weapon| weapon.is_laser) {
        crate::sim::combat::laser::support_beam(
            session,
            lifecycle_outputs,
            rules,
            owner,
            from,
            to,
            weapon,
            supporting,
            prism.intensity(),
        );
    }
    let rearm = match weapon {
        Some(weapon) => {
            let count = weapon.report_count();
            if count > 0 {
                let pick = rng.next_range_i32_inclusive(0, count - 1);
                if let Some(report) = usize::try_from(pick)
                    .ok()
                    .and_then(|pick| weapon.report_item(pick))
                {
                    sounds.emit(crate::sim::world::SimSoundEvent::voc_at_world_coord(
                        rules.sound_name(report),
                        crate::sim::anim_class::AnimWorldCoord {
                            x: from.x,
                            y: from.y,
                            z: from.z,
                        },
                    ));
                }
            }
            weapon.rof
        }
        None => rules.general.prism_support.delay,
    };
    let now = session.binary_frame() as i32;
    if let Some(entity) = entities.get_mut(id) {
        entity.start_prism_support_downtime(now, rearm);
        entity.building.prism_support_count.count = 0;
    }
}
