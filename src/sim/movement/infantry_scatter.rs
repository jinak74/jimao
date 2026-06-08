use super::infantry_action::DO_UNDEPLOY;
use super::scatter::{ScatterFlags, mission_permits_scatter};
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_jumpjet_destination::prepare_jumpjet_infantry_destination;
use crate::sim::movement::jumpjet_movement::jumpjet_foot_destination;
use crate::sim::movement::navcom::begin_foot_destination;
use crate::sim::movement::navcom::foot_null_destination;
use crate::sim::movement::scatter::scatter_nearby_cell;
use crate::sim::movement::scatter_cell::foot_scatter_neighbor;
use crate::sim::movement::teleport_movement::teleport_move_to;
use crate::sim::movement::walk_path::infantry_stop_driver;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::cell_overlay;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::owner_is_human;

fn represented_infantry_destination(actor: &crate::sim::game_entity::GameEntity) -> bool {
    actor.category() == crate::map::entities::EntityCategory::Infantry
        && actor
            .locomotor
            .as_ref()
            .is_some_and(|loco| match loco.active_kind() {
                LocomotorKind::Walk
                | LocomotorKind::Drive
                | LocomotorKind::Ship
                | LocomotorKind::Hover
                | LocomotorKind::Mech
                | LocomotorKind::Teleport => true,
                LocomotorKind::Jumpjet => loco.jumpjet_runtime().is_some(),
                _ => false,
            })
}

const DEPLOY_DOINGS: std::ops::RangeInclusive<i32> = 0x1B..=0x1E;

enum EnterRadioArm {

    Continue,

    Queued,

    Docking,
}

#[derive(Clone, Copy, Debug)]
pub(super) struct InfantryScatterFacts {

    pub(super) doing: i32,

    pub(super) moving: bool,

    pub(super) mission_scatter: bool,

    pub(super) fraidycat: bool,

    pub(super) has_target: bool,

    pub(super) player_scatter: bool,

    pub(super) scatter_ability: bool,

    pub(super) human: bool,

    pub(super) in_team: bool,
}

pub(super) fn infantry_scatter_gates_admit(
    facts: &InfantryScatterFacts,
    flags: ScatterFlags,
) -> Option<bool> {
    let forced = flags.forced && !facts.moving;
    if !forced && (!facts.mission_scatter || (!facts.fraidycat && facts.has_target)) {
        return Some(false);
    }
    if !crate::rules::infantry_sequence::scatter_allowed_by_doing(facts.doing)? {
        return Some(false);
    }
    if forced {
        return Some(true);
    }
    let owner_gated =
        !facts.player_scatter && !facts.scatter_ability && !flags.no_kidding && facts.human;
    Some(facts.fraidycat && !(owner_gated && !facts.in_team))
}

impl Simulation {

    #[cfg(test)]
    pub(super) fn infantry_scatter_admitted(
        &mut self,
        id: u64,
        flags: ScatterFlags,
        rules: &RuleSet,
    ) -> Result<bool, String> {
        infantry_scatter_admitted(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            flags,
            rules,
        )
    }
}

pub(super) fn infantry_scatter_admitted(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    flags: ScatterFlags,
    rules: &RuleSet,
) -> Result<bool, String> {
    let infantry = substrate
        .entities
        .get(id)
        .ok_or("Scatter lost its infantryman")?;

    if rules.ares_form() && infantry.deactivated.is_offline() {
        return Ok(false);
    }
    let doing = infantry
        .mission_leaf
        .as_infantry()
        .ok_or("Scatter requires an Infantry Doing")?
        .doing();
    let human = owner_is_human(session, houses, infantry.owner());
    if DEPLOY_DOINGS.contains(&doing) {
        if flags.forced && flags.no_kidding {
            infantry_do_action(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                substrate,
                interner,
                terrain_objects,
                session,
                debug_tools,
                rng,
                fog,
                alliances,
                lifecycle_test_events,
                sounds,
                teams,
                houses,
                zone_grid,
                path_grid_slot,
                resolved_terrain,
                shared_cell_dummy,
                overlays,
                ares_firestorm,
                triggers,
                id,
                DO_UNDEPLOY,
                false,
                rules,
            )?;
        } else if human {
            return Ok(false);
        }
    }
    let infantry = substrate
        .entities
        .get(id)
        .ok_or("Scatter lost its infantryman")?;
    let object = entity_object_type(&*interner, infantry, rules)
        .ok_or("Scatter requires an Infantry type")?;

    let moving = flags.forced
        && super::motion_query::is_moving(infantry)
            .ok_or("Scatter requires an active locomotor Is_Moving")?;
    let facts = InfantryScatterFacts {
        doing: infantry
            .mission_leaf
            .as_infantry()
            .ok_or("Scatter requires an Infantry Doing")?
            .doing(),
        moving,
        mission_scatter: mission_permits_scatter(infantry, rules),
        fraidycat: object.fraidycat,
        has_target: infantry.attack_target.target().is_some(),
        player_scatter: rules.general.player_scatter,
        scatter_ability: crate::sim::combat::veterancy::has_weapon_ability(
            infantry.veterancy.rank_kind(),
            object,
            crate::rules::object_type::Ability::Scatter,
        ),
        human,
        in_team: teams.team_for_member(id).is_some(),
    };
    infantry_scatter_gates_admit(&facts, flags)
        .ok_or_else(|| String::from("Scatter has an invalid Doing"))
}

