use super::*;
use crate::map::overlay::OverlayEntry;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::sim::anim_class::destroy_anim;
use crate::sim::anim_class::presentation_anim_orphaned;
use crate::sim::ares_make_stuff_up::ares_make_stuff_up_logic;
use crate::sim::combat::CombatLightRequest;
use crate::sim::combat::ScreenShakeUpdate;
use crate::sim::light_sources::LightingSources;
use crate::sim::multiplayer_checksum::compute_multiplayer_frame_checksum;
use crate::sim::scenario_post_map::refresh_bridge_runtime_after_crate_mark;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimFireEvent;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::command_schedule::issue_generated_frame_commands;
use crate::sim::world::command_schedule::transfer_local_commands;
use crate::sim::world::gated::FrameStepTrace;
use crate::sim::world::ice::solidify_ice;
use crate::sim::world::ice::tick_ice_growth;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::lifecycle::trace_lifecycle_for_test;
use crate::sim::world::network_commands::network_command_queues;
use crate::sim::world::planning::prune_invalid_planning_nodes;
use crate::sim::world::planning::publish_planning_commands;
use crate::sim::world::shroud_refresh::tick_fog_regrowth;
use crate::sim::world::shroud_refresh::tick_shroud_growth;
use crate::sim::world::sim_frame_upkeep::refresh_fog;
use crate::sim::world::sim_frame_upkeep::spawn_wakes_for_frame;
use crate::sim::world::sim_map_services::natural_outcome_exit_ready;
use crate::sim::world::sim_map_services::termination_frame_requested;
use crate::sim::world::sim_map_services::tick_scenario_lighting_transition;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_map_services::trace_house_ai_activation_order;
use crate::sim::world::sim_navigation_rebuild::finalize_frame_overlays_and_navigation;
use crate::sim::world::sim_navigation_rebuild::finish_terrain_navigation_changes;
#[cfg(debug_assertions)]
use crate::sim::world::sim_object_admission::debug_assert_factory_invariants;
#[cfg(debug_assertions)]
use crate::sim::world::sim_object_admission::debug_assert_lifecycle_consistent;
#[cfg(debug_assertions)]
use crate::sim::world::sim_object_admission::debug_assert_logic_membership_consistent;
use crate::sim::world::sim_state_access::note_revision;
use crate::sim::world::terrain_deformation::finish_terrain_dent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum FrameStep {

    SessionCommands,

    AdmitCommands,

    Triggers,

    Shroud,

    Lighting,

    IceGrowth,

    OreGrowth,

    IceSolidify,

    BombList,

    Kamikaze,

    TeamScript,

    DiskLasers,

    LightningStorm,

    Radiation,

    LogicVector,

    Wakes,

    Vision,

    TerrainNavigation,

    LocalAnims,

    IonBlasts,

    CrateRegen,

    Factories,

    Houses,

    FrameCommit,

    PendingDelete,
}

pub(crate) const LOGIC_STEPS: [FrameStep; 22] = [
    FrameStep::SessionCommands,
    FrameStep::AdmitCommands,
    FrameStep::Triggers,
    FrameStep::Shroud,
    FrameStep::Lighting,
    FrameStep::IceGrowth,
    FrameStep::OreGrowth,
    FrameStep::IceSolidify,
    FrameStep::BombList,
    FrameStep::Kamikaze,
    FrameStep::TeamScript,
    FrameStep::DiskLasers,
    FrameStep::LightningStorm,
    FrameStep::Radiation,
    FrameStep::LogicVector,
    FrameStep::Wakes,
    FrameStep::Vision,
    FrameStep::TerrainNavigation,
    FrameStep::LocalAnims,
    FrameStep::IonBlasts,
    FrameStep::CrateRegen,
    FrameStep::Factories,
];

impl FrameStep {

    fn profile_slot(self) -> Option<usize> {
        use crate::sim::frame_profile::phase;
        Some(match self {
            Self::SessionCommands => phase::COMMANDS_INGRESS,
            Self::AdmitCommands => phase::COMMANDS_ADMIT,
            Self::Triggers => phase::TRIGGERS,
            Self::Shroud => phase::SHROUD,
            Self::Lighting => phase::LIGHTING,
            Self::IceGrowth | Self::OreGrowth | Self::IceSolidify => phase::ORE_GROWTH,
            Self::BombList => return None,

            Self::LocalAnims => phase::EFFECTS,
            Self::Kamikaze | Self::DiskLasers => phase::BOMBS,
            Self::TeamScript => phase::TEAM_AI,
            Self::LightningStorm => phase::SUPERWEAPONS,
            Self::Radiation => phase::RADIATION,
            Self::LogicVector => phase::UNIT_AI,
            Self::Wakes => phase::WAKES,
            Self::Vision => phase::VISION,
            Self::TerrainNavigation => phase::COMBAT,
            Self::IonBlasts => phase::ION_BLASTS,
            Self::CrateRegen => phase::CRATES,
            Self::Factories => phase::PRODUCTION,
            Self::Houses | Self::FrameCommit | Self::PendingDelete => return None,
        })
    }
}

pub(super) struct FrameInputs<'a> {
    rules: &'a RuleSet,
    overlay_registry: Option<&'a OverlayTypeRegistry>,
    tick_ms: u32,
    effects: FrameEffects<'a>,

    tube_turns: std::collections::BTreeSet<u64>,
}

impl<'a> FrameInputs<'a> {
    fn bound(rules: &'a RuleSet, tick_ms: u32, effects: FrameEffects<'a>) -> Self {
        Self::new(rules, Some(rules.overlay_registry()), tick_ms, effects)
    }

    pub(super) fn new(
        rules: &'a RuleSet,
        overlay_registry: Option<&'a OverlayTypeRegistry>,
        tick_ms: u32,
        effects: FrameEffects<'a>,
    ) -> Self {
        Self {
            rules,
            overlay_registry,
            tick_ms,
            effects,
            tube_turns: Default::default(),
        }
    }
}

