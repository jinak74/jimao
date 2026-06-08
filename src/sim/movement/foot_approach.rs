use super::foot_path::{chebyshev, coord_cell};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::cell_center;
use crate::sim::cell_rect;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{self, TargetKind, in_range};
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::movement::bump_crush::{CrushTarget, object_is_crushable_by};
use crate::sim::movement::foot_coordinate::foot_navigation_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_mark::foot_mark_remove;
use crate::sim::movement::foot_path::estimate_zone_cost;
use crate::sim::movement::ground_pose::object_distance_to;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::navcom::locomotor_stop_moving;
use crate::sim::movement::track_path::assign_null_destination;
use crate::sim::movement::walk_head::foot_force_immediate_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_hierarchy::ThreatPrecheckMemo;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::map_size_diamond;
use crate::sim::world::owner_is_human;
use crate::util::direction::cell_delta_unchecked;
use crate::util::direction_tables::facing16_between;
use crate::util::native_trig::facing_step_world_xy;
use crate::util::native_x87::{X87Chop53, distance_3d_leptons, sqrt_approx_f32};

const OFFSETS: [i16; 25] = [
    0, 1, -1, 2, -2, 3, -3, 4, -4, 5, -5, 6, -6, 8, -8, 16, -16, 24, -24, 32, -32, 48, -48, 64, -64,
];

#[cfg(all(test, tests_sim_movement))]
#[path = "foot_approach_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "approach_crush_tests.rs"]
mod approach_crush_tests;

#[cfg(all(test, tests_sim_movement))]
#[path = "mission_approach_tests.rs"]
mod mission_approach_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ApproachCrush {

    pub(crate) controlled_by_human: bool,

    pub(crate) nav_com: bool,

    pub(crate) crusher: bool,

    pub(crate) reach: i32,

    pub(crate) techno: bool,

    pub(crate) object: bool,

    pub(crate) omni: bool,

    pub(crate) is_human: bool,

    pub(crate) passive: bool,
}

impl ApproachCrush {

    pub(crate) fn computer_arm(
        self,
        distance: impl FnOnce() -> i32,
        crushable: impl FnOnce() -> bool,
    ) -> bool {
        !self.controlled_by_human
            && !self.nav_com
            && self.crusher
            && distance() < self.reach
            && self.techno
            && crushable()
    }

    pub(crate) fn omni_arm(self, crushable: impl FnOnce() -> bool) -> bool {
        self.omni && !(self.is_human && self.passive) && self.object && crushable()
    }
}

fn approach_crush(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> Option<(ApproachCrush, u64)> {
    let actor = entities.get(id)?;
    let TargetKind::Entity(target) = actor.attack_target.target()? else {
        return None;
    };
    if actor.category() != EntityCategory::Unit || !entities.contains(target) {
        return None;
    }
    let object = interner.object_type(actor.type_ref(), rules)?;
    let crusher = crate::sim::combat::veterancy::is_crusher(actor.veterancy.rank_kind(), object);

    if !crusher && !object.omni_crusher {
        return None;
    }
    let facts = ApproachCrush {
        controlled_by_human: owner_is_human(session, houses, actor.owner()),
        nav_com: actor.navigation.nav_com().is_some(),
        crusher,
        reach: rules.combat_damage.crush,
        techno: true,
        object: true,

        omni: object.omni_crusher
            && (!rules.ares_form() || object.techno_combat().combat().omni_crusher_aggressive()),
        is_human: houses
            .get(&actor.owner())
            .is_some_and(|house| house.is_human()),
        passive: actor.passive_scan.acquired(),
    };
    Some((facts, target))
}

impl Simulation {

    pub fn object_crushable_by_unit(&self, id: u64, target: u64, rules: &RuleSet) -> bool {
        object_crushable_by_unit(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            self.session.binary_frame(),
            id,
            target,
            rules,
        )
    }
}

pub fn object_crushable_by_unit(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    binary_frame: u32,
    id: u64,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some(victim)) = (entities.get(id), entities.get(target)) else {
        return false;
    };
    interner
        .object_type(actor.type_ref(), rules)
        .is_some_and(|object| {
            object_is_crushable_by(
                object.omni_crusher,
                CrushTarget::from_entity(victim, binary_frame),
                |owner| {
                    crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(alliances),
                        interner,
                        actor.owner(),
                        owner,
                    )
                },
            )
        })
}

