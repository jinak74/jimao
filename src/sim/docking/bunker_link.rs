use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::docking::bunker_install::BunkerRuntime;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::force_track;
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
#[cfg(test)]
use crate::sim::world::gated::BunkerWallEvents;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::object_deselect;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};
use crate::util::fixed_math::SIM_ONE;

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub enum BunkerLink {

    #[default]
    None,

    Installed(u64),
}

impl BunkerLink {

    pub fn installed_in(self) -> Option<u64> {
        match self {
            BunkerLink::Installed(id) => Some(id),
            _ => None,
        }
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BunkerLinks {
    #[serde(default)]
    occupant: Option<u64>,
    #[serde(default)]
    link: BunkerLink,
}

impl BunkerLinks {

    pub const fn occupant(self) -> Option<u64> {
        self.occupant
    }

    pub const fn link(self) -> BunkerLink {
        self.link
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bunker_occupant_for_test(&mut self, occupant: Option<u64>) {
        self.occupant = occupant;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_bunker_link_for_test(&mut self, link: BunkerLink) {
        self.link = link;
    }
}

pub fn can_auto_deploy_here(
    entities: &EntityStore,
    interner: &StringInterner,
    unit_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(unit) = entities.get(unit_id) else {
        return false;
    };
    let Some(obj) = interner.object_type(unit.type_ref(), rules) else {
        return false;
    };
    obj.bunkerable
        && obj.has_turret
        && crate::sim::combat::combat_weapon::is_armed(unit, obj, entities, rules, interner)
        && obj.speed_type != crate::rules::locomotor_type::SpeedType::Hover
        && unit.parasite.eater().is_none()
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn install_bunker_link_for_test(
        &mut self,
        building_id: u64,
        unit_id: u64,
        rules: &RuleSet,
    ) {
        install_bunker_link_for_test(
            &mut self.substrate,
            &self.interner,
            &mut self.lifecycle_outputs,
            &mut self.sound_events,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            building_id,
            unit_id,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn install_bunker_link_for_test(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    install_bunker_link(
        substrate,
        interner,
        lifecycle_outputs,
        sounds,
        houses,
        terrain,
        binary_frame,
        building_id,
        unit_id,
        rules,
    );
}

pub(crate) fn install_bunker_link(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    if !substrate
        .entities
        .get(unit_id)
        .is_some_and(|unit| unit.category() == EntityCategory::Unit)
        || substrate.entities.get(building_id).is_none()
    {
        return;
    }
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = Some(unit_id);
    }
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::Installed(building_id);
        u.assign_object_group(-1);
    }
    object_deselect(&mut substrate.entities, &mut *lifecycle_outputs, unit_id);
    if let Some(rt) = substrate
        .entities
        .get_mut(building_id)
        .and_then(|b| b.building.bunker_runtime.as_mut())
    {
        rt.occupy();
    }
    let now = binary_frame;
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        unit_id,
        MissionId::from_known(MissionType::Guard),
        1,
        now,
        &LiveReadyInputProvider { rules },
    );
    emit_bunker_wall_sound(&*substrate, terrain, &mut *sounds, building_id, true);
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn break_bunker_link(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building_id: u64,
) -> Option<u64> {
    let unit_id = substrate.entities.get(building_id)?.bunker.occupant()?;

    crate::sim::radio::transmit_object_message(
        &mut *substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        &mut *lifecycle_test_events,
        building_id,
        unit_id,
        crate::sim::radio::RadioMessage::Break,
        crate::sim::radio::RadioPayload::default(),
        crate::rules::ruleset::RuleSet::empty_for_test(),
    );
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::None;
    }
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = None;
    }
    Some(unit_id)
}

pub(crate) fn emit_bunker_wall_sound(
    substrate: &ObjectSubstrate,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    sound_events: &mut FrameChannel<SimSoundEvent>,
    building_id: u64,
    up: bool,
) {
    let Some(b) = substrate.entities.get(building_id) else {
        return;
    };
    let world = crate::sim::movement::ground_pose::object_location(b, terrain).into();
    sound_events.emit(if up {
        SimSoundEvent::BunkerWallsUp { world }
    } else {
        SimSoundEvent::BunkerWallsDown { world }
    });
}

pub(crate) fn unit_unload_empties_bunker(
    sim: &mut Simulation,
    unit_id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(unit) = sim
        .substrate
        .entities
        .get(unit_id)
        .filter(|unit| unit.bunker.link().installed_in().is_some())
    else {
        return false;
    };
    if let Some(building) = sim.substrate.occupancy.first_building_on_layer(
        unit.position.rx(),
        unit.position.ry(),
        crate::sim::movement::locomotor::MovementLayer::Ground,
    ) {
        release_normal(sim, building, rules, effects);
    }
    true
}

pub(crate) fn release_normal(
    sim: &mut Simulation,
    building_id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    emit_bunker_wall_anim(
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
        &mut sim.bunker_wall_events,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        false,
        rules,
    );
    emit_bunker_wall_sound(
        &sim.substrate,
        sim.resolved_terrain.as_ref(),
        &mut sim.sound_events,
        building_id,
        false,
    );
    let Some(unit_id) = sim
        .substrate
        .entities
        .get(building_id)
        .and_then(|building| building.bunker.occupant())
    else {
        reset_bunker_idle(&mut sim.substrate, building_id);
        queue_guard(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            building_id,
            rules,
        );
        return;
    };
    if !is_release_unit(&sim.substrate.entities, unit_id) {
        return;
    }

    if let Some(unit) = sim.substrate.entities.get_mut(unit_id) {
        unit.bunker.link = BunkerLink::None;
    }
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "unit-link");
    power_and_force_release(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        building_id,
        unit_id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);

    if let Some(cell) = bunker_exit_cell(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.zone_grid.as_ref(),
        sim.path_grid.as_deref(),
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        sim.session.binary_frame(),
        building_id,
        unit_id,
        rules,
    ) {
        sim.set_unit_destination(
            unit_id,
            crate::sim::components::NavTargetRef::cell(cell.0, cell.1),
            rules,
            true,
            effects,
        );
    }
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "destination");
    let now = sim.session.binary_frame();
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        unit_id,
        MissionId::from_known(MissionType::Move),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "move");
    if let Some(building) = sim.substrate.entities.get_mut(building_id) {
        building.bunker.occupant = None;
    }
    reset_bunker_idle(&mut sim.substrate, building_id);
    queue_guard(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        building_id,
        rules,
    );
    #[cfg(test)]
    release_tests::record(
        &sim.substrate.entities,
        building_id,
        unit_id,
        "building-link",
    );
    break_first_contact(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        sim.session.binary_frame(),
        building_id,
        rules,
    );
    #[cfg(test)]
    release_tests::record(&sim.substrate.entities, building_id, unit_id, "break");
}

