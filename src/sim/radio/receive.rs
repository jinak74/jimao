use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::aircraft_nearest_friendly_airfield_cell;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_tunnel::ares_tunnel_has_room;
use crate::sim::ares_tunnel::ares_tunnel_type;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::set_building_anim_slot;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::NavTargetRef;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::limpet::clear_limpets;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::authority::mission_host_promote;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ScatterFlags;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::radio::{
    RadioMessage, RadioPayload, RadioResponse, transmit, transmit_object_message,
    transmit_object_message_to_contact,
};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::LifecycleTestEvent;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::is_evacuation_civilian;
use crate::sim::world::object_deselect;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::trace_lifecycle_for_test;
use crate::sim::world::{FrameEffects, Simulation};

pub(crate) const DOCK_FACING: u16 = 0x4000;

const DOCK_PAD_OFFSET: [i32; 2] = [3, 1];

#[cfg(test)]
pub(crate) fn dock_pad_cell(rx: u16, ry: u16) -> (u16, u16) {
    dock_pad_cell_at(rx, ry, DOCK_PAD_OFFSET)
}

fn dock_pad_cell_at(rx: u16, ry: u16, offset: [i32; 2]) -> (u16, u16) {
    (
        (rx as i16).wrapping_add(offset[0] as i16) as u16,
        (ry as i16).wrapping_add(offset[1] as i16) as u16,
    )
}

pub(crate) fn receive_radio(
    sim: &mut Simulation,
    target_sid: u64,
    sender_sid: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    if msg.is_object_message() {
        return receive_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            target_sid,
            sender_sid,
            msg,
            payload,
            rules,
        );
    }
    let Some(category) = sim.substrate.entities.get(target_sid).map(|t| t.category()) else {
        return RadioResponse::None;
    };
    match category {
        EntityCategory::Structure => {
            building_receive(sim, target_sid, sender_sid, msg, payload, rules, effects)
        }
        EntityCategory::Unit => {
            unit_receive(sim, target_sid, sender_sid, msg, payload, rules, effects)
        }
        EntityCategory::Infantry => {
            foot_receive(sim, target_sid, sender_sid, msg, payload, rules, effects)
        }
        EntityCategory::Aircraft => {
            aircraft_receive(sim, target_sid, sender_sid, msg, payload, rules, effects)
        }
    }
}

pub(crate) fn receive_object_message(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    target: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
) -> RadioResponse {
    if msg == RadioMessage::AnimStop {
        return anim_stop_receive(substrate, interner, target, sender, rules);
    }
    let Some(category) = substrate.entities.get(target).map(|t| t.category()) else {
        return RadioResponse::None;
    };
    match category {
        EntityCategory::Structure => building_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            target,
            sender,
            msg,
            payload,
            rules,
        ),
        EntityCategory::Unit => unit_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            target,
            sender,
            msg,
            rules,
        ),
        EntityCategory::Infantry => foot_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            target,
            sender,
            msg,
            rules,
        ),
        EntityCategory::Aircraft => aircraft_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            target,
            sender,
            msg,
            rules,
        ),
    }
}

pub(crate) fn anim_stop_receive(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    target: u64,
    sender: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(entity) = substrate.entities.get(target) else {
        return RadioResponse::None;
    };
    match entity.category() {
        EntityCategory::Structure
            if entity_object_type(interner, entity, rules)
                .is_some_and(|object| object.weapons_factory) =>
        {
            RadioResponse::Roger
        }
        EntityCategory::Aircraft if aircraft_refuses_radio(entity) => RadioResponse::None,
        _ => radio_anim_stop(substrate, target, sender),
    }
}

fn building_receive(
    sim: &mut Simulation,
    building: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let response = match msg {

        RadioMessage::DockArrived => {
            let selling = sim.substrate.entities.get(building).is_some_and(|entity| {
                entity.mission.effective().known() == Some(MissionType::Selling)
            });
            if !selling {
                if let Some(entity) = sim.substrate.entities.get_mut(building) {
                    crate::sim::mission::authority::queue_entity_mission_deferred(
                        entity,
                        MissionId::from_known(MissionType::Guard),
                    );
                }
                if let Some(entity) = sim.substrate.entities.get(building)
                    && let Some(object) = entity_object_type(&sim.interner, entity, rules)
                    && object.construction_yard
                {
                    let damaged = crate::sim::building_art::requested_damage_state(
                        entity.health,
                        object.strength,
                        rules.general.condition_yellow,
                    );
                    clear_building_anim_slot(
                        &mut sim.substrate,
                        &mut sim.terrain_objects,
                        &mut sim.fog,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.expiry_listeners,
                        sim.smudge_grid.as_ref(),
                        &mut sim.alpha_shapes,
                        building,
                        7,
                    );
                    clear_building_anim_slot(
                        &mut sim.substrate,
                        &mut sim.terrain_objects,
                        &mut sim.fog,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.expiry_listeners,
                        sim.smudge_grid.as_ref(),
                        &mut sim.alpha_shapes,
                        building,
                        18,
                    );
                    set_building_anim_slot(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &sim.building_upgrade_art_names,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.fog,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.expiry_listeners,
                        &mut sim.resolved_terrain,
                        &sim.shared_cell_dummy,
                        &mut sim.overlay_grid,
                        &mut sim.smudge_grid,
                        &mut sim.dirty_cells,
                        &sim.power_states,
                        &mut sim.alpha_shapes,
                        building,
                        8,
                        damaged,
                        false,
                        0,
                        rules,
                    );
                }
            }
            let _ = techno_receive(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                building,
                sender,
                msg,
                payload,
                rules,
                effects,
            );
            RadioResponse::Roger
        }
        RadioMessage::CanDock => building_docking(sim, building, sender, rules, effects),
        RadioMessage::DockNow => building_dock_now(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.ares_tunnels,
            &sim.trigger_runtime,
            building,
            sender,
            payload,
            rules,
            effects,
        ),
        _ => techno_receive(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.ares_tunnels,
            &sim.trigger_runtime,
            building,
            sender,
            msg,
            payload,
            rules,
            effects,
        ),
    };
    sim.apply_call_follow_ups(rules, effects);
    response
}

fn building_object_arms(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    building: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
) -> RadioResponse {
    match msg {

        RadioMessage::Break => {
            if let Some(entity) = substrate.entities.get_mut(building) {
                entity.begin_building_body(
                    crate::sim::building_construction::BuildingBodyMode::Idle,
                    binary_frame as i32,
                );
            }
            let _ = techno_object_arms(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                building,
                sender,
                msg,
                rules,
            );
            RadioResponse::Roger
        }

        RadioMessage::DockApproach => {
            if let Some(entity) = substrate.entities.get_mut(building) {
                crate::sim::mission::authority::queue_entity_mission_deferred(
                    entity,
                    MissionId::from_known(MissionType::Repair),
                );
            }
            let _ = techno_object_arms(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                building,
                sender,
                msg,
                rules,
            );
            RadioResponse::Roger
        }
        RadioMessage::CanEnter => building_can_load(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            building,
            sender,
            payload,
            rules,
        ),
        RadioMessage::RequestClearance => {
            let Some(object) = substrate
                .entities
                .get(building)
                .and_then(|entity| entity_object_type(interner, entity, rules))
            else {
                return RadioResponse::None;
            };

            if (object.unit_repair || object.bunker)
                && sender
                    .and_then(|from| substrate.entities.get(from))
                    .zip(substrate.entities.get(building))
                    .is_some_and(|(from, dock)| {
                        let a = crate::sim::movement::ground_pose::object_get_coords(dock, terrain);
                        let b = crate::sim::movement::ground_pose::object_get_coords(from, terrain);
                        crate::util::native_x87::distance_3d_leptons(
                            [a.x, a.z, a.y],
                            [b.x, b.z, b.y],
                        ) < 0x180
                    })
            {
                return RadioResponse::Roger;
            }

            let _ = techno_object_arms(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                building,
                sender,
                msg,
                rules,
            );
            if substrate
                .entities
                .get(building)
                .and_then(|entity| entity_object_type(interner, entity, rules))
                .is_some_and(|object| object.weapons_factory || object.unit_repair || object.bunker)
            {
                RadioResponse::Queued
            } else {
                RadioResponse::Roger
            }
        }
        _ => techno_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            building,
            sender,
            msg,
            rules,
        ),
    }
}

pub(crate) enum CanLoad {
    Answer(RadioResponse),
    AskOccupied,
}

