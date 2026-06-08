use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::clear_building_damage_fire_slots;
use crate::sim::ares_tiberium_storage::ares_sale_storage_payout;
use crate::sim::ares_transports::ares_kick_out_hospital_armory;
use crate::sim::combat::gattling::gattling_stop_sale_loop;
use crate::sim::combat::{KillCallback, KillSource};
use crate::sim::components::BuildingDown;
use crate::sim::crew_survival::building_survivor_count;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::construction_yard_redeploy_core_gate;
use crate::sim::world::deploy_voice_request;
use crate::sim::world::house_is_human_player;
use crate::sim::world::owner_is_human;
use crate::sim::world::{SimSoundEvent, Simulation, UninitContext};

#[cfg(all(test, tests_sim_production))]
#[path = "pack_voice_tests.rs"]
mod pack_voice_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "building_upgrade_sale_tests.rs"]
mod building_upgrade_sale_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "captured_building_sale_tests.rs"]
mod captured_building_sale_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "building_sale_trigger_tests.rs"]
mod building_sale_trigger_tests;

#[cfg(all(test, tests_sim_production))]
#[path = "unit_sale_tests.rs"]
mod unit_sale_tests;

pub(crate) fn type_refund(
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    house: &crate::sim::house_state::HouseState,
    factors: &crate::rules::ruleset::HouseCostFactors,
    policy: RulePolicy,
    full: bool,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF32Bits};

    let pct = if full {
        NativeF32Bits::ONE
    } else {
        X87::store_f32_masked_chop(X87::load_f64(rules.general.refund_percent))
    };
    let slot = object.factor_slot();
    let m1 = factors.country[slot];

    let m2 = if rules.ares_form() {
        factors.ares_factory_plant(slot, object.ares_production().factory_plant_multiplier())
    } else {
        factors.factory_plant[slot]
    };
    if object.soylent != 0 {
        return X87::ftol_i32_low_masked(X87::mul(
            X87::load_i32(object.soylent),
            X87::load_f32(m1),
        ));
    }
    let value = X87::ftol_i32_low_masked(X87::mul(
        X87::mul(X87::load_i32(rules.type_cost(object)), X87::load_f32(m2)),
        X87::load_f32(m1),
    ));
    if house.is_controlled_by_human(policy) {
        X87::ftol_i32_low_masked(X87::mul(X87::load_i32(value), X87::load_f32(pct)))
    } else {
        value
    }
}

pub fn techno_refund(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
) -> Option<i32> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let owner = entity.owner();
    Some(type_refund(
        rules,
        object,
        houses.get(&owner)?,
        &Simulation::house_cost_factors(houses, owner)?,
        session.rule_policy(),
        false,
    ))
}

pub(crate) fn sell_useless_repair_contact(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    context: UninitContext<'_>,
) -> bool {
    let Some((owner, useless)) = sim
        .substrate
        .entities
        .get(id)
        .map(|entity| (entity.owner(), entity.is_useless()))
    else {
        return false;
    };
    if !useless
        || sim
            .houses
            .get(&owner)
            .is_none_or(|house| house.is_controlled_by_human(sim.session.rule_policy()))
    {
        return false;
    }
    foot_on_sold(sim, rules, id, context)
}

pub(crate) fn foot_on_sold(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    mut context: UninitContext<'_>,
) -> bool {

    if rules.ares_form()
        && !sim.bomb_detonate_on_sell(id, rules, context.registry(), context.effects())
    {
        return true;
    }
    let Some(owner) = sim.substrate.entities.get(id).map(|entity| entity.owner()) else {
        return false;
    };
    if house_is_human_player(&sim.session, &sim.houses, owner) {
        sim.sound_events.emit(SimSoundEvent::HouseEva {
            owner,
            event: "EVA_UnitSold",
        });
        if rules.general.sell_sound.is_some() {

            sim.sound_events
                .emit(SimSoundEvent::WallSold { receiver: owner });
        }
    }
    let Some(refund) = techno_refund(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) else {
        return false;
    };
    crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
    sim.stun(id, context.reborrow());
    sim.techno_limbo_with_context(id, context.reborrow());
    sim.uninit_with_context(id, context);
    true
}