struct LogicRequest<'a> {
    ingress: &'a mut Vec<CommandEnvelope>,
    lane: TickLane,
    poll_triggers: bool,
}

impl Simulation {
    pub(crate) fn has_suspended_frame(&self) -> bool {
        self.frame_continuation.is_some()
    }
}

#[inline]
fn enter_frame_step(revision: &mut u64, frame_step_trace: &mut FrameStepTrace, step: FrameStep) {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = frame_step_trace;
    note_revision(revision);
    #[cfg(any(test, feature = "test-support"))]
    frame_step_trace.push(step);
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = step;
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn take_frame_step_trace(&mut self) -> Vec<FrameStep> {
        take_frame_step_trace(&mut self.frame_step_trace)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn take_frame_step_trace(frame_step_trace: &mut FrameStepTrace) -> Vec<FrameStep> {
    std::mem::take(&mut *frame_step_trace)
}

impl Simulation {

    pub(crate) fn advance_master_frame(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        poll_triggers: bool,
        effects: &mut FrameEffects<'_>,
    ) -> Result<MasterFrameOutput, FrameAdvanceError> {
        let commands = if lane == TickLane::Ordinary {
            commands.to_vec()
        } else {
            Vec::new()
        };
        self.advance_master_frame_from(
            commands,
            rules,
            overlay_registry,
            tick_ms,
            lane,
            poll_triggers,
            effects,
        )
    }

    pub(crate) fn advance_master_frame_from(
        &mut self,
        commands: Vec<CommandEnvelope>,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        poll_triggers: bool,
        effects: &mut FrameEffects<'_>,
    ) -> Result<MasterFrameOutput, FrameAdvanceError> {
        if self.frame_continuation.is_some() {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "pending frame must be resumed before another Logic visit".to_owned(),
            ));
        }

        debug_assert!(
            !has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups),
            "an anim or discovery follow-up was left between frames"
        );

        debug_assert!(
            self.substrate.call_follow_ups.is_empty(),
            "a call's follow-up was left between frames"
        );

        let mut frame_clock = self
            .frame_profiling
            .then(crate::sim::frame_profile::FrameClock::start);
        #[cfg(feature = "debug-tools")]
        self.apply_debug_tools(rules);
        let mut inputs = FrameInputs::new(rules, overlay_registry, tick_ms, effects.reborrow());

        *self.frame_sync_checksum = None;
        self.combat_light_requests.discard();
        self.screen_shake_updates.discard();

        let mut frame = FrameCompletion {
            commands: Vec::new(),
            execute_tick: self.session.tick().saturating_add(1),
            executed_commands: 0,
            spawned_entities: false,
            destroyed_structure: false,
            ownership_changed: false,
            bridge_state_changed: false,
        };
        let mut ingress = commands;
        let mut request = LogicRequest {
            ingress: &mut ingress,
            lane,
            poll_triggers,
        };
        for step in LOGIC_STEPS {
            enter_frame_step(&mut self.revision, &mut self.frame_step_trace, step);
            match frame_clock.as_mut() {
                Some(clock) if step == FrameStep::LogicVector => clock.split_object_pass(|| {
                    self.run_logic_step(step, &mut inputs, &mut request, &mut frame)
                })?,
                _ => self.run_logic_step(step, &mut inputs, &mut request, &mut frame)?,
            }

            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(inputs.rules, &mut inputs.effects);
            }
            if let (Some(clock), Some(slot)) = (frame_clock.as_mut(), step.profile_slot()) {
                clock.stamp(slot);
            }
        }
        let tail_result = self.run_late_region(&mut inputs, &mut frame, None)?;
        if let Some(clock) = frame_clock.as_mut() {
            clock.stamp(crate::sim::frame_profile::phase::LATE_AI);
        }
        frame.bridge_state_changed |= self
            .trigger_effects
            .iter()
            .any(|effect| matches!(effect, TriggerEffect::BridgeStateChanged));
        Ok(self.complete_or_suspend_frame(frame, tail_result, &mut inputs, frame_clock))
    }

    fn run_logic_step(
        &mut self,
        step: FrameStep,
        inputs: &mut FrameInputs<'_>,
        request: &mut LogicRequest<'_>,
        frame: &mut FrameCompletion,
    ) -> Result<(), FrameAdvanceError> {
        let FrameInputs {
            rules,
            overlay_registry,
            ref mut effects,
            ..
        } = *inputs;
        match step {
            FrameStep::SessionCommands => {
                if request.lane == TickLane::Ordinary {
                    frame.executed_commands += self.apply_due_frame_ingress_commands(
                        request.ingress,
                        rules,
                        frame.execute_tick,
                        effects,
                    );
                }
            }
            FrameStep::AdmitCommands => {
                if request.lane == TickLane::Ordinary {
                    frame.commands = self.admit_frame_commands(
                        std::mem::take(request.ingress),
                        rules,
                        effects,
                    );
                }

                effects.before_logic(self);
                self.lifecycle_outputs.emit(LifecycleOutput::LogicVisit);
            }
            FrameStep::Triggers => {

                if rules.ares() {
                    ares_make_stuff_up_logic(
                        &mut self.substrate.entities,
                        &mut self.substrate.anims,
                        &self.interner,
                        &mut self.scenario_rng,
                        self.resolved_terrain.as_ref(),
                        self.session.binary_frame(),
                        rules,
                    );
                }
                if request.poll_triggers {
                    self.poll_triggers_for_master_frame(rules, overlay_registry, effects);
                }

            }
            FrameStep::Shroud => {
                tick_shroud_growth(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.display,
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &mut self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    UninitContext::new(rules).with_effects(effects),
                );

                self.tick_pending_shroud_conceal(UninitContext::new(rules).with_effects(effects));
                tick_fog_regrowth(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &self.substrate.display,
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &self.substrate.anims,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.type_tech_levels,
                    &self.terrain_objects,
                    &mut self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.lifecycle_outputs,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &mut self.native_allocated_cell_cursor,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    UninitContext::new(rules).with_effects(effects),
                );
            }
            FrameStep::Lighting => tick_scenario_lighting_transition(
                &mut self.session,
                &mut self.lighting_sources,
                &self.lightning_storm,
                &self.psychic_dominator,
                &mut self.trigger_runtime,
                rules,
            ),
            FrameStep::IceGrowth => tick_ice_growth(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.entities,
                &self.interner,
                &mut self.session,
                &mut self.scenario_rng,
                &mut self.navigation_requests,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.dynamic_terrain_cells,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.dirty_cells,
                rules,
                overlay_registry,
            ),
            FrameStep::OreGrowth => self.tick_ore_growth_rungs(rules, overlay_registry)?,
            FrameStep::IceSolidify => solidify_ice(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &mut self.navigation_requests,
                &mut self.zone_grid,
                &mut self.path_grid,
                &mut self.structure_navigation_cells,
                &mut self.resolved_terrain,
                &mut self.dynamic_terrain_cells,
                &mut self.ice_cracks,
                self.bridge_state.as_ref(),
                &mut self.overlay_grid,
                &mut self.dirty_cells,
                rules,
                overlay_registry,
            ),

            FrameStep::BombList => Self::bomb_list_update(
                &self.interner,
                &mut self.substrate,
                &self.houses,
                &self.resolved_terrain,
                &mut self.bombs,
                &mut self.sound_events,
                rules,
            ),
            FrameStep::Kamikaze => self.kamikaze_update(rules, effects),
            FrameStep::TeamScript => self.run_team_ai_pass(rules, overlay_registry, effects),
            FrameStep::DiskLasers => {

                frame.bridge_state_changed |=
                    self.tick_disk_lasers(rules, overlay_registry, effects);
                self.lifecycle_outputs.emit(LifecycleOutput::LaserUpdate {
                    frame: self.session.binary_frame() as i32,
                });
            }

            FrameStep::LightningStorm => {
                frame.bridge_state_changed |=
                    crate::sim::superweapon::tick_active_superweapon_effects(
                        self,
                        rules,
                        overlay_registry,
                        effects,
                    );
            }
            FrameStep::Radiation => {
                self.radiation.tick_decay(
                    self.session.binary_frame(),
                    rules,
                    self.resolved_terrain.as_ref(),
                    &mut self.lighting_sources,
                );

            }
            FrameStep::LogicVector => {

                let object_pass =
                    self.advance_live_object_pass(rules, overlay_registry, effects)?;
                frame.ownership_changed |= object_pass.ownership_changed();
                inputs.tube_turns = object_pass.tube_turns;
                frame.spawned_entities |= std::mem::take(&mut *self.mission_spawned_entities);
                frame.destroyed_structure |= object_pass.destroyed_structure;
                frame.bridge_state_changed |= object_pass.bridge_state_changed;

            }

            FrameStep::Wakes => spawn_wakes_for_frame(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &self.houses,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                &inputs.tube_turns,
            ),
            FrameStep::Vision => {

                let vision_config = sight_reveal_config(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    &self.houses,
                    rules,
                );
                refresh_fog(
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &mut self.substrate.entities,
                    &mut self.substrate.discovery_follow_ups,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.houses,
                    &mut self.reveal_viewers,
                    &self.path_grid,
                    self.resolved_terrain.as_ref(),
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    &vision_config,
                    rules,
                );
            }
            FrameStep::TerrainNavigation => {

                finish_terrain_navigation_changes(
                    self.playfield_bounds(),
                    &self.substrate.entities,
                    &self.interner,
                    *self.object_placement_scope_depth,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &mut self.structure_navigation_cells,
                    self.resolved_terrain.as_ref(),
                    self.bridge_state.as_ref(),
                    &mut self.overlay_grid,
                    &mut self.dirty_cells,
                    rules,
                    &[],
                );
                Self::flush_smudge_dirty(&mut self.smudge_grid, &mut self.dirty_cells);

            }
            FrameStep::LocalAnims => {

                let end = self.substrate.anims.local_id_end();
                let mut stretch = [0; 64];
                let mut cursor = None;
                loop {
                    let count = self
                        .substrate
                        .anims
                        .local_ids_after(cursor, end, &mut stretch);
                    let Some(&last) = stretch[..count].last() else {
                        break;
                    };
                    cursor = Some(last);
                    for &id in &stretch[..count] {

                        if presentation_anim_orphaned(
                            &self.substrate.entities,
                            &self.substrate.anims,
                            id,
                        ) {
                            destroy_anim(
                                self.object_placement_scope_depth(),
                                &mut self.substrate,
                                &mut self.interner,
                                &self.building_upgrade_art_names,
                                &mut self.terrain_objects,
                                &self.ore_growth_config,
                                &mut self.ore_growth_state,
                                &self.session,
                                &mut self.scenario_rng,
                                &mut self.native_unique_ids,
                                &mut self.fog,
                                &mut self.lifecycle_test_events,
                                &mut self.sound_events,
                                &mut self.projectiles,
                                &mut self.waves,
                                &mut self.expiry_listeners,
                                &mut self.resolved_terrain,
                                &self.shared_cell_dummy,
                                &mut self.overlay_grid,
                                &mut self.smudge_grid,
                                &mut self.dirty_cells,
                                &self.power_states,
                                &mut self.alpha_shapes,
                                id,
                                rules,
                            );
                            continue;
                        }
                        frame.bridge_state_changed |= self
                            .visit_anim(id, rules, overlay_registry, effects)
                            .map_err(|error| {
                                FrameAdvanceError::new(
                                    self.session.tick(),
                                    self.session.binary_frame(),
                                    id,
                                    error.to_string(),
                                )
                            })?;
                    }
                }

                self.advance_presented_particle_systems(rules);
            }

            FrameStep::IonBlasts => {
                frame.bridge_state_changed |=
                    self.update_ion_blasts(rules, overlay_registry, effects);
                self.alpha_shapes.purge_disabled();
            }
            FrameStep::CrateRegen => {

                finish_terrain_dent(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.building_upgrade_art_names,
                    &self.terrain_objects,
                    &self.session,
                    &self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.lighting_sources,
                    &mut self.houses,
                    &mut self.zone_grid,
                    &mut self.path_grid,
                    &mut self.structure_navigation_cells,
                    &mut self.resolved_terrain,
                    &mut self.dynamic_terrain_cells,
                    &mut self.terrain_dent,
                    self.bridge_state.as_ref(),
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &self.trigger_runtime,
                    rules,
                    effects,
                );

                if let Some(overlay_registry) = overlay_registry {
                    let regen =
                        crate::sim::crates::tick_crate_regeneration(self, rules, overlay_registry)
                            .map_err(|error| {
                                FrameAdvanceError::new(
                                    self.session.tick(),
                                    self.session.binary_frame(),
                                    0,
                                    error.to_string(),
                                )
                            })?;
                    if regen.visible != 0 {

                        frame.bridge_state_changed |= refresh_bridge_runtime_after_crate_mark(
                            self.playfield_bounds(),
                            self.playfield_size_height(),
                            self.resolved_terrain.as_ref(),
                            &mut self.bridge_state,
                        );
                    }
                }
            }
            FrameStep::Factories => {

                if rules.ares() {
                    self.ares_refresh_temporal_factories(rules, effects);
                }
                production::step_factories(
                    &mut self.production,
                    &self.session,
                    &self.debug_tools,
                    &mut self.houses,
                );
                #[cfg(any(test, feature = "test-support"))]
                trace_house_ai_activation_order(
                    &mut self.house_ai_activation_order_test_trace,
                    HouseAiActivationOrderTestEvent::ProductionCompleted,
                );
            }
            FrameStep::Houses | FrameStep::FrameCommit | FrameStep::PendingDelete => {
                unreachable!("{step:?} runs in the frame tail")
            }
        }
        Ok(())
    }

    fn run_late_region(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        frame: &mut FrameCompletion,
        cursor: Option<house_defeat::HouseOutcomeCursor>,
    ) -> Result<FrameTailResult, FrameAdvanceError> {
        let FrameInputs {
            rules,
            overlay_registry,
            ref mut effects,
            ..
        } = *inputs;
        if cursor.is_none() {
            enter_frame_step(
                &mut self.revision,
                &mut self.frame_step_trace,
                FrameStep::Houses,
            );
        }

        let generated = match self.house_rung(
            rules,
            overlay_registry,
            self.session.tick() > 0,
            effects,
            cursor,
        ) {
            Ok(generated) => generated,
            Err(cursor) => return Ok(FrameTailResult::OutcomeWait(cursor)),
        };
        issue_generated_frame_commands(
            &self.substrate.entities,
            &self.session,
            &self.houses,
            &mut self.pending_commands,
            &mut self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            *self.replaying_recorded_commands,
            generated,
        );

        publish_planning_commands(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            &mut self.planning,
        );
        #[cfg(any(test, feature = "test-support"))]
        if self.session.tick() > 0 {
            trace_house_ai_activation_order(
                &mut self.house_ai_activation_order_test_trace,
                HouseAiActivationOrderTestEvent::DefeatProcessed,
            );
        }

        if self.session.execution_topology().command_queue_route() == CommandQueueRoute::Multiplayer
        {
            *self.frame_sync_checksum = Some(FrameSyncChecksum {
                frame: self.session.binary_frame(),
                checksum: compute_multiplayer_frame_checksum(
                    &self.substrate.logic,
                    &self.substrate.display,
                    &self.substrate.entities,
                    &self.substrate.anims,
                    &self.substrate.voxel_anims,
                    &self.substrate.spotlights,
                    &self.substrate.particle_systems,
                    &self.terrain_objects,
                    &mut self.scenario_rng,
                    &self.projectiles,
                    &self.waves,
                    &self.houses,
                    self.smudge_grid.as_ref(),
                    &self.trigger_runtime,
                    self.session.binary_frame(),
                ),
            });
        }

        let context = if let Some(sync) = &*self.frame_sync_checksum {
            let checksum = sync.checksum.as_ref().map_err(|error| {
                FrameAdvanceError::new(
                    self.session.tick(),
                    self.session.binary_frame(),
                    0,
                    format!("multiplayer checksum: {error}"),
                )
            })?;
            effects.record_frame_checksum(sync.frame, checksum.value);
            Some(NetworkQueueContext {
                frame: sync.frame,
                checksum: checksum.value,
            })
        } else {
            None
        };

        self.run_network_command_tail(inputs, frame, context)
    }

    fn run_network_command_tail(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        frame: &mut FrameCompletion,
        context: Option<NetworkQueueContext>,
    ) -> Result<FrameTailResult, FrameAdvanceError> {
        let FrameInputs {
            rules,
            ref mut effects,
            ..
        } = *inputs;
        let pass = if let Some(context) = context {
            match effects.exchange_commands(
                context,
                &mut network_command_queues(
                    &self.substrate.entities,
                    &mut self.session,
                    &self.houses,
                    &mut self.pending_commands,
                    &mut self.local_commands,
                    &self.dispatch_reserved_slots,
                    &mut self.frame_command_admissions,
                    *self.replaying_recorded_commands,
                ),
            ) {
                Ok(pass) => pass,
                Err(NetworkCommandError::Interrupted(reason)) => {
                    frame
                        .commands
                        .extend(std::mem::take(&mut *self.frame_command_admissions));
                    return Ok(FrameTailResult::Interrupted(reason));
                }
                Err(error) => {
                    return Err(FrameAdvanceError::new(
                        self.session.tick(),
                        self.session.binary_frame(),
                        0,
                        format!("network exchange: {error}"),
                    ));
                }
            }
        } else {
            None
        };
        if pass == Some(NetworkQueuePass::Waiting) {
            frame
                .commands
                .extend(std::mem::take(&mut *self.frame_command_admissions));
            return Ok(FrameTailResult::Waiting(context.expect("network context")));
        }

        if pass.is_none() {
            transfer_local_commands(
                &self.session,
                &mut self.pending_commands,
                &mut self.local_commands,
                &self.dispatch_reserved_slots,
                &mut self.frame_command_admissions,
                *self.replaying_recorded_commands,
            );
        }

        let result = if pass == Some(NetworkQueuePass::SkipDispatch) {
            Ok((0, false))
        } else {

            self.dispatch_owned_commands(&[], rules, frame.execute_tick, effects)
        };

        if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
            self.apply_world_follow_ups(rules, effects);
        }
        let failure = match result {
            Ok((executed, spawned)) => {
                frame.executed_commands += executed;
                frame.spawned_entities |= spawned;
                None
            }
            Err((NetworkCommandError::Mismatch(failure), executed, spawned)) => {
                frame.executed_commands += executed;
                frame.spawned_entities |= spawned;
                Some(failure)
            }
            Err((NetworkCommandError::Unavailable(cause), _, _)) => {
                return Err(FrameAdvanceError::new(
                    self.session.tick(),
                    self.session.binary_frame(),
                    0,
                    cause,
                ));
            }
            Err((NetworkCommandError::Interrupted(reason), _, _)) => {
                return Ok(FrameTailResult::Interrupted(reason));
            }
        };

        if failure.is_none() && pass != Some(NetworkQueuePass::SkipDispatch) {
            if has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups) {
                self.apply_world_follow_ups(rules, effects);
            }
        }
        frame
            .commands
            .extend(std::mem::take(&mut *self.frame_command_admissions));
        *self.replaying_recorded_commands = false;
        if failure.is_some() {

            return Ok(FrameTailResult::Checksum(
                failure.expect("checksum failure"),
            ));
        }
        Ok(FrameTailResult::Complete(
            self.commit_frame_tail(inputs, frame.execute_tick),
        ))
    }

    pub(super) fn commit_frame_tail(
        &mut self,
        inputs: &mut FrameInputs<'_>,
        execute_tick: u64,
    ) -> bool {
        let FrameInputs {
            rules,
            overlay_registry: _,
            tick_ms,
            ref mut effects,
            ..
        } = *inputs;

        publish_planning_commands(
            &self.session,
            &mut self.pending_commands,
            &self.local_commands,
            &self.dispatch_reserved_slots,
            &mut self.frame_command_admissions,
            &mut self.planning,
        );

        if termination_frame_requested(&self.session, *self.quit_requested, *self.connection_lost) {
            return false;
        }

        self.session.commit_native_frame(tick_ms);
        enter_frame_step(
            &mut self.revision,
            &mut self.frame_step_trace,
            FrameStep::FrameCommit,
        );
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            &mut self.lifecycle_test_events,
            LifecycleTestEvent::BinaryFrameCommitted,
        );

        debug_assert!(
            !has_world_follow_ups(&self.substrate.anims, &self.substrate.discovery_follow_ups),
            "an anim or discovery follow-up outlived its frame"
        );
        debug_assert!(
            self.substrate.call_follow_ups.is_empty(),
            "a call's follow-up outlived its frame"
        );

        enter_frame_step(
            &mut self.revision,
            &mut self.frame_step_trace,
            FrameStep::PendingDelete,
        );
        self.process_pending_delete_with(rules, effects, 1, self.session.started());

        prune_invalid_planning_nodes(
            &self.substrate.entities,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            &mut self.planning,
        );

        #[cfg(debug_assertions)]
        if std::env::var("OCCUPANCY_DEBUG").is_ok() {
            debug_assert!(
                self.substrate
                    .occupancy
                    .validate_memberships(&self.substrate.entities)
                    .is_ok()
            );
        }

        self.session.complete_tick(execute_tick);
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn advance_tick(
        &mut self,
        commands: &[CommandEnvelope],
        rules: Option<&RuleSet>,
        path_grid: Option<&PathGrid>,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
    ) -> TickResult {
        install_fixture_path_grid(&mut self.path_grid, path_grid);
        self.advance_master_frame(
            commands,
            rules.unwrap_or(RuleSet::empty_for_test()),
            overlay_registry,
            tick_ms,
            TickLane::Ordinary,
            false,
            &mut FrameEffects::default(),
        )
        .expect("fixture frame must complete")
        .into_tick()
    }

    pub fn advance_app_frame(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.advance_and_collect_frame(
            commands,
            rules,
            Some(rules.overlay_registry()),
            tick_ms,
            lane,
            effects,
        )
    }

    pub(crate) fn advance_app_frame_owned(
        &mut self,
        commands: Vec<CommandEnvelope>,
        rules: &RuleSet,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.advance_and_collect_from(
            commands,
            rules,
            Some(rules.overlay_registry()),
            tick_ms,
            lane,
            effects,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn advance_app_frame_without_overlay_types_for_test(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.advance_and_collect_frame(commands, rules, None, tick_ms, lane, effects)
    }

    fn advance_and_collect_frame(
        &mut self,
        commands: &[CommandEnvelope],
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        let frame = self.advance_master_frame(
            commands,
            rules,
            overlay_registry,
            tick_ms,
            lane,
            true,
            effects,
        );
        self.finish_collected_frame(frame, effects)
    }

    fn advance_and_collect_from(
        &mut self,
        commands: Vec<CommandEnvelope>,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        tick_ms: u32,
        lane: TickLane,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        let frame = self.advance_master_frame_from(
            commands,
            rules,
            overlay_registry,
            tick_ms,
            lane,
            true,
            effects,
        );
        self.finish_collected_frame(frame, effects)
    }

    fn finish_collected_frame(
        &mut self,
        frame: Result<MasterFrameOutput, FrameAdvanceError>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.unit_voice_visit_interest.clear();
        Ok(collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            frame?,
            effects,
        ))
    }

    pub fn pending_outcome_wait(&self) -> Option<crate::sim::house_state::HouseOutcomeKind> {
        pending_outcome_wait(&self.frame_continuation)
    }
}