pub(crate) fn unit_approach_head(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    let crush = approach_crush(entities, interner, session, houses, id, rules);
    if let Some((facts, target)) = crush
        && facts.computer_arm(
            || {
                object_distance_to(
                    entities,
                    voxel_anims,
                    terrain_objects,
                    terrain,
                    id,
                    TargetKind::Entity(target),
                )
                .unwrap_or(i32::MAX)
            },
            || {
                object_crushable_by_unit(
                    entities,
                    interner,
                    alliances,
                    session.binary_frame(),
                    id,
                    target,
                    rules,
                )
            },
        )
    {
        return Some(NavTargetRef::object(target));
    }
    if let Some(destination) = balloon_hover_approach(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        id,
        rules,
    ) {
        return Some(destination);
    }
    crush
        .filter(|&(facts, target)| {
            facts.omni_arm(|| {
                object_crushable_by_unit(
                    entities,
                    interner,
                    alliances,
                    session.binary_frame(),
                    id,
                    target,
                    rules,
                )
            })
        })
        .map(|(_, target)| NavTargetRef::object(target))
}

pub(crate) fn balloon_hover_approach(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    let actor = entities.get(id)?;
    let target = actor.attack_target.target()?;
    let object = interner.object_type(actor.type_ref(), rules)?;
    if actor.category() != EntityCategory::Unit || !object.balloon_hover {
        return None;
    }
    let (_, selected) = foot_target_weapon(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        binary_frame,
        actor,
        object,
        target,
        rules,
    )?;
    balloon_hover_destination(selected.map(|selected| selected.weapon), target, rules)
}

pub(super) fn foot_target_weapon<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    actor: &crate::sim::game_entity::GameEntity,
    object: &'r crate::rules::object_type::ObjectType,
    target: TargetKind,
    rules: &'r RuleSet,
) -> Option<(i32, Option<combat::combat_weapon::SelectedWeapon<'r>>)> {
    combat::combat_weapon::select_weapon_against(
        rules,
        actor,
        object,
        &combat::combat_weapon::attacker_facts(actor, object),
        Some(&target),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        terrain,
        Some(alliances),
    )
}

impl Simulation {

    pub(crate) fn approach_target(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) {

        #[cfg(test)]
        if super::approach_oracle_seam::take_approach_return().is_some() {
            return;
        }
        let headed = approach_unit_head(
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
        if headed {
            return;
        }

        if self.substrate.entities.get(id).is_some_and(|actor| {
            actor.attack_target.target().is_some() && actor.infantry_deploy_doing()
        }) {
            self.approach_infantry_deploy_arm(id, rules, frame_effects);
            return;
        }
        if !owns_foot_approach(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            &self.resolved_terrain,
            id,
            rules,
        ) {
            return;
        }
        self.approach_foot_target(id, rules, registry, frame_effects)
            .expect("ordinary Foot approach requires valid live map/navigation state");

        #[cfg(feature = "phobos")]
        if self
            .substrate
            .entities
            .get(id)
            .filter(|actor| actor.category() == EntityCategory::Infantry)
            .and_then(|actor| self.object_type(actor.type_ref(), rules))
            .is_some_and(|object| rules.infantry_auto_deploy_for(object))
        {
            self.approach_infantry_deploy_arm(id, rules, frame_effects);
        }
    }
}

pub(crate) fn approach_unit_head(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(destination) = unit_approach_head(
        entities,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        rules,
    ) else {
        return false;
    };
    let _ = leave_destination_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(destination),
        rules,
        false,
    );
    true
}

impl Simulation {

    fn approach_infantry_deploy_arm(
        &mut self,
        id: u64,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(actor) = self.substrate.entities.get(id) else {
            return;
        };
        if owner_is_human(&self.session, &self.houses, actor.owner()) {
            return;
        }
        let Some(object) = self.object_type(actor.type_ref(), rules) else {
            return;
        };
        if !object.deployer || !object.deploy_fire {
            return;
        }
        let slot = object.deploy_fire_weapon;

        let in_reach = actor.attack_target.target().is_none_or(|target| {
            crate::sim::world::can_fire_at(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &self.active_wave_links,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                &self.power_states,
                rules,
                id,
                target,
                slot,
            )
        });
        if crate::sim::world::weapon_at_index(
            &self.substrate.entities,
            &self.interner,
            rules,
            id,
            slot,
        )
        .is_none_or(|weapon| weapon.area_fire)
        {
            return;
        }
        if actor.infantry_deploy_doing() {
            if !in_reach {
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
                    super::infantry_action::DO_UNDEPLOY,
                    false,
                    rules,
                );
                self.apply_call_follow_ups(rules, frame_effects);
                if let Err(cause) = answer {
                    log::debug!("infantry {id} Approach undeploy: {cause}");
                }
            }
            return;
        }
        if !in_reach {
            return;
        }
        if !crate::sim::movement::motion_query::is_moving(actor).unwrap_or(false) {

            let deploy = self.infantry_request_deploy(id, false, rules);
            self.apply_call_follow_ups(rules, frame_effects);
            if let Err(cause) = deploy {
                log::debug!("infantry {id} Approach deploy: {cause}");
            }
            return;
        }
        let answer = locomotor_stop_moving(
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
        if let Err(cause) = answer {
            log::debug!("infantry {id} Approach deploy stop: {cause}");
        }

        if let Some(actor) = self.substrate.entities.get_mut(id) {
            actor.mission_leaf.set_infantry_pending_deploy(1);
        }
        let _ = self.scenario_rng.next_range_u32_inclusive(0, 2);
    }
}

