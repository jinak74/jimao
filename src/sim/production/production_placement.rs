use crate::map::entities::EntityCategory;
use crate::map::houses::is_allied_with;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::CommandRefusal;
use crate::sim::intern::{InternKey, InternedId};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;

use super::production_tech::{
    producer_candidates_for_owner_category, production_category_for_object,
};
use super::production_types::*;
use super::wall_placement;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::ares_firestorm::ares_firestorm_placement_shadow;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_upgrades::can_install_building_upgrade;
use crate::sim::cell_rect::PlayfieldBounds;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::debug_flags_for;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::slave_manager::slave_manager_hand_off;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::building_upgrade_host_at;
use crate::sim::world::cell_objects;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::owner_is_human;
use crate::sim::world::terrain_cell_level;

pub fn placement_preview_for_owner_with_overlays(
    sim: &Simulation,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<BuildingPlacementPreview> {
    let obj = rules.object(type_id)?;
    let (width, height) = obj.foundation.dimensions();

    let native_cells = sim
        .resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    let evaluation = evaluate_building_placement(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.production,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.house_alliances,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        rules,
        owner,
        type_id,
        rx,
        ry,
        overlay_registry,
        native_cells.as_ref(),
    );
    let mut reason = evaluation.reason;

    let in_build_area = evaluation.in_build_area;
    let owner_id = sim.interner.get(owner);
    let wall_overlay_id = overlay_registry.and_then(|registry| {
        obj.wall
            .then(|| wall_placement::linked_overlay_id(obj, registry))
            .flatten()
    });

    let mut cells = Vec::with_capacity(usize::from(width) * usize::from(height));

    let all_unshrouded = sim.session.current_house().is_none_or(|viewer| {
        native_cells.as_ref().is_none_or(|query| {
            (0..width).all(|dx| {
                (0..height).all(|dy| {
                    !crate::sim::vision::cell_is_shrouded(
                        &sim.fog,
                        query,
                        viewer,
                        (rx.wrapping_add(dx), ry.wrapping_add(dy)),
                    )
                })
            })
        })
    });
    if let Some(query) = native_cells.as_ref() {
        for (dx, dy) in obj.foundation.cell_offsets() {
            let cx = rx.wrapping_add_signed(dx);
            let cy = ry.wrapping_add_signed(dy);
            let (level, slope) = query.ground_fields(query.lookup((cx as i16, cy as i16)));

            let unshrouded = sim.session.current_house().is_none_or(|viewer| {
                !crate::sim::vision::cell_is_shrouded(&sim.fog, query, viewer, (cx, cy))
            });
            let upgrade = obj.building_upgrade().host().is_some();
            let clear = if upgrade {

                owner_id.is_some_and(|owner| {
                    building_upgrade_host_at(
                        &sim.substrate.occupancy,
                        &sim.substrate.entities,
                        &sim.terrain_objects,
                        (cx, cy),
                        true,
                    )
                    .is_some_and(|host| {
                        can_install_building_upgrade(
                            &sim.substrate.entities,
                            &sim.interner,
                            host,
                            obj,
                            owner,
                            rules,
                        )
                    })
                })
            } else {
                (!obj.wall || wall_overlay_id.is_some())
                    && crate::sim::build_site::is_clear_to_build(
                        sim.playfield_bounds(),
                        sim.object_placement_scope_depth(),
                        &sim.substrate.occupancy,
                        &sim.substrate.raw_cell_occupation,
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.terrain_objects,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.houses,
                        sim.resolved_terrain.as_ref(),
                        sim.overlay_grid.as_ref(),
                        rules,
                        overlay_registry,
                        query.lookup((cx as i16, cy as i16)),
                        crate::sim::build_site::building_speed_type(obj),
                        Some(obj),
                        owner_id,
                        Some(query),
                        None,
                    )
            };
            cells.push(BuildingPlacementCell {
                coord: (cx, cy),
                valid: (upgrade || in_build_area) && unshrouded && clear,
                level: level as i8,
                slope,
            });
        }
    }

    let local_owner =
        sim.session.current_house().is_some() && sim.session.current_house() == owner_id;
    let replaces_tile = sim
        .resolved_terrain
        .as_ref()
        .is_some_and(|terrain| crate::sim::build_site::resolved_to_tile(terrain, obj));
    let foundation_visible = !local_owner || all_unshrouded || replaces_tile;
    if !foundation_visible && reason.is_none() {
        reason = Some(BuildingPlacementError::BlockedTerrain);
    }

    let firestorm_shadow: Option<Vec<(u16, u16)>> = if rules.ares_form() {
        (!obj.laser_fence_post && obj.building_type_ext().is_linkable())
            .then(|| owner_id.zip(native_cells.as_ref()))
            .flatten()
            .map(|(owner_id, query)| {
                ares_firestorm_placement_shadow(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    obj,
                    (rx, ry),
                    owner_id,
                    rules,
                    overlay_registry,
                    query,
                )
            })
    } else {
        None
    };
    let wall_coords = if let Some(cells) = firestorm_shadow {
        cells
    } else {
        match (owner_id, wall_overlay_id, overlay_registry) {
            (Some(owner_id), Some(overlay_id), Some(registry)) if obj.wall => {
                wall_placement::autofill_cells(
                    sim.playfield_bounds(),
                    sim.object_placement_scope_depth(),
                    &sim.substrate.occupancy,
                    &sim.substrate.raw_cell_occupation,
                    &sim.substrate.entities,
                    &sim.interner,
                    &sim.terrain_objects,
                    &sim.session,
                    &sim.debug_tools,
                    &sim.houses,
                    sim.resolved_terrain.as_ref(),
                    sim.overlay_grid.as_ref(),
                    rules,
                    registry,
                    obj,
                    (rx, ry),
                    owner_id,
                    overlay_id,
                    native_cells.as_ref(),
                )
            }
            _ => Vec::new(),
        }
    };

    let wall_autofill_cells = native_cells.as_ref().map_or_else(Vec::new, |query| {
        wall_coords
            .into_iter()
            .map(|coord| {
                let (level, slope) =
                    query.ground_fields(query.lookup((coord.0 as i16, coord.1 as i16)));
                BuildingPlacementCell {
                    coord,
                    valid: reason.is_none(),
                    level: level as i8,
                    slope,
                }
            })
            .collect()
    });
    Some(BuildingPlacementPreview {
        rx,
        ry,
        width,
        height,
        valid: reason.is_none(),
        in_build_area,
        foundation_visible,
        reason,
        cells,
        wall_autofill_cells,
    })
}

pub(crate) fn cycle_active_producer_for_owner_category<'k>(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &mut ProductionState,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &mut Houses,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    category: ProductionCategory,
) -> bool {
    let candidates = producer_candidates_for_owner_category(
        entities,
        rules,
        interner.key_name(owner.into()),
        category,
        true,
        interner,
    );
    if candidates.is_empty() {
        return false;
    }

    let next_sid = match candidates
        .iter()
        .position(|candidate| production.is_primary_factory(candidate.0))
    {
        Some(index) => candidates[(index + 1) % candidates.len()].0,
        None => candidates[0].0,
    };

    production.is_primary_factory(next_sid)
        || super::can_build::toggle_factory_primary(
            playfield_bounds,
            entities,
            interner,
            production,
            session,
            sounds,
            houses,
            rules,
            next_sid,
        )
}