pub fn foot_can_be_sold(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if !matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Aircraft
    ) {
        return false;
    }
    let Some(depot_id) = entity.seldom.radio_contacts.slot(0) else {
        return false;
    };
    if !player_unit_sale_type_admits(entities, interner, rules, id, depot_id) {
        return false;
    }
    let terrain = resolved_terrain;
    let Some(dock) = crate::sim::movement::building_dock_coordinate(
        entities,
        depot_id,
        Some(id),
        terrain,
        rules,
        interner,
    ) else {
        return false;
    };
    let at = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    crate::util::native_x87::distance_3d_leptons([at.x, at.y, at.z], [dock.x, dock.y, dock.z])
        < 0x80
}

pub fn player_unit_sale_type_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
    building_id: u64,
) -> bool {
    let (Some(object), Some(building_type)) = (
        entities
            .get(id)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules)),
        entities
            .get(building_id)
            .filter(|building| building.category() == EntityCategory::Structure)
            .and_then(|building| interner.object_type(building.type_ref(), rules)),
    ) else {
        return false;
    };
    building_type
        .building_type_ext()
        .unit_sell(building_type.unit_repair)
        && !object
            .techno_combat()
            .unsellable(rules.ares_general().units_unsellable())
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SellOrder {

    Player,

    Undeploy,

    DelegatedRedeploy { explicit: bool },

    Computer,
}

pub(crate) fn sell_after_owner_change(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if !sim.session.rule_policy().uses_ai_economy() {
        return;
    }
    let Some(building) = sim
        .substrate
        .entities
        .get(id)
        .filter(|entity| entity.category() == EntityCategory::Structure)
    else {
        return;
    };
    let owner = building.owner();
    let initial_owner = building.initial_owner();
    if owner == initial_owner
        || sim
            .houses
            .get(&owner)
            .is_none_or(|house| house.is_controlled_by_human(sim.session.rule_policy()))
        || sim
            .houses
            .get(&initial_owner)
            .is_none_or(|house| house.multiplay_passive())
    {
        return;
    }

    loop {
        let Some(building) = sim.substrate.entities.get(id) else {
            return;
        };
        let upgrades = building.building_upgrades();

        if upgrades.count() <= 0 {
            break;
        }
        let upgrade = usize::try_from(i32::from(upgrades.count()) - 1)
            .ok()
            .and_then(|slot| upgrades.types().get(slot))
            .copied()
            .flatten()
            .and_then(|kind| sim.object_type(kind, rules));
        let (Some(upgrade), Some(house), Some(factors)) = (
            upgrade,
            sim.houses.get(&owner),
            Simulation::house_cost_factors(&sim.houses, owner),
        ) else {

            return;
        };

        let refund = type_refund(
            rules,
            upgrade,
            house,
            &factors,
            sim.session.rule_policy(),
            true,
        );
        crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
        let _ = sim.power_down_building_upgrade(id, rules, frame_effects);
        Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, owner, true);
    }

    let _ = sell_back(sim, rules, id, SellOrder::Computer, registry, frame_effects);
}