pub(crate) fn owns_foot_approach(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&ZoneGrid>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };
    let Some(target) = actor.attack_target.target() else {
        return false;
    };
    matches!(
        actor.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) && actor.locomotor.is_some()
        && !actor.infantry_deploy_doing()
        && match target {
            TargetKind::Cell(..) => true,
            TargetKind::Entity(target) => {
                entities.contains(target) || terrain_objects.objects().contains_key(&target)
            }
        }
        && resolved_terrain.is_some()
        && zone_grid.is_some()
        && interner.object_type(actor.type_ref(), rules).is_some()
}

impl Simulation {

    pub(crate) fn approach_foot_target(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<Option<NavTargetRef>, String> {
        let Some(actor) = self.substrate.entities.get(id) else {
            return Ok(None);
        };
        let Some(target) = actor.attack_target.target() else {
            return Ok(None);
        };

        if matches!(target, TargetKind::Entity(target) if actor.lift.target() == Some(target)) {
            return Ok(None);
        }
        let object = self
            .object_type(actor.type_ref(), rules)
            .ok_or("Approach requires mover type")?;

        let Some((index, selected)) = foot_target_weapon(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            actor,
            object,
            target,
            rules,
        ) else {
            return Ok(None);
        };
        let weapon = selected.map(|selected| selected.weapon);
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("Approach requires map cells")?;
        let identity = target.cell_identity(terrain);
        let target_reference = NavTargetRef::from(target);
        let cells = NativeCellQuery::canonical(terrain);
        let mut range = combat::combat_weapon::weapon_range(
            actor,
            object,
            index,
            &self.substrate.entities,
            rules,
            &self.interner,
        );
        if range >= 512 {
            range -= 128;
        }
        let los = combat::line_of_fire::LineOfFireInputs {
            overlay_grid: self.overlay_grid.as_ref(),
            overlay_registry: registry,
            alliances: Some(&self.house_alliances),
            buildings: Some(combat::line_of_fire::CellBuildings::of(
                &self.substrate.occupancy,
                &self.substrate.entities,
            )),
        };
        let can_fire = match (weapon, identity) {

            (None, _) => false,
            (Some(weapon), Some(identity)) => in_range::cell_target_in_range(
                actor,
                identity,
                weapon,
                rules,
                &self.interner,
                terrain,
                &los,
                Some(&self.substrate.entities),
            )
            .ok_or("Approach CanFireAt coordinate failed")?,
            (Some(_), None) => combat::can_fire_at_target_in_query(
                &self.substrate.entities,
                &self.terrain_objects,
                self.overlay_grid.as_ref(),
                self.session.binary_frame(),
                rules,
                &self.interner,
                id,
                &target,
                &cells,
                Some(&self.house_alliances),
                &los,
                Some(&target),
            ),
        };
        let mission = actor.mission.current().known();
        let human = self
            .houses
            .get(&actor.owner())
            .is_none_or(|h| h.is_controlled_by_human(self.session.rule_policy()));

        let passive_target = rules.ares_form() && actor.passive_scan.acquired();
        let may_approach = object.can_approach_target
            && actor.drain.target().is_none()
            && actor.bunker.link().installed_in().is_none()
            && !(actor.passenger_role().in_open_transport() || passive_target);

        if !can_fire
            && (mission == Some(MissionType::Sticky)
                || !may_approach
                    && !(mission == Some(MissionType::Attack)
                        || human && mission == Some(MissionType::AreaGuard)
                        || !human && mission == Some(MissionType::Hunt)))
        {
            self.assign_target_represented(id, None, rules, frame_effects)
                .map_err(|e| format!("Approach target clear: {e}"))?;
            assign_null_destination(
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
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            return Ok(None);
        }

        let cells = NativeCellQuery::canonical(terrain);
        let mut clear_nav = false;
        if let Some(nav) = actor.navigation.nav_com()
            && object.can_recalc_approach_target
            && !can_fire
        {
            let own = approach_nav_center(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                target_reference,
                &cells,
            )?;
            let nav = approach_nav_center(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                nav,
                &cells,
            )?;
            clear_nav = distance_3d_leptons([own.x, own.y, own.z], [nav.x, nav.y, nav.z])
                > range.wrapping_mul(rules.general.approach_target_reset_multiplier);
        }
        if clear_nav {

            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .navigation
                .stop_moving();
        }
        let actor = self.substrate.entities.get(id).unwrap();
        let terrain = self.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);
        if actor.navigation.nav_com().is_some()
            && !super::air_movement::is_high_flying_in_query(
                actor,
                &cells,
                Some((rules, &self.interner)),
            )
            || can_fire && actor.in_playfield()
        {
            return Ok(None);
        }

        if let Some(entry) = actor.navigation.nav_queue().first().copied() {
            self.assign_destination_keeping_queue(id, Some(entry), rules, frame_effects)
                .map_err(|e| format!("Approach queued destination: {e}"))?;
            self.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .navigation
                .pop_nav_queue_front();
            return Ok(Some(entry));
        }

        let cliff = match target {
            TargetKind::Cell(rx, ry) if terrain.is_destroyable_cliff(rx, ry) => {
                let own = foot_navigation_coordinate(
                    &self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    id,
                )?;
                Some(destroyable_cliff_nearest_cell(
                    self.playfield_bounds(),
                    self.resolved_terrain.as_ref(),
                    (rx, ry),
                    ((own.x / 256) as i16, (own.y / 256) as i16),
                ))
            }
            _ => None,
        };
        let (target, identity, target_reference) = match cliff {
            Some((x, y)) => {
                let redirected = TargetKind::Cell(x as u16, y as u16);
                self.assign_target_represented(id, Some(redirected), rules, frame_effects)
                    .map_err(|e| format!("Approach cliff target: {e}"))?;
                (
                    redirected,
                    redirected.cell_identity(self.resolved_terrain.as_ref().unwrap()),
                    NavTargetRef::cell(x as u16, y as u16),
                )
            }
            None => (target, identity, target_reference),
        };
        let actor = self.substrate.entities.get(id).unwrap();
        let terrain = self.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);

        let foundation = match target {
            TargetKind::Entity(id) => self
                .substrate
                .entities
                .get(id)
                .filter(|t| t.category() == EntityCategory::Structure)
                .map(|t| {
                    let (width, height) = t.seldom.type_facts.foundation().dimensions();
                    (i32::from(width), i32::from(height))
                }),
            TargetKind::Cell(..) => None,
        };
        let mut radius = approach_search_radius(range, actor.category(), foundation);
        let own = approach_nav_center(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.terrain_objects,
            target_reference,
            &cells,
        )?;
        let target_cell = ((own.x / 256) as i16, (own.y / 256) as i16);
        let source = super::ground_pose::position_world_coord(&actor.position);
        let facing = facing16_between([own.x, own.y], [source.x, source.y]);
        let facing_byte = ((u32::from(facing) + 128) >> 8) as u8;

        let target_bridge = match target {
            TargetKind::Cell(..) => cells.flags(identity.unwrap()) & 0x100 != 0,
            TargetKind::Entity(id) => self.substrate.entities.get(id).is_some_and(|target| {
                target.category() != EntityCategory::Structure && target.on_bridge()
            }),
        };
        let category = actor.category();

        let flies = actor
            .locomotor
            .as_ref()
            .is_some_and(|loco| loco.active_kind() == LocomotorKind::Jumpjet);
        let close_range = object.close_range;

        if category == EntityCategory::Infantry && close_range {
            radius = radius.max(332);
        }
        let forced = close_range && {
            let forced = approach_close_range_spot(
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
                target,
                own,
                rules,
                registry,
            );
            self.apply_call_follow_ups(rules, frame_effects);
            forced?
        };
        let terrain = self.resolved_terrain.as_ref().unwrap();
        let cells = NativeCellQuery::canonical(terrain);

        let _ = if let Some(identity) = identity {
            in_range::native_cell_range_coords(identity, &cells)
        } else {
            in_range::resolve_target_coords_3d(
                &target,
                &self.substrate.entities,
                &self.terrain_objects,
                rules,
                &self.interner,
                &cells,
            )
        }
        .ok_or("Approach target surface failed")?;

        let full_map_span = 2 * i32::from(crate::map::cell_index::MAX_CELL_SIDE);
        if radius / 256 > full_map_span {
            let (x, y) = (i32::from(target_cell.0), i32::from(target_cell.1));
            let dx = x.abs().max((i32::from(terrain.width()) - x).abs());
            let dy = y.abs().max((i32::from(terrain.height()) - y).abs());
            radius = radius.min((dx + dy + 2) * 256 + radius % 256);
        }
        let mut retained_candidate = target_cell;

        let mut chosen = forced.then_some(target_cell);

        let spots = category == EntityCategory::Infantry && close_range;

        let zone_costs = ThreatPrecheckMemo::default();
        'rings: while chosen.is_none() && radius > 204 {
            for offset in OFFSETS {
                let direction = (i16::from(facing_byte).wrapping_add(offset) as u16) << 8;
                let [x, y] = facing_step_world_xy([own.x, own.y], direction, radius);
                let radial = ((x / 256) as i16, (y / 256) as i16);
                let mut point = if spots {
                    let cell = NativeCellQuery::canonical(self.resolved_terrain.as_ref().unwrap())
                        .lookup_world(x, y);

                    Self::place_infantry_spot_in_cell(
                        &self.interner,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &self.resolved_terrain,
                        rules,
                        cell,
                        own,
                    )?
                    .unwrap_or(DriveCoord { x: 0, y: 0, z: 0 })
                } else {
                    DriveCoord::from(cell_center(radial.into(), 0))
                };
                let cells = NativeCellQuery::canonical(self.resolved_terrain.as_ref().unwrap());
                point.z = in_range::native_ground_target_z(point.x, point.y, &cells)
                    .ok_or("Approach candidate surface failed")? as i32;
                if !approach_accepts(
                    &self.substrate.occupancy,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.house_alliances,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    id,
                    point,
                    &target,
                    weapon,
                    close_range.then_some(own),
                    rules,
                    registry,
                )? {
                    continue;
                }
                retained_candidate = radial;
                if !cell_rect::cell_is_in_playfield_height_aware_in_query(
                    (i32::from(radial.0), i32::from(radial.1)),
                    self.playfield_bounds(),
                    Some(cells.terrain()),
                    Some(&cells),
                ) {
                    continue;
                }
                let mut candidate = radial;
                let mut admitted = approach_admits(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.houses,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    &mut self.overlay_grid,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    id,
                    candidate,
                    close_range,
                    rules,
                    registry,
                )?;

                if !admitted && category != EntityCategory::Infantry {
                    for direction in 0..8 {
                        let (dx, dy) = cell_delta_unchecked(direction);
                        candidate = (
                            candidate.0.wrapping_add(dx as i16),
                            candidate.1.wrapping_add(dy as i16),
                        );

                        if approach_accepts(
                            &self.substrate.occupancy,
                            &self.substrate.entities,
                            &self.interner,
                            &self.terrain_objects,
                            &self.house_alliances,
                            self.resolved_terrain.as_ref(),
                            self.overlay_grid.as_ref(),
                            id,
                            DriveCoord::from(cell_center(candidate.into(), 0)),
                            &target,
                            weapon,
                            close_range.then_some(own),
                            rules,
                            registry,
                        )? && approach_admits(
                            self.playfield_bounds(),
                            self.object_placement_scope_depth(),
                            &mut self.substrate,
                            &self.interner,
                            &self.session,
                            &self.fog,
                            &mut self.lifecycle_test_events,
                            &mut self.houses,
                            &mut self.zone_grid,
                            &mut self.path_grid,
                            &self.structure_navigation_cells,
                            &mut self.resolved_terrain,
                            &mut self.overlay_grid,
                            &mut self.power_states,
                            &self.trigger_runtime,
                            id,
                            candidate,
                            close_range,
                            rules,
                            registry,
                        )? {
                            admitted = true;
                            retained_candidate = candidate;
                            break;
                        }
                    }
                }
                if !admitted {
                    continue;
                }
                if flies {
                    chosen = Some(candidate);
                    break 'rings;
                }
                let actor = self
                    .substrate
                    .entities
                    .get(id)
                    .ok_or("Approach actor retired")?;
                let cells = NativeCellQuery::canonical(self.resolved_terrain.as_ref().unwrap());
                let candidate_bridge = cells.flags(cells.lookup(candidate)) & 0x100 != 0;
                if estimate_zone_cost(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    id,
                    candidate,
                    target_cell,
                    candidate_bridge,
                    target_bridge,
                    rules,
                    Some(&zone_costs),
                )? <= chebyshev(candidate, target_cell) + 8
                {
                    chosen = Some(candidate);
                    break 'rings;
                }
                let source_nav = foot_navigation_coordinate(
                    &self.substrate.entities,
                    self.resolved_terrain.as_ref(),
                    id,
                )?;
                let start = coord_cell(source_nav);
                let source_bridge = super::ground_pose::navigation_should_be_on_bridge(
                    &cells,
                    source_nav,
                    source,
                    actor.on_bridge(),
                    actor.active_tube().is_some(),
                )?;
                if estimate_zone_cost(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    &self.team_script_vm,
                    &self.houses,
                    self.zone_grid.as_ref(),
                    self.resolved_terrain.as_ref(),
                    id,
                    start,
                    candidate,
                    source_bridge,
                    candidate_bridge,
                    rules,
                    Some(&zone_costs),
                )? <= chebyshev(start, candidate) + 8
                {
                    chosen = Some(candidate);
                    break 'rings;
                }
            }
            radius -= 256;
        }
        if let Some(cell) = chosen {

            self.assign_destination_represented(
                id,
                Some(NavTargetRef::cell(cell.0 as u16, cell.1 as u16)),
                rules,
                frame_effects,
            )
            .map_err(|e| format!("Approach destination: {e}"))?;

            self.resolved_terrain
                .as_ref()
                .unwrap()
                .native_cell_identity(cell);
            return Ok(Some(NavTargetRef::cell(cell.0 as u16, cell.1 as u16)));
        }