pub(crate) fn can_load(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares_tunnels: &AresTunnels,
    building_id: u64,
    from: u64,
    payload: RadioPayload,
    rules: &RuleSet,
) -> CanLoad {
    let (Some(building), Some(unit)) = (entities.get(building_id), entities.get(from)) else {
        return CanLoad::Answer(RadioResponse::None);
    };
    let (Some(building_type), Some(unit_type)) = (
        interner.object_type(building.type_ref(), rules),
        interner.object_type(unit.type_ref(), rules),
    ) else {
        return CanLoad::Answer(RadioResponse::None);
    };
    if !crate::sim::combat::combat_weapon::is_ally_by_object(
        Some(alliances),
        interner,
        building.owner(),
        unit.owner(),
    ) {
        return CanLoad::Answer(RadioResponse::None);
    }
    let absorbs = building_type.absorbs_passengers();
    let ares = rules.ares_form();

    let tunnel: Option<usize> = if ares {
        ares_tunnel_type(entities, interner, building_id, rules)
    } else {
        None
    };
    if matches!(
        building.mission.effective().known(),
        Some(MissionType::Construction | MissionType::Selling)
    ) || building.in_construction_bstate()
        || (!payload.ignore_dock_capacity
            && !absorbs
            && tunnel.is_none()
            && !building.seldom.radio_contacts.has_free_or(from))
        || (unit_type.movement_zone != crate::rules::locomotor_type::MovementZone::Amphibious
            && building_type.naval != unit_type.naval)
        || unit_type.balloon_hover
        || !building.building_online()
    {
        return CanLoad::Answer(RadioResponse::Negatory);
    }

    if ares
        && !building_type
            .techno_combat()
            .movement()
            .passenger_allowed(unit_type.category, &unit_type.id)
    {
        return CanLoad::Answer(RadioResponse::Negatory);
    }

    if let Some(tunnel) = tunnel {
        if let Some(manager) = unit.capture_manager()
            && (manager.has_any() || unit.seldom.mind_control.is_mind_controlled())
        {
            return CanLoad::Answer(RadioResponse::Negatory);
        }
        if ares_tunnel_has_room(ares_tunnels, building.owner(), tunnel, rules)
            && crate::sim::passenger::PassengerCargo::size_within_limit(
                unit_type.size,
                building_type.size_limit,
            )
        {
            return CanLoad::Answer(RadioResponse::Roger);
        }
    }
    if absorbs && tunnel.is_none() {
        let class_refused = match unit.category() {
            EntityCategory::Unit => !building_type.unit_absorb,
            EntityCategory::Infantry => !building_type.infantry_absorb,
            _ => false,
        };
        if class_refused
            || unit
                .capture_manager()
                .is_some_and(|manager| manager.has_any())
        {
            return CanLoad::Answer(RadioResponse::Negatory);
        }
        let passengers = building
            .passenger_role()
            .cargo()
            .map_or(0, |cargo| cargo.count());
        if i64::from(passengers) < i64::from(building_type.passengers)
            && crate::sim::passenger::PassengerCargo::size_within_limit(
                unit_type.size,
                building_type.size_limit,
            )
        {
            return CanLoad::Answer(RadioResponse::Roger);
        }
    }

    if building_type.grinding
        || (rules.ra2() && building_type.cloning && unit.category() == EntityCategory::Infantry)
    {
        return CanLoad::Answer(RadioResponse::Roger);
    }

    if building_type.bunker {
        if !crate::sim::docking::bunker_link::can_auto_deploy_here(entities, interner, from, rules)
        {
            return CanLoad::Answer(RadioResponse::Negatory);
        }
        return CanLoad::AskOccupied;
    }
    if building_type.unit_repair {
        if !matches!(
            unit.category(),
            EntityCategory::Unit | EntityCategory::Aircraft
        ) {
            return CanLoad::Answer(RadioResponse::Negatory);
        }
        return CanLoad::AskOccupied;
    }

    if building_type.hospital && unit.category() == EntityCategory::Infantry {

        let refused = unit
            .capture_manager()
            .is_some_and(|manager| manager.has_any())
            || unit.seldom.mind_control.is_mind_controlled()
            || (!rules.ra2() && building.ammo().map_or(0, |ammo| ammo.current()) == 0);
        return CanLoad::Answer(if refused {
            RadioResponse::Negatory
        } else {
            RadioResponse::Roger
        });
    }

    if building_type.armory() && unit.category() == EntityCategory::Infantry {
        let refused = unit
            .capture_manager()
            .is_some_and(|manager| manager.has_any())
            || unit.seldom.mind_control.is_mind_controlled()
            || crate::sim::docking::armory::promotions_remaining(building) <= 0;
        return CanLoad::Answer(if refused {
            RadioResponse::Negatory
        } else {
            RadioResponse::Roger
        });
    }

    if building_type.helipad {
        return CanLoad::Answer(if unit.category() == EntityCategory::Aircraft {
            RadioResponse::Roger
        } else {
            RadioResponse::Negatory
        });
    }
    if unit.category() == EntityCategory::Unit
        && (building_type.dock_unload && unit_type.harvester
            || building_type.weeder && unit_type.weeder)
    {

        return CanLoad::Answer(RadioResponse::Roger);
    }
    CanLoad::Answer(RadioResponse::None)
}

fn building_can_load(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    building_id: u64,
    sender: Option<u64>,
    payload: RadioPayload,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(from) = sender else {
        return RadioResponse::None;
    };
    match can_load(
        &substrate.entities,
        interner,
        alliances,
        ares_tunnels,
        building_id,
        from,
        payload,
        rules,
    ) {
        CanLoad::Answer(reply) => reply,
        CanLoad::AskOccupied => match transmit_object_message(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            building_id,
            from,
            RadioMessage::IsOccupied,
            RadioPayload::default(),
            rules,
        ) {
            RadioResponse::Roger => RadioResponse::Negatory,
            _ => RadioResponse::Roger,
        },
    }
}

pub(crate) fn can_load_query(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares_tunnels: &AresTunnels,
    carrier_id: u64,
    from: u64,
    rules: &RuleSet,
) -> RadioResponse {
    match entities.get(carrier_id).map(|carrier| carrier.category()) {
        Some(EntityCategory::Structure) => {}
        Some(EntityCategory::Unit) => {
            return unit_can_enter_radio(
                occupancy,
                entities,
                interner,
                alliances,
                carrier_id,
                Some(from),
                rules,
            );
        }
        Some(EntityCategory::Aircraft) => {
            return aircraft_can_enter_radio(
                entities,
                interner,
                alliances,
                carrier_id,
                Some(from),
                rules,
            );
        }
        Some(EntityCategory::Infantry) | None => {
            return RadioResponse::None;
        }
    }
    match can_load(
        entities,
        interner,
        alliances,
        ares_tunnels,
        carrier_id,
        from,
        RadioPayload::default(),
        rules,
    ) {
        CanLoad::Answer(reply) => reply,
        CanLoad::AskOccupied => match foot_is_occupied(occupancy, entities, from, Some(carrier_id))
        {
            RadioResponse::Roger => RadioResponse::Negatory,
            _ => RadioResponse::Roger,
        },
    }
}