pub fn pending_outcome_wait(
    frame_continuation_slot: &Option<crate::sim::world::FrameContinuation>,
) -> Option<crate::sim::house_state::HouseOutcomeKind> {
    match frame_continuation_slot {
        Some(FrameContinuation::Outcome(pending)) => Some(pending.cursor.kind),
        _ => None,
    }
}

impl Simulation {
    pub(crate) fn validate_frame_continuation_for_restore(&self) -> Result<(), &'static str> {
        validate_frame_continuation_for_restore(
            &self.session,
            &self.houses,
            &self.frame_continuation,
        )
    }
}

pub(crate) fn validate_frame_continuation_for_restore(
    session: &ScenarioSession,
    houses: &crate::sim::houses::Houses,
    frame_continuation_slot: &Option<crate::sim::world::FrameContinuation>,
) -> Result<(), &'static str> {
    if let Some(FrameContinuation::Outcome(pending)) = frame_continuation_slot {
        let owner = houses
            .order()
            .get(pending.cursor.index)
            .ok_or("outcome cursor has no House")?;
        let kind = houses.get(owner).and_then(|house| {
            house.pending_outcome(session.binary_frame() as i32, session.rule_policy())
        });
        if kind != Some(pending.cursor.kind) {
            return Err("outcome cursor disagrees with the waiting House result");
        }
        if pending.frame.execute_tick != session.tick().saturating_add(1) {
            return Err("outcome cursor disagrees with the suspended frame");
        }
    }
    Ok(())
}