impl Simulation {

    pub(super) fn infantry_scatter_null(
        &mut self,
        id: u64,
        flags: ScatterFlags,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let admitted = infantry_scatter_admitted(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            flags,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted? {
            return Ok(false);
        }
        let infantry = self
            .substrate
            .entities
            .get(id)
            .ok_or("Scatter lost its infantryman")?;
        let coord = super::foot_coordinate::current_coordinate(infantry);
        let start = super::scatter_cell::null_start_direction(
            (coord.x, coord.y),
            infantry.body_facing.current(self.session.binary_frame()),
            &mut self.scenario_rng,
        );
        if let Some(cell) = scatter_nearby_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        ) {
            return self.infantry_scatter_destination(
                id,
                cell,
                rules,
                registry,
                true,
                frame_effects,
            );
        }
        let Some(destination) = foot_scatter_neighbor(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            id,
            start,
            rules,
        )?
        else {
            return Ok(false);
        };
        if let Some(infantry) = self.substrate.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                infantry,
                MissionId::from_known(MissionType::Move),
            );
        }
        self.infantry_scatter_destination(id, destination, rules, registry, false, frame_effects)
    }

    pub(crate) fn infantry_scatter_from(
        &mut self,
        id: u64,
        source: (i32, i32),
        flags: ScatterFlags,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let admitted = infantry_scatter_admitted(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            flags,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted? {
            return Ok(());
        }
        let Some(destination) = select_infantry_scatter_away_from(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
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
            rules,
        )?
        else {
            return Ok(());
        };
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                MissionId::from_known(MissionType::Move),
            );
        }
        self.infantry_scatter_destination(id, destination, rules, registry, false, frame_effects)
            .map(|_| ())
    }
}

fn select_infantry_scatter_away_from(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    id: u64,
    source: (i32, i32),
    rules: &RuleSet,
) -> Result<Option<(u16, u16)>, String> {
    let Some(infantry) = entities.get(id) else {
        return Ok(None);
    };
    let current = super::foot_coordinate::current_coordinate(infantry);
    let start = super::scatter_cell::source_start_direction(
        (current.x, current.y),
        source,
        super::scatter_cell::OctantJitter::Infantry,
        &mut *rng,
    );
    foot_scatter_neighbor(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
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
    )
}

impl Simulation {

    fn infantry_scatter_destination(
        &mut self,
        id: u64,
        cell: (u16, u16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        process_now: bool,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let infantry = self
            .substrate
            .entities
            .get(id)
            .ok_or("Scatter lost its infantryman")?;
        let kind = infantry.locomotor.as_ref().map(|loco| loco.active_kind());
        self.assign_infantry_destination(
            id,
            NavTargetRef::cell(cell.0, cell.1),
            rules,
            registry,
            frame_effects,
        )?;
        if !process_now
            || !matches!(
                kind,
                Some(LocomotorKind::Walk | LocomotorKind::Teleport | LocomotorKind::Jumpjet)
            )
        {
            return Ok(false);
        }

        #[cfg(test)]
        if answered_process::answer(id) {
            return Ok(false);
        }
        if kind == Some(LocomotorKind::Walk) && self.path_grid().is_none() {
            return Err(String::from("Scatter Process requires navigation"));
        }
        let outcome = self
            .process_active_locomotor(
                id,
                rules,
                &mut crate::sim::world::ObjectAiCtx {
                    overlay_registry: registry,
                    effects: frame_effects.reborrow(),
                    ..Default::default()
                },
            )
            .map_err(|error| format!("Scatter Process failed: {error:?}"))?;
        Ok(outcome.bridge_state_changed())
    }
}

#[cfg(test)]
pub(crate) mod answered_process {
    use std::cell::RefCell;

