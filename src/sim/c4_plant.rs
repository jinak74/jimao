use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::combat::TargetKind;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::NameNote;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::foot_current_coordinate;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::foot_stop_driver;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::timer::CdTimer;
use crate::sim::trigger_runtime::TagNote;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::{FrameAdvanceError, FrameEffects, Simulation, UninitContext};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct PendingC4Detonation {

    timer: CdTimer,

    source_entity_id: Option<u64>,
}

impl PendingC4Detonation {

    pub(crate) fn new(timer: CdTimer, source_entity_id: Option<u64>) -> Self {
        Self {
            timer,
            source_entity_id,
        }
    }

    pub(crate) fn timer(&self) -> CdTimer {
        self.timer
    }

    pub(crate) fn source_entity_id(&self) -> Option<u64> {
        self.source_entity_id
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub(crate) struct C4Detonation {
    pending: Option<PendingC4Detonation>,
}

impl C4Detonation {

    pub(crate) fn pending(self) -> Option<PendingC4Detonation> {
        self.pending
    }

    pub(crate) fn plant(&mut self, frame: i32, fuse: i32, planter: u64, _: NameNote) {
        self.pending = Some(PendingC4Detonation::new(
            CdTimer::started(frame, fuse),
            Some(planter),
        ));
    }

    pub(crate) fn arm_post_mortem(&mut self, current_frame: i32, duration_frames: i32) {
        let replace = self
            .pending
            .is_none_or(|pending| duration_frames < pending.timer.remaining(current_frame));
        if replace {
            let retained_source = self.pending.and_then(|pending| pending.source_entity_id);
            self.pending = Some(PendingC4Detonation::new(
                CdTimer::started(current_frame, duration_frames),
                retained_source,
            ));
        }
    }

    pub(crate) fn arm_destruction(&mut self, frame: i32, duration_frames: i32) {
        self.restart_fuse(frame, duration_frames);
    }

    pub(crate) fn arm_sabotage(&mut self, frame: i32, duration_frames: i32) {
        self.restart_fuse(frame, duration_frames);
    }

    fn restart_fuse(&mut self, frame: i32, duration_frames: i32) {
        let retained_source = self.pending.and_then(|pending| pending.source_entity_id);
        self.pending = Some(PendingC4Detonation::new(
            CdTimer::started(frame, duration_frames),
            retained_source,
        ));
    }

    pub(crate) fn has_time_left(self, frame: i32) -> bool {
        self.pending
            .is_some_and(|pending| pending.timer.remaining(frame) > 0)
    }

    pub(crate) fn cancel(&mut self) {
        self.pending = None;
    }

    pub(crate) fn forget_source(&mut self) {
        if let Some(pending) = self.pending.as_mut() {
            pending.source_entity_id = None;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, pending: Option<PendingC4Detonation>) {
        NameNote::fixture();
        self.pending = pending;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct C4Arrival {

    pub(crate) returns: bool,

    pub(crate) bridge_state_changed: bool,
}

const PLANTED: C4Arrival = C4Arrival {
    returns: true,
    bridge_state_changed: false,
};

impl Simulation {

    pub(crate) fn infantry_per_cell_c4(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<C4Arrival, FrameAdvanceError> {
        let Some(infantry) = self.substrate.entities.get(id) else {
            return Ok(C4Arrival::default());
        };

        let ares = rules.ares_form();
        let c4 = |object: &crate::rules::object_type::ObjectType| {
            if ares {
                crate::sim::combat::veterancy::holds_c4(infantry.veterancy.rank_kind(), object)
            } else {
                object.c4
            }
        };
        if infantry.mission.effective().known() != Some(MissionType::Sabotage)
            || !self.object_type(infantry.type_ref(), rules).is_some_and(c4)
        {
            return Ok(C4Arrival::default());
        }
        let heading_for = infantry
            .navigation
            .nav_com()
            .and_then(NavTargetRef::object_id);
        let Some(building) = self
            .substrate
            .occupancy
            .first_building_on_layer(
                infantry.position.rx(),
                infantry.position.ry(),
                MovementLayer::Ground,
            )
            .filter(|&building| heading_for == Some(building))
        else {
            return self.infantry_per_cell_c4_cell(id, rules, registry, effects);
        };

        let context = UninitContext::new(rules).with_effects(effects);
        self.dispatch_object_tag_event(building, 1, Some(id), None, context);
        let frame = self.session.binary_frame();
        let Some(target) = self.substrate.entities.get(building) else {
            return Ok(C4Arrival::default());
        };
        let refused = target.mission.effective().known() == Some(MissionType::Selling)
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                target.invulnerability.as_ref(),
                frame,
            )

            || (rules.npatch_fixes()
                && self.substrate.entities.get(id).is_some_and(|planter| {
                    crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(&self.house_alliances),
                        &self.interner,
                        planter.owner(),
                        target.owner(),
                    )
                }));
        if !refused {
            if target.building.pending_c4_detonation.pending().is_some() {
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
                self.apply_call_follow_ups(rules, effects);
                Self::rearm_c4_planter(
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.substrate,
                    &self.houses,
                    id,
                    building,
                    rules,
                );
                self.scatter_from_building(id, building, rules, registry, effects)?;
                return Ok(PLANTED);
            }
            let (flash, fuse) = (rules.c4_flash_frames(), rules.c4_delay_frames());
            self.substrate.flash_building(building, flash, frame);
            if let Some(target) = self.substrate.entities.get_mut(building) {
                let note = target.note_names();
                target
                    .building
                    .pending_c4_detonation
                    .plant(frame as i32, fuse, id, note);
            }
        }
        if let Some(infantry) = self.substrate.entities.get_mut(id) {
            infantry.navigation.stop_moving();
        }
        crate::sim::combat::world_fire::start_uncloaking_to_fire(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.receiver_fixture,
            &mut self.sound_events,
            rules,
            id,
        );
        Self::rearm_c4_planter(
            &self.interner,
            &self.session,
            &mut self.scenario_rng,
            &mut self.substrate,
            &self.houses,
            id,
            building,
            rules,
        );
        self.scatter_from_building(id, building, rules, registry, effects)?;
        Ok(PLANTED)
    }
}

pub(crate) fn infantry_per_cell_sabotage(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    id: u64,
    building: u64,
    rules: &RuleSet,
) -> bool {
    let frame = session.binary_frame();
    let Some(target) = substrate.entities.get(building) else {
        return false;
    };
    let refused = crate::sim::superweapon::invulnerability::is_invulnerable(
        target.invulnerability.as_ref(),
        frame,
    ) || target.is_warped_out()
        || target.mission.effective().known() == Some(MissionType::Selling);
    if refused {
        if let Some(infantry) = substrate.entities.get_mut(id) {
            infantry.navigation.stop_moving();
        }
        crate::sim::combat::world_fire::start_uncloaking_to_fire(
            &mut *substrate,
            interner,
            session,
            receiver_fixture,
            &mut *sounds,
            rules,
            id,
        );
    } else if target.building.pending_c4_detonation.pending().is_none() {
        let fuse = rules.c4_delay_frames();
        substrate.flash_building(building, fuse / 2, frame);
        if let Some(target) = substrate.entities.get_mut(building) {
            let note = target.note_names();
            target
                .building
                .pending_c4_detonation
                .plant(frame as i32, fuse, id, note);
        }
        substrate
            .call_follow_ups
            .tag(TagNote::object(building, 1, Some(id), None));
        return true;
    }
    Simulation::rearm_c4_planter(
        interner,
        session,
        &mut *rng,
        &mut *substrate,
        houses,
        id,
        building,
        rules,
    );
    false
}

impl Simulation {

    pub(crate) fn infantry_per_cell_c4_cell(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<C4Arrival, FrameAdvanceError> {
        let frame_error = |sim: &Simulation, cause: String| {
            FrameAdvanceError::new(sim.session.tick(), sim.session.binary_frame(), id, cause)
        };
        let Some(infantry) = self.substrate.entities.get(id) else {
            return Ok(C4Arrival::default());
        };
        let location = foot_current_coordinate(&self.substrate.entities, id)
            .map_err(|cause| frame_error(self, cause))?;
        let own_cell = self.resolved_terrain.as_ref().map(|terrain| {
            let cells = NativeCellQuery::canonical(terrain);
            cells.coord(cells.lookup_world(location.x, location.y))
        });
        let at_nav_com = matches!(
            (infantry.navigation.nav_com(), own_cell),
            (Some(NavTargetRef::Cell { rx, ry }), Some(cell)) if (rx as i16, ry as i16) == cell
        );
        if !at_nav_com {
            return Ok(C4Arrival::default());
        }
        c4_cell_blast(
            &mut self.substrate.call_follow_ups,
            &mut self.interner,
            Some(id),
            location,
            rules,
        );
        self.apply_call_follow_ups(rules, effects);
        let answer = foot_stop_driver(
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
        self.apply_call_follow_ups(rules, effects);
        answer.map_err(|cause| frame_error(self, cause))?;

        let location = foot_current_coordinate(&self.substrate.entities, id)
            .map_err(|cause| frame_error(self, cause))?;
        let frame = self.session.binary_frame();
        let octant = crate::util::direction_tables::dir_from_facing16(
            self.substrate
                .entities
                .get(id)
                .map_or(0, |infantry| infantry.body_facing_current(frame)),
        );
        let (dx, dy) = crate::util::direction_tables::LEPTON_DELTAS[usize::from(octant)];
        let away_from = DriveCoord {
            x: location.x.wrapping_add(dx),
            y: location.y.wrapping_add(dy),
            z: location.z,
        };
        let bridge_state_changed = self
            .scatter(
                id,
                Some(away_from),
                ScatterFlags::new(true, true),
                rules,
                registry,
                effects,
            )
            .map_err(|cause| frame_error(self, cause))?;
        let now = self.session.binary_frame();
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Move),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
        let nav_com = self
            .substrate
            .entities
            .get(id)
            .and_then(|infantry| infantry.navigation.nav_com());
        let marks = match nav_com {
            None => true,
            Some(nav_com) => nav_com_cell_is_water(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                nav_com,
            ),
        };
        if marks {
            foot_mark_put(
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
                rules,
                registry,
            );
        }
        for _ in 0..2 {
            let location = foot_current_coordinate(&self.substrate.entities, id)
                .map_err(|cause| frame_error(self, cause))?;
            c4_cell_blast(
                &mut self.substrate.call_follow_ups,
                &mut self.interner,
                None,
                location,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let alive = self
            .substrate
            .entities
            .get(id)
            .is_some_and(|infantry| infantry.lifecycle.object_alive());
        if alive {
            foot_mark_put(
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
                rules,
                registry,
            );
        }
        Ok(C4Arrival {
            returns: !alive,
            bridge_state_changed,
        })
    }
}

fn c4_cell_blast(
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    source: Option<u64>,
    at: DriveCoord,
    rules: &RuleSet,
) {
    let Some(warhead) = rules.warhead(&rules.bridge_warheads.c4_name) else {
        return;
    };
    let warhead_ref = interner.intern(&warhead.id);
    call_follow_ups.damage(DamageNote::Area {
        impact: ProjectileCoord::new(at.x, at.y, at.z),
        damage: rules.bridge_rules.strength,
        affects_tiberium: true,
        origin: (
            source.unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
            None,
            warhead_ref,
        ),
    });
}

fn nav_com_cell_is_water(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    nav_com: NavTargetRef,
) -> bool {
    let Some(terrain) = resolved_terrain else {
        return false;
    };
    let cells = NativeCellQuery::canonical(terrain);
    let target = match nav_com {
        NavTargetRef::Cell { rx, ry } => TargetKind::Cell(rx, ry),
        NavTargetRef::Object { id } => TargetKind::Entity(id),
    };
    crate::sim::movement::ground_pose::target_get_coords(
        target,
        entities,
        voxel_anims,
        terrain_objects,
        Some(&cells),
    )
    .is_some_and(|coord| {
        cells.land_type(cells.lookup_world(coord.x, coord.y))
            == i32::from(LandType::Water.as_index())
    })
}

impl Simulation {

    fn rearm_c4_planter(
        interner: &StringInterner,
        session: &ScenarioSession,
        scenario_rng: &mut SimRng,
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        id: u64,
        building: u64,
        rules: &RuleSet,
    ) {
        let Some(planter) = substrate.entities.get(id) else {
            return;
        };
        let Some(obj) = interner.object_type(planter.type_ref(), rules) else {
            return;
        };
        let weapon = crate::sim::combat::combat_weapon::get_weapon(
            planter,
            obj,
            1,
            &substrate.entities,
            rules,
            interner,
        );
        let snap = crate::sim::combat::build_attacker_snapshot(
            planter,
            TargetKind::Entity(building),
            None,
        );
        let burst_index = planter.seldom.weapon_burst.index();
        let live = planter.live_particles();
        let rof = crate::sim::combat::world_fire::snapshot_get_rof(
            scenario_rng,
            &*substrate,
            houses,
            rules,
            &snap,
            obj,
            weapon,
            live,
            burst_index,
        );
        let frame = session.binary_frame() as i32;
        if let Some(planter) = substrate.entities.get_mut(id) {
            planter.seldom.rearm_timer.start(frame, rof);
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "c4_plant_tests.rs"]
mod tests;