        if object.hunter_seeker || category == EntityCategory::Infantry && object.vehicle_thief {
            self.assign_destination_represented(id, Some(target_reference), rules, frame_effects)
                .map_err(|e| format!("Approach Target destination: {e}"))?;
            return Ok(Some(target_reference));
        }
        let cells = NativeCellQuery::canonical(self.resolved_terrain.as_ref().unwrap());
        let fallback = approach_fallback(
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
            retained_candidate,
            rules,
            &cells,
        )?;
        self.assign_target_represented(id, None, rules, frame_effects)
            .map_err(|e| format!("Approach exhausted target clear: {e}"))?;
        if let Some(cell) = fallback {
            self.assign_destination_represented(
                id,
                Some(NavTargetRef::cell(cell.0, cell.1)),
                rules,
                frame_effects,
            )
            .map_err(|e| format!("Approach fallback destination: {e}"))?;
        } else {
            assign_null_destination(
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
                rules,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        Ok(None)
    }
}

fn destroyable_cliff_nearest_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: (u16, u16),
    own: (i16, i16),
) -> (i16, i16) {
    let terrain = resolved_terrain;
    let Some(tile) = terrain.and_then(|grid| grid.destroyable_cliff_tile(target.0, target.1))
    else {
        return (target.0 as i16, target.1 as i16);
    };
    let mut best = (0, 0);
    let mut best_distance = 10000.0_f64;
    for row in 0..tile.height {
        for column in 0..tile.width {
            let cell = (
                tile.origin.0.wrapping_add(i16::from(column)),
                tile.origin.1.wrapping_add(i16::from(row)),
            );
            if !tile.has_image(column, row)
                || !cell_rect::cell_is_in_playfield_height_aware(
                    (i32::from(cell.0), i32::from(cell.1)),
                    playfield_bounds,
                    terrain,
                )
            {
                continue;
            }
            let dx = i32::from(cell.0) - i32::from(own.0);
            let dy = i32::from(cell.1) - i32::from(own.1);
            let root = sqrt_approx_f32(X87Chop53::load_i32(dy * dy + dx * dx))
                .expect("a finite int32 has a finite root");
            let distance = f64::from(f32::from_bits(root.bits()));
            if distance < best_distance {
                best_distance = distance;
                best = cell;
            }
        }
    }
    best
}