pub(crate) fn place_production_with_overlays<'k>(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: impl Into<InternKey<'k>>,
    request: ProductionPlacement<'_>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Result<(), CommandRefusal> {
    let owner = owner.into();

    let (category, cell, selection) = match request {
        ProductionPlacement::Building { type_id, cell } => {
            let Some(object) = sim.interner.key_object_type(type_id, rules) else {
                return Err(CommandRefusal::Other);
            };
            if object.category != ObjectCategory::Building {
                return Err(CommandRefusal::Other);
            }
            let Some(mut selection) = super::ProductionSelection::for_type(rules, object) else {
                return Err(CommandRefusal::Other);
            };
            selection.rtti = selection.object_rtti();
            (
                production_category_for_object(object),
                cell,
                Some(selection),
            )
        }
        ProductionPlacement::Mobile { category } => (category, (u16::MAX, u16::MAX), None),
        ProductionPlacement::Selected { selection, cell } => {
            let Some(category) = selection.category(rules) else {
                return Err(CommandRefusal::Other);
            };
            (category, cell, Some(selection))
        }
    };
    let Some(owner_id) = sim.interner.key_id(owner) else {
        return Err(CommandRefusal::Other);
    };
    let Some(complete) = sim
        .production
        .factories()
        .view(owner_id, category)
        .and_then(|factory| factory.complete_object())
    else {
        return Err(CommandRefusal::NotReady);
    };
    let type_id = complete.type_id;

    let (rx, ry) = if matches!(cell, (0, 0) | (u16::MAX, u16::MAX)) {
        use crate::sim::ai_base_building::BuildingExit;

        let cancellation = selection.map_or(
            super::ProductionCancellation::Category(category),
            super::ProductionCancellation::Selected,
        );
        let Some(owner_id) = sim.interner.key_id(owner) else {
            return Err(CommandRefusal::Other);
        };
        let Some(object) = sim
            .production
            .factories()
            .view(owner_id, category)
            .and_then(|factory| factory.complete_object())
        else {
            return Err(CommandRefusal::NotReady);
        };
        let product_type_id = object.type_id;
        let Some(entity_id) = object.entity_id else {
            return Err(CommandRefusal::Other);
        };
        let Some(obj) = sim
            .substrate
            .entities
            .get(entity_id)
            .and_then(|entity| entity_object_type(&sim.interner, entity, rules))
        else {
            return Err(CommandRefusal::Other);
        };
        let is_building = obj.category == ObjectCategory::Building;

        let producer = super::object_find_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.production,
            &sim.session,
            &sim.debug_tools,
            &sim.houses,
            &sim.trigger_runtime,
            rules,
            entity_id,
            false,
            true,
        )
        .or_else(|| {
            (obj.category == ObjectCategory::Aircraft)
                .then(|| {
                    super::object_find_factory(
                        &sim.substrate.entities,
                        &sim.interner,
                        &sim.type_tech_levels,
                        &sim.production,
                        &sim.session,
                        &sim.debug_tools,
                        &sim.houses,
                        &sim.trigger_runtime,
                        rules,
                        entity_id,
                        true,
                        true,
                    )
                })
                .flatten()
        });
        let Some(producer) = producer else {
            return Err(CommandRefusal::CannotPlace);
        };
        let exit = super::production_queue::exit_produced_object(
            sim,
            rules,
            producer,
            entity_id,
            (0, 0),
            overlay_registry,
            effects,
        );
        let accepted = exit == BuildingExit::Placed
            || exit == BuildingExit::TryLater
                && sim
                    .production
                    .factories()
                    .building_factory(producer)
                    .is_some();

        if accepted {

            if owner_is_human(&sim.session, &sim.houses, owner_id)
                && let Some(factory_entity) = sim.substrate.entities.get(producer)
            {
                let coords = crate::sim::movement::ground_pose::object_get_coords(
                    factory_entity,
                    sim.resolved_terrain.as_ref(),
                );
                sim.sound_events
                    .emit(crate::sim::world::SimSoundEvent::UnitComplete {
                        owner: owner_id,
                        type_id: product_type_id,
                        radar: crate::sim::radar::RadarEventRequest::new(
                            crate::sim::radar::RadarEventType::UnitReady,
                            crate::util::lepton::lepton_to_cell_packed(coords.x) as u16,
                            crate::util::lepton::lepton_to_cell_packed(coords.y) as u16,
                        ),
                    });
            }
            super::factory_lifecycle::release_delivered_mobile(
                sim,
                rules,
                owner_id,
                category,
                cancellation,
                effects,
            );
        } else if is_building {

            return Err(CommandRefusal::CannotPlace);
        } else {

            super::factory_lifecycle::refund_failed_delivery(
                sim,
                rules,
                owner_id,
                cancellation,
                effects,
            );
        }
        return CommandRefusal::CannotPlace.unless(accepted);
    } else {
        cell
    };
    let Some(obj) =
        sim.interner
            .object_type_in_category(type_id, category.object_category(), rules)
    else {
        return Err(CommandRefusal::Other);
    };
    if obj.category != ObjectCategory::Building {
        return Err(CommandRefusal::Other);
    }

    let type_interned = type_id;

    let Some(held) = super::factory_lifecycle::ready_object(
        &sim.substrate.entities,
        &sim.production,
        owner_id,
        category,
        type_interned,
    ) else {
        return Err(CommandRefusal::NotReady);
    };

    let Some(yard) = super::object_find_factory(
        &sim.substrate.entities,
        &sim.interner,
        &sim.type_tech_levels,
        &sim.production,
        &sim.session,
        &sim.debug_tools,
        &sim.houses,
        &sim.trigger_runtime,
        rules,
        held.entity_id(),
        false,
        false,
    ) else {
        return Err(CommandRefusal::CannotPlace);
    };
    crate::sim::radio::transmit(
        sim,
        yard,
        held.entity_id(),
        crate::sim::radio::RadioMessage::Hello,
        crate::sim::radio::RadioPayload::default(),
        rules,
        effects,
    );
    let new_sid = if obj.wall {
        if evaluate_resolved_building_placement(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
            sim.interner.key_name(owner),
            Some(obj),
            rx,
            ry,
            overlay_registry,
            None,
        )
        .reason
        .is_some()
        {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        }
        let Some(registry) = overlay_registry else {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        };

        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                held.entity_id(),
                crate::sim::components::DriveCoord {
                    x: i32::from(rx) * 256 + 128,
                    y: i32::from(ry) * 256 + 128,
                    z: 0,
                },
                0,
                crate::sim::world::PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                effects,
            )
            .is_none()
        {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        }
        wall_placement::autofill_walls(sim, rules, registry, obj, (rx, ry), owner_id, effects);

        held.entity_id()
    } else {
        let foundation = &obj.foundation;
        let z: u8 = terrain_cell_level(sim.resolved_terrain.as_ref(), rx, ry).unwrap_or(0);
        log::info!(
            "Placing building {} at ({},{}) z={} foundation={}",
            sim.interner.resolve(type_id),
            rx,
            ry,
            z,
            foundation,
        );

        if evaluate_resolved_building_placement(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
            sim.interner.key_name(owner),
            Some(obj),
            rx,
            ry,
            overlay_registry,
            None,
        )
        .reason
        .is_some()
        {
            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        }
        let Some(new_sid) = sim.reveal_constructed_object_at_height(
            held.entity_id(),
            rx,
            ry,
            0,
            z,
            crate::sim::world::PlacementEvidence::EvaluateMark,
            rules,
            effects,
        ) else {

            failed_building_unlimbo(
                &mut sim.substrate,
                &sim.interner,
                &sim.terrain_objects,
                &sim.house_alliances,
                &mut sim.lifecycle_outputs,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                &sim.ares_tunnels,
                sim.session.binary_frame(),
                rules,
                owner_id,
                yard,
            );
            return Err(CommandRefusal::CannotPlace);
        };

        if let Some(ge) = sim.substrate.entities.get(new_sid) {
            let (fw, fh) = foundation.dimensions();

            let screen = crate::util::lepton::lepton_to_screen(
                ge.position.rx(),
                ge.position.ry(),
                ge.position.sub_x(),
                ge.position.sub_y(),
                ge.position.z(),
            );
            log::info!(
                "  → spawned sid={} screen=({:.0},{:.0}) foundation_cells: ({},{})..({},{})",
                new_sid,
                screen.0,
                screen.1,
                rx,
                ry,
                rx + fw - 1,
                ry + fh - 1,
            );
        }

        new_sid
    };

    slave_manager_hand_off(&mut sim.substrate, new_sid);
    sim.apply_call_follow_ups(rules, effects);

    if rules.ares_form() {
        sim.ares_build_lines(
            new_sid,
            (rx, ry),
            owner_id,
            rules,
            overlay_registry,
            effects,
        );
    }
    held.complete_placement(&mut sim.production, &sim.session);
    crate::sim::radio::transmit(
        sim,
        new_sid,
        yard,
        crate::sim::radio::RadioMessage::DockArrived,
        crate::sim::radio::RadioPayload::default(),
        rules,
        effects,
    );
    held.abandon_after_placement(
        sim,
        rules,
        selection.expect("tactical PLACE has a selector"),
        effects,
    );

    sim.sound_events
        .emit(crate::sim::world::SimSoundEvent::BuildingPlaced {
            owner: owner_id,
            building_type: type_interned,
        });
    sim.lifecycle_outputs
        .emit(crate::sim::world::LifecycleOutput::BuildingPlacementSucceeded { owner: owner_id });
    crate::sim::radio::transmit_to_contact(
        sim,
        yard,
        crate::sim::radio::RadioMessage::Break,
        rules,
        effects,
    );

    let object = super::factory_lifecycle::BuiltObject::capture(&sim.substrate.entities, new_sid);
    super::factory_lifecycle::record_last_built(
        &sim.interner,
        &mut sim.sound_events,
        &mut sim.houses,
        rules,
        owner_id,
        object,
    );

    Ok(())
}

