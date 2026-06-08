#[cfg(any(test, feature = "test-support"))]
use std::sync::Arc;

use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::intern::InternedId;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::pathfinding::PathGrid;
use crate::sim::production;
use crate::sim::vision;

use super::FrameEffects;
#[cfg(any(test, feature = "test-support"))]
use super::HouseAiActivationOrderTestEvent;
use super::SimSoundEvent;
use super::Simulation;
use super::WAKE_DRAW_FLAGS;
use super::wake_anchor_for;
use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::DiscoveryFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::HouseAiActivationOrderTestTrace;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::shroud_refresh::refresh_sight_sources;
use crate::sim::world::shroud_refresh::reset_shroud_for_owner;
use crate::sim::world::shroud_refresh::reveal_map_for_owner;
use crate::sim::world::sim_house_ownership::building_services_require_discovery;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_map_services::trace_house_ai_activation_order;

impl Simulation {
    pub(crate) fn default_vision_range_for_category(category: EntityCategory) -> u16 {
        match category {
            EntityCategory::Infantry => 5,
            EntityCategory::Unit => 6,
            EntityCategory::Aircraft => 8,
            EntityCategory::Structure => 7,
        }
    }
}

fn house_has_spy_sat_provider(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> bool {
    let selling =
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Selling);
    let house = &houses[&owner];
    let require_discovery = building_services_require_discovery(session, house);
    for &stable_id in house.base_projection().buildings() {
        let Some(entity) = entities.get(stable_id) else {
            continue;
        };
        let coarse_candidate = !entity.lifecycle.in_limbo()
            && entity.lifecycle.cell_marked()
            && (!require_discovery || entity.seldom.discovery.discovered_by_current_house())
            && entity.mission.current() != selling
            && entity.mission.queued() != selling
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.spy_sat);
        if !coarse_candidate {
            continue;
        }

        if rules.ares() && (entity.seldom.ares.radar_jam.is_jammed() || entity.emp_remaining() > 0)
        {
            continue;
        }

        return !entity.is_warped_out();
    }
    false
}