fn foot_is_occupied(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    foot: u64,
    sender: Option<u64>,
) -> RadioResponse {
    let Some(entity) = entities.get(foot) else {
        return RadioResponse::None;
    };
    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(entity);
    let building = u16::try_from(x / 256)
        .ok()
        .zip(u16::try_from(y / 256).ok())
        .and_then(|(rx, ry)| {
            occupancy.first_building_on_layer(
                rx,
                ry,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
        });
    if sender.is_some() && building == sender {
        RadioResponse::Roger
    } else {
        RadioResponse::Negatory
    }
}

fn building_docking(
    sim: &mut Simulation,
    building_id: u64,
    sender: Option<u64>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some(from) = sender else {
        return RadioResponse::None;
    };

    let Some(building) = sim.substrate.entities.get(building_id) else {
        return RadioResponse::None;
    };

    if !building.building_online() {
        return RadioResponse::Negatory;
    }
    let Some(object) = sim.object_type(building.type_ref(), rules) else {
        return RadioResponse::None;
    };

    let unit_repair = object.unit_repair;
    let bunker = object.bunker;
    if unit_repair
        && building.seldom.radio_contacts.contains(from)
        && !sim
            .substrate
            .entities
            .get(from)
            .is_some_and(|contact| contact.foot_speed.limpeted())
        && transmit(
            sim,
            building_id,
            from,
            RadioMessage::IsRepairing,
            RadioPayload::default(),
            rules,
            effects,
        ) == RadioResponse::Negatory
    {
        return RadioResponse::Negatory;
    }

    if bunker
        && sim
            .substrate
            .entities
            .get(building_id)
            .is_some_and(|building| building.seldom.radio_contacts.contains(from))
        && !crate::sim::docking::bunker_link::can_auto_deploy_here(
            &sim.substrate.entities,
            &sim.interner,
            from,
            rules,
        )
    {
        return RadioResponse::Negatory;
    }
    let building = sim
        .substrate
        .entities
        .get(building_id)
        .expect("docking retains building");
    let object = sim
        .object_type(building.type_ref(), rules)
        .expect("docking retains type");
    let pad_dock = object.dock_unload || object.weeder;
    let helipad = object.helipad;
    let (rx, ry) = (building.position.rx(), building.position.ry());

    let pad_offset = if rules.ares_form() {
        object.building_type_ext().dock_unload_cell
    } else {
        DOCK_PAD_OFFSET
    };

    if object.hospital {
        if !building.seldom.radio_contacts.has_free_or(from) {
            let capacity = building.seldom.radio_contacts.capacity();
            for slot in 0..capacity {
                let contact = sim
                    .substrate
                    .entities
                    .get(building_id)
                    .and_then(|building| building.seldom.radio_contacts.slot(slot));
                if let Some(contact) = contact
                    && transmit(
                        sim,
                        building_id,
                        contact,
                        RadioMessage::IsRepairing,
                        RadioPayload::default(),
                        rules,
                        effects,
                    ) == RadioResponse::Negatory
                {
                    transmit(
                        sim,
                        building_id,
                        contact,
                        RadioMessage::RunAway,
                        RadioPayload::default(),
                        rules,
                        effects,
                    );
                }
            }
            return if sim
                .substrate
                .entities
                .get(building_id)
                .is_some_and(|building| building.seldom.radio_contacts.has_free_or(from))
            {
                RadioResponse::Roger
            } else {
                RadioResponse::Negatory
            };
        }
        transmit(
            sim,
            building_id,
            from,
            RadioMessage::MoveToCell,
            RadioPayload {
                target: Some(NavTargetRef::cell(rx, ry)),
                ..Default::default()
            },
            rules,
            effects,
        );
        return RadioResponse::Roger;
    }

    if !building.seldom.radio_contacts.contains(from)
        && building.seldom.radio_contacts.has_free_or(from)
    {
        transmit(
            sim,
            building_id,
            from,
            RadioMessage::Hello,
            RadioPayload::default(),
            rules,
            effects,
        );
    }

    let contacted = sim
        .substrate
        .entities
        .get(building_id)
        .is_some_and(|building| building.seldom.radio_contacts.contains(from));
    let pad_force = contacted
        && pad_dock
        && sim.substrate.entities.get(from).is_some_and(|foot| {
            foot.category() != EntityCategory::Structure
                && foot.navigation.nav_com().is_some()
                && foot.navigation.nav_com()
                    != crate::sim::movement::building_dock_cell(
                        &sim.substrate.entities,
                        building_id,
                        Some(from),
                        sim.resolved_terrain.as_ref(),
                        rules,
                        &sim.interner,
                    )
                    .map(|(x, y)| NavTargetRef::cell(x, y))
        });

    let repair_force = (unit_repair || bunker)
        && sim
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| {
                building
                    .seldom
                    .radio_contacts
                    .slot(0)
                    .map(|id| (building, id))
            })
            .and_then(|(building, id)| sim.substrate.entities.get(id).map(|unit| (building, unit)))
            .is_some_and(|(building, unit)| {
                let a = crate::sim::movement::ground_pose::object_get_coords(
                    building,
                    sim.resolved_terrain.as_ref(),
                );
                let b = crate::sim::movement::ground_pose::object_get_coords(
                    unit,
                    sim.resolved_terrain.as_ref(),
                );
                crate::util::native_x87::distance_3d_leptons([a.x, a.y, a.z], [b.x, b.y, b.z]) > 128
            });
    let force = pad_force || repair_force;
    let moving = transmit(
        sim,
        building_id,
        from,
        RadioMessage::NeedToMove,
        RadioPayload::default(),
        rules,
        effects,
    );
    if moving != RadioResponse::Roger && !force {
        return RadioResponse::Roger;
    }

    if !pad_dock {
        if helipad
            && transmit(
                sim,
                building_id,
                from,
                RadioMessage::MoveToCell,
                RadioPayload {
                    target: Some(NavTargetRef::object(building_id)),
                    ..RadioPayload::default()
                },
                rules,
                effects,
            ) == RadioResponse::AlreadyThere
        {
            crate::sim::radio::transmit_to_contact(
                sim,
                building_id,
                RadioMessage::Tether,
                rules,
                effects,
            );
        }
        return RadioResponse::Roger;
    }

    let pad = dock_pad_cell_at(rx, ry, pad_offset);
    let arrived = transmit(
        sim,
        building_id,
        from,
        RadioMessage::MoveToCell,
        RadioPayload {
            target: Some(NavTargetRef::cell(pad.0, pad.1)),
            ..RadioPayload::default()
        },
        rules,
        effects,
    );
    if arrived != RadioResponse::AlreadyThere {
        return RadioResponse::Roger;
    }
    transmit(
        sim,
        building_id,
        from,
        RadioMessage::Tether,
        RadioPayload::default(),
        rules,
        effects,
    );

    let _ = transmit(
        sim,
        building_id,
        from,
        RadioMessage::PrepareToDock,
        RadioPayload::default(),
        rules,
        effects,
    );
    RadioResponse::Roger
}

fn building_dock_now(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    building_id: u64,
    sender: Option<u64>,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some(from) = sender else {
        return RadioResponse::None;
    };
    let Some(building) = substrate.entities.get(building_id) else {
        return RadioResponse::None;
    };

    if building.mission.effective() == MissionId::from_known(MissionType::Selling) {
        return RadioResponse::Negatory;
    }
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return RadioResponse::None;
    };

    let tunnel = rules.ares_form()
        && ares_tunnel_type(&substrate.entities, interner, building_id, rules).is_some();
    if object.absorbs_passengers() || tunnel {
        return RadioResponse::Roger;
    }

    if object.unit_repair || object.unit_reload || object.hospital || object.armory() {

        if let Some(building) = substrate.entities.get_mut(building_id) {
            building.mission_leaf.set_building_ready_latch(1);
        }
        let now = session.binary_frame();
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            &*houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            building_id,
            MissionId::from_known(MissionType::Repair),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            &*houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            from,
            MissionId::from_known(MissionType::Sleep),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
        return RadioResponse::Roger;
    }

    if object.bunker {
        if let Some(building) = substrate.entities.get_mut(building_id) {
            building.mission_leaf.set_building_ready_latch(1);
        }
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            &*houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            building_id,
            MissionId::from_known(MissionType::Repair),
            0,
            session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
        return RadioResponse::Roger;
    }

    if object.dock_unload {
        let _ = mission_queue_exact(
            &substrate.occupancy,
            &mut substrate.entities,
            interner,
            &*houses,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            from,
            MissionId::from_known(MissionType::Unload),
            0,
            session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
        return RadioResponse::Roger;
    }
    techno_receive(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        session,
        fog,
        alliances,
        lifecycle_test_events,
        houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain,
        dirty_cells,
        power_states,
        ares_tunnels,
        triggers,
        building_id,
        sender,
        RadioMessage::DockNow,
        payload,
        rules,
        effects,
    )
}

fn unit_receive(
    sim: &mut Simulation,
    unit: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    match msg {
        RadioMessage::PrepareToDock => {
            unit_prepare_to_dock(sim, unit, sender, payload, rules, effects)
        }

        RadioMessage::RunAway => {
            unit_run_away(sim, unit, rules, effects);
            foot_receive(sim, unit, sender, msg, payload, rules, effects)
        }
        RadioMessage::CanDock => match sender {
            Some(from) => unit_docking(sim, unit, from, payload, rules, effects),
            None => RadioResponse::None,
        },
        RadioMessage::HoldStill => unit_hold_still(sim, unit, sender, payload, rules, effects),

        RadioMessage::DockNow => RadioResponse::None,
        _ => foot_receive(sim, unit, sender, msg, payload, rules, effects),
    }
}