fn approach_nav_center(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    target: NavTargetRef,
    cells: &NativeCellQuery<'_>,
) -> Result<DriveCoord, String> {
    let id = match target {
        NavTargetRef::Cell { rx, ry } => {
            let cell = TargetKind::Cell(rx, ry)
                .cell_identity(cells.terrain())
                .unwrap();
            let (x, y, z) = crate::sim::cell_kernel::native_cell_own_coords(cell, cells)
                .ok_or("NavCom Cell coordinate failed")?;
            return Ok(DriveCoord {
                x: x as i32,
                y: y as i32,
                z: z as i32,
            });
        }
        NavTargetRef::Object { id } => id,
    };
    super::ground_pose::target_get_coords(
        TargetKind::Entity(id),
        entities,
        voxel_anims,
        terrain_objects,
        Some(cells),
    )
    .ok_or_else(|| "retired Approach NavCom".to_owned())
}

fn approach_close_range_spot(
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
    target: TargetKind,
    target_center: DriveCoord,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    use super::ground_pose::{position_world_coord, query_object_cell};
    use crate::sim::cell_kernel::{native_cell_own_xy, native_xy_distance};
    let terrain = resolved_terrain
        .as_ref()
        .ok_or("Approach requires map cells")?;
    let cells = NativeCellQuery::canonical(terrain);
    let location = position_world_coord(
        &substrate
            .entities
            .get(id)
            .ok_or("Approach actor retired")?
            .position,
    );

    let own_centre = native_cell_own_xy(query_object_cell(&cells, location), &cells);
    let target_centre = match target {
        TargetKind::Entity(target) => {

            let coordinate = if let Some(target) = substrate.entities.get(target) {
                position_world_coord(&target.position)
            } else {
                super::ground_pose::target_get_coords(
                    TargetKind::Entity(target),
                    &substrate.entities,
                    &substrate.voxel_anims,
                    terrain_objects,
                    Some(&cells),
                )
                .ok_or("Approach Target retired")?
            };
            native_cell_own_xy(query_object_cell(&cells, coordinate), &cells)
        }
        TargetKind::Cell(..) => native_cell_own_xy(
            target
                .cell_identity(terrain)
                .ok_or("Approach Cell Target")?,
            &cells,
        ),
    };

    let [ax, ay] = native_cell_own_xy(cells.lookup_world(own_centre[0], own_centre[1]), &cells);
    let [bx, by] = native_cell_own_xy(
        cells.lookup_world(target_centre[0], target_centre[1]),
        &cells,
    );
    let reach = native_xy_distance(ax - bx, ay - by);

    if reach > 384 {
        return Ok(false);
    }

    let cell = query_object_cell(&cells, location);
    let spot = Simulation::place_infantry_spot_in_cell(
        &*interner,
        &mut *rng,
        &*substrate,
        resolved_terrain,
        rules,
        cell,
        target_center,
    )?;

    let [x, y] = spot.map_or([0, 0], |spot| [spot.x, spot.y]);
    if native_xy_distance(x - target_centre[0], y - target_centre[1]) >= reach {
        return Ok(false);
    }

    let forced = foot_force_immediate_destination(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &mut *substrate,
        &mut *interner,
        terrain_objects,
        session,
        debug_tools,
        &mut *rng,
        fog,
        alliances,
        &mut *lifecycle_test_events,
        &mut *sounds,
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
        spot,
        rules,
        registry,
    );
    forced?;
    Ok(true)
}