pub(crate) fn sell_back(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    order: SellOrder,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((owner, buildup, firestorm_wall, selling, c4)) =
        sim.substrate.entities.get(id).and_then(|entity| {
            if entity.category() != EntityCategory::Structure {
                return None;
            }
            let type_id = sim.interner.resolve(entity.type_ref());
            Some((
                entity.owner(),
                rules.has_buildup(type_id),
                rules
                    .object(type_id)
                    .is_some_and(|object| object.firestorm_wall),

                entity.mission.effective().known() == Some(MissionType::Selling),
                entity.building.pending_c4_detonation.pending().is_some(),
            ))
        })
    else {
        return false;
    };

    if rules.ares_form() {
        ares_kick_out_hospital_armory(
            &sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.interner,
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        sim.substrate.ares_prism_remove_from_network(id, true);
    }
    if !buildup {

        if rules.ares_form()
            && firestorm_wall
            && !sim.bomb_detonate_on_sell(id, rules, registry, frame_effects)
        {
            return true;
        }
        if firestorm_wall {
            let mut context = UninitContext::new(rules).with_effects(frame_effects);
            let _ = sim.techno_limbo_with_context(id, context.reborrow());
            sim.uninit_with_context(id, context);
        }
        return firestorm_wall;
    }
    if order == SellOrder::Computer && c4 {
        return false;
    }
    if selling {
        if order == SellOrder::Computer {
            return false;
        }
    } else {
        let explicit = matches!(
            order,
            SellOrder::Undeploy | SellOrder::DelegatedRedeploy { explicit: true }
        );
        let mut route = BuildingDown::commenced(sim.session.binary_frame() as i32, explicit);
        if matches!(order, SellOrder::DelegatedRedeploy { .. }) {
            route = route.with_delegated_owner(owner);
        }
        begin_selling(
            &mut sim.substrate,
            &sim.interner,
            &mut sim.sound_events,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            rules,
            id,
            route,
        );
    }
    sim.sound_events.emit(SimSoundEvent::SellClick { owner });
    true
}

pub(crate) fn begin_selling(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    id: u64,
    route: BuildingDown,
) {
    let now = binary_frame;
    let selling = MissionId::from_known(MissionType::Selling);
    let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
    if mission_queue_exact(
        &substrate.occupancy,
        &mut substrate.entities,
        interner,
        houses,
        terrain,
        binary_frame,
        id,
        selling,
        0,
        now,
        &readiness,
    )
    .is_err()
        || substrate.mission_commence_exact(id, now).is_err()
    {
        return;
    }
    let Some(type_id) = substrate
        .entities
        .get(id)
        .map(|entity| interner.resolve(entity.type_ref()))
    else {
        return;
    };
    let control = rules.buildup_control(type_id);
    let sell_rate = rules.ares_form().then(|| rules.buildup_sell_rate(type_id));
    let Some(entity) = substrate.entities.get_mut(id) else {
        return;
    };
    if entity.mission.current() != selling {
        return;
    }
    entity.bind_building_construction_control(control);
    if let Some(sell_rate) = sell_rate {
        entity.bind_building_sell_rate(sell_rate);
    }
    entity.install_building_down(route);
    if rules.npatch_fixes() {

        gattling_stop_sale_loop(&mut substrate.entities, sounds, id);
    }
}

pub fn player_sell_type_admits(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    id: u64,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        entity.category() == EntityCategory::Structure
            && interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| !object.unsellable || undeploys(rules, object))
    })
}

pub fn can_sell_building(sim: &Simulation, rules: &RuleSet, id: u64) -> bool {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return false;
    };
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return false;
    };
    let buildup_sale = rules.has_buildup(&object.id)
        && !entity.in_construction_bstate()
        && !entity.building_up()
        && !matches!(
            entity.mission.effective().known(),
            Some(MissionType::Selling | MissionType::Construction)
        );
    let ares = rules.ares_form();

    if ares && entity.seldom.ares.ares_raid.raided() {
        return false;
    }

    let wall_sale = if ares {
        object.building_type_ext().firestorm_wall && !sim.ares_firestorm.is_active(entity.owner())
    } else {
        object.firestorm_wall
    };
    entity.category() == EntityCategory::Structure
        && entity.drain.draining_me().is_none()
        && !object.unsellable
        && (buildup_sale || wall_sale)
}

pub(crate) fn undeploy_target<'r>(rules: &'r RuleSet, type_id: &str) -> Option<&'r str> {
    let target = rules.object(type_id)?.undeploys_into.as_deref()?;
    rules.object(target).map(|_| target)
}

pub(super) fn undeploys(rules: &RuleSet, object: &crate::rules::object_type::ObjectType) -> bool {
    undeploy_target(rules, &object.id).is_some()
}

pub(crate) fn archive_less_sale(
    rules: &RuleSet,
    type_id: &str,
    entity: &crate::sim::game_entity::GameEntity,
) -> bool {
    entity.building_down() && undeploy_target(rules, type_id).is_some() && !sale_archive(entity)
}

fn sale_archive(entity: &crate::sim::game_entity::GameEntity) -> bool {
    entity.archive_target().is_some() || entity.sale_is_undeploy_order()
}

fn qualifying_undeploy(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if !undeploys(rules, object) {
        return false;
    }
    if !object.construction_yard {
        return true;
    }
    session.rule_policy().allows_construction_yard_redeploy()
        && sale_archive(entity)
        && construction_yard_redeploy_core_gate(
            session,
            entity,
            owner_is_human(session, houses, entity.owner())
                || entity.sale_admitted_delegated_redeploy(),
        )
}