impl Simulation {

    pub fn resume_outcome_wait(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        if pending_outcome_wait(&self.frame_continuation).is_none() {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no House outcome wait is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::Outcome(mut pending)) = self.frame_continuation.take() else {
            unreachable!("checked House outcome continuation")
        };
        let mut inputs = FrameInputs::bound(rules, pending.tick_ms, effects.reborrow());
        let result = self.run_late_region(&mut inputs, &mut pending.frame, Some(pending.cursor))?;
        let output = self.complete_or_suspend_frame(pending.frame, result, &mut inputs, None);
        self.unit_voice_visit_interest.clear();
        Ok(collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            output,
            &mut inputs.effects,
        ))
    }

    pub fn pending_network_failure(&self) -> Option<crate::sim::command_queue::ChecksumMismatch> {
        pending_network_failure(self.frame_continuation.as_ref())
    }
}

pub fn pending_network_failure(
    frame_continuation: Option<&crate::sim::world::FrameContinuation>,
) -> Option<crate::sim::command_queue::ChecksumMismatch> {
    match frame_continuation {
        Some(FrameContinuation::Checksum(pending)) => Some(pending.failure),
        _ => None,
    }
}

impl Simulation {
    pub fn pending_network_wait(&self) -> bool {
        pending_network_wait(&self.frame_continuation)
    }
}