    thread_local! {
        static PROCESSED: RefCell<Option<Vec<u64>>> = const { RefCell::new(None) };
    }

    pub(crate) fn install() {
        PROCESSED.with(|seam| *seam.borrow_mut() = Some(Vec::new()));
    }

    pub(crate) fn finish() -> Vec<u64> {
        PROCESSED.with(|seam| seam.borrow_mut().take().unwrap_or_default())
    }

    pub(super) fn answer(id: u64) -> bool {
        PROCESSED.with(|seam| {
            seam.borrow_mut()
                .as_mut()
                .map(|processed| processed.push(id))
                .is_some()
        })
    }
}

fn infantry_setter_refuses(
    session: &ScenarioSession,
    houses: &Houses,
    actor: &crate::sim::game_entity::GameEntity,
) -> bool {
    owner_is_human(session, houses, actor.owner())
        && actor
            .mission_leaf
            .as_infantry()
            .is_some_and(|leaf| DEPLOY_DOINGS.contains(&leaf.doing()))
}

pub(crate) fn infantry_setter_receiver(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|actor| {
        entity_object_type(interner, actor, rules).is_some()
            && represented_infantry_destination(actor)
    })
}

pub(crate) fn infantry_destination_inputs_available(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    requested: NavTargetRef,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    use crate::map::cell_index::NativeCellIdentity;
    use crate::rules::locomotor_type::LocomotorKind;

    let Some(actor) = entities.get(id) else {
        return false;
    };
    if entity_object_type(interner, actor, rules).is_none() {
        return false;
    }
    if !represented_infantry_destination(actor) || actor.infantry.is_none() {
        return false;
    }
    if actor.mission_leaf.as_infantry().is_none() {
        return false;
    }
    if infantry_setter_refuses(session, houses, actor) {
        return true;
    }

    if !matches!(requested, NavTargetRef::Cell { .. })
        && super::navcom::nav_target_coordinate(
            requested,
            Some(id),
            entities,
            voxel_anims,
            terrain_objects,
            resolved_terrain,
            Some((rules, interner)),
        )
        .is_err()
    {
        return false;
    }
    let loco = actor.locomotor.as_ref().expect("represented receiver");

    if loco.active_kind() == LocomotorKind::Teleport {
        let Some(terrain) = resolved_terrain else {
            return false;
        };
        let Ok(point) = super::navcom::nav_target_coordinate(
            requested,
            Some(id),
            entities,
            voxel_anims,
            terrain_objects,
            resolved_terrain,
            Some((rules, interner)),
        ) else {
            return false;
        };
        let (rx, ry) = ((point.x / 256) as i16, (point.y / 256) as i16);

        for (x, y) in [(rx, ry), (0, 0)] {
            let cell = terrain
                .native_fixed_cell_index(x, y)
                .map_or(NativeCellIdentity::Dummy, NativeCellIdentity::Real);
            let overlay = cell_overlay(resolved_terrain, overlays, cell).overlay_id;
            if overlay.is_some_and(|id| registry.and_then(|r| r.flags(id)).is_none()) {
                return false;
            }
        }
    }
    let Some(moving) = super::motion_query::is_moving(actor) else {
        return false;
    };

    !moving || resolved_terrain.is_some()
}

impl Simulation {

