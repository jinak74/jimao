use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::intern::InternedId;
use crate::sim::superweapon::{super_nearly_ready, super_types_with_type};
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::TeamTarget;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::power_system::PowerStates;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::team_script_vm::actions::team_assign_mission_target;
use crate::sim::team_script_vm::actions::team_find_target_building;
use crate::sim::team_script_vm::actions::team_leader;
use crate::sim::team_script_vm::actions::team_quarry_threat;
use crate::sim::team_script_vm::team_ai::team_target_cell_of_coord;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SuperStep {

    Fire,

    Wait,

    Finish,
}

pub(super) enum ChronoshiftTarget {
    Building(i32),
    Quarry(i32),
}

impl Simulation {

    pub(super) fn team_action_iron_curtain(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        if rules.ares_form() {
            self.team_action_ares_iron_curtain(team_id, argument, rules, registry, frame_effects);
        } else {
            let checked = team_leader(
                self.object_placement_scope_depth(),
                &self.substrate.entities,
                &self.interner,
                &self.team_script_vm,
                team_id,
                rules,
            )
            .and_then(|leader| {

                let owner = self.substrate.entities.get(leader)?.owner();
                let curtain =
                    super_types_with_type(rules, SuperWeaponKind::IronCurtain.native_index())
                        .next()?;
                Some((
                    owner,
                    team_super_step(
                        &self.interner,
                        &self.power_states,
                        &self.super_weapons,
                        self.session.binary_frame(),
                        owner,
                        curtain,
                        rules,
                    ),
                ))
            });
            match checked {
                Some((_, SuperStep::Wait)) => return,
                Some((owner, SuperStep::Fire)) => {
                    if let Some(centre) = team_centre_cell(
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        &self.team_script_vm,
                        self.resolved_terrain.as_ref(),
                        team_id,
                    ) {
                        self.team_fire_super(
                            owner,
                            SuperWeaponKind::IronCurtain,
                            centre,
                            rules,
                            registry,
                            frame_effects,
                        );
                    }
                }
                Some((_, SuperStep::Finish)) | None => {}
            }
            if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
                team.advance_pending = true;
            }
        }
    }

    pub(super) fn team_action_chronoshift(
        &mut self,
        team_id: u64,
        destination: ChronoshiftTarget,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let checked = team_leader(
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            rules,
        )
        .and_then(|leader| {
            let owner = self.substrate.entities.get(leader)?.owner();
            let sphere = super_types_with_type(rules, SuperWeaponKind::ChronoSphere.native_index())
                .last()?;
            super_types_with_type(rules, SuperWeaponKind::ChronoWarp.native_index()).last()?;
            Some((
                leader,
                owner,
                team_super_step(
                    &self.interner,
                    &self.power_states,
                    &self.super_weapons,
                    self.session.binary_frame(),
                    owner,
                    sphere,
                    rules,
                ),
            ))
        });
        match checked {
            Some((_, _, SuperStep::Wait)) => return,
            Some((leader, owner, SuperStep::Fire)) => {

                let target = match destination {
                    ChronoshiftTarget::Building(argument) => team_find_target_building(
                        &self.substrate.entities,
                        &self.interner,
                        &self.house_alliances,
                        &self.team_script_vm,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        team_id,
                        leader,
                        argument,
                    )
                    .map(TeamTarget::Object),
                    ChronoshiftTarget::Quarry(quarry) => team_quarry_threat(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        &mut self.substrate,
                        &self.interner,
                        &self.type_tech_levels,
                        &self.terrain_objects,
                        &self.session,
                        &mut self.scenario_rng,
                        &self.fog,
                        &self.house_alliances,
                        &self.active_wave_links,
                        &self.team_script_vm,
                        &self.houses,
                        &mut self.scan_batch,
                        self.zone_grid.as_ref(),
                        self.path_grid.as_deref(),
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        &self.power_states,
                        team_id,
                        leader,
                        quarry,
                        rules,
                        registry,
                    )
                    .map(TeamTarget::from),
                };
                if let Some(target) = target
                    && let Some(centre) = team_centre_cell(
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        &self.team_script_vm,
                        self.resolved_terrain.as_ref(),
                        team_id,
                    )
                    && let Some(TeamTarget::Cell { x, y }) = team_target_cell_of_coord(
                        &self.substrate.entities,
                        &self.substrate.voxel_anims,
                        &self.terrain_objects,
                        self.resolved_terrain.as_ref(),
                        target,
                    )
                {
                    self.team_fire_super(
                        owner,
                        SuperWeaponKind::ChronoSphere,
                        centre,
                        rules,
                        registry,
                        frame_effects,
                    );
                    self.team_fire_super(
                        owner,
                        SuperWeaponKind::ChronoWarp,
                        (x, y),
                        rules,
                        registry,
                        frame_effects,
                    );
                    team_assign_mission_target(
                        self.playfield_bounds(),
                        &self.substrate.occupancy,
                        &mut self.substrate.entities,
                        &mut self.substrate.call_follow_ups,
                        &self.substrate.voxel_anims,
                        &self.interner,
                        &self.terrain_objects,
                        &self.session,
                        &self.house_alliances,
                        &mut self.team_script_vm,
                        &self.houses,
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        team_id,
                        Some(target),
                        rules,
                    );
                    self.apply_call_follow_ups(rules, frame_effects);
                }
            }
            Some((_, _, SuperStep::Finish)) | None => {}
        }
        if let Some(team) = self.team_script_vm.teams.get_mut(&team_id) {
            team.advance_pending = true;
        }
    }
}