fn approach_accepts(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    point: DriveCoord,
    target: &TargetKind,
    weapon: Option<&crate::rules::weapon_type::WeaponType>,
    close_range_target: Option<DriveCoord>,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("Approach actor retired")?;
    let cells = NativeCellQuery::canonical(terrain.ok_or("Approach requires map cells")?);
    let in_range = weapon.is_some_and(|weapon| {
        in_range::compute_in_range_in_query(
            actor,
            (i64::from(point.x), i64::from(point.y), i64::from(point.z)),
            target,
            weapon,
            rules,
            interner,
            entities,
            terrain_objects,
            &cells,
            &combat::line_of_fire::LineOfFireInputs {
                overlay_grid: overlays,
                overlay_registry: registry,
                alliances: Some(alliances),
                buildings: Some(combat::line_of_fire::CellBuildings::of(occupancy, entities)),
            },
        )
    });

    Ok(in_range
        || close_range_target.is_some_and(|target| {
            crate::sim::cell_kernel::native_xy_distance(point.x - target.x, point.y - target.y)
                <= 307
        }))
}

fn approach_admits(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    id: u64,
    candidate: (i16, i16),
    close_range: bool,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> Result<bool, String> {
    if close_range {
        foot_mark_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            structure_navigation_cells,
            &mut *resolved_terrain,
            &mut *overlay_grid,
            id,
            rules,
            registry,
        );
    }
    let cells = NativeCellQuery::canonical(
        resolved_terrain
            .as_ref()
            .ok_or("Approach requires map cells")?,
    );
    let clear = approach_cell_is_clear(
        &substrate.raw_cell_occupation,
        &substrate.entities,
        interner,
        zone_grid_slot.as_ref(),
        resolved_terrain.as_ref(),
        overlay_grid.as_ref(),
        id,
        candidate,
        rules,
        &cells,
    );
    if close_range {
        foot_mark_put(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            overlay_grid,
            power_states,
            triggers,
            id,
            rules,
            registry,
        );
    }
    clear
}

