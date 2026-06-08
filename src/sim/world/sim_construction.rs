use std::collections::BTreeMap;

use crate::map::resolved_terrain::RealCellBridgeFlags0x1180;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::pathfinding::terrain_speed;
use crate::sim::production::ProductionState;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::util::forked::Forked;

use super::ChangedLooks;
#[cfg(any(test, feature = "test-support"))]
use super::DEFAULT_SIM_SEED;
use super::FrameChannel;
use super::LoadObjectLifecycle;
use super::NavigationRequests;
use super::ObjectSubstrate;
use super::Simulation;
use super::SyncedWorld;
use super::TypeTechLevels;
use super::disk_laser;
use super::display_layers;
use super::every_frame;
use super::planning;
use crate::sim::anim_class::AnimStore;
use crate::sim::particles::ParticleSystemStore;

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn new() -> Self {
        Self::with_seed(DEFAULT_SIM_SEED)
    }

    pub fn resolve_type_handles(&mut self, rules: &RuleSet) {
        resolve_type_handles(&mut self.interner, &mut self.rule_handles, rules)
    }
}

pub fn resolve_type_handles(
    interner: &mut crate::sim::intern::StringInterner,
    rule_handles_slot: &mut Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
    rules: &RuleSet,
) {
    interner.bind_types(rules);
    *rule_handles_slot = Some(crate::sim::type_handle_table::ResolvedRuleHandles::resolve(
        rules,
        &mut *interner,
    ));
    if !rules.general.move_flash.name.is_empty() {
        interner.intern(&rules.general.move_flash.name);
    }
}

impl Simulation {

    pub fn intern_rule_type_ids(&mut self, rules: &RuleSet) {
        intern_rule_type_ids(&mut self.interner, rules)
    }
}

pub fn intern_rule_type_ids(interner: &mut crate::sim::intern::StringInterner, rules: &RuleSet) {
    for id in rules
        .infantry_ids
        .iter()
        .chain(&rules.vehicle_ids)
        .chain(&rules.aircraft_ids)
        .chain(&rules.building_ids)
        .chain(&rules.super_weapon_order)
    {
        interner.intern(id);
    }
}

impl Simulation {

    pub fn resolve_rule_animation_lists(&mut self, rules: &RuleSet) {
        resolve_rule_animation_lists(
            &mut self.interner,
            &mut self.bridge_explosions,
            &mut self.metallic_debris,
            rules,
        )
    }
}

pub fn resolve_rule_animation_lists(
    interner: &mut crate::sim::intern::StringInterner,
    bridge_explosions: &mut Vec<InternedId>,
    metallic_debris: &mut Vec<InternedId>,
    rules: &RuleSet,
) {
    *bridge_explosions = rules
        .bridge_rules
        .explosions
        .iter()
        .map(|name| interner.intern(name))
        .collect();
    *metallic_debris = rules
        .general
        .metallic_debris
        .iter()
        .map(|name| interner.intern(name))
        .collect();
}

impl Simulation {

    pub fn rule_handles(&self) -> crate::sim::type_handle_table::ResolvedRuleHandles {
        rule_handles(&self.rule_handles)
    }
}

pub fn rule_handles(
    rule_handles_slot: &Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
) -> crate::sim::type_handle_table::ResolvedRuleHandles {
    rule_handles_slot.expect(
        "Simulation::resolve_type_handles must run at sim init \
         before combat reads warhead handles",
    )
}

impl Simulation {

    pub(crate) fn resolved_rule_handles(
        &self,
    ) -> Option<crate::sim::type_handle_table::ResolvedRuleHandles> {
        *self.rule_handles
    }