pub(crate) fn release_sell_destroy(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building_id: u64,
    rules: &RuleSet,
) {
    let Some(unit_id) = substrate
        .entities
        .get(building_id)
        .and_then(|building| building.bunker.occupant())
    else {
        return;
    };
    if !is_release_unit(&substrate.entities, unit_id) {
        return;
    }
    power_and_force_release(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        building_id,
        unit_id,
        rules,
    );
    if let Some(u) = substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::None;
    }
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "unit-link");
    if let Some(b) = substrate.entities.get_mut(building_id) {
        b.bunker.occupant = None;
    }
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "building-link");
    break_first_contact(
        &mut *substrate,
        interner,
        terrain_objects,
        alliances,
        &mut *lifecycle_test_events,
        houses,
        resolved_terrain.as_ref(),
        ares_tunnels,
        binary_frame,
        building_id,
        rules,
    );
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "break");
}

fn is_release_unit(entities: &EntityStore, unit_id: u64) -> bool {
    entities
        .get(unit_id)
        .is_some_and(|unit| unit.category() == EntityCategory::Unit)
}

fn power_and_force_release(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) {
    let Some(unit) = substrate.entities.get_mut(unit_id) else {
        return;
    };

    unit.locomotor
        .as_mut()
        .expect("bunker release Unit requires a locomotor")
        .power_on();
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "power");
    let Some(building) = substrate.entities.get(building_id) else {
        return;
    };

    let mut head = object_get_coords(building, resolved_terrain.as_ref());
    head.x = head.x.wrapping_sub(128);
    head.y = head.y.wrapping_add(128);

    let _ = force_track(
        playfield_bounds,
        playfield_size_height,
        substrate,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        unit_id,
        0x47,
        head,
        rules,
        Some(rules.overlay_registry()),
    );
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "force");

    if let Some(unit) = substrate.entities.get_mut(unit_id) {
        unit.foot_speed.set_speed_fraction(SIM_ONE);
    }
    #[cfg(test)]
    release_tests::record(&substrate.entities, building_id, unit_id, "speed");
}

fn break_first_contact(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    building_id: u64,
    rules: &RuleSet,
) {
    let contact = substrate
        .entities
        .get(building_id)
        .and_then(|building| building.seldom.radio_contacts.slot(0));
    if let Some(contact) = contact {
        crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            &mut *lifecycle_test_events,
            building_id,
            contact,
            crate::sim::radio::RadioMessage::Break,
            crate::sim::radio::RadioPayload::default(),
            rules,
        );
    }
}

