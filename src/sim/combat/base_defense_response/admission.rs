use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;

use super::super::TargetKind;
use super::super::combat_weapon::is_armed;
use super::super::fire_error::FireError;
use super::super::fire_error_world::FireSubject;
use super::ExistingTargetDisposition;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;

pub(super) fn destination_cell(
    entity: &GameEntity,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Result<(i32, i32), String> {
    let coord = crate::sim::movement::nav_target_coordinate(
        crate::sim::components::NavTargetRef::object(entity.stable_id()),
        None,
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        Some((rules, interner)),
    )?;
    Ok((
        i32::from(crate::util::lepton::lepton_to_cell_packed(coord.x)),
        i32::from(crate::util::lepton::lepton_to_cell_packed(coord.y)),
    ))
}

pub(super) fn current_target_disposition(
    candidate: &GameEntity,
    attacker_id: u64,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> ExistingTargetDisposition {
    match candidate.attack_target.target() {
        Some(TargetKind::Entity(id)) if id == attacker_id => {
            ExistingTargetDisposition::RequestedAttacker
        }
        Some(TargetKind::Entity(id))
            if entities.get(id).is_some_and(|target| {
                interner
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|object| is_armed(target, object, entities, rules, interner))
            }) =>
        {
            ExistingTargetDisposition::OtherArmedTarget
        }
        _ => ExistingTargetDisposition::NoneOrUnarmed,
    }
}

pub(super) fn primary_range_leptons(
    candidate: &GameEntity,
    object: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i32 {
    crate::sim::combat::combat_weapon::weapon_range(candidate, object, 0, entities, rules, interner)
}

pub(super) fn candidate_admitted(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    candidate: &GameEntity,
    candidate_object: &ObjectType,
    victim: &GameEntity,
    attacker_id: u64,
    requires_recruitable_mission: bool,
) -> bool {
    if !candidate.is_object_alive()
        || candidate.owner() != victim.owner()
        || teams
            .team_for_member(candidate.stable_id())
            .is_some_and(|(_, is_base_defense)| !is_base_defense)
        || !candidate.seldom.base_defense_response.recruitable_a
        || !candidate.seldom.base_defense_response.recruitable_b
        || !is_armed(candidate, candidate_object, entities, rules, interner)
        || (requires_recruitable_mission
            && !crate::sim::mission::control::current_control(rules, &candidate.mission)
                .is_some_and(|entry| entry.recruitable))
    {
        return false;
    }

    let peek = FireSubject {
        occupancy,
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer: candidate,
        obj: candidate_object,
        target: Some(TargetKind::Entity(attacker_id)),
        weapon_index: 0,
    }
    .fire_error(false);
    if peek == FireError::Illegal {
        return false;
    }
    if candidate.category() == EntityCategory::Unit
        && (candidate_object.resource_gatherer || candidate.bunker.link().installed_in().is_some())
    {
        return false;
    }
    true
}