    #[inline]
    pub fn object_type<'r>(
        &self,
        type_ref: InternedId,
        rules: &'r RuleSet,
    ) -> Option<&'r ObjectType> {
        self.interner.object_type(type_ref, rules)
    }

    pub fn with_seed(seed: u64) -> Self {
        Self::synthetic(
            seed,
            &crate::sim::scenario_session::ScenarioDescriptor::default(),
        )
    }

    pub fn synthetic(seed: u64, desc: &crate::sim::scenario_session::ScenarioDescriptor) -> Self {
        let mut session = ScenarioSession::from_descriptor(desc);
        session.record_random_seed(seed);
        let mut simulation = Self::construct(session);
        *simulation.native_unique_ids =
            Some(crate::sim::native_identity::NativeUniqueIdCursor::for_synthetic_simulation());
        *simulation.state_hash_interval = None;
        simulation
    }

    pub fn from_descriptor(desc: &crate::sim::scenario_session::ScenarioDescriptor) -> Self {
        Self::construct(ScenarioSession::from_descriptor(desc))
    }

    pub(super) fn construct(session: ScenarioSession) -> Self {
        let seed = session.seed();
        let mut out = Self {
            movement_pass_cache: Default::default(),
            reveal_viewers: Default::default(),
            civilian_house_memo: Default::default(),
            expiry_listeners: Default::default(),
            path_batch: Forked::new(None),
            idle_sleep: Default::default(),
            scan_batch: Forked::new(None),
            effect_anims: Default::default(),
            turn_streams: Default::default(),
            interner: Forked::new(crate::sim::intern::StringInterner::new()),
            type_tech_levels: Forked::new(TypeTechLevels::default()),
            rule_handles: Forked::new(None),
            production: Forked::new(ProductionState::default()),
            terrain_objects: Default::default(),
            ore_growth_config: Forked::new(crate::sim::ore_growth::OreGrowthConfig::disabled()),
            ore_growth_state: Forked::new(crate::sim::ore_growth::OreGrowthState::new(0, 0)),
            session: Forked::new(session),
            debug_tools: Default::default(),
            frame_profiling: Forked::new(false),
            frame_profile: Default::default(),
            object_placement_scope_depth: Forked::new(0),
            buildup_bypass: Forked::new(false),
            reflected_warhead: Default::default(),
            ares_made_up_rules: Forked::new(None),
            scenario_rng: Forked::new(SimRng::new(seed)),
            main_rng: Forked::new(SimRng::new(seed)),
            mapgen_rng: Forked::new(SimRng::new(0)),
            native_unique_ids: Forked::new(None),
            authored_tiberium_value_total: Forked::new(None),
            post_load_particle_system_constructed: Default::default(),
            native_map_tubes: Forked::new(crate::map::tubes::NativeMapTubes::default()),
            load_objects: Forked::new(LoadObjectLifecycle::default()),
            fog: Forked::new(FogState::default()),
            house_alliances: Default::default(),
            substrate: ObjectSubstrate::new(),
            lifecycle_outputs: Forked::new(FrameChannel::default()),
            unit_voice_visit_interest: Default::default(),
            mission_spawned_entities: Forked::new(false),
            navigation_requests: Forked::new(NavigationRequests::default()),
            ownership_changed_since_output: Forked::new(false),
            frame_overlay_updates: Forked::new(Vec::new()),
            frame_overlay_removals: Forked::new(Vec::new()),
            terminal_score_snapshot: Default::default(),
            lifecycle_test_events: Default::default(),
            receiver_fixture: Default::default(),
            trigger_effects: Forked::new(FrameChannel::default()),
            revision: Forked::new(0),
            frame_step_trace: Default::default(),
            house_ai_activation_order_test_trace: Default::default(),
            sound_events: Forked::new(FrameChannel::default()),
            lighting_sources: Forked::new(crate::sim::light_sources::LightingSources::default()),
            fire_events: Forked::new(FrameChannel::default()),
            combat_light_requests: Forked::new(FrameChannel::default()),
            screen_shake_updates: Forked::new(FrameChannel::default()),
            projectiles: Forked::new(crate::sim::projectile::ProjectileStore::new()),
            warhead_anim_runtime: Default::default(),
            waves: Forked::new(crate::sim::wave::WaveStore::new()),
            active_wave_links: Forked::new(Default::default()),
            object_custom_sounds: Forked::new(BTreeMap::new()),
            bale_events: Default::default(),
            bunker_wall_events: Default::default(),
            team_script_vm: Forked::new(TeamScriptVm::default()),
            houses: Forked::new(crate::sim::houses::Houses::default()),
            zone_grid: Forked::new(None),
            path_grid: Forked::new(None),
            structure_navigation_cells: Forked::new(Default::default()),
            resolved_terrain: Forked::new(None),
            shared_cell_dummy: Forked::new(SharedCellDummy::fresh()),
            native_local_cell_cursor: Forked::new(None),
            native_allocated_cell_cursor: Forked::new(None),
            real_cell_bridge_flags_0x1180: Forked::new(RealCellBridgeFlags0x1180::default()),
            dynamic_terrain_cells: Default::default(),
            ice_cracks: Forked::new(Vec::new()),
            terrain_dent: Forked::new(None),
            bridge_state: Forked::new(None),
            pending_bridge_collapses: Default::default(),
            overlay_grid: Forked::new(None),
            crate_authority: Forked::new(crate::sim::crates::CrateAuthority::default()),
            smudge_grid: Forked::new(None),
            radiation: Forked::new(crate::sim::radiation::RadiationState::default()),
            bombs: Forked::new(crate::sim::bomb::BombList::default()),
            kamikaze: Forked::new(crate::sim::kamikaze::KamikazeTracker::default()),
            disk_lasers: Forked::new(disk_laser::DiskLasers::default()),
            playfield_bounds: Forked::new(None),
            playfield_size_height: Forked::new(None),
            playfield_revision: Forked::new(0),
            bridge_explosions: Forked::new(Vec::new()),
            metallic_debris: Forked::new(Vec::new()),
            dirty_cells: Default::default(),
            power_states: Default::default(),
            building_upgrade_art_names: Default::default(),
            voxel_type_damage: Default::default(),
            super_weapons: Default::default(),
            lightning_storm: Default::default(),
            psychic_dominator: Default::default(),
            unit_deliveries: Default::default(),
            ares_chrono_warps: Default::default(),
            ares_firestorm: Default::default(),
            ares_tunnels: Default::default(),
            ion_blasts: Forked::new(Default::default()),
            alpha_shapes: Default::default(),
            terrain_speed_config: Forked::new(terrain_speed::TerrainSpeedConfig::default()),
            input_delay_ticks: Forked::new(u64::from(
                crate::util::config::default_input_delay_ticks(),
            )),
            quit_requested: Forked::new(false),
            executed_exit_owner: Forked::new(None),
            departed_senders: Forked::new(Vec::new()),
            connection_lost: Forked::new(false),
            frame_sync_checksum: Forked::new(None),
            state_hash_interval: every_frame(),
            pending_commands: Default::default(),
            local_commands: Default::default(),
            jol_local_orders: Default::default(),
            dispatch_reserved_slots: Default::default(),
            frame_command_admissions: Forked::new(Vec::new()),
            frame_continuation: Forked::new(None),
            planning: Forked::new(planning::PlanningState::default()),
            replaying_recorded_commands: Forked::new(false),
            trigger_runtime: Forked::new(TriggerRuntime::default()),
        };
        debug_assert_eq!(out.scenario_rng.state(), out.main_rng.state());

        *out.fog = FogState::new(out.session.map_width(), out.session.map_height());
        out
    }

    pub(crate) fn bridge_rng(&mut self) -> &mut SimRng {
        &mut self.scenario_rng
    }

    #[cfg(test)]
    pub(crate) fn particle_rng(&mut self) -> &mut SimRng {
        particle_rng(&mut self.substrate.particle_systems, &mut self.scenario_rng)
    }
}