pub fn sell_stage_zero(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    if qualifying_undeploy(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) {

        if let Some(sound_id) = deploy_voice_request(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            rules,
            id,
            true,
        ) {
            let sound_id = rules.sound_name(sound_id);
            sim.sound_events.emit(SimSoundEvent::UnitVoiceRequested {
                owner: id,
                sound_id,
            });
        }

        let sound = sim.substrate.entities.get(id).and_then(|entity| {
            let sound = sim
                .object_type(entity.type_ref(), rules)?
                .deploy_sound
                .clone()?;
            Some((
                sound,
                crate::sim::movement::ground_pose::object_location(
                    entity,
                    sim.resolved_terrain.as_ref(),
                ),
            ))
        });
        if let Some((sound, location)) = sound {
            let deploy_sound_id = sim.interner.intern(&sound);
            sim.sound_events.emit(SimSoundEvent::EntityDeployed {
                deploy_sound_id,
                world: location.into(),
            });
        }

        let recall = sim.entities().get(id).is_some_and(|building| {
            if building.slave_manager().is_none() {
                return false;
            }
            let Some(crate::sim::combat::TargetKind::Cell(x, y)) = building.archive_target() else {
                return false;
            };
            let own = crate::sim::slave_manager::owner_cell(building);
            (x as i16, y as i16) != own
                && sim.resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                    cells.land_type(cells.lookup((x as i16, y as i16))) == 5
                })
        });
        if recall {
            sim.handle_returned_slaves(id, rules, frame_effects);
        }
    }
    if sim
        .substrate
        .entities
        .get(id)
        .and_then(|building| building.bunker.occupant())
        .is_some()
    {
        crate::sim::docking::bunker_link::release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    if let Some((owner, upgrade_type, type_id)) =
        sim.substrate.entities.get(id).and_then(|building| {
            let upgrades = building.building_upgrades();
            (upgrades.count() != 0).then(|| {
                let upgrade_type = usize::try_from(i32::from(upgrades.count()) - 1)
                    .ok()
                    .and_then(|slot| upgrades.types().get(slot))
                    .copied()
                    .flatten();
                (building.owner(), upgrade_type, building.type_ref())
            })
        })
    {

        let Some(upgrade_type) = upgrade_type else {

            return;
        };
        let Some(temporary) = sim.construct_object_limbo_at_height(
            upgrade_type,
            owner,
            0,
            0,
            0,
            0,
            rules,
            frame_effects,
        ) else {
            return;
        };
        let refund = techno_refund(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            rules,
            temporary,
        );
        if let Some(refund) = refund {
            crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
        }
        sim.discard_constructed_limbo(temporary, rules, frame_effects);
        if refund.is_none() {
            return;
        }
        sim.power_down_building_upgrade(id, rules, frame_effects);

        Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, owner, true);

        sim.sound_events
            .emit(SimSoundEvent::StructureSold { owner, type_id });

        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Guard),
            0,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        return;
    }
    crate::sim::radio::broadcast(
        sim,
        id,
        crate::sim::radio::RadioMessage::RunAway,
        rules,
        frame_effects,
    );
    clear_building_damage_fire_slots(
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
        id,
        rules,
    );
}

pub(crate) fn sell_stage_one(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    crate::sim::radio::broadcast_object_message(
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
    if sim
        .substrate
        .entities
        .get(id)
        .is_none_or(|building| building.seldom.tether.partner().is_some())
    {
        return false;
    }
    let spawned = {
        let spawned = sale_survivors(sim, rules, registry, id, frame_effects);
        sale_sounds(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            rules,
            id,
        );
        spawned
    };
    let now = sim.session.binary_frame() as i32;
    if let Some(building) = sim.substrate.entities.get_mut(id) {
        let mut status = building.mission.handler_state();
        if building.building_down() {

            if rules.ares_form() {
                building.building.no_survivor.mark();
            }
            building.begin_building_pack_up_stage_two(&mut status, now);
        }
        building.mission.set_handler_state(status);
    }
    spawned
}

fn sale_survivors(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((skip, cells)) = sim.substrate.entities.get(id).and_then(|entity| {
        let object = sim.object_type(entity.type_ref(), rules)?;
        Some((
            sale_archive(entity) && undeploys(rules, object),
            crate::sim::crew_survival::foundation_cells(
                entity.position.rx(),
                entity.position.ry(),
                &object.foundation,
            )
            .collect::<Vec<_>>(),
        ))
    }) else {
        return false;
    };
    if skip {
        return false;
    }

    let count = building_survivor_count(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    );

    if rules.ares_form() {
        sim.ares_sell_tunnel(id, rules, registry, frame_effects);
    }
    let passengers =
        sim.eject_absorbed_passengers(rules, registry, id, None, &cells, frame_effects);
    let garrison = crate::sim::passenger::garrison_eject::sell_building_occupants(
        sim,
        rules,
        id,
        crate::sim::passenger::garrison_eject::GarrisonEjectMode::PlayerSell,
        frame_effects,
    );
    let crew = sim.spawn_sale_crew(rules, registry, id, count, &cells, frame_effects);
    passengers > 0 || garrison > 0 || crew
}

fn sale_sounds(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    rules: &RuleSet,
    id: u64,
) {
    let Some((owner, position, one_cell_undeploy, packup)) = entities.get(id).and_then(|entity| {
        let object = interner.object_type(entity.type_ref(), rules)?;
        Some((
            entity.owner(),
            entity.position,
            undeploys(rules, object) && object.foundation.dimensions() == (1, 1),
            object.packup_sound.as_deref(),
        ))
    }) else {
        return;
    };
    if one_cell_undeploy {
        return;
    }
    let audible_to = Some([owner, owner]);
    if !qualifying_undeploy(entities, interner, session, houses, rules, id)
        && let Some(sound) = rules.general.sell_sound.as_deref()
    {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            audible_to,
            &position,
        ));
    }
    if let Some(sound) = packup {
        sounds.emit(SimSoundEvent::voc_at_for(
            rules.sound_name(sound),
            audible_to,
            &position,
        ));
    }
}