fn team_super_step(
    interner: &StringInterner,
    power_states: &PowerStates,
    super_weapons: &SuperWeapons,
    binary_frame: u32,
    owner: InternedId,
    type_name: &str,
    rules: &RuleSet,
) -> SuperStep {
    let charged = interner
        .get(type_name)
        .and_then(|type_id| super_weapons.get(&owner)?.get(&type_id))
        .is_some_and(|instance| instance.is_ready());

    let full_power = power_states
        .get(&owner)
        .is_none_or(|power| power.has_full_power());
    if charged && full_power {
        SuperStep::Fire
    } else if super_nearly_ready(
        interner,
        super_weapons,
        binary_frame,
        rules,
        owner,
        type_name,
    ) {
        SuperStep::Wait
    } else {
        SuperStep::Finish
    }
}

impl Simulation {

    fn team_action_ares_iron_curtain(
        &mut self,
        team_id: u64,
        argument: i32,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        use crate::rules::superweapon_targeting::AiTargetingMode;
        use crate::util::native_x87::{MaskedX87Chop53 as F, MaskedX87Ordering as O};
        let mut found = None;
        let mut fire = false;
        let owner = team_leader(
            self.object_placement_scope_depth(),
            &self.substrate.entities,
            &self.interner,
            &self.team_script_vm,
            team_id,
            rules,
        )
        .and_then(|leader| self.substrate.entities.get(leader))
        .map(|leader| leader.owner());
        if let Some(owner) = owner {
            let power = self.power_states.get(&owner);
            let (output, drain) =
                power.map_or((0, 0), |power| (power.total_output(), power.total_drain()));
            let has_power = drain == 0 || drain <= output;
            let frame = self.session.binary_frame() as i32;
            for name in &rules.super_weapon_order {
                if fire {
                    break;
                }
                let (Some(sw), Some(metadata)) =
                    (rules.super_weapon(name), rules.super_weapon_metadata(name))
                else {
                    continue;
                };
                if metadata.targeting().mode() != AiTargetingMode::IronCurtain
                    || metadata.launch().group() != argument
                {
                    continue;
                }
                let Some(instance) = self
                    .interner
                    .get(name)
                    .and_then(|id| self.super_weapons.get(&owner)?.get(&id))
                else {
                    continue;
                };
                if instance.is_ready() && (has_power || !sw.is_powered) {
                    found = Some(name.as_str());
                    fire = true;
                } else if found.is_none() && instance.is_active() {
                    let recharge = instance.recharge_time(sw);
                    let elapsed = recharge.wrapping_sub(instance.charge_remaining(frame));
                    let as_float =
                        |value: i32| F::load_f32(F::store_f32_masked_chop(F::load_i32(value)));
                    let threshold = F::mul(
                        F::load_f32(rules.general.ai_minor_super_ready_percent),
                        as_float(recharge),
                    );
                    if matches!(
                        F::compare(as_float(elapsed), threshold),
                        O::Greater | O::Equal
                    ) {
                        found = Some(name.as_str());
                    }
                }
            }
            if fire
                && let Some((name, centre)) = found.zip(team_centre_cell(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    &self.team_script_vm,
                    self.resolved_terrain.as_ref(),
                    team_id,
                ))
            {
                let sw_type_id = self.interner.intern(name);
                self.fire_super_weapon_selected(
                    rules,
                    owner,
                    sw_type_id,
                    (centre.0 as u16, centre.1 as u16),
                    registry,
                    frame_effects,
                    crate::sim::superweapon::SuperWeaponTargetSource::Manual,
                    None,
                );
            }
        }
        if (fire || found.is_none())
            && let Some(team) = self.team_script_vm.teams.get_mut(&team_id)
        {
            team.advance_pending = true;
        }
    }
}

fn team_centre_cell(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    teams: &TeamScriptVm,
    terrain: Option<&ResolvedTerrainGrid>,
    team_id: u64,
) -> Option<(i16, i16)> {
    let zone = teams.teams.get(&team_id)?.zone?;
    match team_target_cell_of_coord(entities, voxel_anims, terrain_objects, terrain, zone)? {
        TeamTarget::Cell { x, y } => Some((x, y)),
        TeamTarget::Object(_) => None,
    }
}

impl Simulation {

    fn team_fire_super(
        &mut self,
        owner: InternedId,
        kind: SuperWeaponKind,
        (x, y): (i16, i16),
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(name) = usize::try_from(kind.native_index())
            .ok()
            .and_then(|index| rules.super_weapon_order.get(index))
        else {
            return;
        };
        let sw_type_id = self.interner.intern(name);

        let selection = self
            .paid_super_weapon_selection(owner)
            .filter(|selection| selection.destination == sw_type_id);
        self.fire_super_weapon_selected(
            rules,
            owner,
            sw_type_id,
            (x as u16, y as u16),
            registry,
            frame_effects,
            crate::sim::superweapon::SuperWeaponTargetSource::Manual,
            selection,
        );
    }
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "super_actions_tests.rs"]
mod tests;
