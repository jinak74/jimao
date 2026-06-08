use super::ground_pose;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{self, TargetKind};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_approach::foot_target_weapon;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;

pub(super) fn foot_per_cell_range_stop(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };
    let reached = (|| {
        let target = actor.attack_target.target()?;
        let actor_type = interner.object_type(actor.type_ref(), rules)?;
        let (index, selected) = foot_target_weapon(
            entities,
            interner,
            terrain_objects,
            alliances,
            resolved_terrain,
            overlays,
            binary_frame,
            actor,
            actor_type,
            target,
            rules,
        )?;
        let TargetKind::Entity(target_id) = target else {
            return None;
        };
        let target_entity = entities.get(target_id)?;
        if target_entity.category() == EntityCategory::Structure {
            return None;
        }

        let xyz = ground_pose::position_world_coord(&target_entity.position);
        if actor_type.open_topped {
            let own = ground_pose::position_world_coord(&actor.position);
            let distance = crate::util::native_x87::distance_3d_leptons(
                [own.x, own.y, own.z],
                [xyz.x, xyz.y, xyz.z],
            );
            let range = combat::combat_weapon::weapon_range(
                actor, actor_type, index, entities, rules, interner,
            );
            return Some(distance < range);
        }
        let terrain = resolved_terrain?;
        let cell = terrain.native_cell_identity(((xyz.x / 256) as i16, (xyz.y / 256) as i16));

        combat::in_range::cell_target_in_range(
            actor,
            cell,
            selected?.weapon,
            rules,
            interner,
            terrain,
            &combat::line_of_fire::LineOfFireInputs {
                overlay_grid: overlays,
                overlay_registry: registry,
                alliances: Some(alliances),
                buildings: Some(combat::line_of_fire::CellBuildings::of(occupancy, entities)),
            },
            Some(entities),
        )
    })()
    .unwrap_or(false);
    reached && range_stop_admits(actor)
}

fn range_stop_admits(entity: &GameEntity) -> bool {
    [21, 11, 1, 15].contains(&entity.mission.effective().raw())
        && entity.navigation.nav_queue().is_empty()
}
