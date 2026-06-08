use std::collections::BTreeSet;
use std::sync::Arc;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::release_object_sight_with_context;
use crate::sim::world::sight_reveal_config;
use crate::sim::world::update_object_sight_with_context;
use crate::sim::world::{FrameEffects, SimSoundEvent, UninitContext};
use crate::util::native_x87::{MaskedX87Chop53 as X, NativeF32Bits, NativeF64Bits};

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Limpets(Option<Box<Attached>>);

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct Attached {

    houses: BTreeSet<InternedId>,

    speed_factor: NativeF32Bits,
}

impl Limpets {

    pub(crate) fn is_attached(&self) -> bool {
        self.0.is_some()
    }

    pub(crate) fn attached_by(&self, house: InternedId) -> bool {
        self.0
            .as_ref()
            .is_some_and(|attached| attached.houses.contains(&house))
    }

    fn with_viewers(
        &self,
        clients: &[InternedId],
        viewers: Arc<[InternedId]>,
    ) -> Arc<[InternedId]> {
        let Some(attached) = &self.0 else {
            return viewers;
        };
        let mut joined = viewers.to_vec();
        joined.extend(
            clients
                .iter()
                .copied()
                .filter(|client| attached.houses.contains(client) && !viewers.contains(client)),
        );
        if joined.len() == viewers.len() {
            return viewers;
        }
        joined.sort_unstable();
        joined.dedup();
        joined.into()
    }

    fn attach(&mut self, house: InternedId, limpet_factor: i32) {
        let speed_factor = speed_factor(limpet_factor);
        match &mut self.0 {
            Some(attached) => {
                attached.houses.insert(house);
                attached.speed_factor = speed_factor;
            }
            None => {
                self.0 = Some(Box::new(Attached {
                    houses: BTreeSet::from([house]),
                    speed_factor,
                }));
            }
        }
    }

    fn clear(&mut self) {
        self.0 = None;
    }
}

pub(crate) fn seen_through_by(entity: &GameEntity, house: InternedId) -> bool {
    entity.foot_speed.limpeted() && entity.seldom.limpets.attached_by(house)
}

pub(crate) fn sight_viewers(
    entity: &GameEntity,
    clients: &[InternedId],
    viewers: Arc<[InternedId]>,
) -> Arc<[InternedId]> {
    if !entity.foot_speed.limpeted() {
        return viewers;
    }
    entity.seldom.limpets.with_viewers(clients, viewers)
}

pub(crate) fn carry(from: &GameEntity, to: &mut GameEntity) {
    to.seldom.limpets = from.seldom.limpets.clone();
    to.foot_speed.sync_limpets(&to.seldom.limpets);
}

pub(crate) fn speed_factor(limpet_factor: i32) -> NativeF32Bits {
    if limpet_factor > 100 {
        return NativeF32Bits::POSITIVE_ZERO;
    }

    let remaining = (100 - i64::from(limpet_factor)) as f64;
    X::store_f32_masked_chop(X::mul(
        X::load_f64(NativeF64Bits::from_bits(remaining.to_bits())),
        X::load_f64(NativeF64Bits::from_bits(0.01_f64.to_bits())),
    ))
}

pub(crate) fn max_speed(entity: &GameEntity, type_speed: i32) -> i32 {
    if !entity.foot_speed.limpeted() {
        return type_speed;
    }
    match &entity.seldom.limpets.0 {
        Some(attached) if entity.category() == crate::map::entities::EntityCategory::Unit => {
            X::ftol_i32_low_masked(X::mul(
                X::load_i32(type_speed),
                X::load_f32(attached.speed_factor),
            ))
        }
        _ => type_speed,
    }
}

pub(crate) fn limpet_fire_at(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entity_store: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
    firer: u64,
    target: u64,
    weapon: &WeaponType,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(limpet_factor) = rules
        .weapon_warhead(weapon)
        .map(|warhead| warhead.limpet_factor)
        .filter(|&factor| factor != 0)
    else {
        return false;
    };
    let entities = &*entity_store;
    let (Some(firer_entity), Some(target_entity)) = (entities.get(firer), entities.get(target))
    else {
        return false;
    };
    let house = firer_entity.owner();
    if target_entity.seldom.limpets.attached_by(house) {
        return true;
    }
    let sequence = firer_entity.techno_ctor_random_word();
    change_limpets(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        &mut *entity_store,
        &mut *discovery_follow_ups,
        interner,
        session,
        &mut *fog,
        alliances,
        &mut *houses,
        reveal_viewers,
        path_grid_slot,
        terrain,
        &mut *dirty_cells,
        &mut *power_states,
        triggers,
        target,
        rules,
        effects,
        |limpets| {
            limpets.attach(house, limpet_factor);
        },
    );
    if let Some(report) = super::combat::world_fire::per_shot_report(weapon, false, sequence) {
        sounds.emit(SimSoundEvent::VocCentered {
            sound_id: rules.sound_name(report),
        });
    }
    call_follow_ups.push(crate::sim::world::CallFollowUp::Teardown(
        crate::sim::world::Teardown::UnInit {
            id: firer,
            effects: true,
        },
    ));
    true
}

pub(crate) fn clear_limpets(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if entities
        .get(id)
        .is_some_and(|entity| entity.foot_speed.limpeted())
    {
        change_limpets(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            id,
            rules,
            effects,
            Limpets::clear,
        );
    }
}

pub(crate) fn wrap_drone_stage(
    entities: &mut EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.native_stage().value() < 10
        || entity.category() != crate::map::entities::EntityCategory::Unit
        || !interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.is_limpet_drone)
    {
        return;
    }
    if let Some(entity) = entities.get_mut(id) {
        entity.set_native_stage_value(0);
    }
}

fn change_limpets(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
    change: impl FnOnce(&mut Limpets),
) {
    let config = sight_reveal_config(playfield_bounds, playfield_size_height, &*houses, rules);
    let sees = entities
        .get(id)
        .is_some_and(|entity| crate::sim::vision::holds_sight(entity, &config));
    let mut context = UninitContext::new(rules).with_effects(effects);
    if sees {
        release_object_sight_with_context(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            id,
            context.reborrow(),
        );
    }
    if let Some(entity) = entities.get_mut(id) {
        change(&mut entity.seldom.limpets);
        entity.foot_speed.sync_limpets(&entity.seldom.limpets);
    }
    if sees {
        update_object_sight_with_context(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            occupancy,
            entities,
            discovery_follow_ups,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            terrain,
            dirty_cells,
            power_states,
            triggers,
            id,
            0,
            None,
            context,
        );
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "limpet_tests.rs"]
mod tests;