pub(super) fn queue_guard(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    building_id: u64,
    rules: &RuleSet,
) {
    let now = binary_frame;
    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        building_id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

pub(crate) fn clear_bunker(sim: &mut Simulation, building_id: u64, rules: &RuleSet) {
    let occupant = sim
        .substrate
        .entities
        .get(building_id)
        .and_then(|b| b.bunker.occupant());
    let Some(unit_id) = occupant else {
        clear_building_anim_slot(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            building_id,
            10,
        );
        clear_building_anim_slot(
            &mut sim.substrate,
            &mut sim.terrain_objects,
            &mut sim.fog,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            sim.smudge_grid.as_ref(),
            &mut sim.alpha_shapes,
            building_id,
            11,
        );
        return;
    };
    emit_bunker_wall_anim(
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
        &mut sim.bunker_wall_events,
        &mut sim.expiry_listeners,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &sim.power_states,
        &mut sim.alpha_shapes,
        building_id,
        false,
        rules,
    );
    emit_bunker_wall_sound(
        &sim.substrate,
        sim.resolved_terrain.as_ref(),
        &mut sim.sound_events,
        building_id,
        false,
    );
    break_first_contact(
        &mut sim.substrate,
        &sim.interner,
        &sim.terrain_objects,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        &sim.ares_tunnels,
        sim.session.binary_frame(),
        building_id,
        rules,
    );
    if let Some(u) = sim.substrate.entities.get_mut(unit_id) {
        u.bunker.link = BunkerLink::None;
    }
    if let Some(b) = sim.substrate.entities.get_mut(building_id) {
        b.bunker.occupant = None;
    }
    reset_bunker_idle(&mut sim.substrate, building_id);
    queue_guard(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        building_id,
        rules,
    );
}

pub fn break_links_on_despawn(substrate: &mut ObjectSubstrate, id: u64) {
    let Some(e) = substrate.entities.get(id) else {
        return;
    };
    let occupant = e.bunker.occupant();
    let host = e.bunker.link().installed_in();
    if let Some(unit_id) = occupant
        && let Some(u) = substrate.entities.get_mut(unit_id)
    {
        u.bunker.link = BunkerLink::None;
    }
    if let Some(building_id) = host
        && let Some(b) = substrate.entities.get_mut(building_id)
    {
        b.bunker.occupant = None;
        if let Some(rt) = b.building.bunker_runtime.as_mut() {
            *rt = BunkerRuntime::idle();
        }
    }
}

pub(super) fn reset_bunker_idle(substrate: &mut ObjectSubstrate, building_id: u64) {
    if let Some(b) = substrate.entities.get_mut(building_id)
        && let Some(rt) = b.building.bunker_runtime.as_mut()
    {
        *rt = BunkerRuntime::idle();
    }
}

fn bunker_exit_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    building_id: u64,
    unit_id: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let building = entities.get(building_id)?;
    let unit = entities.get(unit_id)?;
    let speed_type = interner.object_type(unit.type_ref(), rules)?.speed_type;
    let seed = (
        i32::from((building.position.rx() as i16).wrapping_sub(1)),
        i32::from((building.position.ry() as i16).wrapping_add(1)),
    );
    Some(
        nearby_passable_cell(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            entities,
            terrain_objects,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            binary_frame,
            seed,
            NearbyArgs::plain(
                PassabilityArgs {
                    speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                NearbyFootprint::SINGLE,
            ),
        )
        .unwrap_or((0, 0)),
    )
}

pub(crate) fn emit_bunker_wall_anim(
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
    bunker_wall_events: &mut crate::sim::world::gated::BunkerWallEvents,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    building_id: u64,
    up: bool,
    rules: &RuleSet,
) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = bunker_wall_events;
    let Some(b) = substrate.entities.get(building_id) else {
        return;
    };
    let Some(object) = interner.object_type(b.type_ref(), rules) else {
        return;
    };
    let damaged = at_or_below_condition_yellow(
        b.health.current(),
        object.strength,
        rules.general.condition_yellow,
    );
    crate::sim::world::building_anim::set_bunker_wall_slots(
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
        building_id,
        up,
        damaged,
    );
    #[cfg(any(test, feature = "test-support"))]
    bunker_wall_events.push(crate::sim::components::BunkerWallAnimEvent {
        building_id,
        up,
        damaged,
    });
}

