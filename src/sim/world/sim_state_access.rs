use std::collections::BTreeMap;

#[cfg(any(test, feature = "test-support"))]
use crate::map::houses::HouseAllianceMap;
use crate::map::resolved_terrain::RealCellBridgeFlags0x1180;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SavedCellLandValues;
use crate::map::resolved_terrain::SharedCellDummy;
#[cfg(any(test, feature = "test-support"))]
use crate::rules::ruleset::RuleSet;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::native_identity::NativeUniqueIdCursor;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::overlay_grid::recalc_overlay_passability;
use crate::sim::pathfinding::terrain_speed;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerState;
use crate::sim::production::ProductionState;
use crate::sim::rng::MainRng;
use crate::sim::rng::SimRng;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::scenario_session::ScenarioPauseChange;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;

#[cfg(any(test, feature = "test-support"))]
use super::DeferredDeleteQueue;
#[cfg(any(test, feature = "test-support"))]
use super::ObjectSubstrate;
use super::SimFireEvent;
use super::SimSoundEvent;
use super::Simulation;
use super::SimulationRngState;
use super::SimulationRngViews;
use super::SnapshotProcessState;
#[cfg(any(test, feature = "test-support"))]
use super::display_layers;
use crate::rules::sound_ini::SoundReference;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::movement::movement_tick::MovementPassCache;
use crate::sim::occupancy::RawCellOccupationGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::snapshot::retains_snapshot_continuation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::ice::CrackedIce;

impl Simulation {

    pub fn rng_views(&self) -> SimulationRngViews<'_> {
        rng_views(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
    }
}

pub fn rng_views<'w>(
    rng: &'w SimRng,
    main_rng: &'w SimRng,
    mapgen_rng: &'w SimRng,
) -> SimulationRngViews<'w> {
    SimulationRngViews {
        scenario: rng.logical_view(),
        main: main_rng.logical_state(),
        mapgen: mapgen_rng.logical_view(),
    }
}

impl Simulation {

    pub fn parity_digest(&self) -> crate::sim::parity_digest::ParityDigest {
        parity_digest(
            &self.substrate.entities,
            &self.scenario_rng,
            &self.main_rng,
            &self.mapgen_rng,
            &self.houses,
            self.session.tick(),
        )
    }
}

pub fn parity_digest(
    entities: &EntityStore,
    rng: &SimRng,
    main_rng: &SimRng,
    mapgen_rng: &SimRng,
    houses: &crate::sim::houses::Houses,
    tick: u64,
) -> crate::sim::parity_digest::ParityDigest {
    let views = rng_views(rng, main_rng, mapgen_rng);
    crate::sim::parity_digest::ParityDigest::capture(
        tick,
        &*entities,
        houses,
        views.main.index_a,
        views.main.index_b,
        views.scenario.index_a,
        views.scenario.index_b,
    )
}

impl Simulation {

    pub fn rng_state(&self) -> SimulationRngState {
        rng_state(&self.scenario_rng, &self.main_rng, &self.mapgen_rng)
    }
}

pub fn rng_state(rng: &SimRng, main_rng: &SimRng, mapgen_rng: &SimRng) -> SimulationRngState {
    SimulationRngState {
        scenario: rng.logical_state(),
        main: main_rng.logical_state(),
        mapgen: mapgen_rng.logical_state(),
    }
}

