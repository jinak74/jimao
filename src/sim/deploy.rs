use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::foot_navigation_coordinate;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{SimSoundEvent, Simulation};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct CrushImmunity(u8);

impl CrushImmunity {

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn from_raw(raw: u8) -> Self {
        Self(raw)
    }

    pub(crate) const fn get(self) -> u8 {
        self.0
    }

    pub(crate) fn grant(&mut self) {
        self.0 = 1;
    }

    pub(crate) fn revoke(&mut self) {
        self.0 = 0;
    }
}

pub(crate) fn issue_order(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    if !sim.substrate.entities.get(id).is_some_and(|e| {
        e.lifecycle.object_alive()
            && !e.lifecycle.in_limbo()
            && e.seldom.tether.partner().is_none()

            && (matches!(e.category(), EntityCategory::Structure | EntityCategory::Infantry)
                || crate::sim::mcv_deploy::is_mcv(&sim.interner, e, rules)
                || crate::sim::unit_simple_deploy::is_simple_deployer(&sim.interner, e, rules)
                || unit_fires_on_deploy(&sim.interner, e, rules)
                || (e.category() == EntityCategory::Unit
                    && (e.bunker.link().installed_in().is_some()
                        || crate::sim::transport_unload::is_vehicle_transport_type(&sim.interner, e, rules))))
    }) {
        return false;
    }

    if crate::sim::movement::ground_pose::event_hidden_flat_cell(
        &sim.substrate.entities,
        sim.resolved_terrain.as_ref(),
        id,
    ) {
        return false;
    }

    if matches!(
        sim.substrate
            .entities
            .get(id)
            .expect("admitted actor")
            .mission
            .current()
            .known(),
        Some(MissionType::Construction | MissionType::Selling)
    ) {
        return false;
    }

    let (rx, ry) = {
        let entity = sim.substrate.entities.get(id).unwrap();
        (entity.position.rx(), entity.position.ry())
    };
    if sim
        .substrate
        .occupancy
        .first_building_on_layer(rx, ry, MovementLayer::Ground)
        .and_then(|building| sim.substrate.entities.get(building))
        .and_then(|building| sim.object_type(building.type_ref(), rules))
        .is_some_and(|kind| kind.weapons_factory)
    {
        return false;
    }

    crate::sim::radio::transmit_object_message_to_contact(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );

    assign_null_destination(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &mut sim.scenario_rng,
        &sim.fog,
        &sim.house_alliances,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &sim.team_script_vm,
        &sim.houses,
        sim.zone_grid.as_ref(),
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        &sim.ares_tunnels,
        &sim.trigger_runtime,
        id,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    let _ = sim.assign_target_represented(id, None, rules, effects);
    sim.mission_queue_exact(
        id,
        MissionId::from_known(MissionType::Unload),
        0,
        sim.session.binary_frame(),
        &crate::sim::mission::authority::LiveReadyInputProvider { rules },
    )
    .is_ok()
}

pub fn unit_fires_on_deploy(
    interner: &StringInterner,
    entity: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
) -> bool {
    entity.category() == EntityCategory::Unit
        && entity.bunker.link().installed_in().is_none()
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| {
                object.passengers < 1 && object.deploy_fire && !object.is_simple_deployer
            })
}

pub(crate) fn own_map_cell(
    entities: &EntityStore,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
) -> Option<(u16, u16)> {
    let coord = foot_navigation_coordinate(entities, terrain, id).ok()?;
    packed_map_cell(terrain, coord.x, coord.y)
}

