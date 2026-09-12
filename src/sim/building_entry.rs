use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat::parasite::parasite_force_release;
use crate::sim::components::NavTargetRef;
use crate::sim::docking::bunker_link::can_auto_deploy_here;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::leave_destination_represented;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::overlay_grid::OverlayGrid;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::radio::transmit;
use crate::sim::radio::{RadioMessage, RadioPayload, RadioResponse};
use crate::sim::reverse_engineering::ares_entered_grinder;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vehicle_theft::ares_enter_nearest_vehicle;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_absorbers;
use crate::sim::world::house_bunkers;
use crate::sim::world::house_grinders;
use crate::sim::world::house_is_human_player;
use crate::sim::world::house_occupiables;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::native_x87::object_distance;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct BuildingEntryLatches {

    should_enter_absorber: bool,

    should_enter_occupiable: bool,

    #[serde(default)]
    should_enter_nearest_occupiable: bool,
}

impl BuildingEntryLatches {

    pub(crate) fn set_nearest_occupiable_seek(&mut self, value: bool) {
        self.should_enter_nearest_occupiable = value;
    }

    pub(crate) const fn should_enter_absorber(self) -> bool {
        self.should_enter_absorber
    }

    pub(crate) const fn should_enter_occupiable(self) -> bool {
        self.should_enter_occupiable
    }

    pub(crate) const fn should_enter_nearest_occupiable(self) -> bool {
        self.should_enter_nearest_occupiable
    }

    pub(crate) const fn seeking(self) -> bool {
        self.should_enter_absorber
            || self.should_enter_occupiable
            || self.should_enter_nearest_occupiable
    }

    pub(crate) fn clear_occupy_seeks(&mut self) {
        self.should_enter_occupiable = false;
        self.should_enter_nearest_occupiable = false;
    }

    pub(crate) fn clear_absorber_seek(&mut self) {
        self.should_enter_absorber = false;
    }
}

fn pick_bio_reactor(
    walk: impl IntoIterator<Item = (u64, bool, i32)>,
    contact: Option<u64>,
    pending: Option<u64>,
) -> (Option<u64>, bool) {
    let mut best = None;
    let mut best_distance = i32::MAX;
    for (id, roger, distance) in walk {
        if roger && distance < best_distance {
            best_distance = distance;
            best = Some(id);
        }
    }
    let reissue = best.is_some_and(|best| contact != Some(best) && pending != Some(best));
    (best, reissue)
}

fn pick_nearest_admitted(
    walk: impl IntoIterator<Item = (u64, i32)>,
    mut admits: impl FnMut(u64) -> bool,
) -> Option<u64> {
    let mut best = None;
    let mut best_distance = i32::MAX;
    for (id, distance) in walk {
        if distance < best_distance && admits(id) {
            best_distance = distance;
            best = Some(id);
        }
    }
    best
}

fn garrison_seek_reissues(pick: u64, nav_com: Option<NavTargetRef>, mission: MissionId) -> bool {
    let heading = nav_com == Some(NavTargetRef::object(pick));
    !(heading && mission == MissionId::from_known(MissionType::Capture))
}

pub(crate) fn foot_enter_grinder(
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
    let Some(foot) = entities.get(id) else {
        return false;
    };
    let walk = walk_from_last(
        entities,
        terrain,
        foot,
        house_grinders(entities, interner, houses, foot.owner(), rules),
    );
    let Some(best) = pick_nearest_admitted(walk, |_| true) else {
        return false;
    };
    let _ = crate::sim::mission::authority::leave_destination_represented(
        entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::Eaten,
        commence: false,
    });
    true
}

impl Simulation {