pub(crate) fn particle_rng<'w>(
    particle_systems: &'w mut ParticleSystemStore,
    rng: &'w mut SimRng,
) -> &'w mut SimRng {
    particle_stream(particle_systems, rng)
}

pub(crate) fn particle_stream<'w>(
    particle_systems: &'w mut ParticleSystemStore,
    rng: &'w mut SimRng,
) -> &'w mut SimRng {
    if particle_systems.presenting() {
        particle_systems.presented_rng()
    } else {
        &mut *rng
    }
}

impl Simulation {
    pub(crate) fn superweapon_rng(&mut self) -> &mut SimRng {
        &mut self.scenario_rng
    }

    pub fn clone_scenario_rng(&self) -> SimRng {
        clone_scenario_rng(&self.scenario_rng)
    }
}

pub fn clone_scenario_rng(rng: &SimRng) -> SimRng {
    (*rng).clone()
}

impl Simulation {

    pub fn occupancy(&self) -> &OccupancyGrid {
        &self.substrate.occupancy
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn occupancy_mut(&mut self) -> &mut OccupancyGrid {
        &mut self.substrate.occupancy
    }

    pub fn entities(&self) -> &EntityStore {
        &self.substrate.entities
    }

    pub fn take_looks(&mut self) -> ChangedLooks {
        take_looks(&mut self.substrate.entities, &mut self.substrate.anims)
    }
}

pub fn take_looks(entities: &mut EntityStore, anims: &mut AnimStore) -> ChangedLooks {
    ChangedLooks {
        entities: entities.take_looks(),
        anims: anims.take_looks(),
    }
}

impl Simulation {