pub(super) fn assess_house_spy_sat(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    owner: InternedId,
    rules: &RuleSet,
) {
    power_states.house_mut(owner).skip_radar_recheck();
    let active = house_has_spy_sat_provider(
        &substrate.entities,
        interner,
        session,
        &*houses,
        owner,
        rules,
    );
    if houses[&owner].spy_sat_active() != active {

        if active {
            reveal_map_for_owner(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                native_allocated_cell_cursor_slot,
                dirty_cells,
                power_states,
                triggers,
                owner,
                rules,
            );
        } else {
            reset_shroud_for_owner(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                session,
                fog,
                alliances,
                houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                native_allocated_cell_cursor_slot,
                dirty_cells,
                power_states,
                triggers,
                owner,
                rules,
            );
        }
        if let Some(house) = houses.get_mut(&owner) {
            house.record_spy_sat(active);

            if session.current_house() == Some(owner) {
                let sound = if active {
                    &rules.general.spy_sat_activation_sound
                } else {
                    &rules.general.spy_sat_deactivation_sound
                };
                if let Some(sound_id) = sound {
                    sounds.emit(SimSoundEvent::VocCentered {
                        sound_id: rules.sound_name(sound_id),
                    });
                }
            }
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn reconcile_active_vision_structures(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    rules: &RuleSet,
) {
    for owner in houses.order().to_vec() {
        assess_house_spy_sat(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            triggers,
            owner,
            rules,
        );
    }
}

pub(super) fn update_house_anger_and_activation(
    session: &ScenarioSession,
    house_ai_activation_order_test_trace: &mut HouseAiActivationOrderTestTrace,
    houses: &mut Houses,
    owner: InternedId,
    rules: &RuleSet,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = house_ai_activation_order_test_trace;
    let current_frame = session.binary_frame() as i32;
    let policy = session.rule_policy();
    let iq_production = Some(rules.general.iq_production);
    let represented = houses.contains_key(&owner);
    if let Some((house, house_order)) = houses.get_mut_with_order(&owner) {
        house.decay_anger_scores(house_order, current_frame);
    }
    if represented {
        #[cfg(any(test, feature = "test-support"))]
        trace_house_ai_activation_order(
            house_ai_activation_order_test_trace,
            HouseAiActivationOrderTestEvent::HouseAngerDecay(owner),
        );
        if let Some(iq_production) = iq_production {
            houses
                .get_mut(&owner)
                .expect("represented House remains registered during its update")
                .update_ai_activation(policy, iq_production);
            #[cfg(any(test, feature = "test-support"))]
            trace_house_ai_activation_order(
                house_ai_activation_order_test_trace,
                HouseAiActivationOrderTestEvent::HouseActivation(owner),
            );
        }
    }
}

pub(super) fn refresh_fog(
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    discovery_follow_ups: &mut DiscoveryFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &mut RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    terrain: Option<&ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    config: &vision::VisionConfig,
    rules: &RuleSet,
) {
    refresh_sight_sources(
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
        config,
        rules,
    );

    if session.tick() == 1 {
        log::info!(
            "Fog grid: {}x{}, {} owners",
            fog.width(),
            fog.height(),
            fog.by_owner().len()
        );
        for (owner, vis) in fog.by_owner().iter() {
            let total = vis.width() as u32 * vis.height() as u32;
            let visible_count = vis.cells_raw().iter().filter(|c| **c & 0x02 != 0).count();
            let revealed_count = vis.cells_raw().iter().filter(|c| **c & 0x01 != 0).count();
            log::info!(
                "  Owner '{}': {}/{} visible, {}/{} revealed",
                owner,
                visible_count,
                total,
                revealed_count,
                total
            );
        }
        use std::collections::BTreeMap as DiagMap;
        let mut entity_stats: DiagMap<String, (u32, u16, u16, u16, u16)> = DiagMap::new();
        for entity in entities.values() {
            let entry = entity_stats
                .entry(interner.resolve(entity.owner()).to_string())
                .or_insert((0, u16::MAX, u16::MAX, 0, 0));
            entry.0 += 1;
            entry.1 = entry.1.min(entity.position.rx());
            entry.2 = entry.2.min(entity.position.ry());
            entry.3 = entry.3.max(entity.position.rx());
            entry.4 = entry.4.max(entity.position.ry());
        }
        for (owner, (count, min_rx, min_ry, max_rx, max_ry)) in &entity_stats {
            log::info!(
                "  Entities '{}': {} units, rx={}..{}, ry={}..{}",
                owner,
                count,
                min_rx,
                max_rx,
                min_ry,
                max_ry
            );
        }
    }
}

pub(crate) fn announce_super_weapon_building_complete(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    super_weapons: &SuperWeapons,
    stable_id: u64,
    rules: &RuleSet,
) {
    let Some(building) = entities
        .get(stable_id)
        .filter(|e| e.category() == EntityCategory::Structure && !e.death.is_dying())
    else {
        return;
    };
    let owner = building.owner();
    let sw_type = if rules.ares() {
        crate::sim::superweapon::first_available_building_super(
            entities,
            &*interner,
            session,
            houses,
            super_weapons,
            rules,
            building,
        )
        .map(|instance| instance.type_id())
    } else {
        interner
            .object_type(building.type_ref(), rules)
            .and_then(|obj| obj.super_weapon.as_deref())
            .map(|section| interner.intern(section))
    };
    let Some(sw_type) = sw_type else {
        return;
    };
    sounds.emit(SimSoundEvent::SuperWeaponDetected { owner, sw_type });
}

impl Simulation {

    pub(crate) fn visit_building_down(
        &mut self,
        sid: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::building_construction::PackUpFrame;
        let now = self.session.binary_frame() as i32;
        let visit = {
            let Some(entity) = self.substrate.entities.get(sid) else {
                return;
            };

            if !entity.building_down()
                || entity.mission.current().known()
                    != Some(crate::sim::mission::MissionType::Selling)
                || entity.ai_frozen()
                || !entity.is_ai_alive()
                || entity.lifecycle.in_limbo()
            {
                return;
            }
            let Some(entity) = self.substrate.entities.get_mut(sid) else {
                return;
            };
            let mut status = entity.mission.handler_state();
            let visit = entity.advance_building_down(&mut status);
            entity.mission.set_handler_state(status);
            entity.mission.write_dispatch_epilogue(now, 1);
            visit
        };

        production::toggle_repair(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &mut self.sound_events,
            &self.houses,
            rules,
            sid,
            production::RepairControl::Stop,
        );
        let spawned = match visit {
            PackUpFrame::StageZero => {
                production::sell_stage_zero(self, rules, sid, effects);
                false
            }
            PackUpFrame::StageOne => {
                production::sell_stage_one(self, rules, overlay_registry, sid, effects)
            }
            PackUpFrame::Complete => {
                production::sell_complete(self, rules, overlay_registry, sid, effects)
            }
            PackUpFrame::Waiting => false,
        };
        if spawned {
            *self.mission_spawned_entities = true;
        }
    }
}

pub(crate) fn spawn_wakes_for_frame(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    tube_turns: &std::collections::BTreeSet<u64>,
) {
    if !session.binary_frame().is_multiple_of(10) && !session.binary_frame().is_multiple_of(8) {
        return;
    }
    let binary_frame = session.binary_frame();
    let terrain = resolved_terrain.as_ref();
    let rules_context = crate::sim::movement::SpeedRules::new(rules, &*interner, houses);
    let wake_positions: Vec<crate::sim::anim_class::AnimWorldCoord> = substrate
        .entities
        .values()
        .filter_map(|entity| {

            if tube_turns.contains(&entity.stable_id()) {
                return None;
            }
            let underwater = interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.underwater);
            wake_anchor_for(entity, rules_context, underwater, terrain, binary_frame)
        })
        .collect();
    if wake_positions.is_empty() {
        return;
    }

    let wake_name = interner.intern(&rules.general.wake.name);
    for world in wake_positions {
        let (rx, ry, sub_x, sub_y, level) = world.to_cell_sub_z();
        let descriptor = AnimClassSpawnDescriptor {
            loop_count: 1,
            draw_flags: WAKE_DRAW_FLAGS,
            ..AnimClassSpawnDescriptor::new(wake_name, rx, ry, sub_x, sub_y, level)
        };
        if let Err(error) = spawn_anim_at_world(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            descriptor,
            world,
        ) {
            log::debug!(
                "wake [{}] did not construct: {error}",
                rules.general.wake.name
            );
        }
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_fixture_path_grid(&mut self, path_grid: Option<&PathGrid>) {
        install_fixture_path_grid(&mut self.path_grid, path_grid)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn install_fixture_path_grid(
    path_grid_slot: &mut Option<std::sync::Arc<crate::sim::pathfinding::PathGrid>>,
    path_grid: Option<&PathGrid>,
) {
    if path_grid_slot.as_deref().is_none()
        && let Some(grid) = path_grid
    {
        *path_grid_slot = Some(Arc::new(grid.clone()));
    }
}

impl Simulation {

    pub fn hash_state_every(&mut self, frames: std::num::NonZeroU64) {
        hash_state_every(&mut self.state_hash_interval, frames)
    }
}

pub fn hash_state_every(
    state_hash_interval_slot: &mut Option<std::num::NonZeroU64>,
    frames: std::num::NonZeroU64,
) {
    *state_hash_interval_slot = Some(frames);
}

impl Simulation {

    pub fn next_frame_hashes_state(&self) -> bool {
        next_frame_hashes_state(&self.state_hash_interval, self.session.tick())
    }
}

pub fn next_frame_hashes_state(
    state_hash_interval_slot: &Option<std::num::NonZeroU64>,
    tick: u64,
) -> bool {
    state_hash_interval_slot
        .is_some_and(|frames| tick.saturating_add(1).is_multiple_of(frames.get()))
}

impl Simulation {

    pub fn set_frame_profiling(&mut self, enabled: bool) {
        set_frame_profiling(&mut self.frame_profiling, &mut self.frame_profile, enabled)
    }
}

pub fn set_frame_profiling(
    frame_profiling: &mut bool,
    frame_profile: &mut crate::sim::frame_profile::FrameProfile,
    enabled: bool,
) {
    if *frame_profiling != enabled {
        frame_profile.reset();
        *frame_profiling = enabled;
    }
}

impl Simulation {
    pub fn frame_profile(&self) -> &crate::sim::frame_profile::FrameProfile {
        &self.frame_profile
    }

    #[cfg(feature = "telemetry")]
    pub fn reset_frame_profile(&mut self) {
        reset_frame_profile(&mut self.frame_profile)
    }
}

#[cfg(feature = "telemetry")]
pub fn reset_frame_profile(frame_profile: &mut crate::sim::frame_profile::FrameProfile) {
    frame_profile.reset();
}

impl Simulation {

    pub fn prepare_unit_voice_visits(&mut self, owners: std::collections::BTreeSet<u64>) {
        prepare_unit_voice_visits(&mut self.unit_voice_visit_interest, owners)
    }
}

pub fn prepare_unit_voice_visits(
    unit_voice_visit_interest: &mut std::collections::BTreeSet<u64>,
    owners: std::collections::BTreeSet<u64>,
) {
    *unit_voice_visit_interest = owners;
}

pub(super) fn record_unit_voice_visit(
    unit_voice_visit_interest: &std::collections::BTreeSet<u64>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    owner: u64,
) {
    if unit_voice_visit_interest.contains(&owner) {
        sounds.emit(SimSoundEvent::UnitVoiceVisit { owner });
    }
}

pub(crate) fn move_unit_voice(
    unit_voice_visit_interest: &mut std::collections::BTreeSet<u64>,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    from: u64,
    to: u64,
) {
    if unit_voice_visit_interest.remove(&from) {
        unit_voice_visit_interest.insert(to);
    }
    sounds.emit(SimSoundEvent::UnitVoiceMoved { from, to });
}