pub(crate) fn restore_snapshot_process_state(
    raw_occupation: &mut RawCellOccupationGrid,
    session: &mut ScenarioSession,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    process: SnapshotProcessState<'_>,
    retain_continuation: bool,
) {
    match process {
        SnapshotProcessState::Live(live) => {
            if !retain_continuation {
                session.record_random_seed(live.session.seed());
                *mapgen_rng = (*live.mapgen_rng).clone();
                raw_occupation.retain_process_dummy_from(&live.substrate.raw_cell_occupation);
            }
            *main_rng = (*live.main_rng).clone();
            bind_shared_cell_dummy(
                resolved_terrain,
                shared_cell_dummy,
                live.effective_shared_cell_dummy(),
            );
        }
        SnapshotProcessState::Cold(main) => {
            if !retain_continuation {
                session.record_random_seed(0);
                *mapgen_rng = SimRng::new(0);
            }
            *main_rng = main.checkpoint();
        }
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn retain_process_state_for_load(
    raw_occupation: &mut RawCellOccupationGrid,
    session: &mut ScenarioSession,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    process: SnapshotProcessState<'_>,
) {
    let retain_continuation = retains_snapshot_continuation(session);
    restore_snapshot_process_state(
        raw_occupation,
        session,
        main_rng,
        mapgen_rng,
        resolved_terrain,
        shared_cell_dummy,
        process,
        retain_continuation,
    );
}

pub fn restore_replay_startup(
    session_owner: &mut ScenarioSession,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    houses: &crate::sim::houses::Houses,
    session: crate::sim::scenario_session::ScenarioSession,
    scenario: SimRng,
    main: SimRng,
    mapgen: SimRng,
) -> Result<(), String> {
    if session_owner.tick() != 0
        || session_owner.binary_frame() != 0
        || session.tick() != 0
        || session.binary_frame() != 0
    {
        return Err("replay startup must precede the first ordinary frame".into());
    }
    if !session_owner.started() {
        return Err("replay startup requires the completed loader's started publication".into());
    }
    if session.seed() != session_owner.seed() || session.map_name() != session_owner.map_name() {
        return Err("replay startup seed/map differs from its constructed world".into());
    }
    if !scenario.valid_checkpoint() || !main.valid_checkpoint() || !mapgen.valid_checkpoint() {
        return Err("invalid replay RNG checkpoint".into());
    }
    if session
        .current_house()
        .is_some_and(|owner| !houses.contains_key(&owner))
    {
        return Err("replay startup House is absent from the constructed world".into());
    }
    *session_owner = session;

    session_owner.publish_started();
    *rng = scenario;
    *main_rng = main;
    *mapgen_rng = mapgen;
    Ok(())
}

impl Simulation {

    pub fn initialize_random_number_system(&mut self, seed: u32) {
        initialize_random_number_system(
            &mut self.session,
            &mut self.scenario_rng,
            &mut self.main_rng,
            seed,
        )
    }
}

pub fn initialize_random_number_system(
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    main_rng: &mut SimRng,
    seed: u32,
) {
    session.record_random_seed(u64::from(seed));
    *rng = SimRng::new(u64::from(seed));
    *main_rng = SimRng::new(u64::from(seed));
}

pub(crate) fn reconstruct_cellclass_dummy_for_map_resize(
    raw_occupation: &mut RawCellOccupationGrid,
    base_reservations: &mut crate::sim::cell_rect::CellReservationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    triggers: &mut TriggerRuntime,
) {
    effective_shared_cell_dummy(terrain, shared_cell_dummy).reconstruct_for_map_resize();
    triggers.reconstruct_dummy_for_map_resize();
    base_reservations.reconstruct_dummy_for_map_resize();
    raw_occupation.reconstruct_dummy_for_map_resize();
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn retain_player_load_process_for_test(&mut self, process: SnapshotProcessState<'_>) {
        retain_player_load_process_for_test(
            &mut self.substrate.raw_cell_occupation,
            &mut self.session,
            &mut self.main_rng,
            &mut self.mapgen_rng,
            &mut self.resolved_terrain,
            &mut self.shared_cell_dummy,
            process,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn retain_player_load_process_for_test(
    raw_occupation: &mut RawCellOccupationGrid,
    session: &mut ScenarioSession,
    main_rng: &mut SimRng,
    mapgen_rng: &mut SimRng,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    process: SnapshotProcessState<'_>,
) {
    retain_process_state_for_load(
        raw_occupation,
        session,
        main_rng,
        mapgen_rng,
        resolved_terrain,
        shared_cell_dummy,
        process,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn reconstruct_map_dummy_for_test(&mut self) {
        reconstruct_map_dummy_for_test(
            &mut self.substrate.raw_cell_occupation,
            &mut self.substrate.base_reservations,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            &mut self.trigger_runtime,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn reconstruct_map_dummy_for_test(
    raw_occupation: &mut RawCellOccupationGrid,
    base_reservations: &mut crate::sim::cell_rect::CellReservationGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    triggers: &mut TriggerRuntime,
) {
    reconstruct_cellclass_dummy_for_map_resize(
        raw_occupation,
        base_reservations,
        terrain,
        shared_cell_dummy,
        triggers,
    );
}

impl Simulation {

    pub fn bind_shared_cell_dummy(&mut self, shared_cell_dummy: SharedCellDummy) {
        bind_shared_cell_dummy(
            &mut self.resolved_terrain,
            &mut self.shared_cell_dummy,
            shared_cell_dummy,
        )
    }
}

pub fn bind_shared_cell_dummy(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy_owner: &mut SharedCellDummy,
    shared_cell_dummy: SharedCellDummy,
) {
    *shared_cell_dummy_owner = shared_cell_dummy.clone();
    if let Some(terrain) = resolved_terrain.as_mut() {
        terrain.bind_shared_cell_dummy(shared_cell_dummy);
    }
}

impl Simulation {

    pub fn bind_tile_variant_selector(
        &mut self,
        selector: crate::map::tile_variant_selector::TileVariantSelector,
    ) {
        bind_tile_variant_selector(&mut self.resolved_terrain, selector)
    }
}

pub fn bind_tile_variant_selector(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    selector: crate::map::tile_variant_selector::TileVariantSelector,
) {
    if let Some(terrain) = resolved_terrain.as_mut() {
        terrain.bind_tile_variant_selector(selector);
    }
}

impl Simulation {

    pub fn interner(&self) -> &crate::sim::intern::StringInterner {
        &self.interner
    }

    pub fn production(&self) -> &ProductionState {
        &self.production
    }

    pub fn session(&self) -> &ScenarioSession {
        &self.session
    }

    pub fn scenario_rng(&self) -> &SimRng {
        &self.scenario_rng
    }

    pub fn main_rng(&self) -> &SimRng {
        &self.main_rng
    }

    pub fn mapgen_rng(&self) -> &SimRng {
        &self.mapgen_rng
    }

    pub fn native_unique_ids(&self) -> Option<&crate::sim::native_identity::NativeUniqueIdCursor> {
        self.native_unique_ids.as_ref()
    }

    pub fn fog(&self) -> &FogState {
        &self.fog
    }

    pub fn house_alliances(&self) -> &HouseAlliances {
        &self.house_alliances
    }

    pub fn sound_events(&self) -> &[SimSoundEvent] {
        self.sound_events.as_slice()
    }

    pub fn lighting_sources(&self) -> &crate::sim::light_sources::LightingSources {
        &self.lighting_sources
    }

    pub fn fire_events(&self) -> &[SimFireEvent] {
        self.fire_events.as_slice()
    }

    pub fn projectiles(&self) -> &crate::sim::projectile::ProjectileStore {
        &self.projectiles
    }

    pub fn waves(&self) -> &crate::sim::wave::WaveStore {
        &self.waves
    }

    pub fn team_script_vm(&self) -> &TeamScriptVm {
        &self.team_script_vm
    }

    pub fn houses(&self) -> &crate::sim::houses::Houses {
        &self.houses
    }

    pub fn trigger_runtime(&self) -> &TriggerRuntime {
        &self.trigger_runtime
    }

    pub fn zone_grid(&self) -> Option<&ZoneGrid> {
        self.zone_grid.as_ref()
    }

    pub fn resolved_terrain(&self) -> Option<&ResolvedTerrainGrid> {
        self.resolved_terrain.as_ref()
    }

    pub fn real_cell_bridge_flags_0x1180(&self) -> &RealCellBridgeFlags0x1180 {
        &self.real_cell_bridge_flags_0x1180
    }

    pub fn bridge_state(&self) -> Option<&BridgeRuntimeState> {
        self.bridge_state.as_ref()
    }

    pub fn overlay_grid(&self) -> Option<&crate::sim::overlay_grid::OverlayGrid> {
        self.overlay_grid.as_ref()
    }

    pub fn crate_authority(&self) -> &crate::sim::crates::CrateAuthority {
        &self.crate_authority
    }

    pub(crate) fn crate_slot_updates(&mut self) -> crate::sim::crates::CrateSlotUpdates<'_> {
        crate_slot_updates(&mut self.scenario_rng, &mut self.crate_authority)
    }
}

pub(crate) fn crate_slot_updates<'w>(
    rng: &'w mut SimRng,
    crate_authority: &'w mut crate::sim::crates::CrateAuthority,
) -> crate::sim::crates::CrateSlotUpdates<'w> {
    crate::sim::crates::CrateSlotUpdates::new(&mut *crate_authority, &mut *rng)
}

impl Simulation {
    pub(in crate::sim) fn reset_crates_after_user_load(
        &mut self,
        saved_land: &SavedCellLandValues,
    ) -> Result<(), crate::sim::snapshot::SnapshotRestoreError> {
        reset_crates_after_user_load(
            &mut self.overlay_grid,
            &mut self.crate_authority,
            saved_land,
        )
    }
}

pub(in crate::sim) fn reset_crates_after_user_load(
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    crate_authority: &mut crate::sim::crates::CrateAuthority,
    saved_land: &SavedCellLandValues,
) -> Result<(), crate::sim::snapshot::SnapshotRestoreError> {
    let overlays = overlay_grid.as_mut().ok_or(
        crate::sim::snapshot::SnapshotRestoreError::MissingMapAuthorityComponent {
            component: "OverlayGrid",
        },
    )?;
    crate_authority.reset_coordinates_after_user_load();
    overlays.reset_crate_fields_after_user_load(saved_land.allocated_cells());
    Ok(())
}

impl Simulation {
    pub fn smudge_grid(&self) -> Option<&crate::sim::smudge_grid::SmudgeGrid> {
        self.smudge_grid.as_ref()
    }

    pub fn radiation(&self) -> &crate::sim::radiation::RadiationState {
        &self.radiation
    }

    pub fn playfield_bounds(&self) -> Option<crate::sim::cell_rect::PlayfieldBounds> {
        *self.playfield_bounds
    }

    pub fn playfield_size_height(&self) -> Option<i32> {
        *self.playfield_size_height
    }

    pub fn revision(&self) -> u64 {
        *self.revision
    }

    pub(crate) fn note_revision(&mut self) {
        note_revision(&mut self.revision)
    }
}

pub(crate) fn note_revision(revision: &mut u64) {
    *revision = revision.wrapping_add(1);
}

impl Simulation {
    pub fn playfield_revision(&self) -> u64 {
        *self.playfield_revision
    }

    pub fn bridge_explosions(&self) -> &[InternedId] {
        &self.bridge_explosions
    }

    pub fn metallic_debris(&self) -> &[InternedId] {
        &self.metallic_debris
    }

    pub fn radar_terrain_dirty_cells(&self) -> &[(u16, u16)] {
        self.dirty_cells.radar()
    }

    pub fn radar_terrain_dirty_generation(&self) -> u64 {
        self.dirty_cells.radar_generation()
    }

    pub fn power_states(&self) -> &BTreeMap<InternedId, PowerState> {
        self.power_states.as_map()
    }

    pub fn super_weapons(
        &self,
    ) -> &BTreeMap<InternedId, BTreeMap<InternedId, crate::sim::superweapon::SuperWeaponInstance>>
    {
        self.super_weapons.as_map()
    }

    pub fn lightning_storm(&self) -> &crate::sim::superweapon::lightning_storm::LightningStorm {
        &self.lightning_storm
    }

    pub fn psychic_dominator(
        &self,
    ) -> &crate::sim::superweapon::psychic_dominator::PsychicDominatorState {
        &self.psychic_dominator
    }

    pub fn terrain_speed_config(&self) -> &terrain_speed::TerrainSpeedConfig {
        &self.terrain_speed_config
    }

    pub(crate) fn install_terrain_speed_rules(
        &mut self,
        general: &crate::rules::ruleset::GeneralRules,
    ) {
        install_terrain_speed_rules(&mut self.terrain_speed_config, general)
    }
}

pub(crate) fn install_terrain_speed_rules(
    terrain_speed_config: &mut crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    general: &crate::rules::ruleset::GeneralRules,
) {
    *terrain_speed_config = terrain_speed::TerrainSpeedConfig::from_general(
        general.tracked_uphill,
        general.tracked_downhill,
        general.wheeled_uphill,
        general.wheeled_downhill,
    );
}

impl Simulation {

    pub(crate) fn record_authored_tiberium_value_total(&mut self, total: i32) {
        record_authored_tiberium_value_total(&mut self.authored_tiberium_value_total, total)
    }
}

pub(crate) fn record_authored_tiberium_value_total(
    authored_tiberium_value_total_slot: &mut Option<i32>,
    total: i32,
) {
    *authored_tiberium_value_total_slot = Some(total);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn authored_tiberium_value_total(&self) -> Option<i32> {
        *self.authored_tiberium_value_total
    }

    pub(crate) fn note_mission_spawned_entities(&mut self) {
        note_mission_spawned_entities(&mut self.mission_spawned_entities)
    }
}

pub(crate) fn note_mission_spawned_entities(mission_spawned_entities: &mut bool) {
    *mission_spawned_entities = true;
}

impl Simulation {

    pub(crate) fn custom_sound_objects(&self) -> impl Iterator<Item = u64> + '_ {
        custom_sound_objects(&self.object_custom_sounds)
    }
}

pub(crate) fn custom_sound_objects(
    object_custom_sounds: &std::collections::BTreeMap<u64, SoundReference>,
) -> impl Iterator<Item = u64> + '_ {
    object_custom_sounds.keys().copied()
}

impl Simulation {
    pub fn input_delay_ticks(&self) -> u64 {
        *self.input_delay_ticks
    }

    pub fn quit_requested(&self) -> bool {
        *self.quit_requested
    }

    pub fn base_reservations(&self) -> &crate::sim::cell_rect::CellReservationGrid {
        &self.substrate.base_reservations
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn pending_delete(&self) -> &DeferredDeleteQueue {
        &self.substrate.pending_delete
    }

    pub fn air_slots(&self) -> &crate::sim::occupancy::AirSlotGrid {
        &self.substrate.air_slots
    }

    pub fn next_stable_object_id(&self) -> u64 {
        self.substrate.next_stable_object_id.peek()
    }

    pub fn install_session_mode(&mut self, mode: crate::sim::scenario_session::ScenarioGameMode) {
        install_session_mode(&mut self.session, &mut self.mapgen_rng, mode)
    }
}

pub fn install_session_mode(
    session: &mut ScenarioSession,
    mapgen_rng: &mut SimRng,
    mode: crate::sim::scenario_session::ScenarioGameMode,
) {
    let class = session.multiplayer_mode_class();
    install_session_admission(
        session,
        mapgen_rng,
        mode,
        class,
        mode.stock_rule_policy(class),
    );
}

impl Simulation {

    pub fn install_session_admission(
        &mut self,
        mode: crate::sim::scenario_session::ScenarioGameMode,
        class: Option<crate::skirmish_modes::MpModeClass>,
        rule_policy: crate::rules::rule_policy::RulePolicy,
    ) {
        install_session_admission(
            &mut self.session,
            &mut self.mapgen_rng,
            mode,
            class,
            rule_policy,
        )
    }
}

pub fn install_session_admission(
    session: &mut ScenarioSession,
    mapgen_rng: &mut SimRng,
    mode: crate::sim::scenario_session::ScenarioGameMode,
    class: Option<crate::skirmish_modes::MpModeClass>,
    rule_policy: crate::rules::rule_policy::RulePolicy,
) {
    if mode.is_network() && !session.execution_topology().is_lockstep() {

        *mapgen_rng = SimRng::new(session.seed());
    }
    session.install_admission(mode, class, rule_policy);
}

impl Simulation {

    pub fn install_network_timing(&mut self, max_ahead_frames: i32) {
        install_network_timing(&mut self.session, max_ahead_frames)
    }
}

pub fn install_network_timing(session: &mut ScenarioSession, max_ahead_frames: i32) {
    session.install_network_timing(max_ahead_frames);
}

impl Simulation {

    pub fn install_control_grants(
        &mut self,
        grants: Vec<crate::sim::control_authority::ControlGrant>,
    ) -> Result<(), crate::sim::control_authority::ControlGrantError> {
        install_control_grants(&mut self.session, &self.houses, grants)
    }
}

pub fn install_control_grants(
    session: &mut ScenarioSession,
    houses: &crate::sim::houses::Houses,
    grants: Vec<crate::sim::control_authority::ControlGrant>,
) -> Result<(), crate::sim::control_authority::ControlGrantError> {
    session.install_control_grants(houses, grants)
}

impl Simulation {

    pub fn control_scope_for_source(
        &self,
        source: i8,
        house: InternedId,
    ) -> crate::sim::control_authority::ControlScope {
        control_scope_for_source(&self.session, &self.houses, source, house)
    }
}

pub fn control_scope_for_source(
    session: &ScenarioSession,
    houses: &crate::sim::houses::Houses,
    source: i8,
    house: InternedId,
) -> crate::sim::control_authority::ControlScope {
    session.control_scope_for_source(houses, source, house)
}

impl Simulation {

    pub fn install_jol_start(&mut self, tournament: i32, squad_lists: [Vec<String>; 2]) {
        install_jol_start(&mut self.session, tournament, squad_lists)
    }
}

pub fn install_jol_start(
    session: &mut ScenarioSession,
    tournament: i32,
    squad_lists: [Vec<String>; 2],
) {
    session.install_jol_start(tournament, squad_lists);
}

impl Simulation {

    pub fn install_waypoints(
        &mut self,
        waypoints: &std::collections::HashMap<u32, crate::map::waypoints::Waypoint>,
    ) {
        install_waypoints(&mut self.session, waypoints)
    }
}

pub fn install_waypoints(
    session: &mut ScenarioSession,
    waypoints: &std::collections::HashMap<u32, crate::map::waypoints::Waypoint>,
) {
    session.install_waypoints(waypoints);
}

impl Simulation {

    pub fn publish_scenario_started(&mut self) {
        publish_scenario_started(&mut self.session)
    }

    /// 실제 대전과 재생에서 동일한 시뮬레이션 실행 설정을 적용한다.
    pub fn configure_match_execution(&mut self) {
        self.batch_path_searches();
        self.batch_target_scans();
        self.present_effect_anims();
        self.separate_turn_streams(true);
        self.sleep_idle_objects_in_match();
    }
}

pub fn publish_scenario_started(session: &mut ScenarioSession) {
    session.publish_started();
}

impl Simulation {

    pub fn retire_scenario_started(&mut self) {
        retire_scenario_started(&mut self.session)
    }
}

pub fn retire_scenario_started(session: &mut ScenarioSession) {
    session.retire_started();
}

impl Simulation {

    pub fn reset_campaign_mission_counter_on_shell_exit(&mut self) {
        reset_campaign_mission_counter_on_shell_exit(&mut self.session)
    }
}

pub fn reset_campaign_mission_counter_on_shell_exit(session: &mut ScenarioSession) {
    session.reset_campaign_mission_counter_on_shell_exit();
}

impl Simulation {

    pub fn set_campaign_map_stage(&mut self, stage: u16) {
        set_campaign_map_stage(&mut self.session, stage)
    }
}

pub fn set_campaign_map_stage(session: &mut ScenarioSession, stage: u16) {
    session.set_campaign_map_stage(stage);
}

impl Simulation {

    pub fn retire_ambient_change_inputs(
        &mut self,
    ) -> [Option<crate::util::native_x87::NativeF64Bits>; 2] {
        retire_ambient_change_inputs(&mut self.session)
    }
}

pub fn retire_ambient_change_inputs(
    session: &mut ScenarioSession,
) -> [Option<crate::util::native_x87::NativeF64Bits>; 2] {
    session.lighting_mut().retire_ambient_change_inputs()
}

impl Simulation {

    pub fn register_house(&mut self, house: HouseState) {
        register_house(&mut self.houses, house)
    }
}

pub fn register_house(houses: &mut crate::sim::houses::Houses, house: HouseState) {
    houses.register(house);
}

impl Simulation {

    pub fn make_house_multiplay_passive(&mut self, house: InternedId) -> bool {
        make_house_multiplay_passive(&mut self.houses, house)
    }
}

pub fn make_house_multiplay_passive(
    houses: &mut crate::sim::houses::Houses,
    house: InternedId,
) -> bool {
    let Some(state) = houses.get_mut(&house) else {
        return false;
    };
    state.make_multiplay_passive();
    true
}

impl Simulation {

    pub(crate) fn take_resolved_terrain_for_load(&mut self) -> Option<ResolvedTerrainGrid> {
        self.resolved_terrain.take()
    }

    pub(crate) fn install_bridge_runtime(&mut self, bridges: BridgeRuntimeState) {
        install_bridge_runtime(&mut self.bridge_state, bridges)
    }
}

pub(crate) fn install_bridge_runtime(
    bridge_state_slot: &mut Option<BridgeRuntimeState>,
    bridges: BridgeRuntimeState,
) {
    *bridge_state_slot = Some(bridges);
}

impl Simulation {

    pub(crate) fn install_smudge_grid(&mut self, smudges: SmudgeGrid) {
        install_smudge_grid(&mut self.smudge_grid, &mut self.dirty_cells, smudges)
    }
}

pub(crate) fn install_smudge_grid(
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    smudges: SmudgeGrid,
) {
    *smudge_grid_slot = Some(smudges);
    crate::sim::world::Simulation::flush_smudge_dirty(&mut *smudge_grid_slot, &mut *dirty_cells);
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn install_native_unique_id_cursor(&mut self, cursor: NativeUniqueIdCursor) {
        install_native_unique_id_cursor(&mut self.native_unique_ids, cursor)
    }
}

pub(crate) fn install_native_unique_id_cursor(
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    cursor: NativeUniqueIdCursor,
) {
    *native_unique_ids_slot = Some(cursor);
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn bomb_defuse_for_test(&mut self, carrier: u64) {
        bomb_defuse_for_test(
            &mut self.substrate,
            &mut self.sound_events,
            &mut self.bombs,
            carrier,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn bomb_defuse_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    bombs: &mut crate::sim::bomb::BombList,
    carrier: u64,
) {
    crate::sim::world::Simulation::bomb_defuse(&mut *substrate, &mut *bombs, &mut *sounds, carrier);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bomb_list_update_for_test(&mut self, rules: &RuleSet) {
        bomb_list_update_for_test(
            &mut self.substrate,
            &self.interner,
            &mut self.sound_events,
            &self.houses,
            &self.resolved_terrain,
            &mut self.bombs,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn bomb_list_update_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    bombs: &mut crate::sim::bomb::BombList,
    rules: &RuleSet,
) {
    crate::sim::world::Simulation::bomb_list_update(
        interner,
        &mut *substrate,
        houses,
        resolved_terrain,
        &mut *bombs,
        &mut *sounds,
        rules,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn light_building_for_test(&mut self, id: u64, rules: &RuleSet) {
        light_building_for_test(
            &self.substrate.entities,
            &self.interner,
            &mut self.lighting_sources,
            id,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn light_building_for_test(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    id: u64,
    rules: &RuleSet,
) {
    crate::sim::light_sources::light_building(entities, interner, lighting_sources, id, rules);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn initialize_campaign_current_house_for_test(
        &mut self,
        ini: &crate::rules::ini_parser::IniFile,
    ) {
        initialize_campaign_current_house_for_test(&mut self.session, &mut self.houses, ini)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn initialize_campaign_current_house_for_test(
    session: &mut ScenarioSession,
    houses: &mut crate::sim::houses::Houses,
    ini: &crate::rules::ini_parser::IniFile,
) {
    crate::sim::scenario_bootstrap::initialize_campaign_current_house(
        &mut *session,
        &mut *houses,
        ini,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bomb_attach_for_test(&mut self, planter: u64, target: Option<u64>, rules: &RuleSet) {
        bomb_attach_for_test(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &mut self.sound_events,
            self.resolved_terrain.as_ref(),
            &mut self.bombs,
            self.session.binary_frame(),
            planter,
            target,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn bomb_attach_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    alliances: &HouseAlliances,
    sounds: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    bombs: &mut crate::sim::bomb::BombList,
    binary_frame: u32,
    planter: u64,
    target: Option<u64>,
    rules: &RuleSet,
) {
    crate::sim::bomb::bomb_attach(
        substrate,
        interner,
        alliances,
        sounds,
        terrain,
        bombs,
        binary_frame,
        planter,
        target,
        None,
        rules,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn suspend_production_for_test(
        &mut self,
        owner: &str,
        category: crate::sim::production::ProductionCategory,
    ) -> bool {
        suspend_production_for_test(
            &self.interner,
            &mut self.production,
            &self.session,
            owner,
            category,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn suspend_production_for_test(
    interner: &crate::sim::intern::StringInterner,
    production_state: &mut ProductionState,
    session: &ScenarioSession,
    owner: &str,
    category: crate::sim::production::ProductionCategory,
) -> bool {
    crate::sim::production::suspend_production(
        interner,
        &mut *production_state,
        session,
        owner,
        category,
    )
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_trigger_variable_for_test(&mut self, global: bool, index: i32, set: bool) -> bool {
        set_trigger_variable_for_test(
            &self.session,
            &mut self.scenario_rng,
            &mut self.trigger_runtime,
            global,
            index,
            set,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_trigger_variable_for_test(
    session: &ScenarioSession,
    rng: &mut SimRng,
    triggers: &mut TriggerRuntime,
    global: bool,
    index: i32,
    set: bool,
) -> bool {
    crate::sim::world::Simulation::set_trigger_variable(
        session,
        &mut *rng,
        &mut *triggers,
        global,
        index,
        set,
    )
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn submit_object_display_for_test(&mut self, id: u64, layer: display_layers::DisplayLayer) {
        submit_object_display_for_test(&mut self.substrate, id, layer)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn submit_object_display_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    id: u64,
    layer: display_layers::DisplayLayer,
) {
    crate::sim::world::Simulation::submit_object_display(&mut *substrate, id, layer);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_runtime_bridge_mark_stamp_for_test(
        &mut self,
        stamp: crate::map::bridge_facts::BridgeFlagStamp,
        family: crate::map::bridge_facts::BridgeStampFamily,
    ) {
        apply_runtime_bridge_mark_stamp_for_test(
            &mut self.resolved_terrain,
            &mut self.real_cell_bridge_flags_0x1180,
            stamp,
            family,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn apply_runtime_bridge_mark_stamp_for_test(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    stamp: crate::map::bridge_facts::BridgeFlagStamp,
    family: crate::map::bridge_facts::BridgeStampFamily,
) {
    crate::sim::world::Simulation::apply_runtime_bridge_mark_stamp(
        &mut *resolved_terrain,
        &mut *real_cell_bridge_flags_0x1180,
        stamp,
        family,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn pause_scenario_for_test(&mut self, duration: i32) -> ScenarioPauseChange {
        self.session.pause_scenario(duration)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn expire_scenario_pause_for_test(&mut self) -> ScenarioPauseChange {
        self.session.expire_scenario_pause()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn session_mut_for_test(&mut self) -> &mut ScenarioSession {
        &mut self.session
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn fog_mut_for_test(&mut self) -> &mut FogState {
        &mut self.fog
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn substrate_mut_for_test(&mut self) -> &mut ObjectSubstrate {
        substrate_mut_for_test(&mut self.substrate)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn substrate_mut_for_test(
    substrate: &mut crate::sim::world::ObjectSubstrate,
) -> &mut ObjectSubstrate {
    &mut *substrate
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn overlay_grid_mut_for_test(
        &mut self,
    ) -> &mut Option<crate::sim::overlay_grid::OverlayGrid> {
        &mut self.overlay_grid
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn overlay_cell_mut_for_test(
        &mut self,
        rx: u16,
        ry: u16,
    ) -> &mut crate::sim::overlay_grid::OverlayCell {
        overlay_cell_mut_for_test(
            self.resolved_terrain.as_ref(),
            &mut self.overlay_grid,
            rx,
            ry,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn overlay_cell_mut_for_test<'w>(
    resolved_terrain: Option<&'w ResolvedTerrainGrid>,
    overlay_grid: &'w mut Option<crate::sim::overlay_grid::OverlayGrid>,
    rx: u16,
    ry: u16,
) -> &'w mut crate::sim::overlay_grid::OverlayCell {
    let terrain = resolved_terrain.expect("an overlay fixture needs terrain");
    let (width, height) = (terrain.width(), terrain.height());
    overlay_grid
        .get_or_insert_with(|| OverlayGrid::new(width, height))
        .cell_mut_for_test(rx, ry)
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn place_overlay_for_test(
        &mut self,
        cell: (u16, u16),
        overlay_id: u8,
        data: u8,
        registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    ) {
        place_overlay_for_test(
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            cell,
            overlay_id,
            data,
            registry,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn place_overlay_for_test(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<crate::sim::overlay_grid::OverlayGrid>,
    cell: (u16, u16),
    overlay_id: u8,
    data: u8,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let terrain = resolved_terrain
        .as_mut()
        .expect("an overlay fixture needs terrain");
    let grid =
        overlay_grid.get_or_insert_with(|| OverlayGrid::new(terrain.width(), terrain.height()));
    grid.place_overlay(cell.0, cell.1, overlay_id, data);
    recalc_overlay_passability(grid, terrain, registry, cell.0, cell.1);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn houses_mut_for_test(&mut self) -> &mut crate::sim::houses::Houses {
        &mut self.houses
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn resolved_terrain_mut_for_test(&mut self) -> &mut Option<ResolvedTerrainGrid> {
        &mut self.resolved_terrain
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn house_alliances_mut_for_test(&mut self) -> &mut HouseAllianceMap {
        self.house_alliances.as_map_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn scenario_rng_mut_for_test(&mut self) -> &mut SimRng {
        &mut self.scenario_rng
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn super_weapons_mut_for_test(
        &mut self,
    ) -> &mut BTreeMap<InternedId, BTreeMap<InternedId, crate::sim::superweapon::SuperWeaponInstance>>
    {
        self.super_weapons.map_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn take_sound_events_for_test(&mut self) -> Vec<SimSoundEvent> {
        self.sound_events.take_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn crate_authority_mut_for_test(&mut self) -> &mut crate::sim::crates::CrateAuthority {
        &mut self.crate_authority
    }
    #[cfg(any(test, feature = "test-support"))]
    pub fn radiation_mut_for_test(&mut self) -> &mut crate::sim::radiation::RadiationState {
        &mut self.radiation
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn power_states_mut_for_test(&mut self) -> &mut BTreeMap<InternedId, PowerState> {
        self.power_states.map_mut_for_test()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn assess_power_for_test(&mut self, rules: &RuleSet) {
        assess_power_for_test(
            &mut self.substrate.entities,
            &self.interner,
            &mut self.power_states,
            self.session.binary_frame(),
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn assess_power_for_test(
    entities: &mut EntityStore,
    interner: &crate::sim::intern::StringInterner,
    power_states: &mut crate::sim::power_system::PowerStates,
    binary_frame: u32,
    rules: &RuleSet,
) {
    crate::sim::power_system::tick_power_states(
        &mut *power_states,
        &mut *entities,
        rules,
        interner,
        binary_frame,
    );
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn lighting_sources_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::light_sources::LightingSources {
        &mut self.lighting_sources
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn bridge_state_mut_for_test(&mut self) -> &mut Option<BridgeRuntimeState> {
        &mut self.bridge_state
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn playfield_bounds_mut_for_test(
        &mut self,
    ) -> &mut Option<crate::sim::cell_rect::PlayfieldBounds> {
        playfield_bounds_mut_for_test(&mut self.playfield_bounds)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn playfield_bounds_mut_for_test(
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
) -> &mut Option<crate::sim::cell_rect::PlayfieldBounds> {
    &mut *playfield_bounds
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_playfield_bounds_for_test(
        &mut self,
        bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    ) {
        set_playfield_bounds_for_test(&mut self.playfield_bounds, bounds)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_playfield_bounds_for_test(
    playfield_bounds: &mut Option<crate::sim::cell_rect::PlayfieldBounds>,
    bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
) {
    *playfield_bounds = bounds;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_playfield_size_height_for_test(&mut self, height: Option<i32>) {
        set_playfield_size_height_for_test(&mut self.playfield_size_height, height)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_playfield_size_height_for_test(
    playfield_size_height: &mut Option<i32>,
    height: Option<i32>,
) {
    *playfield_size_height = height;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn playfield_size_height_mut_for_test(&mut self) -> &mut Option<i32> {
        playfield_size_height_mut_for_test(&mut self.playfield_size_height)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn playfield_size_height_mut_for_test(
    playfield_size_height: &mut Option<i32>,
) -> &mut Option<i32> {
    &mut *playfield_size_height
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_rule_handles_for_test(
        &mut self,
        handles: Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
    ) {
        set_rule_handles_for_test(&mut self.rule_handles, handles)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_rule_handles_for_test(
    rule_handles_slot: &mut Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
    handles: Option<crate::sim::type_handle_table::ResolvedRuleHandles>,
) {
    *rule_handles_slot = handles;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_quit_requested_for_test(&mut self, requested: bool) {
        set_quit_requested_for_test(&mut self.quit_requested, requested)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_quit_requested_for_test(quit_requested: &mut bool, requested: bool) {
    *quit_requested = requested;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_connection_lost_for_test(&mut self, lost: bool) {
        set_connection_lost_for_test(&mut self.connection_lost, lost)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_connection_lost_for_test(connection_lost: &mut bool, lost: bool) {
    *connection_lost = lost;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn set_terrain_speed_config_for_test(&mut self, config: terrain_speed::TerrainSpeedConfig) {
        set_terrain_speed_config_for_test(&mut self.terrain_speed_config, config)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_terrain_speed_config_for_test(
    terrain_speed_config: &mut crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig,
    config: terrain_speed::TerrainSpeedConfig,
) {
    *terrain_speed_config = config;
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn waves_mut_for_test(&mut self) -> &mut crate::sim::wave::WaveStore {
        &mut self.waves
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn lightning_storm_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::superweapon::lightning_storm::LightningStorm {
        &mut self.lightning_storm
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn projectiles_mut_for_test(&mut self) -> &mut crate::sim::projectile::ProjectileStore {
        &mut self.projectiles
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn main_rng_mut_for_test(&mut self) -> &mut SimRng {
        &mut self.main_rng
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn interner_mut_for_test(&mut self) -> &mut crate::sim::intern::StringInterner {
        &mut self.interner
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn psychic_dominator_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::superweapon::psychic_dominator::PsychicDominatorState {
        &mut self.psychic_dominator
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn production_mut_for_test(&mut self) -> &mut ProductionState {
        &mut self.production
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn native_unique_ids_mut_for_test(
        &mut self,
    ) -> &mut Option<crate::sim::native_identity::NativeUniqueIdCursor> {
        &mut self.native_unique_ids
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn mapgen_rng_mut_for_test(&mut self) -> &mut SimRng {
        &mut self.mapgen_rng
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn real_cell_bridge_flags_0x1180_mut_for_test(&mut self) -> &mut RealCellBridgeFlags0x1180 {
        &mut self.real_cell_bridge_flags_0x1180
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn metallic_debris_mut_for_test(&mut self) -> &mut Vec<InternedId> {
        &mut self.metallic_debris
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn clear_fire_events_for_test(&mut self) {
        clear_fire_events_for_test(&mut self.fire_events)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn clear_fire_events_for_test(
    fire_events: &mut crate::sim::world::FrameChannel<crate::sim::world::SimFireEvent>,
) {
    fire_events.clear_for_test();
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn bridge_explosions_mut_for_test(&mut self) -> &mut Vec<InternedId> {
        &mut self.bridge_explosions
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn base_reservations_mut_for_test(
        &mut self,
    ) -> &mut crate::sim::cell_rect::CellReservationGrid {
        &mut self.substrate.base_reservations
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_next_stable_object_id_for_test(&mut self, next: u64) {
        set_next_stable_object_id_for_test(&mut self.substrate.next_stable_object_id, next)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn set_next_stable_object_id_for_test(
    next_stable_object_id: &mut crate::sim::world::StableIdCursor,
    next: u64,
) {
    next_stable_object_id.set_for_test(next);
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn anims_mut_for_test(&mut self) -> &mut crate::sim::anim_class::AnimStore {
        &mut self.substrate.anims
    }

    pub fn dynamic_terrain_cells(&self) -> &crate::map::resolved_terrain::DynamicTerrainCells {
        &self.dynamic_terrain_cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn dynamic_terrain_cells_mut_for_test(
        &mut self,
    ) -> &mut crate::map::resolved_terrain::DynamicTerrainCells {
        &mut self.dynamic_terrain_cells
    }

    pub fn install_resolved_terrain_for_new_map(&mut self, resolved_terrain: ResolvedTerrainGrid) {
        install_resolved_terrain_for_new_map(
            &mut self.terrain_objects,
            &mut self.houses,
            &mut self.movement_pass_cache,
            &mut self.resolved_terrain,
            &mut self.shared_cell_dummy,
            &mut self.real_cell_bridge_flags_0x1180,
            &mut self.dynamic_terrain_cells,
            &mut self.ice_cracks,
            resolved_terrain,
        )
    }
}

pub fn install_resolved_terrain_for_new_map(
    terrain_objects: &mut TerrainObjectStore,
    houses: &mut crate::sim::houses::Houses,
    movement_pass_cache: &mut MovementPassCache,
    resolved_terrain_grid: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &mut SharedCellDummy,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    dynamic_terrain_cells: &mut crate::map::resolved_terrain::DynamicTerrainCells,
    ice_cracks: &mut Vec<CrackedIce>,
    resolved_terrain: ResolvedTerrainGrid,
) {
    let grid = resolved_terrain.cell_grid();
    houses.configure_cell_grid(grid);
    terrain_objects.configure_cell_grid(grid);
    bind_shared_cell_dummy(
        resolved_terrain_grid,
        shared_cell_dummy,
        resolved_terrain.shared_cell_dummy(),
    );
    *real_cell_bridge_flags_0x1180 = resolved_terrain.capture_real_cell_bridge_flags_0x1180();
    dynamic_terrain_cells.clear();
    ice_cracks.clear();
    *resolved_terrain_grid = Some(resolved_terrain);

    *movement_pass_cache = Default::default();
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn apply_runtime_bridge_flag_stamp(
        &mut self,
        stamp: crate::map::bridge_facts::BridgeFlagStamp,
    ) {
        apply_runtime_bridge_flag_stamp(
            &mut self.resolved_terrain,
            &mut self.real_cell_bridge_flags_0x1180,
            stamp,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn apply_runtime_bridge_flag_stamp(
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
    stamp: crate::map::bridge_facts::BridgeFlagStamp,
) {
    let Some(terrain) = resolved_terrain.as_ref() else {
        return;
    };
    if !terrain.bridge_flag_authority_matches_shape(&*real_cell_bridge_flags_0x1180) {
        *real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
    }
    let updates = resolved_terrain
        .as_mut()
        .expect("terrain presence checked before runtime bridge setter")
        .apply_runtime_bridge_flag_stamp(stamp);
    for (index, flags) in updates {
        real_cell_bridge_flags_0x1180.set_allocated_cell(index, flags);
    }
}

impl Simulation {

    pub(crate) fn apply_runtime_bridge_mark_stamp(
        resolved_terrain: &mut Option<ResolvedTerrainGrid>,
        real_cell_bridge_flags_0x1180: &mut RealCellBridgeFlags0x1180,
        stamp: crate::map::bridge_facts::BridgeFlagStamp,
        family: crate::map::bridge_facts::BridgeStampFamily,
    ) {
        let Some(terrain) = resolved_terrain.as_ref() else {
            return;
        };
        if !terrain.bridge_flag_authority_matches_shape(real_cell_bridge_flags_0x1180) {
            *real_cell_bridge_flags_0x1180 = terrain.capture_real_cell_bridge_flags_0x1180();
        }
        let updates = resolved_terrain
            .as_mut()
            .expect("terrain presence checked before runtime bridge Mark setter")
            .apply_runtime_bridge_mark_stamp(stamp, family);
        for (index, flags) in updates {
            real_cell_bridge_flags_0x1180.set_allocated_cell(index, flags);
        }
    }

    pub fn effective_shared_cell_dummy(&self) -> SharedCellDummy {
        effective_shared_cell_dummy(self.resolved_terrain.as_ref(), &self.shared_cell_dummy)
    }
}

pub fn effective_shared_cell_dummy(
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
) -> SharedCellDummy {
    terrain
        .map(ResolvedTerrainGrid::shared_cell_dummy)
        .unwrap_or_else(|| (*shared_cell_dummy).clone())
}

pub(in crate::sim) fn install_terrain_load_advanced_scenario_rng(
    rng: &mut SimRng,
    scenario_rng: SimRng,
) {
    *rng = scenario_rng;
}

pub(in crate::sim) fn install_variant_advanced_main_rng(sim_rng: &mut SimRng, main_rng: SimRng) {
    *sim_rng = main_rng;
}

impl Simulation {

    pub fn install_fresh_process_main(&mut self, process: &MainRng) {
        install_fresh_process_main(&self.main_rng, process)
    }
}

pub fn install_fresh_process_main(main_rng: &SimRng, process: &MainRng) {

    process.install((*main_rng).clone());
}

pub(in crate::sim) fn install_generated_mapgen_rng(sim_rng: &mut SimRng, mapgen_rng: SimRng) {
    *sim_rng = mapgen_rng;
}

impl Simulation {

    pub fn install_mapgen_continuation(
        &mut self,
        continuation: crate::rng_continuation::MapGenRngContinuation,
    ) {
        install_mapgen_continuation(&mut self.mapgen_rng, continuation)
    }
}

pub fn install_mapgen_continuation(
    mapgen_rng: &mut SimRng,
    continuation: crate::rng_continuation::MapGenRngContinuation,
) {
    install_generated_mapgen_rng(mapgen_rng, SimRng::from_mapgen_continuation(continuation));
}

impl Simulation {

    pub fn mapgen_continuation_for_fresh_load(
        &self,
    ) -> crate::rng_continuation::MapGenRngContinuation {
        self.mapgen_rng.mapgen_continuation()
    }

    pub fn retained_campaign_special_flags(&self) -> crate::map::basic::SpecialFlagsSection {
        retained_campaign_special_flags(&self.session, self.bridge_state.as_ref())
    }
}

pub fn retained_campaign_special_flags(
    session: &ScenarioSession,
    bridge_state: Option<&BridgeRuntimeState>,
) -> crate::map::basic::SpecialFlagsSection {
    crate::map::basic::SpecialFlagsSection {
        inert: Some(session.no_damage()),
        tiberium_grows: Some(session.tiberium_grows_flag()),
        tiberium_spreads: Some(session.tiberium_spreads_flag()),
        destroyable_bridges: Some(bridge_state.is_none_or(|state| state.is_destroyable())),
        harvester_immune: Some(session.harvester_immune()),
        ..Default::default()
    }
}
