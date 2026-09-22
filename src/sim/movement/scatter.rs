use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{LocomotorKind, MovementZone};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::veterancy::RANK_ELITE_U16;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::world::CallFollowUp;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::locomotor::MovementLayer;
use super::scatter_cell::OctantJitter;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::scatter_cell::foot_scatter_neighbor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::LayerIds;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::owner_is_human;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ScatterFlags {

    pub(super) forced: bool,

    pub(super) no_kidding: bool,
}

impl ScatterFlags {
    pub(crate) const fn new(forced: bool, no_kidding: bool) -> Self {
        Self { forced, no_kidding }
    }
}

pub(super) fn mission_permits_scatter(entity: &GameEntity, rules: &RuleSet) -> bool {
    crate::sim::mission::control::current_control(rules, &entity.mission)
        .is_none_or(|entry| entry.scatter)
}

pub(super) fn unit_scatter_admitted(
    interner: &StringInterner,
    unit: &GameEntity,
    flags: ScatterFlags,
    rules: &RuleSet,
    binary_frame: u32,
) -> bool {

    if rules.ares_form() && unit.driver_killed() {
        return false;
    }
    if matches!(unit.mission.effective().raw(), 0 | 6 | 16)
        || interner
            .object_type_in_category(
                unit.type_ref(),
                crate::rules::object_type::ObjectCategory::Vehicle,
                rules,
            )
            .is_some_and(|ty| ty.is_train)
    {
        return false;
    }
    let Some(locomotor) = unit.locomotor.as_ref() else {
        return false;
    };
    locomotor.active_kind() != LocomotorKind::Teleport
        && (flags.forced || mission_permits_scatter(unit, rules))
        && !unit.body_facing.is_rotating(binary_frame)
        && (flags.no_kidding || unit.navigation.nav_com().is_none())
        && !unit.is_deployed()
        && locomotor.is_powered()
}

#[derive(Clone, Copy, Debug)]
pub(super) struct ScatterTechno {
    pub(super) has_scatter_ability: bool,
    pub(super) house_iq: i32,
}