fn failed_building_unlimbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    lifecycle_outputs: &mut FrameChannel<crate::sim::world::lifecycle::LifecycleOutput>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    yard: u64,
) {
    sounds.emit(crate::sim::world::SimSoundEvent::CannotDeployHere { owner });
    lifecycle_outputs.emit(crate::sim::world::LifecycleOutput::BuildingPlacementRetry { owner });
    crate::sim::radio::transmit_object_message_to_contact(
        &mut *substrate,
        interner,
        alliances,
        houses,
        ares_tunnels,
        terrain_objects,
        terrain,
        binary_frame,
        &mut *lifecycle_test_events,
        yard,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
}

struct BuildingPlacementEvaluation {
    reason: Option<BuildingPlacementError>,
    in_build_area: bool,
}

fn evaluate_building_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: &str,
    type_id: &str,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
    native_cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> BuildingPlacementEvaluation {
    evaluate_resolved_building_placement(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        production,
        terrain_objects,
        session,
        debug_tools,
        alliances,
        houses,
        terrain,
        overlays,
        rules,
        owner,
        rules.object(type_id),
        rx,
        ry,
        overlay_registry,
        native_cells,
    )
}

fn evaluate_resolved_building_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: &str,
    obj: Option<&crate::rules::object_type::ObjectType>,
    rx: u16,
    ry: u16,
    overlay_registry: Option<&OverlayTypeRegistry>,
    native_cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> BuildingPlacementEvaluation {

    let upgrade_host = obj.zip(interner.get(owner)).is_some_and(|(obj, owner)| {
        obj.building_upgrade().host().is_some()
            && building_upgrade_host_at(occupancy, entities, terrain_objects, (rx, ry), true)
                .is_some_and(|host| {
                    can_install_building_upgrade(entities, interner, host, obj, owner, rules)
                })
    });
    let in_build_area = upgrade_host
        || obj.is_some_and(|obj| {
            is_within_build_area(
                occupancy,
                entities,
                interner,
                session,
                debug_tools,
                alliances,
                houses,
                rules,
                owner,
                obj,
                rx,
                ry,
            )
        });
    let reason = (|| {
        let Some(obj) = obj else {
            return Err(BuildingPlacementError::NotBuilding);
        };
        if obj.category != ObjectCategory::Building {
            return Err(BuildingPlacementError::NotBuilding);
        }
        let owner_id = interner.get(owner);
        let ready = owner_id
            .zip(interner.get(&obj.id))
            .is_some_and(|(owner_id, type_id)| {
                let category = production_category_for_object(obj);
                super::factory_lifecycle::ready_object(
                    entities, production, owner_id, category, type_id,
                )
                .is_some()
            });
        if !ready {
            return Err(BuildingPlacementError::NotReady);
        }
        if upgrade_host {
            return Ok(());
        }
        if obj.wall
            && overlay_registry
                .and_then(|registry| wall_placement::linked_overlay_id(obj, registry))
                .is_none()
        {
            return Err(BuildingPlacementError::BlockedTerrain);
        }

        if !crate::sim::build_site::can_place_building_at(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            terrain,
            overlays,
            rules,
            overlay_registry,
            obj,
            (rx as i16, ry as i16),
            owner_id,
            native_cells,
            None,
        ) {

            let overlaps_structure = obj.foundation.cell_offsets().into_iter().any(|(dx, dy)| {
                cell_objects(
                    occupancy,
                    terrain_objects,
                    (rx.wrapping_add(dx as u16), ry.wrapping_add(dy as u16)),
                    MovementLayer::Ground,
                )
                .any(|member| {
                    matches!(member, crate::sim::occupancy::CellObjectMember::Entity(id)
                    if entities.get(id).is_some_and(|e| {
                        e.category() == EntityCategory::Structure
                    }))
                })
            });
            return Err(if overlaps_structure {
                BuildingPlacementError::OverlapsStructure
            } else {
                BuildingPlacementError::BlockedTerrain
            });
        }

        if in_build_area {
            Ok(())
        } else {
            Err(BuildingPlacementError::OutOfBuildArea)
        }
    })()
    .err();
    BuildingPlacementEvaluation {
        reason,
        in_build_area,
    }
}

impl Simulation {

    pub fn is_within_build_area(
        &self,
        rules: &RuleSet,
        owner: &str,
        obj: &ObjectType,
        rx: u16,
        ry: u16,
    ) -> bool {
        is_within_build_area(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.debug_tools,
            &self.house_alliances,
            &self.houses,
            rules,
            owner,
            obj,
            rx,
            ry,
        )
    }
}

pub fn is_within_build_area(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    rules: &RuleSet,
    owner: &str,
    obj: &ObjectType,
    rx: u16,
    ry: u16,
) -> bool {
    #[cfg(not(feature = "debug-tools"))]
    let _ = houses;
    #[cfg(not(feature = "debug-tools"))]
    let _ = debug_tools;
    #[cfg(feature = "debug-tools")]
    if interner
        .get(owner)
        .is_some_and(|id| debug_flags_for(session, debug_tools, houses, id).build_anywhere)
    {
        return true;
    }
    let (width, height) = obj.foundation.dimensions();
    let placed_adjacent = obj.adjacent;
    if placed_adjacent < 0 {
        return false;
    }
    let ares = rules.ares_form();
    // Only structures provide base space; walk the building registry instead of the full store.
    for index in 0..entities.building_registry_len() {
        let Some(id) = entities.building_registry_at(index) else {
            continue;
        };
        let Some(e) = entities.get(id) else {
            continue;
        };

        if e.death.is_dying() || e.lifecycle.in_limbo() {
            continue;
        }
        if !ares && !e.unit_delivery_provides_base_space() {
            continue;
        }
        let provider_owner = interner.resolve(e.owner());
        let Some(existing) = entity_object_type(interner, e, rules) else {
            continue;
        };

        if ares {
            let own = provider_owner.eq_ignore_ascii_case(owner);
            if own && e.unit_delivery_provides_base_space() {
                if !existing.base_normal {
                    continue;
                }
            } else if !(session.game_options().build_off_ally
                && existing.eligibile_for_ally_building
                && (own || is_allied_with(alliances.as_map(), provider_owner, owner)))
            {
                continue;
            }
        } else if provider_owner.eq_ignore_ascii_case(owner) {

            if !existing.base_normal {
                continue;
            }
        } else if !(session.game_options().build_off_ally
            && existing.eligibile_for_ally_building

            && is_allied_with(alliances.as_map(), provider_owner, owner))
        {
            continue;
        }

        if crate::sim::occupancy::entity_occupancy_cells(e)
            .into_iter()
            .any(|cell| {
                cell_in_build_area_ring((rx, ry, width, height), cell, placed_adjacent)
                    && occupancy.first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
                        == Some(e.stable_id())
            })
        {
            return true;
        }
    }
    false
}

pub fn build_area_reach_cells(obj: &ObjectType) -> i32 {
    let (width, height) = obj.foundation.dimensions();
    let span = i32::from(width.max(height)).saturating_sub(1);
    obj.adjacent.saturating_add(1).saturating_add(span)
}

fn cell_in_build_area_ring(
    placed: (u16, u16, u16, u16),
    provider_cell: (u16, u16),
    adjacent: i32,
) -> bool {
    let (placed_rx, placed_ry, placed_width, placed_height) = placed;
    let expansion = adjacent.saturating_add(1);
    let placed_min_x = i32::from(placed_rx);
    let placed_min_y = i32::from(placed_ry);
    let placed_max_x = i32::from(placed_rx) + i32::from(placed_width) - 1;
    let placed_max_y = i32::from(placed_ry) + i32::from(placed_height) - 1;
    let min_x = placed_min_x - expansion;
    let min_y = placed_min_y - expansion;
    let max_x = placed_max_x + expansion;
    let max_y = placed_max_y + expansion;
    let (x, y) = (i32::from(provider_cell.0), i32::from(provider_cell.1));
    (min_x..=max_x).contains(&x)
        && (min_y..=max_y).contains(&y)
        && !((placed_min_x..=placed_max_x).contains(&x)
            && (placed_min_y..=placed_max_y).contains(&y))
}