pub fn pending_network_wait(
    frame_continuation_slot: &Option<crate::sim::world::FrameContinuation>,
) -> bool {
    matches!(
        *frame_continuation_slot,
        Some(FrameContinuation::Waiting(_))
    )
}

impl Simulation {
    pub fn pending_network_interruption(&self) -> Option<NetworkInterruption> {
        pending_network_interruption(self.frame_continuation.as_ref())
    }
}

pub fn pending_network_interruption(
    frame_continuation: Option<&crate::sim::world::FrameContinuation>,
) -> Option<NetworkInterruption> {
    match frame_continuation {
        Some(FrameContinuation::Interrupted(pending)) => Some(pending.interruption),
        _ => None,
    }
}

impl Simulation {

    pub fn interrupt_network_wait(&mut self, interruption: NetworkInterruption) -> bool {
        interrupt_network_wait(&mut self.frame_continuation, interruption)
    }
}

pub fn interrupt_network_wait(
    frame_continuation_slot: &mut Option<crate::sim::world::FrameContinuation>,
    interruption: NetworkInterruption,
) -> bool {
    let Some(FrameContinuation::Waiting(_)) = frame_continuation_slot.as_ref() else {
        return false;
    };
    let Some(FrameContinuation::Waiting(pending)) = frame_continuation_slot.take() else {
        unreachable!("checked wait continuation")
    };
    *frame_continuation_slot = Some(FrameContinuation::Interrupted(
        NetworkInterruptionContinuation {
            interruption,
            tick_ms: pending.tick_ms,
            frame: pending.frame,
        },
    ));
    true
}