fn at_or_below_condition_yellow(current: i32, strength: i32, condition_yellow: f64) -> bool {
    use crate::util::native_x87::MaskedX87Ordering::{Equal, Less, Unordered};
    matches!(
        crate::sim::combat::Health::new(current).compare_ratio(strength, condition_yellow),
        Less | Equal | Unordered
    )
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::Health;
    use crate::sim::docking::bunker_install::BunkerRuntime;
    use crate::sim::docking::bunker_install::BunkerState;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::mission::MissionId;
    use crate::sim::world::RevealOutcome;

    pub(super) fn rules() -> RuleSet {
        rules_with("")
    }

    fn rules_with(extra: &str) -> RuleSet {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[VehicleTypes]\n0=TANK\n1=NOGUN\n2=NOTURRET\n3=HOVER\n4=NOBUNKER\n\n\
             [InfantryTypes]\n0=GI\n\n[AircraftTypes]\n\n\
             [BuildingTypes]\n0=NATBNK\n\n\
             [TANK]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\n\
             [NOGUN]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\n\n\
             [NOTURRET]\nStrength=400\nArmor=heavy\nSpeed=6\nPrimary=120mm\n\n\
             [HOVER]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\
             SpeedType=Hover\n\n\
             [NOBUNKER]\nStrength=400\nArmor=heavy\nSpeed=6\nTurret=yes\nPrimary=120mm\n\
             Bunkerable=no\n\n\
             [GI]\nStrength=125\nSpeed=4\nTurret=yes\nPrimary=120mm\n\n\
             [NATBNK]\nStrength=1000\nArmor=heavy\nBunker=yes\n{extra}",
        )))
        .expect("rules parse")
    }

    fn spawn_bunker(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        owner: &str,
    ) {
        let owner_id = interner.intern(owner);
        let type_id = interner.intern("NATBNK");
        let mut ge = GameEntity::new_at_frame_zero_for_test(
            sid,
            10,
            10,
            0,
            0,
            owner_id,
            Health::new(1000),
            type_id,
            EntityCategory::Structure,
            0,
            5,
            false,
        );
        ge.building.bunker_runtime = Some(BunkerRuntime::idle());
        entities.insert(ge);
    }

    fn spawn_tank(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        owner: &str,
        type_name: &str,
    ) {
        spawn_tank_at(entities, interner, sid, owner, type_name, (12, 12));
    }

    fn spawn_tank_at(
        entities: &mut EntityStore,
        interner: &mut StringInterner,
        sid: u64,
        owner: &str,
        type_name: &str,
        (rx, ry): (u16, u16),
    ) {
        let owner_id = interner.intern(owner);
        let type_id = interner.intern(type_name);
        let mut ge = GameEntity::new_at_frame_zero_for_test(
            sid,
            rx,
            ry,
            0,
            0,
            owner_id,
            Health::new(400),
            type_id,
            EntityCategory::Unit,
            0,
            5,
            true,
        );
        ge.locomotor = Some(
            crate::sim::movement::locomotor::LocomotorState::for_test_kind(
                crate::rules::locomotor_type::LocomotorKind::Drive,
            ),
        );
        ge.locomotor
            .as_mut()
            .unwrap()
            .ensure_installed_track_state();
        entities.insert(ge);
    }

    #[test]
    fn install_clears_a_network_group_slot() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        let owner = sim.interner.get("Americans");
        sim.session.set_current_house_for_test(owner);
        let assign = crate::sim::command::Command::AssignControlGroup {
            group: 4,
            entity_ids: vec![1],
        };
        assert!(sim.apply_command("Americans", &assign, Some(&rules)));
        assert_eq!(sim.projected_control_groups()[5], [1]);

        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );
        assert!(sim.projected_control_groups()[5].is_empty());
        assert_eq!(sim.substrate.entities.get(1).unwrap().control_group(), -1);
    }

    #[test]
    fn install_writes_both_sides_deselects_without_limbo_and_emits_up_sound() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );

        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .position
            .set_z_for_test(2);
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );

        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .selection
            .set_selected_for_test(true);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .assign_object_group(4);
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let bunker = sim.substrate.entities.get(2).unwrap();
        assert_eq!(bunker.bunker.occupant(), Some(1));
        assert_eq!(
            bunker.building.bunker_runtime.unwrap().state(),
            BunkerState::Occupied
        );

        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::Installed(2));
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "install leaves the unit active"
        );
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert!(!unit.seldom.selection.is_selected());
        assert_eq!(unit.object_group(), -1);
        let follow: Vec<_> = sim
            .take_lifecycle_outputs_for_test()
            .into_iter()
            .filter(|output| {
                matches!(
                    output,
                    crate::sim::world::LifecycleOutput::FollowReleased { .. }
                )
            })
            .collect();
        assert_eq!(
            follow,
            [crate::sim::world::LifecycleOutput::FollowReleased { stable_id: 1 }],
            "UpdateBunker clears membership before Deselect releases Follow"
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(
            unit.mission.current(),
            MissionId::from_known(MissionType::Guard)
        );

        let up: Vec<_> = sim
            .sound_events
            .iter()
            .filter_map(|e| match e {
                SimSoundEvent::BunkerWallsUp { world } => Some(*world),
                _ => None,
            })
            .collect();

        assert_eq!(
            up,
            [crate::sim::anim_class::AnimWorldCoord {
                x: 10 * 256 + 128,
                y: 10 * 256 + 128,
                z: 208,
            }],
            "exactly one walls-up sound on install, at the bunker's Location"
        );
    }

    #[test]
    fn break_clears_both_sides_and_returns_unit() {
        let mut sim = Simulation::new();
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let released = break_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            2,
        );
        assert_eq!(released, Some(1));
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::None
        );
    }

    pub(super) fn installed_sim() -> Simulation {
        let mut sim = Simulation::new();

        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let rules = rules();
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
        );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );
        sim.sound_events.clear_for_test();
        sim
    }

    #[test]
    fn a_destroyed_bunker_releases_its_tank_before_the_contact_c4() {
        use crate::sim::combat::{
            EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags, world_receiver,
        };
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let rules = rules_with(
            "[CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n\
             [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank_at(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
            (10, 10),
        );
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(1);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .radio_contacts
            .insert(2);
        let event = EntityDamageEvent::direct_receiver(
            2,
            2000,
            0,
            RAD_NO_ATTACKER,
            None,
            sim.interner.intern("C4"),
            ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        );
        world_receiver::commit_entities(
            &mut sim,
            &mut world_receiver::ReceiverRun::default(),
            &[event],
            None,
            &rules,
            Some(crate::sim::tiberium::test_support::overlay_registry()),
            &mut Vec::new(),
        );
        assert!(
            !sim.substrate
                .entities
                .get(2)
                .unwrap()
                .lifecycle
                .object_alive()
        );
        let tank = sim.substrate.entities.get(1).unwrap();
        assert!(tank.lifecycle.object_alive(), "the bunkered tank survives");
        assert_eq!(tank.health.current(), 400);
        assert_eq!(tank.bunker.link(), BunkerLink::None);
    }

    #[test]
    fn a_splash_killing_the_bunker_leaves_the_installed_tank_alive() {
        use crate::sim::combat::{combat_aoe, world_receiver};
        use crate::sim::projectile::ProjectileCoord;

        let rules = rules_with(
            "[CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n1=SPLASH\n\
             [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [SPLASH]\nCellSpread=.9\nPercentAtMax=1\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );

        spawn_tank_at(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
            (10, 10),
        );
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let warhead = rules.warhead("SPLASH").unwrap();
        let warhead_ref = sim.interner.intern("SPLASH");

        let impact = ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0);
        let (rx, ry, sub_x, sub_y, z_leptons) =
            crate::sim::combat::detonation_anim::projectile_impact_cell(impact);
        let area = world_receiver::collect_area(
            &mut sim,
            &rules,
            None,
            (rx, ry),
            2000,
            warhead,
            true,
            (0, None, warhead_ref),
            Some(combat_aoe::AoEAirImpact {
                sub_x,
                sub_y,
                z_leptons,
            }),
            z_leptons.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32),
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert!(
            matches!(
                area.receivers.first(),
                Some(combat_aoe::AreaDamageReceiver::Entity(event)) if event.target_id == 1
            ),
            "the tank's record dispatches first: {:?}",
            area.receivers
        );
        let mut run = world_receiver::ReceiverRun::default();
        let _ = world_receiver::commit_area_with_dispatch(
            &mut sim,
            &mut run,
            &area.receivers,
            &rules,
            None,
            &mut Vec::new(),
        );

        assert!(
            !sim.substrate
                .entities
                .get(2)
                .unwrap()
                .lifecycle
                .object_alive(),
            "the bunker dies to the splash"
        );
        let tank = sim.substrate.entities.get(1).unwrap();
        assert!(tank.lifecycle.object_alive(), "the installed tank survives");
        assert_eq!(
            tank.health.current(),
            400,
            "the gate nullified, not reduced"
        );
        assert_eq!(tank.bunker.link(), BunkerLink::None, "ejected alive");
    }

    #[test]
    fn retail_bunker_splash_at_the_target_coord_leaves_the_installed_tank_alive() {
        use crate::sim::combat::{combat_aoe, world_receiver};
        use crate::sim::command::{Command, CommandEnvelope};
        use crate::sim::movement::ground_pose::object_center_xy;
        use crate::sim::projectile::ProjectileCoord;

        let Some(mut rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art()
        else {
            return;
        };
        let Some((_, mut assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        crate::map::theater::load_theater(&mut assets, "TEMPERATE").unwrap();
        let wall_names = ["NATBNK_A", "NATBNK_B", "NATBNK_AD", "NATBNK_BD"].map(str::to_owned);
        assert_eq!(
            rules.bind_anim_class_assets(&wall_names, &assets, "TEM", "TEMPERATE"),
            0
        );
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4594_70);
        crate::sim::world::intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        sim.set_input_delay_ticks(0);
        sim.session.set_binary_frame_for_test(1);
        let bunker = sim
            .spawn_object("NATBNK", "Americans", 10, 10, 0, &rules)
            .unwrap();
        let tank = sim
            .spawn_object("LTNK", "Americans", 6, 10, 0, &rules)
            .unwrap();
        let owner = sim.interner.intern("Americans");
        sim.queue_command(CommandEnvelope::new(
            owner,
            sim.session.tick() + 1,
            Command::clicked_mission(
                tank,
                crate::sim::mission::MissionType::Enter,
                crate::sim::combat::TargetKind::Entity(bunker),
            ),
        ));
        for _ in 0..600 {
            let commands = sim.take_due_commands();
            let grid = crate::sim::world::path_grid_snapshot(&sim.path_grid);
            sim.advance_tick(&commands, Some(&rules), grid.as_deref(), None, 33);
            if sim
                .substrate
                .entities
                .get(bunker)
                .unwrap()
                .building
                .bunker_runtime
                .as_ref()
                .unwrap()
                .state()
                == crate::sim::docking::bunker_install::BunkerState::Occupied
            {
                break;
            }
        }
        assert_eq!(
            sim.substrate
                .entities
                .get(bunker)
                .unwrap()
                .building
                .bunker_runtime
                .as_ref()
                .unwrap()
                .state(),
            crate::sim::docking::bunker_install::BunkerState::Occupied,
            "install completed"
        );
        assert_eq!(
            sim.substrate.entities.get(tank).unwrap().bunker.link(),
            BunkerLink::Installed(bunker)
        );

        let tank_hp_before = sim.substrate.entities.get(tank).unwrap().health.current();

        let impact = {
            let bunker_entity = sim.substrate.entities.get(bunker).unwrap().clone();
            let center = object_center_xy(&bunker_entity);
            ProjectileCoord::new(center[0], center[1], 0)
        };
        let warhead = rules.warhead("V3WH").unwrap();
        let warhead_ref = sim.interner.intern("V3WH");
        let (rx, ry, sub_x, sub_y, z_leptons) =
            crate::sim::combat::detonation_anim::projectile_impact_cell(impact);
        let area = world_receiver::collect_area(
            &mut sim,
            &rules,
            None,
            (rx, ry),
            2000,
            warhead,
            true,
            (0, None, warhead_ref),
            Some(combat_aoe::AoEAirImpact {
                sub_x,
                sub_y,
                z_leptons,
            }),
            z_leptons.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32),
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert!(
            matches!(
                area.receivers.first(),
                Some(combat_aoe::AreaDamageReceiver::Entity(event)) if event.target_id == tank
            ),
            "the tank's record dispatches first: {:?}",
            area.receivers
        );
        let mut run = world_receiver::ReceiverRun::default();
        let _ = world_receiver::commit_area_with_dispatch(
            &mut sim,
            &mut run,
            &area.receivers,
            &rules,
            None,
            &mut Vec::new(),
        );

        assert!(
            !sim.substrate
                .entities
                .get(bunker)
                .unwrap()
                .lifecycle
                .object_alive(),
            "the bunker dies to the splash"
        );
        let tank_after = sim.substrate.entities.get(tank).unwrap();
        assert!(
            tank_after.lifecycle.object_alive(),
            "the installed tank survives the splash"
        );
        assert_eq!(
            tank_after.health.current(),
            tank_hp_before,
            "the gate nullified the tank's record"
        );
        assert_eq!(
            tank_after.bunker.link(),
            BunkerLink::None,
            "ejected when the bunker died"
        );
    }

    #[test]
    fn a_penetrating_splash_kills_the_installed_tank_then_the_bunker() {
        use crate::sim::combat::{combat_aoe, world_receiver};
        use crate::sim::projectile::ProjectileCoord;

        let rules = rules_with(
            "[CombatDamage]\nC4Warhead=C4\n[Warheads]\n0=C4\n1=PENETRATOR\n\
             [C4]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             [PENETRATOR]\nCellSpread=.9\nPercentAtMax=1\nPenetratesBunker=yes\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        );
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        spawn_bunker(
            &mut sim.substrate.entities,
            &mut sim.interner,
            2,
            "Americans",
        );
        spawn_tank_at(
            &mut sim.substrate.entities,
            &mut sim.interner,
            1,
            "Americans",
            "TANK",
            (10, 10),
        );
        assert!(matches!(sim.reveal(2), RevealOutcome::Revealed { .. }));
        assert!(matches!(sim.reveal(1), RevealOutcome::Revealed { .. }));
        install_bunker_link(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.lifecycle_outputs,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            2,
            1,
            &rules,
        );

        let warhead = rules.warhead("PENETRATOR").unwrap();
        let warhead_ref = sim.interner.intern("PENETRATOR");
        let impact = ProjectileCoord::new(10 * 256 + 128, 10 * 256 + 128, 0);
        let (rx, ry, sub_x, sub_y, z_leptons) =
            crate::sim::combat::detonation_anim::projectile_impact_cell(impact);
        let area = world_receiver::collect_area(
            &mut sim,
            &rules,
            None,
            (rx, ry),
            2000,
            warhead,
            true,
            (0, None, warhead_ref),
            Some(combat_aoe::AoEAirImpact {
                sub_x,
                sub_y,
                z_leptons,
            }),
            z_leptons.div_euclid(crate::util::lepton::LEPTONS_PER_LEVEL as i32),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let mut run = world_receiver::ReceiverRun::default();
        let _ = world_receiver::commit_area_with_dispatch(
            &mut sim,
            &mut run,
            &area.receivers,
            &rules,
            None,
            &mut Vec::new(),
        );

        let tank = sim.substrate.entities.get(1).unwrap();
        assert!(
            !tank.lifecycle.object_alive(),
            "the penetrating splash kills the installed tank"
        );
        assert_eq!(
            tank.bunker.link(),
            BunkerLink::None,
            "the kill instant cleared the tank's link"
        );
        let bunker = sim.substrate.entities.get(2).unwrap();
        assert!(
            !bunker.lifecycle.object_alive(),
            "the bunker's record read the emptied occupant and took the splash"
        );
        assert_eq!(
            bunker.bunker.occupant(),
            None,
            "occupant cleared at the kill"
        );
    }

    #[test]
    fn assign_target_redirects_a_bunkered_tank_to_its_bunker() {
        use crate::sim::combat::TargetKind;
        use crate::sim::mission::concrete_effects::assign_target_stored;
        let mut sim = installed_sim();
        let rules = rules();
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            3,
            "Russians",
            "TANK",
        );
        spawn_tank(
            &mut sim.substrate.entities,
            &mut sim.interner,
            4,
            "Russians",
            "MAGNET",
        );
        let magnet_rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=MAGNET\n\n[InfantryTypes]\n\n[AircraftTypes]\n\n\
             [BuildingTypes]\n\n[MAGNET]\nStrength=400\nPrimary=MagBeam\n\n\
             [WeaponTypes]\n0=MagBeam\n\n[MagBeam]\nDamage=1\nRange=5\nWarhead=Mag\n\n\
             [Warheads]\n0=Mag\n\n[Mag]\nIsLocomotor=yes\n",
        ))
        .unwrap();
        let tank = Some(TargetKind::Entity(1));
        let stored = |sim: &Simulation, receiver, rules| {
            assign_target_stored(
                &sim.substrate.entities,
                sim.terrain_objects.objects(),
                receiver,
                tank,
                Some((rules, &sim.interner)),
            )
        };
        assert_eq!(stored(&sim, 3, &rules), tank);
        assert_eq!(stored(&sim, 4, &magnet_rules), Some(TargetKind::Entity(2)));
        sim.substrate
            .entities
            .get_mut(3)
            .unwrap()
            .seldom
            .airstrike
            .set_test_link(Some(3));
        assert_eq!(stored(&sim, 3, &rules), Some(TargetKind::Entity(2)));
        let own = assign_target_stored(
            &sim.substrate.entities,
            sim.terrain_objects.objects(),
            3,
            Some(TargetKind::Entity(3)),
            None,
        );
        assert_eq!(own, Some(TargetKind::Cell(12, 12)));

        for _ in 0..2 {
            let held = stored(&sim, 3, &rules);
            let receiver = sim.substrate.entities.get_mut(3).unwrap();
            crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                receiver,
                tank,
                held,
                rules.ares_form(),
                rules.npatch_fixes(),
            );
            assert_eq!(receiver.attack_target.target(), Some(TargetKind::Entity(2)));
        }

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .bunker
            .set_bunker_link_for_test(BunkerLink::None);
        assert_eq!(stored(&sim, 3, &rules), tank);
    }

    fn down_sounds(sounds: &FrameChannel<SimSoundEvent>) -> usize {
        sounds
            .iter()
            .filter(|e| matches!(e, SimSoundEvent::BunkerWallsDown { .. }))
            .count()
    }

    #[test]
    fn release_normal_forces_without_teleporting_queues_move_and_plays_down_sound() {
        let mut sim = installed_sim();
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(unit.seldom.in_logic_vector.is_member(), "unit revealed");
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert_eq!((unit.position.rx(), unit.position.ry()), (12, 12));

        assert_eq!(
            unit.navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(9, 11))
        );
        assert_eq!(
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|runtime| runtime.retained())
                .unwrap()
                .track()
                .turn_index(),
            0x47
        );

        assert_eq!(
            unit.mission.queued(),
            MissionId::from_known(MissionType::Move)
        );
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
        assert_eq!(
            down_sounds(&sim.sound_events),
            1,
            "one walls-down on normal eject"
        );
    }

    #[test]
    fn release_normal_exit_skips_raw_occupied_cells_around_the_seed() {
        let mut sim = installed_sim();
        let seed = (9u16, 11u16);
        let exit = (10u16, 12u16);
        for dx in -1i32..=1 {
            for dy in -1i32..=1 {
                let cell = (
                    (i32::from(seed.0) + dx) as u16,
                    (i32::from(seed.1) + dy) as u16,
                );
                if cell != exit {
                    sim.substrate
                        .raw_cell_occupation
                        .mark_ground(cell.0, cell.1, 0x01);
                }
            }
        }
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().navigation.nav_com(),
            Some(crate::sim::components::NavTargetRef::cell(exit.0, exit.1))
        );
    }

    #[test]
    fn release_sell_destroy_forces_without_reposition_no_move_no_sound() {
        let mut sim = installed_sim();
        release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            2,
            &rules(),
        );
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "unit remains active"
        );
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert_eq!((unit.position.rx(), unit.position.ry()), (12, 12));
        assert_eq!(unit.body_facing.destination(), 0);
        assert_eq!(
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|runtime| runtime.retained())
                .unwrap()
                .track()
                .turn_index(),
            0x47
        );
        assert_eq!(
            unit.mission.current(),
            MissionId::from_known(MissionType::Guard),
            "no Move order"
        );
        assert_eq!(down_sounds(&sim.sound_events), 0, "sell teardown is silent");
    }

    #[test]
    fn clear_bunker_plays_down_sound_but_does_not_reposition() {
        let mut sim = installed_sim();
        clear_bunker(&mut sim, 2, &rules());
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "clear preserves live membership"
        );
        assert!(unit.lifecycle.object_alive());
        assert!(!unit.lifecycle.in_limbo());
        assert!(unit.lifecycle.cell_marked());
        assert_eq!(
            (unit.position.rx(), unit.position.ry()),
            (12, 12),
            "not repositioned"
        );
        assert_eq!(down_sounds(&sim.sound_events), 1, "one walls-down on clear");
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
    }

    #[test]
    fn despawn_safety_net_clears_surviving_side() {

        let mut sim = installed_sim();
        break_links_on_despawn(&mut sim.substrate, 2);
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::None
        );

        let mut sim = installed_sim();
        break_links_on_despawn(&mut sim.substrate, 1);
        assert_eq!(
            sim.substrate.entities.get(2).unwrap().bunker.occupant(),
            None
        );
    }

    #[test]
    fn uninit_bunker_clears_occupant_back_link() {

        let mut sim = installed_sim();
        sim.uninit(2);
        assert_eq!(
            sim.substrate.entities.get(1).unwrap().bunker.link(),
            BunkerLink::None
        );
    }

    fn down_anim_events(bunker_wall_events: &BunkerWallEvents) -> usize {
        bunker_wall_events.iter().filter(|e| !e.up).count()
    }

    #[test]
    fn release_normal_emits_one_walls_down_anim_event() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(
            down_anim_events(&sim.bunker_wall_events),
            1,
            "one walls-down anim on normal eject"
        );
        let ev = sim.bunker_wall_events.iter().find(|e| !e.up).unwrap();
        assert_eq!(ev.building_id, 2);
        assert!(
            !ev.damaged,
            "full-health bunker uses the non-damaged variant"
        );
    }

    #[test]
    fn clear_bunker_emits_one_walls_down_anim_event() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        clear_bunker(&mut sim, 2, &rules());
        assert_eq!(
            down_anim_events(&sim.bunker_wall_events),
            1,
            "one walls-down anim on clear"
        );
    }

    #[test]
    fn release_sell_destroy_emits_no_anim_event() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();
        release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            2,
            &rules(),
        );
        assert!(
            sim.bunker_wall_events.is_empty(),
            "sell/destroy teardown emits no wall anim (UndockUnit)"
        );
    }

    #[test]
    fn walls_down_damaged_flag_set_below_condition_yellow() {
        let mut sim = installed_sim();
        sim.bunker_wall_events.clear();

        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .health
            .set_for_test(400);
        release_normal(
            &mut sim,
            2,
            &rules(),
            &mut crate::sim::world::FrameEffects::default(),
        );
        let ev = sim.bunker_wall_events.iter().find(|e| !e.up).unwrap();
        assert!(
            ev.damaged,
            "below-ConditionYellow bunker selects the damaged variant"
        );
    }

    #[test]
    fn sell_occupied_bunker_starts_release_track_without_teleport() {
        let mut rules = rules();
        rules.set_buildup_control_for_test("NATBNK", [0, 25, 2]);
        let mut sim = installed_sim();
        assert!(crate::sim::production::sell_building_now_for_test(
            &mut sim, &rules, 2
        ));
        let unit = sim.substrate.entities.get(1).unwrap();
        assert_eq!(unit.bunker.link(), BunkerLink::None);
        assert!(
            unit.seldom.in_logic_vector.is_member(),
            "occupant remains active after sell"
        );
        assert_eq!((unit.position.rx(), unit.position.ry()), (12, 12));
        assert_eq!(
            unit.locomotor
                .as_ref()
                .and_then(|loco| loco.selected_drive_runtime())
                .and_then(|runtime| runtime.retained())
                .unwrap()
                .track()
                .turn_index(),
            0x47
        );
        assert_eq!(
            down_sounds(&sim.sound_events),
            0,
            "sell is silent (UndockUnit)"
        );
    }
}

#[cfg(test)]
#[path = "bunker_release_tests.rs"]
mod release_tests;