fn unit_object_arms(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    unit: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    rules: &RuleSet,
) -> RadioResponse {
    match msg {

        RadioMessage::Break => {
            if substrate.entities.get(unit).is_some_and(|e| {
                e.mission.effective() == MissionId::from_known(MissionType::Return)
            }) {
                let _ = mission_queue_exact(
                    &substrate.occupancy,
                    &mut substrate.entities,
                    interner,
                    houses,
                    terrain,
                    binary_frame,
                    unit,
                    MissionId::from_known(MissionType::Guard),
                    0,
                    binary_frame,
                    &LiveReadyInputProvider { rules },
                );
            }
            let _ = foot_object_arms(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                unit,
                sender,
                msg,
                rules,
            );
            RadioResponse::Roger
        }
        RadioMessage::CanEnter => unit_can_enter_radio(
            &substrate.occupancy,
            &substrate.entities,
            interner,
            alliances,
            unit,
            sender,
            rules,
        ),
        RadioMessage::WantRide => unit_want_ride(
            &substrate.entities,
            &substrate.voxel_anims,
            interner,
            terrain_objects,
            terrain,
            unit,
            rules,
        ),
        _ => foot_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            unit,
            sender,
            msg,
            rules,
        ),
    }
}

fn unit_hold_still(
    sim: &mut Simulation,
    unit: u64,
    sender: Option<u64>,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let _ = foot_receive(
        sim,
        unit,
        sender,
        RadioMessage::HoldStill,
        payload,
        rules,
        effects,
    );
    let _ = sim.assign_destination_represented(unit, None, rules, effects);
    let _ = sim.assign_target_represented(unit, None, rules, effects);
    let _ = sim.mission_queue_exact(
        unit,
        MissionId::from_known(MissionType::Sleep),
        0,
        sim.session.binary_frame(),
        &LiveReadyInputProvider { rules },
    );
    let Some(entity) = sim.substrate.entities.get_mut(unit) else {
        return RadioResponse::Roger;
    };
    entity.navigation.clear_nav_list();
    if entity.seldom.tether.partner().is_none() || entity.seldom.radio_contacts.slot(0).is_none() {
        if let Some(from) = sender {
            crate::sim::radio::transmit_object_message(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                unit,
                from,
                RadioMessage::Hello,
                RadioPayload::default(),
                rules,
            );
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
            unit,
            RadioMessage::Tether,
            rules,
        );
    }
    RadioResponse::Roger
}

fn unit_want_ride(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    unit: u64,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(entity) = entities.get(unit) else {
        return RadioResponse::None;
    };
    if entity.is_warped_out() {
        return RadioResponse::None;
    }
    let in_tube = entity.low_bridge_tube_state.is_some();
    if let Some(terrain) = resolved_terrain
        && let Ok(coord) = navigation_target_coordinate(
            entities,
            voxel_anims,
            interner,
            terrain_objects,
            resolved_terrain,
            NavTargetRef::object(unit),
            None,
            rules,
        )
    {
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let under_bridge = cells.flags(cells.lookup_world(coord.x, coord.y)) & 0x100 != 0
            && !crate::sim::movement::ground_pose::navigation_should_be_on_bridge(
                &cells,
                coord,
                crate::sim::movement::ground_pose::position_world_coord(&entity.position),
                entity.on_bridge(),
                in_tube,
            )
            .unwrap_or(false);
        if under_bridge {
            return RadioResponse::Negatory;
        }
    }
    if entity.mission.effective() == MissionId::from_known(MissionType::Unload)
        || entity.seldom.tether.partner().is_some()
        || in_tube
    {
        return RadioResponse::Negatory;
    }
    RadioResponse::Roger
}

fn unit_docking(
    sim: &mut Simulation,
    unit: u64,
    from: u64,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some((transport, sender)) = sim
        .substrate
        .entities
        .get(unit)
        .zip(sim.substrate.entities.get(from))
    else {
        return RadioResponse::None;
    };
    let Some((transport_type, sender_type)) = sim
        .object_type(transport.type_ref(), rules)
        .zip(sim.object_type(sender.type_ref(), rules))
    else {
        return RadioResponse::None;
    };
    let moving = crate::sim::movement::motion_query::is_moving(transport) == Some(true);
    if (moving || transport.navigation.nav_com().is_some())
        && transport.mission.current() == MissionId::from_known(MissionType::Move)
    {
        return RadioResponse::Negatory;
    }
    let movement_zone = sender_type.movement_zone;
    let ares = rules.ares_form();
    if transport.seldom.radio_contacts.slot(0) != Some(from) {
        if !transport_has_room(transport, transport_type, sender_type, ares) {
            return RadioResponse::Negatory;
        }
        if transport.seldom.radio_contacts.is_empty() {
            transmit(
                sim,
                unit,
                from,
                RadioMessage::Hello,
                RadioPayload::default(),
                rules,
                effects,
            );
        }
    }
    let Some((transport, sender)) = sim
        .substrate
        .entities
        .get(unit)
        .zip(sim.substrate.entities.get(from))
    else {
        return RadioResponse::None;
    };
    if transport.navigation.nav_com().is_none() {

        let retained_zone = |foot: &crate::sim::game_entity::GameEntity| {
            let (x, y) = foot.navigation.neighbor_state().cell();
            sim.zone_grid
                .as_ref()
                .zip(sim.resolved_terrain.as_ref())
                .and_then(|(zones, terrain)| {
                    zones.get_zone_id_native(terrain, (x as u16, y as u16), movement_zone, false)
                })
        };
        let transport_zone = retained_zone(transport);
        let sender_zone = if sender.category() == EntityCategory::Structure {
            Some(u32::MAX)
        } else {
            retained_zone(sender)
        };

        let on_water = || {
            let at = crate::sim::movement::ground_pose::position_world_coord(&transport.position);
            sim.resolved_terrain.as_ref().is_some_and(|terrain| {
                let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                let cell = cells.lookup(((at.x / 256) as i16, (at.y / 256) as i16));
                cells.land_type(cell)
                    == i32::from(crate::rules::terrain_rules::LandType::Water.as_index())
            })
        };
        if transport_zone != sender_zone || on_water() {
            let _ = sim.assign_destination_represented(
                unit,
                Some(NavTargetRef::object(from)),
                rules,
                effects,
            );
            return RadioResponse::Docking;
        }
    }
    let room =
        sim.substrate.entities.get(unit).is_some_and(|transport| {
            transport_has_room(transport, transport_type, sender_type, ares)
        });
    if transport_type.passengers <= 0 || !room {
        return foot_receive(
            sim,
            unit,
            Some(from),
            RadioMessage::CanDock,
            payload,
            rules,
            effects,
        );
    }
    let _ = foot_receive(
        sim,
        unit,
        Some(from),
        RadioMessage::CanDock,
        payload,
        rules,
        effects,
    );
    let Some(transport) = sim.substrate.entities.get(unit) else {
        return RadioResponse::Roger;
    };
    if crate::sim::movement::motion_query::is_moving(transport) == Some(true)
        || transport.turret_rotation_latch.is_set()
        || transport.seldom.tether.partner().is_some()
    {
        return RadioResponse::Roger;
    }
    if transmit(
        sim,
        unit,
        from,
        RadioMessage::NeedToMove,
        RadioPayload::default(),
        rules,
        effects,
    ) == RadioResponse::Roger
        && transmit(
            sim,
            unit,
            from,
            RadioMessage::MoveToCell,
            RadioPayload {
                target: Some(NavTargetRef::object(unit)),
                ..RadioPayload::default()
            },
            rules,
            effects,
        ) != RadioResponse::Roger
    {
        transmit(
            sim,
            unit,
            from,
            RadioMessage::Break,
            RadioPayload::default(),
            rules,
            effects,
        );
    }
    RadioResponse::Roger
}

pub(crate) fn unit_can_enter_radio(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    unit: u64,
    sender: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    let Some((transport, passenger)) =
        sender.and_then(|sender| entities.get(unit).zip(entities.get(sender)))
    else {
        return RadioResponse::None;
    };
    let Some((transport_type, passenger_type)) = interner
        .object_type(transport.type_ref(), rules)
        .zip(interner.object_type(passenger.type_ref(), rules))
    else {
        return RadioResponse::None;
    };

    let ares = rules.ares_form();
    if ares && transport.driver_killed() {
        return RadioResponse::None;
    }
    if transport_type.passengers == 0
        || !crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            transport.owner(),
            passenger.owner(),
        )
        || transport.is_warped_out()
    {
        return RadioResponse::None;
    }

    let [x, y] = crate::sim::movement::ground_pose::object_center_xy(transport);
    if u16::try_from(x / 256)
        .ok()
        .zip(u16::try_from(y / 256).ok())
        .and_then(|(rx, ry)| {
            occupancy.first_building_on_layer(
                rx,
                ry,
                crate::sim::movement::locomotor::MovementLayer::Ground,
            )
        })
        .is_some()
        || passenger.seldom.mind_control.is_mind_controlled()
        || passenger.parasite.eater().is_some()
        || passenger
            .capture_manager()
            .is_some_and(|manager| manager.has_any())
    {
        return RadioResponse::None;
    }
    if !transport_has_room(transport, transport_type, passenger_type, ares) {
        return RadioResponse::Negatory;
    }

    if ares
        && !transport_type
            .techno_combat()
            .movement()
            .passenger_allowed(passenger_type.category, &passenger_type.id)
    {
        return RadioResponse::Negatory;
    }
    RadioResponse::Roger
}