impl Simulation {

    pub fn resume_after_network_failure(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.resume_failed_network_frame(rules, Some(rules.overlay_registry()), effects)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn resume_after_network_failure_for_test(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        self.resume_failed_network_frame(rules, overlay_registry, effects)
    }

    fn resume_failed_network_frame(
        &mut self,
        rules: &RuleSet,
        overlay_registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        if !matches!(
            *self.frame_continuation,
            Some(FrameContinuation::Checksum(_) | FrameContinuation::Interrupted(_))
        ) {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no checksum modal frame is pending".to_owned(),
            ));
        }
        let (tick_ms, frame) = match self.frame_continuation.take() {
            Some(FrameContinuation::Checksum(pending)) => (pending.tick_ms, pending.frame),
            Some(FrameContinuation::Interrupted(pending)) => (pending.tick_ms, pending.frame),
            _ => unreachable!("checked fatal network continuation"),
        };
        Ok(self.finish_aborted_network_frame(
            frame,
            &mut FrameInputs::new(rules, overlay_registry, tick_ms, effects.reborrow()),
        ))
    }

    pub fn leave_network_wait(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        if !pending_network_wait(&self.frame_continuation) {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no network wait frame is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::Waiting(pending)) = self.frame_continuation.take() else {
            unreachable!("checked wait continuation")
        };
        Ok(self.finish_aborted_network_frame(
            pending.frame,
            &mut FrameInputs::bound(rules, pending.tick_ms, effects.reborrow()),
        ))
    }

    fn finish_aborted_network_frame(
        &mut self,
        frame: FrameCompletion,
        inputs: &mut FrameInputs<'_>,
    ) -> SimFrameOutput {
        let committed = self.commit_frame_tail(inputs, frame.execute_tick);
        let mut frame = self.finish_master_frame(frame, committed, inputs, None);

        frame.tick.state_hash = Some(self.state_hash());
        self.unit_voice_visit_interest.clear();
        collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            frame,
            &mut inputs.effects,
        )
    }

    pub fn resume_network_wait(
        &mut self,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameAdvanceError> {
        if !pending_network_wait(&self.frame_continuation) {
            return Err(FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                0,
                "no network wait frame is pending".to_owned(),
            ));
        }
        let Some(FrameContinuation::Waiting(mut pending)) = self.frame_continuation.take() else {
            unreachable!("checked wait continuation")
        };
        let mut inputs = FrameInputs::bound(rules, pending.tick_ms, effects.reborrow());
        let result =
            self.run_network_command_tail(&mut inputs, &mut pending.frame, Some(pending.context));
        let result = match result {
            Ok(result) => result,
            Err(error) => {
                *self.frame_continuation = Some(FrameContinuation::Waiting(pending));
                return Err(error);
            }
        };
        let output = self.complete_or_suspend_frame(pending.frame, result, &mut inputs, None);
        Ok(collect_frame_output(
            &mut self.lifecycle_outputs,
            &mut self.frame_overlay_updates,
            &mut self.frame_overlay_removals,
            &mut self.trigger_effects,
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.fire_events,
            &mut self.combat_light_requests,
            &mut self.screen_shake_updates,
            &mut self.frame_sync_checksum,
            output,
            &mut inputs.effects,
        ))
    }
}

