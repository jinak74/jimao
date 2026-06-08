use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::mega_mission::foot_assign_target_command;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::radio::RadioMessage;
use crate::sim::slave_manager::reset_slave_manager;
use crate::sim::team_script_vm::leave_team;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

impl Simulation {

    pub(crate) fn begin_megamission_retask(
        &mut self,
        id: u64,
        mission: MissionType,
        target: Option<crate::sim::combat::TargetKind>,
        destination: Option<crate::sim::combat::TargetKind>,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> MissionType {
        let Some(entity) = self.substrate.entities.get(id) else {
            return mission;
        };
        let tethered = entity.seldom.tether.partner().is_some();
        let foot = matches!(
            entity.category(),
            crate::map::entities::EntityCategory::Unit
                | crate::map::entities::EntityCategory::Infantry
                | crate::map::entities::EntityCategory::Aircraft
        );
        let break_tether = tethered
            && entity
                .seldom
                .radio_contacts
                .slot(0)
                .and_then(|contact| self.substrate.entities.get(contact))
                .filter(|contact| {
                    contact.is_object_alive()
                        && contact.category() == crate::map::entities::EntityCategory::Structure
                })
                .and_then(|contact| self.object_type(contact.type_ref(), rules))
                .is_some_and(|object| object.dock_unload);
        if !tethered || break_tether {
            crate::sim::radio::transmit_object_message_to_contact(
                &mut self.substrate,
                &self.interner,
                &self.house_alliances,
                &self.houses,
                &self.ares_tunnels,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                self.session.binary_frame(),
                &mut self.lifecycle_test_events,
                id,
                RadioMessage::Break,
                rules,
            );
        }
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            if break_tether {

                entity.seldom.tether.release();
            }

            entity.pending_entry.clear();
        }

        if foot && mission != MissionType::Unload {
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                id,
                true,
            );
            self.apply_call_follow_ups(rules, frame_effects);
        }
        foot_assign_target_command(
            &mut self.substrate,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            id,
            mission,
            target,
            destination,
            rules,
        )
    }

    pub(crate) fn reset_orders_to_guard(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let now = self.session.binary_frame();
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

        let _ = self.assign_target_represented(id, None, rules, frame_effects);
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.set_archive_target(None);
        }
        let _ =
            self.substrate
                .mission_assign_exact(id, MissionId::from_known(MissionType::Guard), now);
    }

    pub fn queue_order_mission(
        &mut self,
        id: u64,
        mission: MissionType,
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        queue_order_mission(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            mission,
            rules,
        )
    }
}

pub fn queue_order_mission(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    mission: MissionType,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let now = binary_frame;

    let _ = mission_queue_exact(
        occupancy,
        entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(mission),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
}

impl Simulation {

    pub(crate) fn queue_megamission(
        &mut self,
        id: u64,
        mission: MissionType,
        target: Option<crate::sim::combat::TargetKind>,
        destination: Option<crate::sim::combat::TargetKind>,
        rules: &crate::rules::ruleset::RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let queued =
            self.begin_megamission_retask(id, mission, target, destination, rules, frame_effects);

        if mission == MissionType::Harvest {
            crate::sim::miner::clear_unload_latch(&mut self.substrate, id);
        }
        queue_order_mission(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            queued,
            rules,
        );
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.seldom.suspended_attack_target.clear();
            if entity.category() != crate::map::entities::EntityCategory::Structure {
                entity.navigation.clear_suspended_nav_com();
            }
        }

        if queued != MissionType::Attack {
            reset_slave_manager(&mut self.substrate, &self.session, id);
            self.apply_call_follow_ups(rules, frame_effects);
        }
        self.substrate.megamission_foot_clears(id, mission);
    }
}

pub fn commit_stop_miner_guard(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let is_stoppable_miner = substrate.entities.get(id).is_some_and(|entity| {
        entity.is_harvester()
            && matches!(
                entity.mission.current().known(),
                Some(MissionType::Harvest) | Some(MissionType::Return)
            )
    });
    if !is_stoppable_miner {
        return;
    }
    let now = binary_frame;
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        MissionId::from_known(MissionType::Guard),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    let _ = substrate.mission_commence_exact(id, now);
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn megamission_foot_clears(&mut self, id: u64, mission: MissionType) {
        if mission != MissionType::AreaGuard
            && let Some(entity) = self.entities.get_mut(id)
            && matches!(
                entity.category(),
                crate::map::entities::EntityCategory::Unit
                    | crate::map::entities::EntityCategory::Infantry
                    | crate::map::entities::EntityCategory::Aircraft
            )
        {
            entity.set_archive_target(None);
            entity.navigation.clear_nav_list();
        }
    }
}