impl ScatterTechno {
    pub(super) fn from_entity(
        entity: &GameEntity,
        rules: &RuleSet,
        houses: &crate::sim::houses::Houses,
        interner: &StringInterner,
    ) -> Self {
        use crate::sim::combat::veterancy::has_weapon_ability;
        Self {
            has_scatter_ability: interner.object_type(entity.type_ref(), rules).is_some_and(
                |object| {
                    has_weapon_ability(
                        entity.veterancy.rank_kind(),
                        object,
                        crate::rules::object_type::Ability::Scatter,
                    )
                },
            ),

            house_iq: houses
                .get(&entity.owner())
                .map_or(0, |house| house.current_iq()),
        }
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub(super) struct ScatterEligibility {

    pub(super) player_scatter: bool,

    pub(super) iq_scatter: i32,
}

impl ScatterEligibility {
    pub(super) fn from_rules(rules: &RuleSet) -> Self {
        Self {
            player_scatter: rules.general.player_scatter,
            iq_scatter: rules.general.iq_scatter,
        }
    }
}

pub(super) fn scatter_dispatch_allowed(
    eligibility: ScatterEligibility,
    no_kidding: bool,
    elite_in_cell: bool,
    techno: Option<ScatterTechno>,
) -> bool {
    elite_in_cell
        || no_kidding
        || eligibility.player_scatter
        || techno.is_some_and(|facts| {
            facts.has_scatter_ability || facts.house_iq >= eligibility.iq_scatter
        })
}

pub(super) fn retain_scatter_admitted(
    occupants: &mut LayerIds,
    no_kidding: bool,
    rules: &RuleSet,
    entities: &EntityStore,
    houses: &crate::sim::houses::Houses,
    interner: &StringInterner,
) {
    let eligibility = ScatterEligibility::from_rules(rules);
    let elite_in_cell = !no_kidding
        && occupants.iter().any(|&id| {
            entities
                .get(id)

                .is_some_and(|entity| entity.veterancy.rank() >= RANK_ELITE_U16)
        });
    occupants.retain(|&id| {
        entities.get(id).is_some_and(|occupant| {
            scatter_dispatch_allowed(
                eligibility,
                no_kidding,
                elite_in_cell,
                Some(ScatterTechno::from_entity(
                    occupant, rules, houses, interner,
                )),
            )
        })
    });
}

const RECEIVE_DAMAGE_SCATTER_FLAGS: ScatterFlags = ScatterFlags::new(true, false);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum DamageRetaliation {
    Accepted,
    Refused,
}

fn receive_damage_scatter_admitted(
    entity: &GameEntity,
    retaliation: DamageRetaliation,
    human: bool,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Result<bool, String> {
    if !matches!(
        entity.category(),
        EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
    ) {
        return Ok(false);
    }
    let refused = retaliation == DamageRetaliation::Refused;
    if refused
        && (!mission_permits_scatter(entity, rules)
            || entity.seldom.tether.partner().is_some()
            || super::motion_query::is_moving(entity)
                .ok_or("damage Scatter requires an active locomotor Is_Moving")?)
    {
        return Ok(false);
    }
    if entity.attack_target.target().is_some() || entity.navigation.nav_com().is_some() {
        return Ok(false);
    }
    if refused {
        if entity.category() == EntityCategory::Aircraft {
            return Ok(false);
        }
        if !human {
            return Ok(true);
        }
    }
    if rules.general.player_scatter {
        return Ok(true);
    }
    let object = interner
        .object_type(entity.type_ref(), rules)
        .ok_or("damage Scatter requires a Techno type")?;
    Ok(crate::sim::combat::veterancy::has_weapon_ability(
        entity.veterancy.rank_kind(),
        object,
        crate::rules::object_type::Ability::Scatter,
    ))
}

pub(crate) fn receive_damage_scatter(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &crate::sim::houses::Houses,
    id: u64,
    retaliation: DamageRetaliation,
    rules: &RuleSet,
) -> Result<(), String> {
    let Some(entity) = entities.get(id) else {
        return Ok(());
    };

    if entity.locomotor.is_none() {
        return Ok(());
    }
    let human = owner_is_human(session, houses, entity.owner());
    if !receive_damage_scatter_admitted(entity, retaliation, human, rules, interner)? {
        return Ok(());
    }
    call_follow_ups.scatter(id, None, RECEIVE_DAMAGE_SCATTER_FLAGS);
    Ok(())
}

pub(crate) fn foot_idle_scatter(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
) {
    if binary_frame & 0x3F != 0x3F {
        return;
    }
    let (Some(entity), Some(terrain)) = (entities.get(id), resolved_terrain) else {
        return;
    };
    if !entity.category().is_foot() || entity.navigation.nav_com().is_some() || entity.on_bridge() {
        return;
    }
    let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let location = super::ground_pose::position_world_coord(&entity.position);
    let cell = super::ground_pose::query_object_cell(&cells, location);
    if cells.ground_fields(cell).1 != 0
        || !super::ground_pose::terrain_projection_differs(&cells, [location.x, location.y])
        || super::air_movement::current_fly_height(entity, Some(terrain)) != 0
    {
        return;
    }
    call_follow_ups.scatter(id, None, ScatterFlags::new(true, false));
}

impl Simulation {

    pub(crate) fn scatter(
        &mut self,
        id: u64,
        source: Option<DriveCoord>,
        flags: ScatterFlags,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let Some(entity) = self.substrate.entities.get(id) else {
            return Ok(false);
        };
        let source = source.filter(|coord| *coord != super::foot_coordinate::NULL_COORD);
        match (entity.category(), source) {
            (EntityCategory::Unit, None) => {
                unit_scatter_null(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    self.zone_grid.as_ref(),
                    self.path_grid.as_deref(),
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    self.session.binary_frame(),
                    id,
                    flags,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                Ok(false)
            }
            (EntityCategory::Unit, Some(source)) => {
                let scattered = unit_scatter_from(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &self.team_script_vm,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    id,
                    source,
                    flags,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                scattered?;
                Ok(false)
            }
            (EntityCategory::Infantry, None) => {
                self.infantry_scatter_null(id, flags, rules, registry, frame_effects)
            }
            (EntityCategory::Infantry, Some(source)) => {
                self.infantry_scatter_from(
                    id,
                    (source.x, source.y),
                    flags,
                    rules,
                    registry,
                    frame_effects,
                )?;
                Ok(false)
            }
            (EntityCategory::Aircraft, _) => {
                if mission_permits_scatter(entity, rules) {
                    crate::sim::aircraft::enter_idle_mode_for(self, id, rules, frame_effects);
                }
                Ok(false)
            }
            _ => Ok(false),
        }
    }
}

fn unit_scatter_null(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    flags: ScatterFlags,
    rules: &RuleSet,
) {
    let Some(unit) = entities.get(id) else {
        return;
    };
    if !unit_scatter_admitted(interner, unit, flags, rules, binary_frame) {
        return;
    }
    if let Some(cell) = scatter_nearby_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        id,
        rules,
    ) {

        call_follow_ups.push(CallFollowUp::UnitDestination {
            id,
            target: NavTargetRef::cell(cell.0, cell.1),
            clear_queue: true,
        });
    }
}

pub(super) fn unit_scatter_from(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &crate::sim::houses::Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    source: DriveCoord,
    flags: ScatterFlags,
    rules: &RuleSet,
) -> Result<(), String> {
    let Some(unit) = entities.get(id) else {
        return Ok(());
    };
    if !unit_scatter_admitted(interner, unit, flags, rules, session.binary_frame())
        || crate::sim::mission::control::current_control(rules, &unit.mission)
            .is_some_and(|entry| entry.paralyzed)
        || unit.miner().is_some_and(|miner| miner.unload_active())
        || (unit.navigation.nav_com().is_some() && unit.turret_rotation_latch.is_set())
    {
        return Ok(());
    }
    if crate::sim::combat::target_present(unit.attack_target.target(), &*entities, terrain_objects)
        && !flags.forced
        && rng.next_range_u32_inclusive(1, 4) != 1
    {
        return Ok(());
    }
    let current = super::foot_coordinate::current_coordinate(unit);
    let start = super::scatter_cell::source_start_direction(
        (current.x, current.y),
        (source.x, source.y),
        OctantJitter::Unit,
        &mut *rng,
    );
    let Some(cell) = foot_scatter_neighbor(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        &*entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        id,
        start,
        rules,
    )?
    else {
        return Ok(());
    };
    if let Some(unit) = entities.get_mut(id) {
        crate::sim::mission::authority::queue_entity_mission_deferred(
            unit,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Move),
        );
    }
    call_follow_ups.push(CallFollowUp::UnitDestination {
        id,
        target: NavTargetRef::cell(cell.0, cell.1),
        clear_queue: true,
    });
    Ok(())
}

pub(super) fn scatter_nearby_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<(u16, u16)> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let on_bridge = entity.on_bridge();
    let seed = foot_navigation_coordinate(entities, terrain, id).ok()?;
    let seed = (
        i32::from((seed.x / 256) as i16),
        i32::from((seed.y / 256) as i16),
    );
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
        NearbyArgs {
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: on_bridge,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
}

pub(crate) fn scatter_cell_objects(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    cell: (u16, u16),
    layer: MovementLayer,
    source: Option<DriveCoord>,
    flags: ScatterFlags,
    rules: &RuleSet,
) {
    let mut admitted = occupancy
        .get(cell.0, cell.1)
        .map_or_else(LayerIds::new, |occ| occ.snapshot_layer(layer));
    retain_scatter_admitted(
        &mut admitted,
        flags.no_kidding,
        rules,
        entities,
        houses,
        interner,
    );
    for id in admitted {
        call_follow_ups.scatter(id, source, flags);
    }
}

pub(crate) fn scatter_target_cell_from(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &crate::sim::houses::Houses,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    firer: u64,
    target: crate::sim::combat::TargetKind,
    rules: &RuleSet,
) {
    let Some(actor) = entities.get(firer) else {
        return;
    };
    let source = super::ground_pose::object_location(actor, resolved_terrain.as_ref());
    let cells = resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let Some(cell) = super::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    )
    .and_then(|coord| Simulation::map_coord_cell(resolved_terrain, coord.x, coord.y)) else {
        return;
    };
    scatter_cell_objects(
        occupancy,
        entities,
        call_follow_ups,
        interner,
        houses,
        cell,
        MovementLayer::Ground,
        Some(source),
        ScatterFlags::new(true, false),
        rules,
    );
}

#[cfg(all(test, tests_sim_movement))]
#[path = "scatter_tests.rs"]
mod tests;