fn collect_frame_output(
    frame_channel: &mut FrameChannel<crate::sim::world::LifecycleOutput>,
    frame_overlay_updates: &mut Vec<OverlayEntry>,
    frame_overlay_removals: &mut Vec<(u16, u16)>,
    trigger_effects_owner: &mut FrameChannel<crate::sim::trigger_runtime::TriggerEffect>,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    fire_events_owner: &mut FrameChannel<SimFireEvent>,
    combat_light_requests: &mut FrameChannel<CombatLightRequest>,
    screen_shake_updates_owner: &mut FrameChannel<ScreenShakeUpdate>,
    frame_sync_checksum_slot: &mut Option<crate::sim::world::FrameSyncChecksum>,
    frame: MasterFrameOutput,
    effects: &mut FrameEffects<'_>,
) -> SimFrameOutput {
    let MasterFrameOutput {
        tick,
        admitted_commands,
        network_failure,
        network_waiting,
        outcome_waiting,
    } = frame;
    let lighting_events = if outcome_waiting {
        Vec::new()
    } else {
        lighting_sources.take_pending()
    };
    let trigger_effects = if outcome_waiting {
        Vec::new()
    } else {
        trigger_effects_owner.take()
    };

    let combat_lights = if tick.frame_committed {
        combat_light_requests.take()
    } else {
        Vec::new()
    };

    let screen_shake_updates = screen_shake_updates_owner.take();
    let lifecycle_outputs = if outcome_waiting {
        Vec::new()
    } else {
        frame_channel.take()
    };
    let multiplayer_checksum = if outcome_waiting {
        None
    } else {
        frame_sync_checksum_slot.take()
    };
    let overlay_updates = if outcome_waiting {
        Vec::new()
    } else {
        std::mem::take(&mut *frame_overlay_updates)
    };
    let overlay_removals = if outcome_waiting {
        Vec::new()
    } else {
        std::mem::take(&mut *frame_overlay_removals)
    };
    let fire_events = if outcome_waiting {
        Vec::new()
    } else {
        fire_events_owner.take()
    };
    let sound_events = sounds.take();
    let sound_events_delivered = effects.delivered_sound_events();
    assert!(sound_events_delivered <= sound_events.len());
    SimFrameOutput {
        network_waiting,
        outcome_waiting,
        network_failure,
        admitted_commands,
        tick,
        trigger_effects,
        lifecycle_outputs,
        overlay_updates,
        overlay_removals,
        sound_events,
        sound_events_delivered,
        fire_events,
        combat_lights,
        screen_shake_updates,
        lighting_events,
        multiplayer_checksum,
    }
}