fn approach_cell_is_clear(
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid: Option<&ZoneGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    candidate: (i16, i16),
    rules: &RuleSet,
    cells: &NativeCellQuery<'_>,
) -> Result<bool, String> {
    let actor = entities.get(id).ok_or("Approach actor retired")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Approach mover type absent")?;
    let zones = zone_grid.ok_or("Approach requires zones")?;
    let source = coord_cell(foot_navigation_coordinate(entities, terrain, id)?);
    let zone = zones
        .get_zone_id_native_in_query(
            cells.terrain(),
            (source.0 as u16, source.1 as u16),
            object.movement_zone,
            actor.on_bridge(),
            Some(cells),
        )
        .ok_or("Approach source zone absent")?;

    let cell = cell_rect::get_cellclass_in_query(
        Some(cells.terrain()),
        i32::from(candidate.0),
        i32::from(candidate.1),
        Some(cells),
    );
    Ok(cell_rect::check_cell_passability(
        &cell,
        cell_rect::CellPassabilityArgs {
            speed_type: object.speed_type,
            ignore_infantry: false,
            ignore_vehicles: false,
            zone: Some(zone),
            movement_zone: object.movement_zone,
            level: None,
            is_bridge: true,
        },
        &cell_rect::CellPassabilityMap {
            terrain: Some(cells.terrain()),
            overlays,
            zones: Some(zones),
            native_cells: Some(cells),
            raw_occupation: Some(raw_occupation),
            listed_occupancy: None,
        },
    )
    .admits())
}