fn transport_has_room(
    transport: &crate::sim::game_entity::GameEntity,
    transport_type: &crate::rules::object_type::ObjectType,
    sender_type: &crate::rules::object_type::ObjectType,
    ares: bool,
) -> bool {

    if ares && !transport_type.ares_passengers_by_size {
        let heads = transport
            .passenger_role()
            .cargo()
            .map_or(0, |cargo| cargo.count() as i32);
        return heads < transport_type.passengers
            && crate::sim::passenger::PassengerCargo::size_within_limit(
                sender_type.size,
                transport_type.size_limit,
            );
    }
    let occupied = transport
        .passenger_role()
        .cargo()
        .map_or(0, |cargo| cargo.total_size());
    crate::sim::passenger::PassengerCargo::size_fits_transport(
        occupied,
        sender_type.size,
        transport_type.passengers,
        transport_type.size_limit,
    )
}

pub(crate) fn dock_unload_facing(
    entities: &EntityStore,
    interner: &StringInterner,
    unit: u64,
    rules: &RuleSet,
) -> u16 {
    if rules.ares_form()
        && let Some(dock) = entities
            .get(unit)
            .and_then(|entity| entity.seldom.radio_contacts.slot(0))
            .and_then(|dock| entities.get(dock))
            .filter(|dock| dock.category() == EntityCategory::Structure)
        && let Some(object) = interner.object_type(dock.type_ref(), rules)
    {
        return object.building_type_ext().dock_unload_direction();
    }
    DOCK_FACING
}

fn unit_prepare_to_dock(
    sim: &mut Simulation,
    unit: u64,
    sender: Option<u64>,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {

    let _ = foot_receive(
        sim,
        unit,
        sender,
        RadioMessage::PrepareToDock,
        payload,
        rules,
        effects,
    );
    let frame = sim.session.binary_frame();
    let facing = dock_unload_facing(&sim.substrate.entities, &sim.interner, unit, rules);
    let Some(entity) = sim.substrate.entities.get_mut(unit) else {
        return RadioResponse::Roger;
    };

    if !entity.turret_rotation_latch.is_set() && entity.body_facing_current(frame) != facing {
        crate::sim::movement::drive_do_turn(entity, facing, frame);
        return RadioResponse::Roger;
    }
    if crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false) {
        return RadioResponse::Roger;
    }
    let dock = entity
        .seldom
        .radio_contacts
        .slot(0)
        .filter(|_| entity.seldom.tether.partner().is_some())
        .filter(|_| entity.mission.effective() == MissionId::from_known(MissionType::Enter));
    let dock = dock.filter(|&dock| {
        sim.substrate
            .entities
            .get(dock)
            .is_some_and(|contact| contact.category() == EntityCategory::Structure)
    });
    if let Some(dock) = dock {
        transmit(
            sim,
            unit,
            dock,
            RadioMessage::DockNow,
            RadioPayload::default(),
            rules,
            effects,
        );
    }
    RadioResponse::Roger
}

fn unit_run_away(sim: &mut Simulation, unit: u64, rules: &RuleSet, effects: &mut FrameEffects<'_>) {
    let latched_harvester = sim.substrate.entities.get(unit).is_some_and(|entity| {
        entity.miner().is_some_and(|miner| miner.unload_active())
            && sim
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.harvester || object.weeder)
    });
    if !latched_harvester {
        return;
    }
    crate::sim::miner::clear_unload_latch(&mut sim.substrate, unit);
    if let Err(cause) = sim.scatter(
        unit,
        None,
        ScatterFlags::new(true, false),
        rules,
        Some(rules.overlay_registry()),
        effects,
    ) {
        log::debug!("RUN_AWAY unit {unit} did not scatter: {cause}");
    }
    let now = sim.session.binary_frame();
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        unit,
        MissionId::from_known(MissionType::Harvest),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    mission_host_promote(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        unit,
        now,
        rules,
    );
}

struct AircraftHold {
    carryall: bool,
    passengers: i32,
    cargo: i32,
}

impl AircraftHold {
    fn of(
        entity: &crate::sim::game_entity::GameEntity,
        object: Option<&crate::rules::object_type::ObjectType>,
    ) -> Self {
        Self {
            carryall: object.is_some_and(|object| object.carryall),
            passengers: object.map_or(0, |object| object.passengers),
            cargo: entity
                .passenger_role()
                .cargo()
                .map_or(0, |cargo| cargo.count() as i32),
        }
    }
}

fn aircraft_receive(
    sim: &mut Simulation,
    aircraft: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let Some(entity) = sim.substrate.entities.get(aircraft) else {
        return RadioResponse::None;
    };
    if aircraft_refuses_radio(entity) {
        return RadioResponse::None;
    }
    let transport = AircraftHold::of(entity, entity_object_type(&sim.interner, entity, rules));
    match msg {
        RadioMessage::MoveToCell => {
            aircraft_move_here(sim, aircraft, sender, payload, rules, effects)
        }
        RadioMessage::RunAway => {

            let _ = sim.mission_queue_exact(
                aircraft,
                MissionId::from_known(MissionType::Move),
                0,
                sim.session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
            let airfield = aircraft_nearest_friendly_airfield_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                aircraft,
                rules,
            );
            sim.assign_aircraft_destination(aircraft, Some(airfield), rules, effects);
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
                aircraft,
                RadioMessage::Break,
                rules,
            );
            foot_receive(sim, aircraft, sender, msg, payload, rules, effects)
        }
        RadioMessage::CanDock if transport.passengers <= transport.cargo => {
            foot_receive(sim, aircraft, sender, msg, payload, rules, effects)
        }
        RadioMessage::CanDock if transport.passengers > 0 => {
            aircraft_docking(sim, aircraft, sender, payload, rules, effects)
        }
        RadioMessage::DockNow => aircraft_dock_now(sim, aircraft, sender, rules, effects),
        RadioMessage::CanDock => RadioResponse::None,
        _ => foot_receive(sim, aircraft, sender, msg, payload, rules, effects),
    }
}

fn aircraft_object_arms(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    aircraft: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(entity) = substrate.entities.get(aircraft) else {
        return RadioResponse::None;
    };
    if aircraft_refuses_radio(entity) {
        return RadioResponse::None;
    }
    let ammo = entity.ammo().map_or(-1, |ammo| ammo.current());
    let object = entity_object_type(interner, entity, rules);
    let type_ammo = object.map_or(-1, |object| object.ammo);
    let holds_release = AircraftHold::of(entity, object).carryall
        && entity.mission.effective() == MissionId::from_known(MissionType::Move)
        && entity.seldom.tether.partner().is_some()
        && sender.is_some_and(|sender| {
            entity
                .passenger_role()
                .cargo()
                .and_then(|cargo| cargo.passengers().first())
                == Some(&sender)
                || entity.navigation.nav_com() == Some(NavTargetRef::object(sender))
        });
    let target = entity.attack_target.target().is_some();
    match msg {

        RadioMessage::Reload if ammo >= type_ammo / 2 && target => RadioResponse::Roger,

        RadioMessage::QueryReloaded => {
            if !target && ammo == type_ammo {
                RadioResponse::Roger
            } else {
                RadioResponse::Negatory
            }
        }
        RadioMessage::NeedToMove => {

            let _ = foot_object_arms(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                aircraft,
                sender,
                msg,
                rules,
            );
            aircraft_need_to_move(&substrate.entities, interner, aircraft, rules)
        }
        RadioMessage::RequestClearance if holds_release => RadioResponse::Negatory,
        RadioMessage::CanEnter => aircraft_can_enter_radio(
            &substrate.entities,
            interner,
            alliances,
            aircraft,
            sender,
            rules,
        ),
        _ => foot_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            aircraft,
            sender,
            msg,
            rules,
        ),
    }
}