    pub(crate) fn foot_per_cell_eaten(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        use crate::sim::combat::TargetKind;
        use crate::sim::movement::locomotor::MovementLayer;
        use crate::sim::world::{SimSoundEvent, UninitContext};

        let Some(foot) = self.substrate.entities.get(id) else {
            return false;
        };
        if foot.mission.effective().known() != Some(MissionType::Eaten) {
            return false;
        }
        let Some(building_id) = self.substrate.occupancy.first_building_on_layer(
            foot.position.rx(),
            foot.position.ry(),
            MovementLayer::Ground,
        ) else {
            return false;
        };
        let nav_matches = foot.navigation.nav_com() == Some(NavTargetRef::object(building_id));
        if !nav_matches && foot.attack_target.target() != Some(TargetKind::Entity(building_id)) {
            return false;
        }
        let unit = foot.category() == crate::map::entities::EntityCategory::Unit;
        let coordinate = object_get_coords(foot, self.resolved_terrain.as_ref());
        let entry_world = crate::sim::anim_class::AnimWorldCoord {
            x: coordinate.x,
            y: coordinate.y,
            z: coordinate.z,
        };
        let mut context = UninitContext::new(rules).with_effects(effects);
        self.dispatch_object_tag_event(building_id, 1, Some(id), None, context.reborrow());

        for voice in [true, false] {
            if let Some(foot) = self.substrate.entities.get(id)
                && let Some(object) = self.object_type(foot.type_ref(), rules)
                && (!voice || house_is_human_player(&self.session, &self.houses, foot.owner()))
                && let Some(sound_id) = crate::sim::combat::select_death_sound(
                    if voice {
                        &object.voice_die
                    } else {
                        &object.die_sounds
                    },
                    &mut self.main_rng,
                )
            {
                self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                    rules.sound_name(sound_id),
                    entry_world,
                ));
                context.effects().flush_sound(|| self.client_world(), rules);
            }
        }

        credit_grinder_refund(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.houses,
            id,
            building_id,
            rules,
        );
        if unit {

            self.grind_cargo(id, building_id, true, rules, registry, context.effects());

            if let Some(eater) = self
                .substrate
                .entities
                .get(id)
                .and_then(|v| v.parasite.eater())
            {
                credit_grinder_refund(
                    &self.substrate.entities,
                    &self.interner,
                    &self.session,
                    &mut self.houses,
                    eater,
                    building_id,
                    rules,
                );
                parasite_force_release(
                    &mut self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    self.session.binary_frame(),
                    eater,
                    crate::sim::combat::parasite::FORCED_RELEASE_SUPPRESSION_FRAMES,
                );
                self.apply_call_follow_ups(rules, context.effects());
            }
        }
        self.dispatch_object_tag_event(id, 48, Some(id), None, context.reborrow());
        let grinding = self
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| self.object_type(building.type_ref(), rules))
            .is_some_and(|object| object.grinding);

        if rules.ares_form() && grinding {
            ares_entered_grinder(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.type_tech_levels,
                &self.production,
                &self.session,
                &self.debug_tools,
                &mut self.sound_events,
                &mut self.houses,
                &self.trigger_runtime,
                id,
                building_id,
                rules,
            );
            self.apply_call_follow_ups(rules, context.effects());
        }
        if grinding
            && let Some(building) = self.substrate.entities.get(building_id)
            && let Some(object) = self.object_type(building.type_ref(), rules)
        {
            let damaged = building.building_art.anim_slots()[3].map(|_| {
                crate::sim::building_art::requested_damage_state(
                    building.health,
                    object.strength,
                    rules.general.condition_yellow,
                )
            });
            if let Some(sound_id) = rules.general.enter_grinder_sound.as_deref()
                && let Some(foot) = self.substrate.entities.get(id)
            {
                let coordinate = object_get_coords(foot, self.resolved_terrain.as_ref());
                self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                    rules.sound_name(sound_id),
                    crate::sim::anim_class::AnimWorldCoord {
                        x: coordinate.x,
                        y: coordinate.y,
                        z: coordinate.z,
                    },
                ));
                context.effects().flush_sound(|| self.client_world(), rules);
            }

            if let Some(damaged) = damaged {
                clear_building_anim_slot(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.fog,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    building_id,
                    3,
                );
                set_building_anim_slot(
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
                    building_id,
                    10,
                    damaged,
                    false,
                    0,
                    rules,
                );
            }
        }
        self.uninit_with_context(id, context);
        true
    }
}

fn credit_grinder_refund(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &mut Houses,
    victim: u64,
    building: u64,
    rules: &RuleSet,
) {
    if let Some(refund) =
        crate::sim::production::techno_refund(entities, interner, session, &*houses, rules, victim)
        && let Some(owner) = entities.get(building).map(GameEntity::owner)
    {
        crate::sim::credit_income::add_credits(&mut *houses, owner, refund);
    }
}