    pub(crate) fn assign_infantry_destination(
        &mut self,
        id: u64,
        requested: NavTargetRef,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<bool, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("Infantry destination lost actor")?;
        let object = entity_object_type(&self.interner, actor, rules)
            .ok_or("Infantry destination requires type")?;
        if !represented_infantry_destination(actor) {
            return Ok(false);
        }
        if infantry_setter_refuses(&self.session, &self.houses, actor) {
            return Ok(true);
        }
        let jumpjet_type = object.jumpjet;
        if jumpjet_type
            && jumpjet_destination_in_own_cell(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                actor,
                requested,
            )
        {
            return Ok(true);
        }
        let hover_attack = object.hover_attack;
        let human = owner_is_human(&self.session, &self.houses, actor.owner());
        if !infantry_destination_inputs_available(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            requested,
            rules,
            registry,
        ) {
            return Err("Infantry destination requires available class inputs".into());
        }
        let speed_type = object.speed_type;
        let type_allows_up = !object.fraidycat && !object.cyborg;
        let moving = super::motion_query::is_moving(actor) == Some(true);

        if moving
            && infantry_destination_current_cell_clear(
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                self.zone_grid.as_ref(),
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                id,
                speed_type,
            )?
        {
            let actor = self.substrate.entities.get(id).unwrap();
            if jumpjet_type
                || actor.mission.current().raw() != 1

                || !actor.navigation.nav_com().is_some_and(|nav| nav.same_pointer(requested, self.resolved_terrain.as_ref()))
            {
                let answer = infantry_stop_driver(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                answer?;
            }
        }

        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("destination lost infantry after Stop_Driver")?;
        if human
            && type_allows_up

            && actor.navigation.nav_com().is_some_and(|nav| nav.same_pointer(requested, self.resolved_terrain.as_ref()))
            && actor
                .infantry
                .as_ref()
                .is_some_and(|state| state.is_prone())
        {
            let answer = infantry_do_action(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.trigger_runtime,
                id,
                7,
                false,
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            answer?;
        }

        let actor = self
            .substrate
            .entities
            .get_mut(id)
            .ok_or("destination lost infantry after DoAction")?;
        let enter_radio_arm = super::movement_commands::enter_without_contact(actor);
        super::movement_commands::clear_destination_path_head(actor);
        let techno_target = match requested {
            NavTargetRef::Object { id: target } => {
                crate::sim::radio::as_techno(&self.substrate.entities, target)
            }
            NavTargetRef::Cell { .. } => None,
        };
        if let Some(target) = techno_target.filter(|_| enter_radio_arm) {
            match self.infantry_enter_radio_arm(id, target, rules, frame_effects) {
                EnterRadioArm::Continue => {}

                EnterRadioArm::Queued => {
                    foot_null_destination(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.debug_tools,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &mut self.lifecycle_test_events,
                        &mut self.sound_events,
                        &self.team_script_vm,
                        &self.houses,
                        self.zone_grid.as_ref(),
                        &self.path_grid,
                        &self.resolved_terrain,
                        &self.shared_cell_dummy,
                        self.overlay_grid.as_ref(),
                        &self.ares_firestorm,
                        &self.trigger_runtime,
                        id,
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                    return Ok(true);
                }

                EnterRadioArm::Docking => return Ok(true),
            }
        }
        let requested = if jumpjet_type {
            let Some(target) = prepare_jumpjet_infantry_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                self.resolved_terrain.as_ref(),
                id,
                requested,
                hover_attack,
                rules,
            )?
            else {
                foot_null_destination(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.trigger_runtime,
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                return Ok(true);
            };
            target
        } else {
            requested
        };
        let admitted = begin_foot_destination(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
            true,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        if !admitted {
            return Ok(true);
        }
        let Some(kind) = self
            .entities()
            .get(id)
            .and_then(|actor| actor.locomotor.as_ref())
            .map(|loco| loco.active_kind())
        else {
            return Ok(false);
        };
        match kind {
            LocomotorKind::Teleport => {

                let frame = self.session.binary_frame();
                let actor = self.substrate.entities.get_mut(id).unwrap();
                super::navcom::publish_nav_com(actor, requested);

                let point = super::navcom::nav_target_coordinate(
                    requested,
                    Some(id),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )?;
                let accepted = teleport_move_to(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &mut self.scenario_rng,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    &self.path_grid,
                    &self.resolved_terrain,
                    &self.shared_cell_dummy,
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    &self.ares_tunnels,
                    &self.trigger_runtime,
                    id,
                    point,
                    rules,
                    false,
                    registry,
                )?;
                self.apply_call_follow_ups(rules, frame_effects);
                let actor = self.substrate.entities.get_mut(id).unwrap();
                super::DestinationTiming::from_rules(frame, rules).accept(actor);
                Ok(accepted)
            }
            LocomotorKind::Jumpjet => Ok(jumpjet_foot_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &mut self.scenario_rng,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                id,
                requested,
                rules,
            )),
            _ => {
                let coord = super::navcom::nav_target_coordinate(
                    requested,
                    Some(id),
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    Some((rules, &self.interner)),
                )?;
                self.ground_foot_move_to(id, requested, coord, rules, frame_effects)
                    .map_err(|error| error.cause)?;
                if let Some(actor) = self.substrate.entities.get_mut(id) {
                    super::DestinationTiming::from_rules(self.session.binary_frame(), rules)
                        .accept(actor);
                }
                Ok(true)
            }
        }
    }

    fn infantry_enter_radio_arm(
        &mut self,
        id: u64,
        target: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> EnterRadioArm {
        use crate::map::entities::EntityCategory;
        use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
        let busy = self
            .substrate
            .entities
            .get(target)
            .map(|target| (!target.seldom.radio_contacts.is_empty(), target.category()));
        if let Some((true, category)) = busy {
            let Some(actor) = self.substrate.entities.get_mut(id) else {
                return EnterRadioArm::Continue;
            };
            if matches!(category, EntityCategory::Unit | EntityCategory::Structure) {
                let note = actor.note_names();
                actor.pending_entry.install(target, note);
                actor.set_archive_target(None);
                return EnterRadioArm::Queued;
            }
            actor.set_archive_target(Some(crate::sim::combat::TargetKind::Entity(target)));
            return EnterRadioArm::Continue;
        }
        if crate::sim::radio::transmit(
            self,
            id,
            target,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
            frame_effects,
        ) != RadioResponse::Roger
        {
            return EnterRadioArm::Continue;
        }
        match crate::sim::radio::transmit_to_contact(
            self,
            id,
            RadioMessage::CanDock,
            rules,
            frame_effects,
        ) {
            RadioResponse::Docking => EnterRadioArm::Docking,
            RadioResponse::Roger => EnterRadioArm::Continue,
            _ => {
                crate::sim::radio::transmit_to_contact(
                    self,
                    id,
                    RadioMessage::Break,
                    rules,
                    frame_effects,
                );
                EnterRadioArm::Continue
            }
        }
    }
}

fn jumpjet_destination_in_own_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    actor: &crate::sim::game_entity::GameEntity,
    requested: NavTargetRef,
) -> bool {
    let terrain = resolved_terrain;
    let cells = terrain.map(NativeCellQuery::canonical);
    let here = super::ground_pose::object_get_coords(actor, terrain);
    let Some(there) = super::ground_pose::target_get_coords(
        crate::sim::combat::TargetKind::from(requested),
        entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    ) else {
        return false;
    };
    let cell = |coord: crate::sim::components::DriveCoord| (coord.x / 256, coord.y / 256);
    cell(here) == cell(there)
}

impl Simulation {

    #[cfg(test)]
    pub(crate) fn set_infantry_null_destination(&mut self, id: u64, rules: &RuleSet) -> bool {
        set_infantry_null_destination(
            self.playfield_bounds(),
            self.playfield_size_height(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &mut self.scenario_rng,
            &self.fog,
            &self.house_alliances,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &self.team_script_vm,
            &self.houses,
            self.zone_grid.as_ref(),
            &self.path_grid,
            &self.resolved_terrain,
            &self.shared_cell_dummy,
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &self.trigger_runtime,
            id,
            rules,
        )
    }
}

pub(crate) fn set_infantry_null_destination(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = substrate.entities.get(id) else {
        return false;
    };
    if infantry_setter_refuses(session, houses, actor) {
        return false;
    }
    super::movement_commands::clear_destination_path_head(
        substrate.entities.get_mut(id).expect("same setter actor"),
    );
    foot_null_destination(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        debug_tools,
        rng,
        fog,
        alliances,
        lifecycle_test_events,
        sounds,
        teams,
        houses,
        zone_grid,
        path_grid_slot,
        resolved_terrain,
        shared_cell_dummy,
        overlays,
        ares_firestorm,
        triggers,
        id,
        rules,
    );
    true
}

fn infantry_destination_current_cell_clear(
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    speed: crate::rules::locomotor_type::SpeedType,
) -> Result<bool, String> {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::cell_rect::{CellPassabilityArgs, canonical_cell_ref, check_cell_passability};
    let actor = entities.get(id).ok_or("scatter lost current cell owner")?;
    let coord = super::foot_coordinate::current_coordinate(actor);
    let terrain = resolved_terrain.ok_or("scatter setter requires map cells")?;
    let cell = terrain.native_cell_identity(((coord.x / 256) as i16, (coord.y / 256) as i16));
    Ok(check_cell_passability(
        &canonical_cell_ref(terrain, cell),
        CellPassabilityArgs {
            speed_type: speed,
            ignore_infantry: true,
            ignore_vehicles: false,
            zone: None,
            movement_zone: MovementZone::Normal,
            level: None,
            is_bridge: true,
        },
        &cell_passability_map(raw_occupation, zone_grid, resolved_terrain, overlays),
    )
    .admits())
}

#[cfg(all(test, tests_sim_movement))]
#[path = "infantry_scatter_tests.rs"]
mod tests;