impl Simulation {
    fn complete_or_suspend_frame(
        &mut self,
        mut frame: FrameCompletion,
        result: FrameTailResult,
        inputs: &mut FrameInputs<'_>,
        frame_clock: Option<crate::sim::frame_profile::FrameClock>,
    ) -> MasterFrameOutput {
        let tick_ms = inputs.tick_ms;

        frame.ownership_changed |= std::mem::take(&mut *self.ownership_changed_since_output);
        let frame_committed = if let FrameTailResult::Complete(committed) = result {
            committed
        } else {
            let tick = TickResult {
                tick: self.session.tick(),
                frame_committed: false,
                executed_commands: frame.executed_commands,
                state_hash: None,
                terminal_score_finalized: false,
                spawned_entities: frame.spawned_entities,
                destroyed_structure: frame.destroyed_structure,
                ownership_changed: frame.ownership_changed,
                bridge_state_changed: frame.bridge_state_changed,
            };
            let (network_failure, network_waiting, outcome_waiting) = match result {
                FrameTailResult::Checksum(failure) => {
                    *self.frame_continuation =
                        Some(FrameContinuation::Checksum(NetworkFailureContinuation {
                            failure,
                            tick_ms,
                            frame,
                        }));
                    (Some(failure), false, false)
                }
                FrameTailResult::Waiting(context) => {
                    *self.frame_continuation =
                        Some(FrameContinuation::Waiting(NetworkWaitContinuation {
                            context,
                            tick_ms,
                            frame,
                        }));
                    (None, true, false)
                }
                FrameTailResult::Interrupted(interruption) => {
                    *self.frame_continuation = Some(FrameContinuation::Interrupted(
                        NetworkInterruptionContinuation {
                            interruption,
                            tick_ms,
                            frame,
                        },
                    ));
                    (None, false, false)
                }
                FrameTailResult::OutcomeWait(cursor) => {
                    *self.frame_continuation =
                        Some(FrameContinuation::Outcome(HouseOutcomeContinuation {
                            cursor,
                            tick_ms,
                            frame,
                        }));
                    (None, false, true)
                }
                FrameTailResult::Complete(_) => unreachable!(),
            };
            return MasterFrameOutput {
                tick,
                admitted_commands: Vec::new(),
                network_failure,
                network_waiting,
                outcome_waiting,
            };
        };
        self.finish_master_frame(frame, frame_committed, inputs, frame_clock)
    }

    fn finish_master_frame(
        &mut self,
        frame: FrameCompletion,
        frame_committed: bool,
        inputs: &mut FrameInputs<'_>,
        mut frame_clock: Option<crate::sim::frame_profile::FrameClock>,
    ) -> MasterFrameOutput {
        let FrameInputs {
            rules,
            overlay_registry,
            ..
        } = *inputs;
        let FrameCompletion {
            commands,
            execute_tick: _,
            executed_commands,
            mut spawned_entities,
            mut destroyed_structure,
            mut ownership_changed,
            mut bridge_state_changed,
        } = frame;
        macro_rules! profile_phase {
            ($phase:ident) => {
                if let Some(clock) = frame_clock.as_mut() {
                    clock.stamp(crate::sim::frame_profile::phase::$phase);
                }
            };
        }
        spawned_entities |= std::mem::take(&mut *self.mission_spawned_entities);
        bridge_state_changed |= self
            .trigger_effects
            .iter()
            .any(|effect| matches!(effect, TriggerEffect::BridgeStateChanged));

        let navigation = self.navigation_requests.take();
        bridge_state_changed |= navigation.bridges;
        destroyed_structure |= navigation.structures;
        *self.frame_overlay_updates = finalize_frame_overlays_and_navigation(
            self.playfield_bounds(),
            &self.substrate.entities,
            &self.interner,
            &mut self.frame_overlay_removals,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            rules,
            overlay_registry,
            bridge_state_changed || navigation.land,
            destroyed_structure || spawned_entities,
        );
        profile_phase!(OVERLAYS);
        #[cfg(debug_assertions)]
        debug_assert_logic_membership_consistent(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.smudge_grid.as_ref(),
        );
        #[cfg(debug_assertions)]
        debug_assert_lifecycle_consistent(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.pending_delete,
            self.resolved_terrain.as_ref(),
        );
        #[cfg(debug_assertions)]
        debug_assert_factory_invariants(&self.production, self.session.tick());
        profile_phase!(DEBUG_ASSERTS);

        if frame_committed {
            let game_options = *self.session.game_options();
            let binary_frame = self.session.binary_frame();
            let (entities, interner) =
                entities_mut_and_interner(&mut self.substrate.entities, &self.interner);
            animation::tick_non_dying_animations(
                entities,
                rules.animation_sequences(),
                rules,
                &game_options,
                interner,
                binary_frame,
            );
        }
        #[cfg(any(test, feature = "test-support"))]
        building_anim::finalize(&mut self.bale_events, &mut self.bunker_wall_events);
        profile_phase!(ANIMS);
        #[cfg(debug_assertions)]
        debug_assert_logic_membership_consistent(
            &self.substrate.logic,
            &self.substrate.entities,
            &self.substrate.anims,
            &self.substrate.voxel_anims,
            &self.substrate.spotlights,
            &self.substrate.particle_systems,
            &self.terrain_objects,
            &self.projectiles,
            &self.waves,
            self.smudge_grid.as_ref(),
        );
        #[cfg(debug_assertions)]
        debug_assert_lifecycle_consistent(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.substrate.pending_delete,
            self.resolved_terrain.as_ref(),
        );
        profile_phase!(DEBUG_ASSERTS);

        let terminal_score_finalized = !self.session.uses_campaign_world()
            && natural_outcome_exit_ready(&self.session)
            && Self::finalize_terminal_score_snapshot(
                &self.session,
                &mut self.scenario_rng,
                &mut self.terminal_score_snapshot,
                &self.houses,
            );
        profile_phase!(SCORE);

        let state_hash = (!frame_committed
            || self
                .state_hash_interval
                .is_some_and(|frames| self.session.tick().is_multiple_of(frames.get())))
        .then(|| self.state_hash());
        profile_phase!(HASH);
        if let Some(clock) = frame_clock {
            let (phases, total) = clock.finish();
            self.frame_profile.record(phases, total);
        }

        ownership_changed |= std::mem::take(&mut *self.ownership_changed_since_output);
        MasterFrameOutput {
            network_failure: None,
            network_waiting: false,
            outcome_waiting: false,
            admitted_commands: commands,
            tick: TickResult {
                tick: self.session.tick(),
                frame_committed,
                executed_commands,
                state_hash,
                terminal_score_finalized,
                spawned_entities,
                destroyed_structure,
                ownership_changed,
                bridge_state_changed,
            },
        }
    }
}