impl Simulation {
    fn grind_cargo(
        &mut self,
        transport: u64,
        building: u64,
        include_nested: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::passenger::{DepartureRoute, depart_cargo_head};
        while self
            .substrate
            .entities
            .get(transport)
            .and_then(|e| e.passenger_role().cargo())
            .is_some_and(|cargo| !cargo.is_empty())
        {
            let removed = depart_cargo_head(
                self,
                rules,
                transport,
                DepartureRoute::Vehicle,
                |sim, passenger, effects| {
                    if include_nested {
                        sim.grind_cargo(passenger, building, false, rules, registry, effects);
                    }
                    credit_grinder_refund(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.session,
                        &mut sim.houses,
                        passenger,
                        building,
                        rules,
                    );
                    sim.uninit_with_context(
                        passenger,
                        crate::sim::world::UninitContext::new(rules).with_effects(effects),
                    );
                    Ok(())
                },
                effects,
            );
            if removed.is_err() {
                break;
            }
        }
    }

    pub(crate) fn clear_human_absorber_seek_on_unload(
        substrate: &mut ObjectSubstrate,
        houses: &Houses,
        stable_id: u64,
    ) {
        let Some(owner) = substrate.entities.get(stable_id).map(GameEntity::owner) else {
            return;
        };
        if houses.get(&owner).is_some_and(|house| house.is_human())
            && let Some(passenger) = substrate.entities.get_mut(stable_id)
        {
            passenger.seldom.building_entry.clear_absorber_seek();
        }
    }
}