fn aircraft_refuses_radio(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.airstrike_link().is_none()
        && matches!(
            entity.mission.current().known(),
            Some(
                MissionType::Retreat
                    | MissionType::ParadropApproach
                    | MissionType::ParadropOverfly
                    | MissionType::SpyplaneApproach
                    | MissionType::SpyplaneOverfly
            )
        )
}

fn aircraft_can_enter_radio(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    aircraft: u64,
    sender: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    let Some((transport, passenger)) =
        sender.and_then(|sender| entities.get(aircraft).zip(entities.get(sender)))
    else {
        return RadioResponse::None;
    };
    let Some(object) = entity_object_type(interner, transport, rules) else {
        return RadioResponse::None;
    };
    let ares = rules.ares_form();
    if ares && transport.driver_killed() {
        return RadioResponse::None;
    }
    if aircraft_refuses_radio(transport)
        || object.passengers == 0
        || !crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            transport.owner(),
            passenger.owner(),
        )
    {
        return RadioResponse::None;
    }
    let count = transport
        .passenger_role()
        .cargo()
        .map_or(0, |cargo| cargo.count() as i32);
    if count >= object.passengers {
        return RadioResponse::Negatory;
    }
    if ares
        && let Some(from_type) = entity_object_type(interner, passenger, rules)
        && !object
            .techno_combat()
            .movement()
            .passenger_allowed(from_type.category, &from_type.id)
    {
        return RadioResponse::Negatory;
    }
    RadioResponse::Roger
}

fn aircraft_dock_now(
    sim: &mut Simulation,
    aircraft: u64,
    sender: Option<u64>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    if let Some(entity) = sim.substrate.entities.get(aircraft)
        && let Some(object) = entity_object_type(&sim.interner, entity, rules)
        && entity
            .passenger_role()
            .cargo()
            .map_or(0, |cargo| cargo.count() as i32)
            == object.passengers
    {
        let ticks = object.deploy_time_ticks;
        let now = sim.session.binary_frame();
        sim.substrate
            .entities
            .get_mut(aircraft)
            .unwrap()
            .close_door(ticks, now);
    }
    if sender.is_some_and(|sender| {
        is_evacuation_civilian(&sim.substrate.entities, &sim.interner, sender, rules)
    }) {
        sim.assign_target_represented(aircraft, None, rules, effects)
            .expect("civilian evacuation aircraft target");
        sim.assign_aircraft_destination(aircraft, None, rules, effects);
        let _ = sim.mission_queue_exact(
            aircraft,
            MissionId::from_known(MissionType::Retreat),
            0,
            sim.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
    }
    RadioResponse::Code5
}

fn aircraft_docking(
    sim: &mut Simulation,
    aircraft: u64,
    sender: Option<u64>,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let _ = foot_receive(
        sim,
        aircraft,
        sender,
        RadioMessage::CanDock,
        payload,
        rules,
        effects,
    );
    let Some(entity) = sim.substrate.entities.get(aircraft) else {
        return RadioResponse::Roger;
    };
    if crate::sim::movement::motion_query::is_moving(entity) == Some(true) {
        return RadioResponse::Roger;
    }
    let ticks = entity_object_type(&sim.interner, entity, rules)
        .map_or(0, |object| object.deploy_time_ticks);
    let now = sim.session.binary_frame();
    sim.substrate
        .entities
        .get_mut(aircraft)
        .unwrap()
        .open_door(ticks, now);
    let Some(sender) = sender else {
        return RadioResponse::Roger;
    };
    if transmit(
        sim,
        aircraft,
        sender,
        RadioMessage::NeedToMove,
        RadioPayload::default(),
        rules,
        effects,
    ) != RadioResponse::Roger
    {
        return RadioResponse::Roger;
    }
    if transmit(
        sim,
        aircraft,
        sender,
        RadioMessage::MoveToCell,
        RadioPayload {
            target: Some(NavTargetRef::object(aircraft)),
            ..RadioPayload::default()
        },
        rules,
        effects,
    ) != RadioResponse::Roger
    {
        transmit(
            sim,
            aircraft,
            sender,
            RadioMessage::Break,
            RadioPayload::default(),
            rules,
            effects,
        );
    } else if let Some(contact) = sim
        .substrate
        .entities
        .get(aircraft)
        .and_then(|entity| entity.seldom.radio_contacts.slot(0))
    {
        object_deselect(
            &mut sim.substrate.entities,
            &mut sim.lifecycle_outputs,
            contact,
        );
    }
    RadioResponse::Roger
}

fn aircraft_move_here(
    sim: &mut Simulation,
    aircraft: u64,
    sender: Option<u64>,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let _ = foot_receive(
        sim,
        aircraft,
        sender,
        RadioMessage::MoveToCell,
        payload,
        rules,
        effects,
    );
    let dock = payload.target.and_then(|target| match target {
        NavTargetRef::Object { id } => sim
            .substrate
            .entities
            .get(id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .map(|_| id),
        NavTargetRef::Cell { .. } => None,
    });
    let mission = match dock {
        Some(dock) => {
            if crate::sim::radio::transmit_object_message(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                aircraft,
                dock,
                RadioMessage::CanEnter,
                RadioPayload::default(),
                rules,
            ) != RadioResponse::Roger
            {
                return RadioResponse::Negatory;
            }
            MissionType::Enter
        }
        None => MissionType::Move,
    };
    let now = sim.session.binary_frame();
    let _ = mission_queue_exact(
        &sim.substrate.occupancy,
        &mut sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        aircraft,
        MissionId::from_known(mission),
        0,
        now,
        &LiveReadyInputProvider { rules },
    );
    sim.assign_aircraft_destination(aircraft, payload.target, rules, effects);
    let _ = sim.substrate.mission_commence_exact(aircraft, now);
    RadioResponse::Roger
}

fn aircraft_need_to_move(
    entities: &EntityStore,
    interner: &StringInterner,
    aircraft: u64,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(entity) = entities.get(aircraft) else {
        return RadioResponse::None;
    };
    if !crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false) {
        return RadioResponse::Roger;
    }
    let Some(nav_com) = entity.navigation.nav_com() else {
        return RadioResponse::Roger;
    };
    let airport_bound = interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.airport_bound);
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    let own_cell = (location.x / 256, location.y / 256);
    match nav_com {
        NavTargetRef::Cell { rx, ry }
            if airport_bound && (i32::from(rx), i32::from(ry)) == own_cell =>
        {
            RadioResponse::Roger
        }
        _ => RadioResponse::Negatory,
    }
}

fn foot_receive(
    sim: &mut Simulation,
    foot: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    let response = match msg {
        RadioMessage::MoveToCell => {
            let response = foot_move_here(
                &sim.substrate.occupancy,
                &mut sim.substrate.entities,
                &mut sim.substrate.call_follow_ups,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.house_alliances,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                foot,
                payload,
                rules,
            );
            sim.apply_call_follow_ups(rules, effects);
            response
        }
        RadioMessage::RunAway => {
            foot_run_away(sim, foot, rules, effects);
            techno_receive(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &mut sim.fog,
                &sim.house_alliances,
                &mut sim.lifecycle_test_events,
                &mut sim.houses,
                &sim.reveal_viewers,
                &sim.path_grid,
                &sim.resolved_terrain,
                &mut sim.dirty_cells,
                &mut sim.power_states,
                &sim.ares_tunnels,
                &sim.trigger_runtime,
                foot,
                sender,
                msg,
                payload,
                rules,
                effects,
            )
        }

        RadioMessage::RepairTick => {
            if sim
                .substrate
                .entities
                .get(foot)
                .is_some_and(|entity| entity.navigation.nav_com().is_some())
            {
                RadioResponse::Negatory
            } else {
                techno_receive(
                    sim.playfield_bounds(),
                    sim.playfield_size_height(),
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &mut sim.fog,
                    &sim.house_alliances,
                    &mut sim.lifecycle_test_events,
                    &mut sim.houses,
                    &sim.reveal_viewers,
                    &sim.path_grid,
                    &sim.resolved_terrain,
                    &mut sim.dirty_cells,
                    &mut sim.power_states,
                    &sim.ares_tunnels,
                    &sim.trigger_runtime,
                    foot,
                    sender,
                    msg,
                    payload,
                    rules,
                    effects,
                )
            }
        }
        _ => techno_receive(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &mut sim.fog,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &sim.reveal_viewers,
            &sim.path_grid,
            &sim.resolved_terrain,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.ares_tunnels,
            &sim.trigger_runtime,
            foot,
            sender,
            msg,
            payload,
            rules,
            effects,
        ),
    };
    sim.apply_call_follow_ups(rules, effects);
    response
}