fn approach_fallback(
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
    retained: (i16, i16),
    rules: &RuleSet,
    cells: &NativeCellQuery<'_>,
) -> Result<Option<(u16, u16)>, String> {
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    let actor = entities.get(id).ok_or("Approach actor retired")?;
    let object = interner
        .object_type(actor.type_ref(), rules)
        .ok_or("Approach mover type absent")?;
    let source = foot_navigation_coordinate(entities, terrain, id)?;

    let bridge_aware = cells.flags(cells.lookup(retained)) & 0x100 != 0;
    let should_bridge = super::ground_pose::navigation_should_be_on_bridge(
        cells,
        source,
        super::ground_pose::position_world_coord(&actor.position),
        actor.on_bridge(),
        actor.active_tube().is_some(),
    )?;
    let source = coord_cell(source);
    let zone = zone_grid
        .ok_or("Approach requires zones")?
        .get_zone_id_native_in_query(
            cells.terrain(),
            (source.0 as u16, source.1 as u16),
            object.movement_zone,
            should_bridge,
            Some(cells),
        )
        .ok_or("Approach source zone absent")?;
    map_size_diamond(playfield_bounds, playfield_size_height)
        .ok_or("Approach requires map dimensions")?;
    Ok(nearby_passable_cell(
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
        (i32::from(retained.0), i32::from(retained.1)),
        NearbyArgs {
            allow_bridge_cells: false,
            check_height: true,
            ..NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: object.speed_type,
                    required_zone_id: (zone != u32::MAX).then_some(zone),
                    movement_zone: object.movement_zone,
                    bridge_aware_zone: bridge_aware,
                },
                NearbyFootprint::SINGLE,
            )
        },
    )
    .filter(|cell| *cell != (0, 0)))
}

fn approach_search_radius(
    range: i32,
    class: EntityCategory,
    foundation: Option<(i32, i32)>,
) -> i32 {
    let range = foundation.map_or(range, |(width, height)| {
        range.wrapping_add(width.wrapping_add(height).wrapping_mul(64))
    });
    let whole = if class == EntityCategory::Infantry {
        281
    } else {
        179
    };

    let subtraction = whole + i32::from(range > whole);
    let radius = range.wrapping_sub(subtraction).max(0);
    if radius > 0 { radius.max(256) } else { 0 }
}

fn balloon_hover_destination(
    weapon: Option<&crate::rules::weapon_type::WeaponType>,
    target: TargetKind,
    rules: &RuleSet,
) -> Option<NavTargetRef> {
    rules
        .weapon_projectile(weapon?)
        .is_some_and(|projectile| projectile.vertical)
        .then_some(NavTargetRef::from(target))
}