pub(crate) fn sell_complete(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some((owner, undeploys, type_id)) = sim.substrate.entities.get(id).and_then(|entity| {
        let object = sim.object_type(entity.type_ref(), rules)?;
        Some((entity.owner(), undeploys(rules, object), entity.type_ref()))
    }) else {
        return false;
    };

    sim.houses.request_house_tech_tree_recheck(owner);
    let _ = sim.assign_target_represented(id, None, rules, frame_effects);
    if !undeploys {
        sim.sound_events
            .emit(SimSoundEvent::StructureSold { owner, type_id });
    }
    if qualifying_undeploy(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) {
        sim.finish_undeploy(id, rules, registry, frame_effects);
        return true;
    }
    let mut context = UninitContext::new(rules).with_effects(frame_effects);
    let Some(building) = sim.substrate.entities.get_mut(id) else {
        return false;
    };

    building.suppress_building_sale_loss();

    sim.record_the_kill(
        id,
        KillSource::Techno(None),
        KillCallback::Terminal,
        context.reborrow(),
    );

    if rules.ares_form() && !sim.bomb_detonate_on_sell(id, rules, registry, context.effects()) {
        return false;
    }
    sim.lighting_sources.set_building_light_active(id, false);

    if let Some(refund) = techno_refund(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        rules,
        id,
    ) && let Some(owner) = sim.substrate.entities.get(id).map(|entity| entity.owner())
    {

        crate::sim::credit_income::add_credits(&mut sim.houses, owner, refund);
    }

    sim.techno_limbo_with_context(id, context.reborrow());

    if rules.ares_form() {
        ares_sale_storage_payout(
            &mut sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &mut sim.houses,
            id,
            rules,
        );
    }
    sim.uninit_with_context(id, context);
    false
}

#[cfg(any(test, feature = "test-support"))]
pub fn sell_building_now_for_test(sim: &mut Simulation, rules: &RuleSet, id: u64) -> bool {
    if !sell_back(
        sim,
        rules,
        id,
        SellOrder::Player,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    ) || sim
        .substrate
        .entities
        .get(id)
        .is_none_or(|building| !building.building_down())
    {
        return false;
    }

    sim.visit_building_operational(
        id,
        rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    loop {
        let Some(before) = sim
            .substrate
            .entities
            .get(id)
            .map(|building| building.building_upgrades().count())
        else {
            return false;
        };
        sell_stage_zero(
            sim,
            rules,
            id,
            &mut crate::sim::world::FrameEffects::default(),
        );
        if before == 0 {
            break;
        }
        if sim
            .substrate
            .entities
            .get(id)
            .is_none_or(|building| building.building_upgrades().count() >= before)
        {
            return false;
        }
    }
    sell_stage_one(
        sim,
        rules,
        None,
        id,
        &mut crate::sim::world::FrameEffects::default(),
    );
    if sim
        .substrate
        .entities
        .get(id)
        .is_none_or(|building| building.mission.handler_state() < 2)
    {
        return false;
    }
    sell_complete(
        sim,
        rules,
        None,
        id,
        &mut crate::sim::world::FrameEffects::default(),
    );
    true
}
