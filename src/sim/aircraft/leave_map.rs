use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::member_team_is_moving_outside_playfield;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::map_cell_in_bounds;
use crate::sim::world::map_size_diamond;
use crate::sim::world::{CallFollowUp, FrameEffects, Simulation, Teardown};

impl Simulation {

    pub(crate) fn cleanup_aircraft_dummy_cells(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Aircraft)
        {
            return;
        }
        for nav_com in [true, false] {
            let pointer = self.substrate.entities.get(id).and_then(|entity| {
                if nav_com {
                    entity
                        .navigation
                        .nav_com()
                        .map(crate::sim::combat::TargetKind::from)
                } else {
                    entity.attack_target.target()
                }
            });
            let dummy = pointer
                .zip(self.resolved_terrain.as_ref())
                .and_then(|(pointer, terrain)| pointer.cell_identity(terrain))
                == Some(crate::map::cell_index::NativeCellIdentity::Dummy);
            if dummy {
                self.assign_aircraft_destination(id, None, rules, effects);
                self.assign_target_represented(id, None, rules, effects)
                    .expect("live aircraft clears its dummy-cell target");
                super::enter_idle_mode_for(self, id, rules, effects);
            }
        }
    }
}

pub(crate) fn remove_aircraft_off_map(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.category() != EntityCategory::Aircraft {
        return false;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };

    if map_size_diamond(playfield_bounds, playfield_size_height).is_none() {
        return false;
    }
    let terrain = resolved_terrain;
    let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
    let cell = ((location.x / 256) as i16, (location.y / 256) as i16);
    let passes_playfield = object.fly_by
        || object.fly_back
        || crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(cell.0), i32::from(cell.1)),
            playfield_bounds,
            terrain,
        );
    if (passes_playfield && map_cell_in_bounds(playfield_bounds, playfield_size_height, cell))
        || !aircraft_may_leave_map(
            playfield_bounds,
            entities,
            terrain_objects,
            session,
            teams,
            resolved_terrain,
            id,
        )
    {
        return false;
    }
    call_follow_ups.push(CallFollowUp::Teardown(Teardown::UnInit {
        id,
        effects: true,
    }));
    true
}

pub(crate) fn aircraft_may_leave_map(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let target = crate::sim::combat::target_present(
        entity.attack_target.target(),
        entities,
        terrain_objects,
    );
    if target && entity.mission.current() != MissionId::from_known(MissionType::SpyplaneOverfly) {
        return false;
    }
    let mission = entity.mission.effective();
    if !entity.in_playfield()
        || mission == MissionId::from_known(MissionType::ParadropApproach)
        || mission == MissionId::from_known(MissionType::ParadropOverfly)
    {
        return false;
    }
    match teams.team_of(id) {
        Some(_) => {
            member_team_is_moving_outside_playfield(playfield_bounds, session, teams, terrain, id)
        }
        None => entity.is_mission_only(),
    }
}