pub(crate) fn packed_map_cell(
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> Option<(u16, u16)> {
    let terrain = resolved_terrain?;
    let cell = terrain.native_cell_identity(((x / 256) as i16, (y / 256) as i16));
    let at = terrain.native_cell_coord(cell);
    Some((at.0 as u16, at.1 as u16))
}

impl Simulation {

    pub(crate) fn unit_deploy_fire_unload(
        &mut self,
        id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> (i32, bool) {
        let mut bridge_changed = false;

        let targeted = own_map_cell(&self.substrate.entities, self.resolved_terrain.as_ref(), id)
            .is_some_and(|(rx, ry)| {
                self.assign_target_represented(id, Some(TargetKind::Cell(rx, ry)), rules, effects)
                    .is_ok()
            });
        let shot = targeted
            .then(|| self.substrate.entities.get(id))
            .flatten()
            .and_then(|actor| {
                let object = self.object_type(actor.type_ref(), rules)?;
                let target = actor.attack_target.target()?;
                let subject = crate::sim::combat::fire_error_world::FireSubject {
                    occupancy: &self.substrate.occupancy,
                    entities: &self.substrate.entities,
                    voxel_anims: &self.substrate.voxel_anims,
                    interner: &self.interner,
                    terrain_objects: &self.terrain_objects,
                    session: &self.session,
                    alliances: &self.house_alliances,
                    active_wave_links: &self.active_wave_links,
                    houses: &self.houses,
                    terrain: self.resolved_terrain.as_ref(),
                    overlays: self.overlay_grid.as_ref(),
                    power_states: &self.power_states,
                    rules,
                    fog: None,
                    firer: actor,
                    obj: object,
                    target: Some(target),
                    weapon_index: 0,
                };
                (subject.fire_error(true) == crate::sim::combat::fire_error::FireError::Ok)
                    .then_some(target)
            });
        if let Some(target) = shot {
            bridge_changed = self
                .commit_fire_visit(
                    crate::sim::combat::world_fire::FireVisit::Direct {
                        id,
                        target,
                        weapon_index: 0,
                    },
                    rules,
                    overlay_registry,
                    effects,
                )
                .bridge_state_changed;
        }
        (
            self.scenario_rng.next_range_u32_inclusive(0, 2) as i32 + 14,
            bridge_changed,
        )
    }
}

impl Simulation {

    pub fn can_deploy_slash_unload(&self, id: u64, rules: &RuleSet) -> bool {
        can_deploy_slash_unload(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            rules,
        )
    }
}

pub fn can_deploy_slash_unload(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let ares = rules.ares_form();
    let (rx, ry) = (entity.position.rx(), entity.position.ry());
    let terrain = resolved_terrain;
    if terrain.is_some_and(|terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        cells.is_near_tube_northwest(cells.lookup((rx as i16, ry as i16)))
    }) {
        return false;
    }
    match entity.category() {
        EntityCategory::Unit => {

            if entity.is_under_emp() {
                return false;
            }

            if ares && (entity.is_falling_down() || entity.is_warping_in()) {
                return false;
            }
            if entity.active_tube().is_some() {
                return false;
            }
            let bunkered = entity.bunker.link().installed_in().is_some();
            if object.deploys_into.is_none()
                && object.passengers == 0
                && !object.is_simple_deployer
                && !bunkered
                && !object.deploy_fire
            {
                return false;
            }
            if object.deploys_into.is_some()
                && (entity.parasite.eater().is_some()
                    || (crate::sim::mcv_deploy::deploys_into(interner, entity, rules)
                        .is_some_and(|yard| yard.construction_yard)
                        && entity.seldom.mind_control.controller().is_some()))
            {
                return false;
            }
            if object.passengers <= 0 {
                return true;
            }

            if ares && object.techno_combat().movement().no_manual_unload() && !bunkered {
                return false;
            }
            if entity.on_bridge() {
                return false;
            }
            if let Some(terrain) = terrain
                && let Some(own) = terrain.native_fixed_cell_index(rx as i16, ry as i16)
            {
                let cell = |index: usize| &terrain.cells()[index];
                let (x, y) = (rx as i16, ry as i16);
                let near_deck = std::iter::once(Some(own))
                    .chain([4, 0, 2, 6].map(|direction| {
                        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
                        terrain.native_fixed_cell_index(x + dx as i16, y + dy as i16)
                    }))
                    .flatten()
                    .any(|index| cell(index).bridge_facts.has_structural_bridge());
                if near_deck
                    || (houses
                        .get(&entity.owner())
                        .is_some_and(|house| house.is_human())
                        && cell(own).land_type == LandType::Water.as_index())
                {
                    return false;
                }
            }
            !occupancy
                .first_building_on_layer(rx, ry, MovementLayer::Ground)
                .and_then(|building| entities.get(building))
                .and_then(|building| interner.object_type(building.type_ref(), rules))
                .is_some_and(|building| !building.bunker)
        }
        EntityCategory::Structure => false,
        EntityCategory::Infantry => {

            if entity.is_webbed(binary_frame as i32) {
                return false;
            }
            if object.undeploy_delay > -1
                && (entity.infantry_deploy_doing()
                    || entity
                        .mission_leaf
                        .as_infantry()
                        .is_some_and(|leaf| leaf.doing() == 31)
                    || entity.seldom.rearm_timer.remaining(binary_frame as i32) != 0)
            {
                return false;
            }
            object.deployer
        }
        EntityCategory::Aircraft => object.passengers != 0,
    }
}

impl Simulation {

    pub(crate) fn emit_deploy_action_sound(
        interner: &mut StringInterner,
        substrate: &ObjectSubstrate,
        terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        requested: i32,
        rules: &RuleSet,
    ) -> Result<(), String> {
        if !matches!(requested, 27 | 31) {
            return Ok(());
        }
        let actor = substrate
            .entities
            .get(id)
            .ok_or("deployment sound receiver retired")?;
        let object = interner
            .object_type(actor.type_ref(), rules)
            .ok_or("deployment sound requires the object type")?;
        let sound = if requested == 27 {
            object.deploy_sound.as_deref()
        } else {
            object.undeploy_sound.as_deref()
        };
        let Some(sound) = sound else {
            return Ok(());
        };
        let world = crate::sim::movement::ground_pose::object_location(actor, terrain).into();
        let sound_id = interner.intern(sound);
        sound_events.emit(if requested == 27 {
            SimSoundEvent::EntityDeployed {
                deploy_sound_id: sound_id,
                world,
            }
        } else {
            SimSoundEvent::EntityUndeployed {
                undeploy_sound_id: sound_id,
                world,
            }
        });
        Ok(())
    }

    pub(crate) fn infantry_request_deploy(
        &mut self,
        id: u64,
        force: bool,
        rules: &RuleSet,
    ) -> Result<Option<bool>, String> {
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
            crate::sim::movement::infantry_action::DO_DEPLOY,
            force,
            rules,
        );
        answer.map(Some)
    }

    #[cfg(test)]
    pub(crate) fn infantry_pending_deploy_stop_callback(
        &mut self,
        id: u64,
        rules: &RuleSet,
    ) -> Result<(), String> {
        infantry_pending_deploy_stop_callback(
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

pub(crate) fn infantry_pending_deploy_stop_callback(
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
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    triggers: &TriggerRuntime,
    id: u64,
    rules: &RuleSet,
) -> Result<(), String> {
    let actor = substrate
        .entities
        .get(id)
        .ok_or("pending deployment Stop receiver retired")?;
    if !actor
        .mission_leaf
        .as_infantry()
        .is_some_and(|leaf| leaf.pending_deploy() != 0)
    {
        return Ok(());
    }
    substrate
        .entities
        .get_mut(id)
        .expect("same pending deployment receiver")
        .mission_leaf
        .take_infantry_pending_deploy();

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
        crate::sim::movement::infantry_action::DO_DEPLOY,
        false,
        rules,
    )?;
    Ok(())
}

impl Simulation {

    pub(crate) fn infantry_deploy_completion(
        &mut self,
        id: u64,
        completed_doing: i32,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(), String> {
        let next = match completed_doing {
            27 => 28,
            31 => 0,
            other => return Err(format!("deployment completion received Doing{other}")),
        };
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
            next,
            true,
            rules,
        );

        answer?;

        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("deployment completion receiver retired")?;
        let crushable = self
            .object_type(actor.type_ref(), rules)
            .ok_or("deployment completion requires the Infantry type")?
            .deployed_crushable;
        if !crushable {
            let actor = self
                .substrate
                .entities
                .get_mut(id)
                .expect("same deployment completion receiver");
            if completed_doing == 27 {
                actor.seldom.native_crush_immunity.grant();
            } else {
                actor.seldom.native_crush_immunity.revoke();
            }
        }
        if completed_doing == 27 {
            self.shorten_passive_scan_timer(id);
        }

        Ok(())
    }

    pub(crate) fn infantry_mission_unload(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> Result<i32, String> {
        let actor = self
            .substrate
            .entities
            .get(id)
            .ok_or("Infantry Unload receiver retired")?;
        let object = self
            .interner
            .object_type_in_category(
                actor.type_ref(),
                crate::rules::object_type::ObjectCategory::Infantry,
                rules,
            )
            .ok_or("Infantry Unload requires the type")?;
        let doing = actor
            .mission_leaf
            .as_infantry()
            .ok_or("Infantry Unload requires Infantry Doing")?
            .doing();
        if !object.deployer {
            return Ok(450);
        }
        let mut delay = -1;
        if (27..=30).contains(&doing) {
            if object.undeploy_delay <= -1 {
                let undeploy = infantry_do_action(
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
                    31,
                    true,
                    rules,
                );

                undeploy?;
            }

            if rules.ares() {
                delay = 1;
            }
        } else if self.infantry_request_deploy(id, true, rules)?.is_some() {

            let actor = self.substrate.entities.get(id).expect("same Unload actor");
            let (_, deployed_weapon) = combat_weapon::deploy_weapon(object, actor.veterancy.rank());
            let area_fire = deployed_weapon
                .and_then(|(weapon, _)| rules.weapon(weapon))
                .is_some_and(|weapon| weapon.area_fire);
            if area_fire {

                let desolator = if rules.ares_form() {
                    object.techno_combat().roles().is_desolator()
                } else {
                    object.id.eq_ignore_ascii_case("DESO")
                };
                if desolator {
                    delay = rules
                        .animation_sequence_in_category(
                            crate::rules::object_type::ObjectCategory::Infantry,
                            &object.id,
                        )
                        .and_then(|set| set.infantry_action(27))
                        .ok_or("DESO Unload requires its native Deploy sequence record")?
                        .frames_per_facing
                        .wrapping_add(1);
                } else {
                    let coord = foot_navigation_coordinate(
                        &self.substrate.entities,
                        self.resolved_terrain.as_ref(),
                        id,
                    )?;
                    let requested = ((coord.x / 256) as i16, (coord.y / 256) as i16);
                    let terrain = self
                        .resolved_terrain
                        .as_ref()
                        .ok_or("AreaFire Unload requires map cells")?;
                    let cell = terrain.native_cell_identity(requested);
                    let at = terrain.native_cell_coord(cell);
                    self.assign_target_represented(
                        id,
                        Some(TargetKind::Cell(at.0 as u16, at.1 as u16)),
                        rules,
                        effects,
                    )
                    .map_err(|cause| format!("AreaFire Unload target: {cause}"))?;
                }
            }
            if object.undeploy_delay > -1 {
                delay = object.undeploy_delay;
            }
        }
        self.substrate
            .mission_assign_exact(
                id,
                MissionId::from_known(MissionType::Guard),
                self.session.binary_frame(),
            )
            .map_err(|cause| format!("Infantry Unload Guard: {cause}"))?;
        self.assign_destination_represented(id, None, rules, effects)
            .map_err(|cause| format!("Infantry Unload destination: {cause}"))?;
        Ok(if delay > -1 { delay } else { 450 })
    }
}