    pub fn presentation_copy(
        &mut self,
        viewer: Option<InternedId>,
        reuse: Option<Simulation>,
    ) -> Simulation {

        let mut fog = std::mem::take(&mut *self.fog);
        let entities = std::mem::replace(&mut *self.substrate.entities, EntityStore::detached());

        let trigger_runtime = std::mem::replace(
            &mut *self.trigger_runtime,
            crate::sim::trigger_runtime::TriggerRuntime::detached(),
        );
        let expiry_listeners = std::mem::replace(
            &mut *self.expiry_listeners,
            super::expiry_listeners::ExpiryListeners::detached(),
        );
        let zone_grid = self.zone_grid.take();
        let path_grid = self.path_grid.take();
        let team_script_vm = std::mem::take(&mut *self.team_script_vm);
        let movement_pass_cache = std::mem::take(&mut *self.movement_pass_cache);
        let reveal_viewers = std::mem::take(&mut *self.reveal_viewers);

        let base_reservations = std::mem::take(&mut *self.substrate.base_reservations);
        let structure_navigation_cells = std::mem::take(&mut *self.structure_navigation_cells);

        let spatial_threats: Vec<_> = self
            .houses
            .values_mut()
            .map(HouseState::take_spatial_threat)
            .collect();

        let houses = std::mem::take(&mut *self.houses);
        let production = std::mem::take(&mut *self.production);
        let logic = std::mem::take(&mut *self.substrate.logic);
        let display = std::mem::take(&mut *self.substrate.display);
        let voxel_anims = std::mem::take(&mut *self.substrate.voxel_anims);
        let spotlights = std::mem::take(&mut *self.substrate.spotlights);
        let particle_systems = std::mem::take(&mut *self.substrate.particle_systems);
        let pending_delete = std::mem::take(&mut *self.substrate.pending_delete);
        #[cfg(any(test, feature = "test-support"))]
        let test_recorders = (
            std::mem::take(&mut *self.lifecycle_test_events),
            std::mem::take(&mut *self.frame_step_trace),
            std::mem::take(&mut *self.house_ai_activation_order_test_trace),
        );

        let mut synced = SyncedWorld::take(
            &mut self.substrate.occupancy,
            &mut self.substrate.raw_cell_occupation,
            &mut self.substrate.hidden_occupation,
            &mut self.substrate.air_slots,
            &mut self.interner,
            &mut self.terrain_objects,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
        );
        let (mut theirs, old_fog) = reuse.map_or_else(Default::default, |mut old| {
            let theirs = SyncedWorld::take(
                &mut old.substrate.occupancy,
                &mut old.substrate.raw_cell_occupation,
                &mut old.substrate.hidden_occupation,
                &mut old.substrate.air_slots,
                &mut old.interner,
                &mut old.terrain_objects,
                &mut old.resolved_terrain,
                &mut old.overlay_grid,
                &mut old.smudge_grid,
            );
            let old_fog = std::mem::take(&mut *old.fog);
            crate::sim::parallel::drop_on_pool(old);
            (theirs, old_fog)
        });

        let anims = std::mem::take(&mut *self.substrate.anims);
        let mut copy = None;
        let mut fog_copy = None;
        let mut anims_copy = None;
        let mut houses_copy = None;
        let mut production_copy = None;
        let mut logic_copy = None;
        let mut display_copy = None;
        let mut voxel_copy = None;
        let mut spotlights_copy = None;
        let mut particle_copy = None;
        let mut pending_copy = None;
        let this = &*self;
        let fog_ref = &mut fog;
        let anims_ref = &anims;
        let houses_ref = &houses;
        let production_ref = &production;
        let logic_ref = &logic;
        let display_ref = &display;
        let voxel_ref = &voxel_anims;
        let spotlights_ref = &spotlights;
        let particle_ref = &particle_systems;
        let pending_ref = &pending_delete;

        crate::sim::parallel::alongside(
            || synced.sync_into(&mut theirs),
            || {
                crate::sim::parallel::alongside(
                    || {
                        houses_copy = Some(houses_ref.presentation_copy());
                        production_copy = Some(production_ref.clone());
                        logic_copy = Some(logic_ref.clone());
                        display_copy = Some(display_ref.clone());
                        voxel_copy = Some(voxel_ref.clone());
                        spotlights_copy = Some(spotlights_ref.clone());
                        particle_copy = Some(particle_ref.clone());
                        pending_copy = Some(pending_ref.clone());
                    },
                    || {
                        crate::sim::parallel::alongside(
                            || {
                                fog_copy = Some(fog_ref.presentation_copy(viewer, old_fog));
                                anims_copy = Some(anims_ref.clone());
                            },
                            || copy = Some(this.clone()),
                        )
                    },
                )
            },
        );

        *self.houses = houses;
        for (house, grid) in self.houses.values_mut().zip(spatial_threats) {
            house.restore_spatial_threat(grid);
        }
        let mut copy = copy.expect("cloned beside the syncs");
        let fog_copy = fog_copy.expect("fog copied beside the clone");
        *self.production = production;
        *self.substrate.logic = logic;
        *self.substrate.display = display;
        *self.substrate.voxel_anims = voxel_anims;
        *self.substrate.spotlights = spotlights;
        *self.substrate.particle_systems = particle_systems;
        *self.substrate.pending_delete = pending_delete;
        synced.put(
            &mut self.substrate.occupancy,
            &mut self.substrate.raw_cell_occupation,
            &mut self.substrate.hidden_occupation,
            &mut self.substrate.air_slots,
            &mut self.interner,
            &mut self.terrain_objects,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
        );
        *copy.houses = houses_copy.expect("houses cloned beside the rest");
        *copy.production = production_copy.expect("production cloned beside the rest");
        *copy.substrate.logic = logic_copy.expect("logic order cloned beside the rest");
        *copy.substrate.display = display_copy.expect("display layers cloned beside the rest");
        *copy.substrate.voxel_anims = voxel_copy.expect("voxel anims cloned beside the rest");
        *copy.substrate.spotlights = spotlights_copy.expect("spotlights cloned beside the rest");
        *copy.substrate.particle_systems =
            particle_copy.expect("particle systems cloned beside the rest");
        *copy.substrate.pending_delete =
            pending_copy.expect("pending deletes cloned beside the rest");
        {
            let sim = &mut copy;
            theirs.put(
                &mut sim.substrate.occupancy,
                &mut sim.substrate.raw_cell_occupation,
                &mut sim.substrate.hidden_occupation,
                &mut sim.substrate.air_slots,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &mut sim.resolved_terrain,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
            );
        }
        *copy.fog = fog_copy;
        *copy.substrate.anims = anims_copy.expect("anims cloned beside the rest");
        *copy.house_alliances = self
            .house_alliances
            .detached(&self.interner, &copy.interner);
        *copy.shared_cell_dummy = copy.shared_cell_dummy.fork_query_identity();
        *self.fog = fog;
        *self.substrate.anims = anims;
        *self.substrate.entities = entities;
        *self.trigger_runtime = trigger_runtime;
        *self.expiry_listeners = expiry_listeners;
        *self.zone_grid = zone_grid;
        *self.path_grid = path_grid;
        *self.team_script_vm = team_script_vm;
        *self.movement_pass_cache = movement_pass_cache;
        *self.reveal_viewers = reveal_viewers;
        *self.substrate.base_reservations = base_reservations;
        *self.structure_navigation_cells = structure_navigation_cells;
        #[cfg(any(test, feature = "test-support"))]
        {
            (
                *self.lifecycle_test_events,
                *self.frame_step_trace,
                *self.house_ai_activation_order_test_trace,
            ) = test_recorders;
        }
        copy
    }