pub(crate) fn foot_enter_bio_reactor(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_tunnels: &AresTunnels,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(owner) = substrate.entities.get(id).map(GameEntity::owner) else {
        return false;
    };
    let absorbers = house_absorbers(&substrate.entities, interner, houses, owner, rules);
    let mut candidates = Vec::with_capacity(absorbers.len());
    for &absorber in absorbers.iter().rev() {
        let roger = crate::sim::radio::transmit_object_message(
            &mut *substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            resolved_terrain,
            session.binary_frame(),
            &mut *lifecycle_test_events,
            id,
            absorber,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            rules,
        ) == RadioResponse::Roger;
        let distance = match (substrate.entities.get(id), substrate.entities.get(absorber)) {
            (Some(foot), Some(building)) if roger => {

                let terrain = resolved_terrain;
                let from = object_get_coords(foot, terrain);
                let to = object_get_coords(building, terrain);
                object_distance([from.x, from.y, from.z], [to.x, to.y, to.z], None)
            }
            _ => i32::MAX,
        };
        candidates.push((absorber, roger, distance));
    }
    let Some(foot) = substrate.entities.get_mut(id) else {
        return false;
    };
    let (best, reissue) = pick_bio_reactor(
        candidates,
        foot.seldom.radio_contacts.slot(0),
        foot.pending_entry(),
    );
    foot.seldom.building_entry.should_enter_absorber = best.is_some();
    let Some(best) = best else {
        return false;
    };
    if !reissue {
        return true;
    }
    let now = session.binary_frame();
    let _ = mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        resolved_terrain,
        session.binary_frame(),
        id,
        MissionId::from_known(MissionType::Enter),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    let _ = leave_destination_represented(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        &substrate.voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        resolved_terrain,
        overlays,
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    true
}

pub(crate) fn foot_enter_battle_bunker(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(foot) = entities.get(id) else {
        return false;
    };
    let walk = walk_from_last(
        &*entities,
        terrain,
        foot,
        house_occupiables(&*entities, interner, houses, foot.owner(), rules),
    );
    let best = pick_nearest_admitted(walk, |building| {
        crate::sim::passenger::building_can_be_occupied_by(
            playfield_bounds,
            &*entities,
            interner,
            type_tech_levels,
            alliances,
            houses,
            terrain,
            rules,
            building,
            id,
        )
    });
    let Some(foot) = entities.get_mut(id) else {
        return false;
    };
    foot.seldom.building_entry.should_enter_occupiable = best.is_some();
    let Some(best) = best else {
        return false;
    };
    if !garrison_seek_reissues(best, foot.navigation.nav_com(), foot.mission.current()) {
        return true;
    }
    let _ = crate::sim::mission::authority::leave_destination_represented(
        &*entities,
        &mut *call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        terrain,
        overlays,
        id,
        Some(NavTargetRef::object(best)),
        rules,
        false,
    );
    call_follow_ups.push(crate::sim::world::CallFollowUp::QueueMission {
        id,
        mission: MissionType::Capture,
        commence: true,
    });
    true
}

impl Simulation {

    pub(crate) fn foot_enter_nearest_occupiable(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {

        if rules.ares_form()
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|foot| foot.seldom.ares.vehicle_driver.vehicle_seek())
        {
            let found = ares_enter_nearest_vehicle(
                &mut self.substrate.entities,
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
            return found;
        }
        let mut best = None;
        let mut best_distance = i32::MAX;

        // Registry is id-sorted; reverse walk keeps the prior reverse-id tie-break.
        let building_count = self.substrate.entities.building_registry_len();
        for index in (0..building_count).rev() {
            let Some(building_id) = self.substrate.entities.building_registry_at(index) else {
                continue;
            };
            let Some(building) = self.substrate.entities.get(building_id) else {
                continue;
            };
            if !crate::sim::passenger::building_can_be_occupied_by(
                self.playfield_bounds(),
                &self.substrate.entities,
                &self.interner,
                &self.type_tech_levels,
                &self.house_alliances,
                &self.houses,
                self.resolved_terrain.as_ref(),
                rules,
                building_id,
                id,
            ) {
                continue;
            }
            let Some(foot) = self.substrate.entities.get(id) else {
                return false;
            };
            let terrain = self.resolved_terrain.as_ref();
            let from = object_get_coords(foot, terrain);
            let to = object_get_coords(building, terrain);
            let distance = object_distance([from.x, from.y, from.z], [to.x, to.y, to.z], None);
            if distance < best_distance {
                best = Some(building_id);
                best_distance = distance;
            }
        }
        let Some(foot) = self.substrate.entities.get_mut(id) else {
            return false;
        };
        foot.seldom.building_entry.should_enter_nearest_occupiable = best.is_some();
        let Some(best) = best else {
            return false;
        };
        if !garrison_seek_reissues(best, foot.navigation.nav_com(), foot.mission.current()) {
            return true;
        }
        let _ = self.assign_destination_represented(
            id,
            Some(NavTargetRef::object(best)),
            rules,
            effects,
        );
        let now = self.session.binary_frame();
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Capture),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        true
    }

    pub(crate) fn foot_enter_tank_bunker(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !can_auto_deploy_here(&self.substrate.entities, &self.interner, id, rules) {
            return false;
        }
        let Some(foot) = self.substrate.entities.get(id) else {
            return false;
        };
        let walk = walk_from_last(
            &self.substrate.entities,
            self.resolved_terrain.as_ref(),
            foot,
            house_bunkers(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                foot.owner(),
                rules,
            ),
        );
        let best = pick_nearest_admitted(walk, |bunker| {
            self.substrate.entities.get(bunker).is_some_and(|bunker| {
                bunker.seldom.radio_contacts.slot(0).is_none() && bunker.bunker.occupant().is_none()
            })
        });
        let Some(best) = best else {
            return false;
        };
        let _ = self.assign_destination_represented(
            id,
            Some(NavTargetRef::object(best)),
            rules,
            effects,
        );
        crate::sim::radio::transmit_object_message(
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
            best,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
        );
        let now = self.session.binary_frame();
        let _ = mission_queue_exact(
            &self.substrate.occupancy,
            &mut self.substrate.entities,
            &self.interner,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            id,
            MissionId::from_known(MissionType::Enter),
            1,
            now,
            &LiveReadyInputProvider { rules },
        );
        true
    }
}

fn walk_from_last(
    entities: &EntityStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    foot: &GameEntity,
    buildings: Vec<u64>,
) -> Vec<(u64, i32)> {
    let terrain = resolved_terrain;
    let from = object_get_coords(foot, terrain);
    buildings
        .into_iter()
        .rev()
        .map(|building| {
            let distance = entities.get(building).map_or(i32::MAX, |entity| {
                let to = object_get_coords(entity, terrain);
                object_distance([from.x, from.y, from.z], [to.x, to.y, to.z], None)
            });
            (building, distance)
        })
        .collect()
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn set_should_enter_absorber_for_test(entity: &mut GameEntity, value: bool) {
    entity.seldom.building_entry.should_enter_absorber = value;
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn set_should_enter_occupiable_for_test(entity: &mut GameEntity, value: bool) {
    entity.seldom.building_entry.should_enter_occupiable = value;
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn set_should_enter_nearest_occupiable_for_test(entity: &mut GameEntity, value: bool) {
    entity.seldom.building_entry.should_enter_nearest_occupiable = value;
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "building_entry_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_a_b))]
#[path = "grinder_tests.rs"]
mod grinder_tests;
