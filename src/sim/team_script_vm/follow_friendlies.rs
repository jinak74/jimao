use super::TeamTarget;
use super::team_ai::{member_is_live, member_is_live_joined};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::combat_weapon::is_armed;
use crate::sim::components::NavTargetRef;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::motion_query::is_moving;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::actions::canonical_team_cell;
use crate::sim::team_script_vm::orders::team_member_assign_target;
use crate::sim::team_script_vm::orders::team_member_clear_target;
use crate::sim::team_script_vm::orders::team_member_queue_mission;
use crate::sim::team_script_vm::team_ai::team_calc_center;
use crate::sim::team_script_vm::team_ai::team_target_coord;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::native_x87::distance_3d_leptons;

pub(super) fn team_follow_friendly_center(
    object_placement_scope_depth: u32,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    team_id: u64,
) -> (Option<TeamTarget>, Option<u64>) {
    let Some(team) = teams.teams.get(&team_id) else {
        return (None, None);
    };
    let Some(head) = team.members().next() else {
        return (None, None);
    };
    let Some(from) = team_target_coord(
        entities,
        voxel_anims,
        terrain_objects,
        terrain,
        TeamTarget::Object(head),
    ) else {
        return (None, None);
    };
    let mut best = None;
    let mut best_distance = -1;
    for category in [EntityCategory::Unit, EntityCategory::Infantry] {
        for candidate in entities.values_of_category(category) {
            if !member_is_live(candidate, object_placement_scope_active(object_placement_scope_depth))
                || teams.member_team.get(&candidate.stable_id()) == Some(&team_id)

                || !alliances
                    .is_allied(interner, candidate.owner(), team.owner)
            {
                continue;
            }
            let Some(to) = team_target_coord(
                entities,
                voxel_anims,
                terrain_objects,
                terrain,
                TeamTarget::Object(candidate.stable_id()),
            ) else {
                continue;
            };

            let distance = distance_3d_leptons([from.x, from.y, from.z], [to.x, to.y, to.z]);
            if best_distance == -1 || distance < best_distance {
                best = Some(candidate);
                best_distance = distance;
            }
        }
    }
    let Some(friendly) = best else {
        return (None, None);
    };
    let zone = friendly
        .active_tube()
        .and_then(|state| terrain?.tube(state.tube_id()))
        .map_or(TeamTarget::Object(friendly.stable_id()), |tube| {

            canonical_team_cell(terrain, (tube.exit.0 as i16, tube.exit.1 as i16))
        });
    (Some(zone), Some(head))
}

impl Simulation {

    pub(super) fn team_action_follow_friendlies(
        &mut self,
        team_id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        team_calc_center(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.type_tech_levels,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.fog,
            &self.house_alliances,
            &mut self.team_script_vm,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            team_id,
            rules,
        );
        let Some(team) = self.team_script_vm.teams.get_mut(&team_id) else {
            return;
        };

        team.focus = team.zone;
        self.team_coordinate_move(team_id, rules, registry, frame_effects);
        let Some(TeamTarget::Object(friendly)) = self
            .team_script_vm
            .teams
            .get(&team_id)
            .and_then(|team| team.zone)
        else {
            return;
        };
        let mut member = self
            .team_script_vm
            .teams
            .get(&team_id)
            .and_then(|team| team.members().next());

        let mut position = 0;
        while let Some(id) = member {
            let Some(team) = self.team_script_vm.teams.get(&team_id) else {
                return;
            };
            member = team.next_member_after(id);
            let initiated = team.member_initiated(position, id);
            position += 1;
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };
            if !member_is_live_joined(entity, initiated, self.object_placement_scope_active()) {
                continue;
            }
            let Some(followed) = self.substrate.entities.get(friendly) else {
                return;
            };
            let target = followed.attack_target.target();

            if let Some(held) = entity.attack_target.target()
                && !target.is_some_and(|target| {
                    NavTargetRef::from(held)
                        .same_pointer(target.into(), self.resolved_terrain.as_ref())
                })
            {
                team_member_clear_target(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    id,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
            let Some(target) = self
                .substrate
                .entities
                .get(friendly)
                .and_then(|e| e.attack_target.target())
            else {
                continue;
            };
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };
            if is_moving(entity) == Some(false)
                && self
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| {
                        is_armed(
                            entity,
                            object,
                            &self.substrate.entities,
                            rules,
                            &self.interner,
                        )
                    })
                && entity.mission.effective() == MissionId::from_known(MissionType::Guard)
            {

                team_member_queue_mission(
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    id,
                    MissionType::Attack,
                    rules,
                );
                team_member_assign_target(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.substrate.voxel_anims,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.house_alliances,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    id,
                    target.into(),
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
            }
        }

    }
}