    pub fn terrain_objects(&self) -> &crate::sim::terrain_object::TerrainObjectStore {
        &self.terrain_objects
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn terrain_objects_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::terrain_object::TerrainObjectStore {
        &mut self.terrain_objects
    }

    pub fn logic_order(&self) -> &[u64] {
        self.substrate.logic.as_slice()
    }

    pub fn display_layers(&self) -> &display_layers::DisplayLayers {
        &self.substrate.display
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entities_mut_for_test(&mut self) -> &mut EntityStore {
        &mut self.substrate.entities
    }

    #[cfg(test)]
    pub(crate) fn ground_occupation_bits_for_test(&self, rx: u16, ry: u16) -> u8 {
        self.substrate.raw_cell_occupation.ground_bits(rx, ry)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn entity_mut_for_test(
        &mut self,
        stable_id: u64,
    ) -> Option<&mut crate::sim::game_entity::GameEntity> {
        self.substrate.entities.get_mut(stable_id)
    }
}

pub(in crate::sim) fn entities_mut_and_interner<'w>(
    entities: &'w mut EntityStore,
    interner: &'w crate::sim::intern::StringInterner,
) -> (&'w mut EntityStore, &'w crate::sim::intern::StringInterner) {
    (&mut *entities, interner)
}

impl Simulation {

    #[inline]
    pub fn resolve(&self, id: crate::sim::intern::InternedId) -> &str {
        self.interner.resolve(id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mark_radar_terrain_dirty_for_test(
        &mut self,
        cells: impl IntoIterator<Item = (u16, u16)>,
    ) {
        mark_radar_terrain_dirty_for_test(&mut self.dirty_cells, cells)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn mark_radar_terrain_dirty_for_test(
    dirty_cells: &mut crate::sim::dirty_cells::DirtyCells,
    cells: impl IntoIterator<Item = (u16, u16)>,
) {
    dirty_cells.mark_radar(cells);
}