fn foot_object_arms(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    foot: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    rules: &RuleSet,
) -> RadioResponse {
    match msg {
        RadioMessage::NeedToMove => foot_need_to_move(&substrate.entities, foot),
        RadioMessage::IsOccupied => {
            foot_is_occupied(&substrate.occupancy, &substrate.entities, foot, sender)
        }

        RadioMessage::IsUnitLinked => RadioResponse::None,
        _ => techno_object_arms(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            foot,
            sender,
            msg,
            rules,
        ),
    }
}

fn foot_move_here(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    foot: u64,
    payload: RadioPayload,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(entity) = entities.get(foot) else {
        return RadioResponse::None;
    };

    let terrain = resolved_terrain;
    let target_cell = payload.target.and_then(|target| match target {
        NavTargetRef::Cell { rx, ry } => Some((i32::from(rx), i32::from(ry))),
        NavTargetRef::Object { id } => {
            let coords =
                crate::sim::movement::ground_pose::object_get_coords(entities.get(id)?, terrain);
            Some((coords.x / 256, coords.y / 256))
        }
    });
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    if target_cell == Some((location.x / 256, location.y / 256)) {
        return RadioResponse::AlreadyThere;
    }
    let now = session.binary_frame();

    if entity.mission.effective() == MissionId::from_known(MissionType::Guard)
        && entity.mission.queued() == MissionId::NONE
    {
        let _ = mission_queue_exact(
            occupancy,
            &mut *entities,
            interner,
            houses,
            resolved_terrain,
            session.binary_frame(),
            foot,
            MissionId::from_known(MissionType::Move),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
    }

    if entities
        .get(foot)
        .is_some_and(|e| e.mission.queued() == MissionId::from_known(MissionType::Enter))
    {
        mission_host_promote(
            occupancy,
            &mut *entities,
            interner,
            houses,
            resolved_terrain,
            session.binary_frame(),
            foot,
            now,
            rules,
        );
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
        resolved_terrain,
        overlays,
        foot,
        payload.target,
        rules,
        false,
    );

    call_follow_ups.push(crate::sim::world::CallFollowUp::MissionTimer {
        id: foot,
        start: now as i32,
        delay: 0,
    });
    RadioResponse::Roger
}

fn foot_run_away(sim: &mut Simulation, foot: u64, rules: &RuleSet, effects: &mut FrameEffects<'_>) {
    let now = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(foot) else {
        return;
    };

    let aimed_at_contact =
        entity.seldom.radio_contacts.slot(0).is_some_and(|contact| {
            entity.navigation.nav_com() == Some(NavTargetRef::object(contact))
        });
    if aimed_at_contact {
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
            foot,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    let mission = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(foot)
            .map_or(MissionId::NONE, |entity| entity.mission.effective())
    };

    if mission(sim) == MissionId::from_known(MissionType::Sleep) {
        let _ = mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            foot,
            MissionId::from_known(MissionType::Guard),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
        mission_host_promote(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            foot,
            now,
            rules,
        );
    }

    if mission(sim) == MissionId::from_known(MissionType::Enter) {
        let _ = mission_queue_exact(
            &sim.substrate.occupancy,
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            foot,
            MissionId::from_known(MissionType::Guard),
            0,
            now,
            &LiveReadyInputProvider { rules },
        );
    }

    if sim.substrate.entities.get(foot).is_some_and(|entity| {
        !entity.turret_rotation_latch.is_set() && entity.navigation.nav_com().is_none()
    }) && let Err(cause) = sim.scatter(
        foot,
        None,
        ScatterFlags::new(true, true),
        rules,
        Some(rules.overlay_registry()),
        effects,
    ) {
        log::debug!("RUN_AWAY foot {foot} did not scatter: {cause}");
    }
}

fn foot_need_to_move(entities: &EntityStore, foot: u64) -> RadioResponse {
    let Some(entity) = entities.get(foot) else {
        return RadioResponse::None;
    };
    if entity.navigation.nav_com().is_some()
        && crate::sim::movement::motion_query::is_moving(entity).unwrap_or(false)
    {
        RadioResponse::Negatory
    } else {
        RadioResponse::Roger
    }
}

fn techno_receive(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    ares_tunnels: &AresTunnels,
    triggers: &TriggerRuntime,
    techno: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    _payload: RadioPayload,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {
    match msg {
        RadioMessage::RepairTick => techno_repair_tick(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            dirty_cells,
            power_states,
            triggers,
            techno,
            rules,
            effects,
        ),
        _ => techno_object_arms(
            &mut *substrate,
            interner,
            alliances,
            &*houses,
            ares_tunnels,
            terrain_objects,
            resolved_terrain.as_ref(),
            session.binary_frame(),
            &mut *lifecycle_test_events,
            techno,
            sender,
            msg,
            rules,
        ),
    }
}

fn techno_object_arms(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    techno: u64,
    sender: Option<u64>,
    msg: RadioMessage,
    rules: &RuleSet,
) -> RadioResponse {
    match msg {
        RadioMessage::Break => techno_over_out(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            techno,
            sender,
            rules,
        ),

        RadioMessage::HoldStill | RadioMessage::TetherBack | RadioMessage::PrepareToDock => {
            if let Some(from) = sender {
                transmit_object_message(
                    substrate,
                    interner,
                    alliances,
                    houses,
                    ares_tunnels,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    lifecycle_test_events,
                    techno,
                    from,
                    RadioMessage::Tether,
                    RadioPayload::default(),
                    rules,
                );
            }
            let _ = radio_receive(
                substrate,
                interner,
                alliances,
                lifecycle_test_events,
                techno,
                sender,
                msg,
            );
            RadioResponse::Roger
        }

        RadioMessage::IsRepairing => {
            let Some((entity, object)) = substrate.entities.get(techno).and_then(|entity| {
                interner
                    .object_type(entity.type_ref(), rules)
                    .map(|object| (entity, object))
            }) else {
                return RadioResponse::None;
            };
            if entity.health.is_full(object.strength) {
                RadioResponse::Negatory
            } else {
                RadioResponse::Roger
            }
        }
        RadioMessage::Tether => techno_tether(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            techno,
            sender,
            rules,
        ),
        RadioMessage::Untether => techno_untether(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            techno,
            sender,
            rules,
        ),

        RadioMessage::RequestClearance => {
            if let Some(from) = sender {
                transmit_object_message(
                    substrate,
                    interner,
                    alliances,
                    houses,
                    ares_tunnels,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    lifecycle_test_events,
                    techno,
                    from,
                    RadioMessage::Untether,
                    RadioPayload::default(),
                    rules,
                );

                transmit_object_message(
                    substrate,
                    interner,
                    alliances,
                    houses,
                    ares_tunnels,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    lifecycle_test_events,
                    techno,
                    from,
                    RadioMessage::Break,
                    RadioPayload::default(),
                    rules,
                )
            } else {

                transmit_object_message_to_contact(
                    substrate,
                    interner,
                    alliances,
                    houses,
                    ares_tunnels,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    lifecycle_test_events,
                    techno,
                    RadioMessage::Untether,
                    rules,
                );
                transmit_object_message_to_contact(
                    substrate,
                    interner,
                    alliances,
                    houses,
                    ares_tunnels,
                    terrain_objects,
                    terrain,
                    binary_frame,
                    lifecycle_test_events,
                    techno,
                    RadioMessage::Break,
                    rules,
                )
            }
        }
        RadioMessage::Reload => techno_reload(interner, substrate, techno, rules),

        RadioMessage::SecondaryLockSet
        | RadioMessage::SecondaryLockClear
        | RadioMessage::DeploySetNav
        | RadioMessage::QueryReloaded => RadioResponse::None,
        _ => radio_receive(
            substrate,
            interner,
            alliances,
            lifecycle_test_events,
            techno,
            sender,
            msg,
        ),
    }
}

fn techno_reload(
    interner: &StringInterner,
    substrate: &mut ObjectSubstrate,
    techno: u64,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(type_ammo) = substrate
        .entities
        .get(techno)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .map(|object| object.ammo)
    else {
        return RadioResponse::None;
    };
    let Some(ammo) = substrate
        .entities
        .get_mut(techno)
        .and_then(|entity| entity.ammo_mut())
    else {
        return RadioResponse::None;
    };
    if ammo.current() == type_ammo {
        return RadioResponse::Negatory;
    }
    ammo.reload_round();
    RadioResponse::Roger
}

fn techno_repair_tick(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    techno: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) -> RadioResponse {

    clear_limpets(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        &substrate.occupancy,
        &mut substrate.entities,
        &mut substrate.discovery_follow_ups,
        interner,
        session,
        &mut *fog,
        alliances,
        &mut *houses,
        reveal_viewers,
        path_grid_slot,
        resolved_terrain.as_ref(),
        &mut *dirty_cells,
        &mut *power_states,
        triggers,
        techno,
        rules,
        effects,
    );
    let Some(entity) = substrate.entities.get(techno) else {
        return RadioResponse::None;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return RadioResponse::None;
    };
    if entity.health.is_full(object.strength) {
        return RadioResponse::Negatory;
    }
    let strength = object.strength;

    let (cost, heal) = if entity.category() == EntityCategory::Infantry {
        (0, rules.general.infantry_repair_step)
    } else {
        (
            crate::sim::production::repair_step_cost(rules, object),
            rules.general.repair_step,
        )
    };
    let heal = heal.max(1);
    let owner = entity.owner();
    if crate::sim::credit_income::available_money(&*houses, owner) < cost {
        return RadioResponse::InsufficientFunds;
    }
    if cost != 0 {
        crate::sim::credit_income::spend_money(&mut *houses, owner, cost);
    }
    let Some(entity) = substrate.entities.get_mut(techno) else {
        return RadioResponse::None;
    };
    entity.health.heal(heal);
    entity.estimated_health.add_repair(heal);
    let eater = entity.parasite.eater();
    if let Some(eater) = eater {
        crate::sim::combat::parasite::parasite_force_release(
            &mut substrate.entities,
            &mut substrate.call_follow_ups,
            session.binary_frame(),
            eater,
            crate::sim::combat::parasite::FORCED_RELEASE_SUPPRESSION_FRAMES,
        );
    }

    Simulation::retire_damage_smoke_after_self_heal(
        interner,
        &mut *substrate,
        resolved_terrain,
        techno,
        rules,
    );
    let Some(entity) = substrate.entities.get_mut(techno) else {
        return RadioResponse::None;
    };
    if entity.health.is_full(strength) {
        entity.health.set(strength);
        entity.estimated_health.reset(strength);
        RadioResponse::RepairComplete
    } else {
        RadioResponse::Roger
    }
}

fn techno_over_out(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    techno: u64,
    sender: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    if let Some(from) = sender {
        #[cfg(any(test, feature = "test-support"))]
        super::record_test_event(super::RadioTestEvent::ReceiverClassEffect {
            receiver_sid: techno,
            sender_sid: from,
        });
        #[cfg(any(test, feature = "test-support"))]
        trace_lifecycle_for_test(
            lifecycle_test_events,
            LifecycleTestEvent::BreakReceiverClassEffect { target: techno },
        );
        let tethered = |id: u64| {
            substrate
                .entities
                .get(id)
                .is_some_and(|e| e.seldom.tether.partner().is_some())
        };
        if tethered(techno) && tethered(from) {
            transmit_object_message(
                substrate,
                interner,
                alliances,
                houses,
                ares_tunnels,
                terrain_objects,
                terrain,
                binary_frame,
                lifecycle_test_events,
                techno,
                from,
                RadioMessage::Untether,
                RadioPayload::default(),
                rules,
            );
        }
    }
    let _ = radio_receive(
        substrate,
        interner,
        alliances,
        lifecycle_test_events,
        techno,
        sender,
        RadioMessage::Break,
    );
    RadioResponse::Roger
}

fn techno_tether(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    techno: u64,
    sender: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(from) = sender else {
        return RadioResponse::None;
    };
    let Some(entity) = substrate.entities.get(techno) else {
        return RadioResponse::None;
    };
    let airport_bound = entity.category() == EntityCategory::Aircraft
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.airport_bound);
    if airport_bound || entity.seldom.tether.partner().is_some() {
        return radio_receive(
            substrate,
            interner,
            alliances,
            lifecycle_test_events,
            techno,
            sender,
            RadioMessage::Tether,
        );
    }
    if let Some(entity) = substrate.entities.get_mut(techno) {
        entity.seldom.tether.attach(from);
    }
    transmit_object_message(
        substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        lifecycle_test_events,
        techno,
        from,
        RadioMessage::Tether,
        RadioPayload::default(),
        rules,
    );
    RadioResponse::Roger
}

fn techno_untether(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    lifecycle_test_events: &mut LifecycleTestEvents,
    techno: u64,
    sender: Option<u64>,
    rules: &RuleSet,
) -> RadioResponse {
    let Some(entity) = substrate.entities.get_mut(techno) else {
        return RadioResponse::None;
    };
    if entity.seldom.tether.partner().is_none() {
        return radio_receive(
            substrate,
            interner,
            alliances,
            lifecycle_test_events,
            techno,
            sender,
            RadioMessage::Untether,
        );
    }
    entity.seldom.tether.release();
    if let Some(from) = sender {
        transmit_object_message(
            substrate,
            interner,
            alliances,
            houses,
            ares_tunnels,
            terrain_objects,
            terrain,
            binary_frame,
            lifecycle_test_events,
            techno,
            from,
            RadioMessage::Untether,
            RadioPayload::default(),
            rules,
        );
    }
    RadioResponse::Roger
}

fn radio_receive(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver: u64,
    sender: Option<u64>,
    msg: RadioMessage,
) -> RadioResponse {
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = lifecycle_test_events;
    match msg {
        RadioMessage::Hello => radio_hello(interner, alliances, &mut *substrate, receiver, sender),

        RadioMessage::Break => {
            let Some(from) = sender else {
                return RadioResponse::None;
            };
            let removed = substrate
                .entities
                .get_mut(receiver)
                .and_then(|entity| entity.seldom.radio_contacts.remove(from))
                .is_some();
            #[cfg(any(test, feature = "test-support"))]
            super::record_test_event(super::RadioTestEvent::ReceiverCommonCleared {
                receiver_sid: receiver,
                sender_sid: from,
            });
            #[cfg(any(test, feature = "test-support"))]
            trace_lifecycle_for_test(
                &mut *lifecycle_test_events,
                LifecycleTestEvent::BreakReceiverCleared { target: receiver },
            );
            if removed {
                RadioResponse::Roger
            } else {
                RadioResponse::None
            }
        }
        _ => RadioResponse::None,
    }
}

fn radio_anim_stop(
    substrate: &ObjectSubstrate,
    receiver: u64,
    sender: Option<u64>,
) -> RadioResponse {
    #[cfg(any(test, feature = "test-support"))]
    let sender_state = sender
        .and_then(|id| substrate.entities.get(id))
        .map(|entity| {
            (
                entity.lifecycle.cell_marked(),
                substrate.occupancy.contains_entity(
                    entity.position.rx(),
                    entity.position.ry(),
                    entity.stable_id(),
                ),
            )
        });
    #[cfg(not(any(test, feature = "test-support")))]
    let _ = sender;
    let accepted = Simulation::mark_entity_refresh(substrate, receiver);
    #[cfg(any(test, feature = "test-support"))]
    super::record_test_event(super::RadioTestEvent::ObjectMarkRefresh {
        receiver_sid: receiver,
        sender_sid: sender,
        sender_cell_marked: sender_state.map(|state| state.0),
        sender_cell_listed: sender_state.map(|state| state.1),
        accepted,
    });
    let _ = accepted;
    RadioResponse::Roger
}

fn radio_hello(
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    substrate: &mut ObjectSubstrate,
    receiver: u64,
    sender: Option<u64>,
) -> RadioResponse {
    let Some(from) = sender else {
        return RadioResponse::None;
    };
    let (Some(this), Some(other)) = (
        substrate.entities.get(receiver),
        substrate.entities.get(from),
    ) else {
        return RadioResponse::None;
    };
    if this.health.current() == 0 {
        return RadioResponse::None;
    }
    let ally = |asker, other| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(house_alliances),
            interner,
            asker,
            other,
        )
    };
    if !ally(other.owner(), this.owner()) || !ally(this.owner(), other.owner()) {
        return RadioResponse::Negatory;
    }
    let Some(this) = substrate.entities.get_mut(receiver) else {
        return RadioResponse::None;
    };
    let note = this.note_names();
    match this.seldom.radio_contacts.admit(from, note) {
        Some(_) => RadioResponse::Roger,
        None => RadioResponse::Negatory,
    }
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "receive_tests.rs"]
mod tests;
