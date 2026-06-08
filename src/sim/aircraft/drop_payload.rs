use crate::map::bridge_facts::{BRIDGE_FLAG_STRUCTURAL, BRIDGE_FLAG_TRANSITION};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::cell_passability_map;
use crate::sim::cell_rect::{
    CellPassabilityArgs, canonical_cell_ref, cell_is_in_playfield_leptons, check_cell_passability,
};
use crate::sim::components::DriveCoord;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::entity_store::EntityStore;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::infantry_action::DO_PARADROP;
use crate::sim::movement::infantry_action::infantry_do_action;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::parachute_descent::attach_parachute_anim;
use crate::sim::movement::parachute_descent::begin_parachute_descent;
use crate::sim::movement::{ground_pose, walk_head};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::passenger::PassengerRole;
use crate::sim::passenger::{DepartureFailure, DepartureRoute, depart_cargo_head};
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::world::CallFollowUp;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::foot_can_enter;
use crate::sim::world::owner_is_human;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, SimSoundEvent,
    Simulation, UninitContext,
};
use crate::util::native_trig::facing_step_world_xy;

const V_PATTERN_RADIUS_LEPTONS: i32 = 128;

const PARADROP_UNLIMBO_FACING: u8 = 0x80;

#[cfg(any(test, feature = "test-support"))]
#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Observed {

    CellAt([i32; 3]),

    CanEnter(u64, i32),

    Subposition([i32; 3]),

    SpawnParachuted(u64, [i32; 3]),

    Queue(u64, MissionId),

    DoAction(u64, i32, bool),

    PlayAt([i32; 3]),

    RemoveMember(u64),

    Limbo(u64),
    Conceal(u64),
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    pub(crate) static OBSERVED: std::cell::RefCell<Option<Vec<Observed>>> =
        const { std::cell::RefCell::new(None) };
}

#[cfg(any(test, feature = "test-support"))]
fn observe(call: Observed) {
    OBSERVED.with(|log| {
        if let Some(log) = log.borrow_mut().as_mut() {
            log.push(call);
        }
    });
}

fn drop_world_xy(current: [i32; 2], facing: u16, ammo: i32) -> [i32; 2] {
    let drop_facing = if ammo & 1 == 0 {
        facing.wrapping_add(0x3FFF)
    } else {
        facing.wrapping_sub(0x3FFF)
    };
    facing_step_world_xy(current, drop_facing, V_PATTERN_RADIUS_LEPTONS)
}

pub(crate) fn drop_payload(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let mut head = None;
    let result = depart_cargo_head(
        sim,
        rules,
        id,
        DepartureRoute::Paradrop,
        |sim, passenger, effects| {
            head = Some(passenger);
            let ammo = add_ammo(&mut sim.substrate, id, -1);
            let landing = drop_passenger(sim, rules, id, passenger, ammo, effects)?;
            land_tail(
                &mut sim.substrate,
                &mut sim.sound_events,
                &sim.team_script_vm,
                &sim.resolved_terrain,
                rules,
                id,
                passenger,
                landing,
            );
            sim.apply_call_follow_ups(rules, effects);
            restore_plane_passes(&mut sim.substrate.entities, sim.session.binary_frame(), id);
            Ok(())
        },
        effects,
    );
    if let (Err(failure), Some(passenger)) = (result, head)
        && failure != DepartureFailure::NoCargo
    {
        #[cfg(any(test, feature = "test-support"))]
        {
            observe(Observed::Limbo(passenger));
            observe(Observed::Conceal(passenger));
        }
        Simulation::techno_clear_discovery_on_conceal(
            &sim.session,
            &mut sim.substrate,
            &sim.houses,
            passenger,
        );
        add_ammo(&mut sim.substrate, id, 1);
    }
}

fn add_ammo(substrate: &mut ObjectSubstrate, id: u64, delta: i32) -> i32 {
    substrate
        .entities
        .get_mut(id)
        .and_then(|plane| plane.ammo_mut())
        .map_or(0, |ammo| ammo.add(delta))
}

fn drop_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    plane: u64,
    passenger: u64,
    ammo: i32,
    effects: &mut FrameEffects<'_>,
) -> Result<DriveCoord, DepartureFailure> {
    match sim.substrate.entities.get(passenger) {
        None => return Err(DepartureFailure::MissingPassenger),
        Some(rider) if !(rider.lifecycle.object_alive() && rider.lifecycle.in_limbo()) => {
            return Err(DepartureFailure::NotReady);
        }
        Some(_) => {}
    }

    if rules.ares_form()
        && sim
            .substrate
            .entities
            .get(passenger)
            .is_some_and(|rider| rider.category() != EntityCategory::Infantry)
    {
        let Some(plane_entity) = sim.substrate.entities.get(plane) else {
            return Err(DepartureFailure::Placement);
        };
        let [x, y] = ground_pose::position_world_xy(&plane_entity.position);
        let z = ground_pose::object_world_z_leptons(plane_entity, sim.resolved_terrain.as_ref());
        let landing = DriveCoord {
            x: (x & !0x7F) | 0x80,
            y: (y & !0x7F) | 0x80,
            z: z.wrapping_sub(1),
        };
        spawn_parachuted(sim, rules, passenger, landing, 0, effects)?;
        return Ok(landing);
    }
    let frame = sim.session.binary_frame();
    let terrain = sim.resolved_terrain.as_ref();
    let Some(plane_entity) = sim.substrate.entities.get(plane) else {
        return Err(DepartureFailure::Placement);
    };

    let [x, y] = drop_world_xy(
        ground_pose::position_world_xy(&plane_entity.position),
        plane_entity.body_facing_current(frame),
        ammo,
    );
    let z = ground_pose::object_world_z_leptons(plane_entity, terrain);
    let point = DriveCoord { x, y, z };
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::CellAt([x, y, z]));
    let cell = terrain.map(|terrain| NativeCellQuery::canonical(terrain).lookup_world(x, y));

    if let Some(cell) = cell {
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::CanEnter(passenger, ammo));
        match foot_can_enter(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &sim.session,
            &sim.debug_tools,
            &sim.fog,
            &sim.house_alliances,
            &sim.team_script_vm,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            &sim.ares_firestorm,
            passenger,
            cell,
            InfantryEntryArgs::REPAIR,
            rules,
        ) {
            Ok(0) => {}
            Ok(_) => return Err(DepartureFailure::Placement),
            Err(cause) => {
                log::debug!("paradrop passenger {passenger} Can_Enter_Cell: {cause}");
                return Err(DepartureFailure::Placement);
            }
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::Subposition([x, y, z]));
    let Some(spot) = Simulation::place_infantry_in_ground_cell(
        &sim.interner,
        &mut sim.scenario_rng,
        &sim.substrate,
        &sim.resolved_terrain,
        rules,
        point,
    ) else {
        return Err(DepartureFailure::Placement);
    };
    let spot_xy = walk_head::selected_head(point, spot, z, false);
    let landing = DriveCoord {
        x: spot_xy.x,
        y: spot_xy.y,
        z,
    };
    spawn_parachuted(sim, rules, passenger, landing, spot, effects)?;
    Ok(landing)
}

pub(crate) fn spawn_parachuted(
    sim: &mut Simulation,
    rules: &RuleSet,
    passenger: u64,
    landing: DriveCoord,
    spot: u8,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::SpawnParachuted(
        passenger,
        [landing.x, landing.y, landing.z],
    ));
    paradrop(sim, rules, passenger, landing, spot, effects)?;
    let Some(rider) = sim.substrate.entities.get(passenger) else {
        return Ok(());
    };
    if rider.category() != EntityCategory::Infantry {
        return Ok(());
    }
    let human = owner_is_human(&sim.session, &sim.houses, rider.owner());
    let mission = MissionId::from_known(if human {
        MissionType::Guard
    } else {
        MissionType::Hunt
    });
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::Queue(passenger, mission));
    if let Some(rider) = sim.substrate.entities.get_mut(passenger) {
        crate::sim::mission::authority::queue_entity_mission_deferred(rider, mission);
    }
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::DoAction(passenger, DO_PARADROP, true));
    let answer = infantry_do_action(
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
        &sim.trigger_runtime,
        passenger,
        DO_PARADROP,
        true,
        rules,
    );
    sim.apply_call_follow_ups(rules, effects);
    if let Err(cause) = answer {
        log::debug!("paradrop passenger {passenger} Do_Action: {cause}");
    }
    Ok(())
}

fn paradrop(
    sim: &mut Simulation,
    rules: &RuleSet,
    passenger: u64,
    landing: DriveCoord,
    spot: u8,
    effects: &mut FrameEffects<'_>,
) -> Result<(), DepartureFailure> {
    if !cell_is_in_playfield_leptons(
        (landing.x, landing.y, landing.z),
        sim.playfield_bounds(),
        sim.resolved_terrain.as_ref(),
    ) {
        return Err(DepartureFailure::Placement);
    }
    let mut position = sim
        .substrate
        .entities
        .get(passenger)
        .map(|rider| rider.position)
        .ok_or(DepartureFailure::MissingPassenger)?;
    position.put_world_xy([landing.x, landing.y]);
    let (rx, ry) = (position.rx(), position.ry());

    let landing_cell = sim.resolved_terrain.as_ref().map(|terrain| {
        (
            terrain,
            NativeCellQuery::canonical(terrain).lookup_world(landing.x, landing.y),
        )
    });
    let flags = landing_cell.map_or(0, |(terrain, cell)| terrain.native_cell_flags(cell));

    if flags & BRIDGE_FLAG_STRUCTURAL != 0
        && let Some(rider) = sim.substrate.entities.get_mut(passenger)
    {
        rider.on_bridge.store(true);
        if let Some(locomotor) = rider.locomotor.as_mut() {
            locomotor.store_ground_layer(true);
        }
    }
    if flags & BRIDGE_FLAG_STRUCTURAL != 0 && flags & BRIDGE_FLAG_TRANSITION == 0 {
        return Err(DepartureFailure::Placement);
    }

    let (speed_type, movement_zone) = {
        let rider = sim
            .substrate
            .entities
            .get(passenger)
            .ok_or(DepartureFailure::MissingPassenger)?;
        let object_type = sim.object_type(rider.type_ref(), rules);
        (
            rider
                .locomotor
                .as_ref()
                .map(|locomotor| locomotor.speed_type())
                .or_else(|| object_type.map(|object_type| object_type.speed_type))
                .unwrap_or(crate::rules::locomotor_type::SpeedType::Foot),
            rider
                .locomotor
                .as_ref()
                .map(|locomotor| locomotor.movement_zone())
                .or_else(|| object_type.map(|object_type| object_type.movement_zone))
                .unwrap_or(crate::rules::locomotor_type::MovementZone::Normal),
        )
    };
    let admitted = landing_cell.is_some_and(|(terrain, cell)| {
        check_cell_passability(
            &canonical_cell_ref(terrain, cell),
            CellPassabilityArgs {
                speed_type,
                ignore_infantry: false,
                ignore_vehicles: false,
                zone: None,
                movement_zone,
                level: None,
                is_bridge: true,
            },
            &cell_passability_map(
                &sim.substrate.raw_cell_occupation,
                sim.zone_grid.as_ref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
            ),
        )
        .admits()
    });
    if !admitted {
        return Err(DepartureFailure::Placement);
    }

    let on_bridge = sim
        .substrate
        .entities
        .get_mut(passenger)
        .is_some_and(|rider| {
            if rider.category() == EntityCategory::Infantry {
                rider.seldom.sub_cell.hold(spot);
            } else {
                rider.seldom.sub_cell.release();
            }
            rider.passenger_role_mut().clear_carrier_relation();
            rider.on_bridge()
        });
    if !begin_parachute_descent(&mut sim.substrate.entities, passenger, landing.z) {
        return Err(DepartureFailure::ParachuteAttach);
    }
    let level = sim
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(0, |cell| cell.level.wrapping_add(u8::from(on_bridge) * 4));
    let outcome = sim.try_reveal_entity_with_context(
        passenger,
        RevealRequest {
            position: RevealPosition::new(rx, ry, level, None, position.sub_x(), position.sub_y()),
            placement: PlacementEvidence::MarkSucceeded,
            logic_eligible: true,
        },
        UninitContext::new(rules)
            .with_effects(effects)
            .with_unlimbo_facing(Some(PARADROP_UNLIMBO_FACING)),
    );
    if !matches!(outcome, RevealOutcome::Revealed { .. }) {
        return Err(DepartureFailure::ParachuteReveal(outcome));
    }
    attach_parachute_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.lighting_sources,
        &mut sim.projectiles,
        &mut sim.waves,
        &sim.houses,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        passenger,
    );
    Ok(())
}

fn land_tail(
    substrate: &mut ObjectSubstrate,
    sounds: &mut crate::sim::world::FrameChannel<SimSoundEvent>,
    teams: &TeamScriptVm,
    resolved_terrain: &Option<crate::map::resolved_terrain::ResolvedTerrainGrid>,
    rules: &RuleSet,
    plane: u64,
    passenger: u64,
    landing: DriveCoord,
) {

    if rules.ares_form()
        && let Some(entity) = substrate.entities.get_mut(passenger)
    {
        entity.passenger_role_mut().clear_transporter();
        entity.seldom.on_carryall.set(false);
    }
    let Some(plane_entity) = substrate.entities.get(plane) else {
        return;
    };
    #[cfg(any(test, feature = "test-support"))]
    {
        let location = ground_pose::object_location(plane_entity, resolved_terrain.as_ref());
        observe(Observed::PlayAt([location.x, location.y, location.z]));
    }
    sounds.emit(SimSoundEvent::ChuteSound {
        world: ground_pose::object_location(plane_entity, resolved_terrain.as_ref()).into(),
    });
    #[cfg(any(test, feature = "test-support"))]
    observe(Observed::CellAt([landing.x, landing.y, landing.z]));
    Simulation::foot_neighbors_after_payload_drop(
        &mut *substrate,
        resolved_terrain,
        passenger,
        ((landing.x / 256) as i16, (landing.y / 256) as i16),
    );
    if let Some(team) = teams.team_of(plane) {
        #[cfg(any(test, feature = "test-support"))]
        observe(Observed::RemoveMember(passenger));
        substrate.call_follow_ups.push(CallFollowUp::TeamRemove {
            team,
            id: passenger,
        });
    }
}

fn restore_plane_passes(
    entities: &mut crate::sim::entity_store::EntityStore,
    binary_frame: u32,
    plane: u64,
) {
    let frame = binary_frame as i32;
    if let Some(plane_entity) = entities.get_mut(plane) {
        plane_entity.mission_leaf.restore_paradrop_passes();
        plane_entity.seldom.rearm_timer.start(frame, 0);
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::map::playfield::PlayfieldBounds;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::ammo::TechnoAmmo;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::passenger::PassengerCargo;
    use crate::sim::world::RevealOutcome;
    use crate::util::lepton;

    fn drop_test_rules() -> RuleSet {
        drop_test_rules_with_art(&IniFile::empty())
    }

    fn drop_test_rules_with_art(art: &IniFile) -> RuleSet {
        let ini = IniFile::from_str(
            "[InfantryTypes]\n\
             0=E1\n\
             [VehicleTypes]\n\
             [AircraftTypes]\n\
             0=PDPLANE\n\
             [BuildingTypes]\n\
             [Warheads]\n\
             0=SHOTWH\n\
             [E1]\n\
             Name=GI\n\
             Strength=100\n\
             Size=1\n\
             [PDPLANE]\n\
             Name=Paradrop Plane\n\
             Strength=400\n\
             Ammo=100\n\
             [SHOTWH]\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
             InfDeath=1\n",
        );
        RuleSet::from_ini_with_fixed_art_for_test(&ini, art).expect("drop test rules should parse")
    }

    const DROP_PLAYFIELD: PlayfieldBounds = PlayfieldBounds {
        base: 10,
        off_fc: 0,
        off_100: 0,
        off_104: 60,
        off_108: 60,
    };

    fn insert_loaded_paradrop_pair(sim: &mut Simulation, aircraft_id: u64, passenger_id: u64) {
        if sim.resolved_terrain.is_none() {
            sim.install_resolved_terrain_for_new_map(
                crate::map::resolved_terrain::test_retail_clear_grid(64, 64),
            );
        }
        sim.set_playfield_bounds_for_test(Some(DROP_PLAYFIELD));
        let mut aircraft = GameEntity::test_default_of_category(
            aircraft_id,
            "PDPLANE",
            "Americans",
            50,
            20,
            EntityCategory::Aircraft,
        );
        aircraft.set_owner_for_test(sim.interner.intern("Americans"));
        aircraft.set_type_ref_for_test(sim.interner.intern("PDPLANE"));
        aircraft.body_facing.snap(0x8000, 0);
        aircraft.install_ammo_for_test(Some(TechnoAmmo::new(4)));
        let mut cargo = PassengerCargo::new(8, 0.0);
        cargo.board_forced_chain(&[(passenger_id, 1.0)]);
        aircraft.set_passenger_role_for_test(PassengerRole::transport(cargo));
        sim.substrate.entities.insert(aircraft);

        let mut passenger = GameEntity::new_at_frame_zero_for_test(
            passenger_id,
            50,
            20,
            0,
            0,
            sim.interner.intern("Americans"),
            crate::sim::combat::Health::new(100),
            sim.interner.intern("E1"),
            EntityCategory::Infantry,
            0,
            0,
            false,
        );
        passenger.set_is_voxel_for_test(false);
        passenger.set_sub_cell(Some(2));
        passenger.set_passenger_role_for_test(PassengerRole::inside_for_test(aircraft_id, false));
        sim.substrate.entities.insert(passenger);
    }

    fn set_ammo(entities: &mut EntityStore, id: u64, ammo: i32) {
        entities
            .get_mut(id)
            .unwrap()
            .ammo_mut()
            .unwrap()
            .set_current_for_test(ammo);
    }

    fn ammo(entities: &crate::sim::entity_store::EntityStore, id: u64) -> i32 {
        entities.get(id).unwrap().ammo().unwrap().current()
    }

    fn cargo(entities: &crate::sim::entity_store::EntityStore, id: u64) -> Vec<u64> {
        entities
            .get(id)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap()
            .passengers()
            .to_vec()
    }

    fn chute_sounds(sounds: &FrameChannel<SimSoundEvent>) -> Vec<(u16, u16)> {
        sounds
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::ChuteSound { world } => {
                    let (rx, ry, ..) = world.to_cell_sub_z();
                    Some((rx, ry))
                }
                _ => None,
            })
            .collect()
    }

    fn block_three_spots(sim: &mut Simulation, cell: (u16, u16)) {
        for (id, subcell) in [(90, 2), (91, 3), (92, 4)] {
            let mut blocker = GameEntity::test_default(id, "E1", "Americans", cell.0, cell.1);
            blocker.set_owner_for_test(sim.interner.intern("Americans"));
            blocker.set_type_ref_for_test(sim.interner.intern("E1"));
            blocker.set_category_for_test(EntityCategory::Infantry);
            blocker.set_is_voxel_for_test(false);
            blocker.set_sub_cell(Some(subcell));
            {
                let (sub_x, sub_y) = lepton::subcell_lepton_offset(Some(subcell));
                blocker.position.set_sub_x_for_test(sub_x);
                blocker.position.set_sub_y_for_test(sub_y);
            }
            sim.substrate.entities.insert(blocker);
            assert!(matches!(sim.reveal(id), RevealOutcome::Revealed { .. }));
        }
    }

    #[test]
    fn a_drop_attaches_a_canopy_that_winds_down_at_landing_and_plays_out() {
        use crate::rules::art_data::ArtRegistry;
        let mut sim = Simulation::new();
        let mut rules = drop_test_rules();
        rules.general.parachute_shp = Some("PARACH".to_string());
        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[PARACH]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n",
        ));
        art.bind_anim_frame_count_for_test("PARACH", 9);

        rules.install_art_fixture(art);

        let (aircraft_id, passenger_id) = (
            sim.substrate.allocate_stable_id(),
            sim.substrate.allocate_stable_id(),
        );
        insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);

        drop_payload(
            &mut sim,
            aircraft_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert!(cargo(&sim.substrate.entities, aircraft_id).is_empty());
        let parachute = sim.interner.get("PARACH").expect("type interned");
        let canopy = |sim: &Simulation| {
            sim.substrate
                .anims
                .iter()
                .find(|(_, anim)| anim.type_id() == parachute)
                .map(|(id, anim)| (*id, anim.owner_entity(), anim.runtime().loop_remaining))
        };
        let (canopy_id, owner, loops) = canopy(&sim).expect("the drop attached a canopy");
        assert_eq!((owner, loops), (Some(passenger_id), u8::MAX));

        let mut wound_down = false;
        let mut played_out = false;
        for _ in 0..60 {
            sim.advance_tick(&[], Some(&rules), None, None, 100);
            let falling = sim
                .substrate
                .entities
                .get(passenger_id)
                .is_some_and(|passenger| passenger.is_falling_down());
            match canopy(&sim) {
                Some((id, owner, loops)) => {
                    assert_eq!((id, owner), (canopy_id, Some(passenger_id)));
                    assert_eq!(loops == 0, !falling, "zeroed exactly at the landing");
                    wound_down |= loops == 0;
                }
                None => {
                    played_out = true;
                    break;
                }
            }
        }
        assert!(wound_down, "the landing zeroed the remaining loops");
        assert!(played_out, "the canopy left at its last frame");
        assert!(sim.substrate.entities.get(passenger_id).is_some());
    }

    #[test]
    fn a_paratrooper_shot_in_its_fall_explodes_and_leaves() {
        use crate::rules::art_data::ArtRegistry;
        use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
        let mut sim = Simulation::new();

        let art_ini = IniFile::from_str(
            "[PARACH]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n\
             [S_BANG34]\nRate=900\n\
             [E1]\nSequence=E1Sequence\n\
             [E1Sequence]\nReady=0,1,1\nGuard=0,1,1\nWalk=8,6,6\nDie1=134,15,0\n\
             Die2=149,15,0\nParadrop=418,1,0\n",
        );
        let mut rules = drop_test_rules_with_art(&art_ini);
        rules.general.parachute_shp = Some("PARACH".to_string());
        rules.general.infantry_death_anims[3] = Some("S_BANG34".to_string());
        let mut art = ArtRegistry::from_ini(&art_ini);
        art.bind_anim_frame_count_for_test("PARACH", 9);
        art.bind_anim_frame_count_for_test("S_BANG34", 9);
        rules.install_art_fixture(art);
        let (aircraft_id, passenger_id) = (
            sim.substrate.allocate_stable_id(),
            sim.substrate.allocate_stable_id(),
        );
        insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);
        sim.substrate
            .entities
            .get_mut(aircraft_id)
            .unwrap()
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        drop_payload(
            &mut sim,
            aircraft_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        for _ in 0..10 {
            sim.advance_tick(&[], Some(&rules), None, None, 100);
        }
        let passenger = sim.substrate.entities.get(passenger_id).unwrap();
        assert!(passenger.is_falling_down());
        assert_eq!(
            passenger
                .mission_leaf
                .as_infantry()
                .map(|leaf| leaf.doing()),
            Some(DO_PARADROP)
        );
        let at = crate::sim::movement::ground_pose::position_world_coord(&passenger.position);
        assert!(at.z > 1400, "still high in its fall: {at:?}");

        let warhead = sim.interner.intern("SHOTWH");
        let hit = EntityDamageEvent::direct_receiver(
            passenger_id,
            1000,
            0,
            RAD_NO_ATTACKER,
            None,
            warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        sim.commit_noncombat_aoe_hits(
            &rules,
            None,
            &[hit],
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert!(
            sim.substrate
                .entities
                .get(passenger_id)
                .is_none_or(|passenger| !passenger.lifecycle.object_alive()),
            "UnInit at the hit"
        );
        let explode = sim.interner.get("S_BANG34").expect("InfantryExplode built");
        let explosions: Vec<_> = sim
            .substrate
            .anims
            .iter()
            .filter(|(_, anim)| anim.type_id() == explode)
            .map(|(_, anim)| anim.world_coord())
            .collect();
        assert_eq!(explosions.len(), 1, "{explosions:?}");
        assert_eq!(
            (explosions[0].x, explosions[0].y, explosions[0].z),
            (at.x, at.y, at.z),
            "at its Location"
        );
        let parachute = sim.interner.get("PARACH").expect("canopy interned");
        assert!(
            sim.substrate
                .anims
                .iter()
                .filter(|(_, anim)| anim.type_id() == parachute)
                .all(|(_, anim)| anim.owner_entity().is_none() && anim.runtime().inactive),
            "the canopy's owner expired"
        );
    }

    #[test]
    fn a_paratrooper_starts_falling_at_the_planes_z() {
        use crate::map::resolved_terrain::{
            ResolvedTerrainGrid, TEST_OPEN_SPEED_COSTS, test_flat_cell,
        };
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::movement::locomotor::LocomotorState;

        let mut sim = Simulation::new();
        let cells = (0..64u16)
            .flat_map(|y| {
                (0..64u16).map(move |x| {
                    let mut cell = test_flat_cell(x, y);

                    cell.speed_costs = TEST_OPEN_SPEED_COSTS;
                    cell.base_speed_costs = TEST_OPEN_SPEED_COSTS;
                    if (x, y) == (50, 20) {
                        cell.level = 2;
                    }
                    cell
                })
            })
            .collect();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(64, 64, cells));
        let rules = drop_test_rules();
        let (aircraft_id, passenger_id) = (1, 2);
        insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);

        let plane_z = 2 * 104 + 1500;
        let plane = sim.substrate.entities.get_mut(aircraft_id).unwrap();
        plane.position.set_exact_z_leptons_for_test(Some(plane_z));
        plane.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));

        drop_payload(
            &mut sim,
            aircraft_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let passenger = sim.substrate.entities.get(passenger_id).unwrap();
        assert_eq!(
            (passenger.position.rx(), passenger.position.ry()),
            (51, 20),
            "the landing cell is at level 0"
        );
        assert!(passenger.is_falling_down());
        assert_eq!(passenger.position.exact_z_leptons(), Some(plane_z));
    }

    #[test]
    fn a_drop_over_a_bridge_cell_needs_its_0x200_flag() {
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};

        let rules = drop_test_rules();
        let drop = |flags: u32| {
            let mut sim = Simulation::new();
            let cells = (0..64u16)
                .flat_map(|y| {
                    (0..64u16).map(move |x| {
                        let mut cell = test_flat_cell(x, y);
                        if (x, y) == (51, 20) {
                            cell.bridge_facts.raw_flags = flags;
                            cell.has_bridge_deck = true;
                            cell.bridge_deck_level = 4;
                        }
                        cell
                    })
                })
                .collect();
            sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(
                64, 64, cells,
            ));
            insert_loaded_paradrop_pair(&mut sim, 1, 2);
            drop_payload(
                &mut sim,
                1,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let passenger = sim.substrate.entities.get(2).unwrap();
            (
                passenger.passenger_role().is_inside_transport(),
                passenger.on_bridge(),
            )
        };

        assert_eq!(drop(BRIDGE_FLAG_STRUCTURAL), (true, true));
        assert_eq!(
            drop(BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_TRANSITION),
            (false, true)
        );
    }

    #[test]
    fn a_passenger_refused_over_a_bridge_lands_at_deck_height_on_ground() {
        use crate::map::resolved_terrain::{
            ResolvedTerrainGrid, TEST_OPEN_SPEED_COSTS, test_flat_cell,
        };
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::movement::locomotor::LocomotorState;

        let rules = drop_test_rules();
        let mut sim = Simulation::new();
        let cells = (0..64u16)
            .flat_map(|y| {
                (0..64u16).map(move |x| {
                    let mut cell = test_flat_cell(x, y);
                    cell.speed_costs = TEST_OPEN_SPEED_COSTS;
                    cell.base_speed_costs = TEST_OPEN_SPEED_COSTS;
                    if (x, y) == (51, 20) {
                        cell.bridge_facts.raw_flags = BRIDGE_FLAG_STRUCTURAL;
                        cell.has_bridge_deck = true;
                        cell.bridge_deck_level = 4;
                    }
                    cell
                })
            })
            .collect();
        sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(64, 64, cells));
        let (plane, passenger) = (1, 2);
        insert_loaded_paradrop_pair(&mut sim, plane, passenger);
        let plane_entity = sim.substrate.entities.get_mut(plane).unwrap();
        plane_entity
            .position
            .set_exact_z_leptons_for_test(Some(1500));
        plane_entity.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));
        let mut effects = crate::sim::world::FrameEffects::default();

        drop_payload(&mut sim, plane, &rules, &mut effects);
        let rider = sim.substrate.entities.get(passenger).unwrap();
        assert!(rider.passenger_role().is_inside_transport());
        assert!(rider.on_bridge(), "the refusal keeps OnBridge");

        let plane_entity = sim.substrate.entities.get_mut(plane).unwrap();
        plane_entity
            .position
            .put_world_xy([50 * 256 + 128, 24 * 256 + 128]);
        drop_payload(&mut sim, plane, &rules, &mut effects);

        assert!(sim.sound_events.iter().any(|event| matches!(
            event,
            SimSoundEvent::ChuteSound { world } if world.z == 1500
        )));
        let rider = sim.substrate.entities.get(passenger).unwrap();
        assert_eq!((rider.position.rx(), rider.position.ry()), (51, 24));
        assert!(rider.on_bridge());

        let max_fall_rate = rules.general.parachute_max_fall_rate;
        let mut frames = 0;
        while !crate::sim::movement::parachute_descent::advance_fall(
            sim.playfield_bounds(),
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &sim.interner,
            &sim.building_upgrade_art_names,
            &sim.session,
            &sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.houses,
            &mut sim.zone_grid,
            &mut sim.path_grid,
            &mut sim.structure_navigation_cells,
            &mut sim.resolved_terrain,
            sim.bridge_state.as_ref(),
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.power_states,
            &sim.trigger_runtime,
            passenger,
            max_fall_rate,
            &rules,
            &mut effects,
        ) {
            frames += 1;
            assert!(frames < 10_000, "the fall ends");
        }
        let rider = sim.substrate.entities.get(passenger).unwrap();
        assert!(rider.on_bridge());
        assert_eq!(
            ground_pose::object_world_z_leptons(rider, sim.resolved_terrain.as_ref()),
            lepton::BRIDGE_DECK_HEIGHT_LEPTONS,
            "it stands at the deck's height over level-0 ground"
        );
        let cell = sim.substrate.occupancy.get(51, 24).unwrap();
        assert_eq!(cell.snapshot_layer(MovementLayer::Bridge), vec![passenger]);
        assert!(cell.is_empty_on(MovementLayer::Ground));
    }

    #[test]
    fn a_drop_lands_on_a_spot_and_resets_the_planes_passes_and_rearm() {
        let mut sim = Simulation::new();
        let rules = drop_test_rules();
        let (aircraft_id, passenger_id) = (1, 2);
        insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);
        sim.session.set_binary_frame_for_test(77);
        let plane = sim.substrate.entities.get_mut(aircraft_id).unwrap();
        plane.mission_leaf.set_paradrop_passes_for_test(-2);
        plane
            .seldom
            .rearm_timer
            .set_for_test(crate::sim::timer::CdTimer::started(3, 40));

        drop_payload(
            &mut sim,
            aircraft_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert_eq!(chute_sounds(&sim.sound_events), vec![(50, 20)]);
        let plane = sim.substrate.entities.get(aircraft_id).unwrap();
        assert_eq!(
            plane.mission_leaf.as_aircraft().unwrap().paradrop_passes(),
            5
        );
        assert_eq!(
            plane.seldom.rearm_timer.timer(),
            crate::sim::timer::CdTimer::started(77, 0)
        );
        assert_eq!(ammo(&sim.substrate.entities, aircraft_id), 3);
        let passenger = sim.substrate.entities.get(passenger_id).unwrap();
        assert!(passenger.lifecycle.object_alive());
        assert!(!passenger.lifecycle.in_limbo());
        assert!(passenger.lifecycle.cell_marked());
        assert!(passenger.seldom.in_logic_vector.is_member());
        assert_eq!((passenger.position.rx(), passenger.position.ry()), (51, 20));
        let sub_cell = passenger
            .sub_cell()
            .expect("placed infantry should have a subcell");
        assert!(crate::sim::movement::bump_crush::FUNCTIONAL_SUB_CELLS.contains(&sub_cell));
        assert_eq!(
            (passenger.position.sub_x(), passenger.position.sub_y()),
            lepton::subcell_lepton_offset(Some(sub_cell))
        );

        assert_eq!(
            passenger.body_facing_current(sim.session.binary_frame()),
            0x8000
        );
        let occupied_subcells: Vec<(u64, u8)> = sim
            .substrate
            .occupancy
            .get(51, 20)
            .expect("drop cell occupied")
            .infantry(MovementLayer::Ground)
            .collect();
        assert_eq!(occupied_subcells, vec![(passenger_id, sub_cell)]);
    }

    #[test]
    fn a_refused_drop_restores_the_head_and_ammo_and_clears_discovery() {
        let rules = drop_test_rules();
        for human in [false, true] {
            let mut sim = Simulation::new();
            let (aircraft_id, passenger_id) = (1, 2);
            insert_loaded_paradrop_pair(&mut sim, aircraft_id, passenger_id);
            let americans = sim.interner.intern("Americans");
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    americans, 0, None, human, 0, 10,
                ));
            sim.substrate
                .entities
                .get_mut(passenger_id)
                .unwrap()
                .seldom
                .discovery
                .set_discovered_by_current_house_for_test(true);
            sim.substrate
                .entities
                .get_mut(aircraft_id)
                .unwrap()
                .mission_leaf
                .set_paradrop_passes_for_test(2);
            block_three_spots(&mut sim, (51, 20));
            let rearm = sim
                .substrate
                .entities
                .get(aircraft_id)
                .unwrap()
                .seldom
                .rearm_timer
                .timer();

            drop_payload(
                &mut sim,
                aircraft_id,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );

            assert!(chute_sounds(&sim.sound_events).is_empty());
            assert_eq!(
                cargo(&sim.substrate.entities, aircraft_id),
                vec![passenger_id]
            );
            assert_eq!(ammo(&sim.substrate.entities, aircraft_id), 4);
            let plane = sim.substrate.entities.get(aircraft_id).unwrap();
            assert_eq!(
                plane.mission_leaf.as_aircraft().unwrap().paradrop_passes(),
                2
            );
            assert_eq!(plane.seldom.rearm_timer.timer(), rearm);
            let passenger = sim.substrate.entities.get(passenger_id).unwrap();
            assert_eq!(
                passenger.passenger_role().inside_transport_id(),
                Some(aircraft_id)
            );
            assert!(!passenger.is_falling_down());
            assert!(passenger.lifecycle.object_alive() && passenger.lifecycle.in_limbo());
            assert!(
                !passenger.lifecycle.cell_marked() && !passenger.seldom.in_logic_vector.is_member()
            );
            assert_eq!(
                passenger.seldom.discovery.discovered_by_current_house(),
                human
            );
            assert!(
                !sim.substrate
                    .occupancy
                    .contains_entity(51, 20, passenger_id)
            );
        }
    }

    #[test]
    fn ares_a_unit_passenger_drops_from_the_centre_of_the_planes_cell() {
        use crate::rules::locomotor_type::LocomotorKind;
        use crate::sim::movement::locomotor::LocomotorState;
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n[AircraftTypes]\n0=PDPLANE\n\
                 [BuildingTypes]\n[E1]\nStrength=100\n[MTNK]\nStrength=300\n\
                 [PDPLANE]\nStrength=400\nAmmo=100\n",
            ),
            &IniFile::empty(),
        )
        .expect("unit drop rules should parse");
        let mut sim = Simulation::new();
        insert_loaded_paradrop_pair(&mut sim, 1, 2);
        sim.substrate.entities.remove(2);
        let mut tank = GameEntity::new_at_frame_zero_for_test(
            2,
            50,
            20,
            0,
            0,
            sim.interner.intern("Americans"),
            crate::sim::combat::Health::new(300),
            sim.interner.intern("MTNK"),
            EntityCategory::Unit,
            0,
            0,
            true,
        );
        tank.set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
        sim.substrate.entities.insert(tank);
        let plane_z = 1500;
        let plane = sim.substrate.entities.get_mut(1).unwrap();
        plane.position.put_world_xy([50 * 256 + 30, 20 * 256 + 200]);
        plane.position.set_exact_z_leptons_for_test(Some(plane_z));
        plane.locomotor = Some(LocomotorState::for_test_kind(LocomotorKind::Fly));

        OBSERVED.with(|log| *log.borrow_mut() = Some(Vec::new()));
        drop_payload(
            &mut sim,
            1,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let observed = OBSERVED.with(|log| log.borrow_mut().take()).unwrap();

        let centre = [50 * 256 + 128, 20 * 256 + 128, plane_z - 1];
        assert_eq!(observed[0], Observed::SpawnParachuted(2, centre));
        assert!(
            !observed
                .iter()
                .any(|call| matches!(call, Observed::Queue(..) | Observed::DoAction(..))),
            "{observed:?}"
        );
        assert!(cargo(&sim.substrate.entities, 1).is_empty());
        let tank = sim.substrate.entities.get(2).unwrap();
        assert!(tank.is_falling_down() && !tank.lifecycle.in_limbo());
        assert_eq!(
            (tank.position.rx(), tank.position.ry()),
            (50, 20),
            "not half a cell aside"
        );
        assert_eq!(
            ground_pose::position_world_coord(&tank.position),
            DriveCoord {
                x: centre[0],
                y: centre[1],
                z: centre[2]
            }
        );
        assert_eq!(chute_sounds(&sim.sound_events), vec![(50, 20)]);
    }

    #[test]
    fn attach_failed_retry_clears_peer_radio_contact_to_passenger() {
        let mut sim = Simulation::new();
        let rules = drop_test_rules();
        let aircraft_id = 1;
        let missing_passenger_id = 7;
        let peer_id = 9;
        insert_loaded_paradrop_pair(&mut sim, aircraft_id, 2);
        sim.substrate.entities.remove(2);
        let cargo_hold = sim
            .substrate
            .entities
            .get_mut(aircraft_id)
            .unwrap()
            .passenger_role_mut_for_test()
            .cargo_mut()
            .unwrap();
        cargo_hold.clear_contents();
        cargo_hold.board_forced_chain(&[(missing_passenger_id, 1.0)]);

        let mut peer = GameEntity::test_default(peer_id, "E1", "Americans", 11, 10);
        peer.set_owner_for_test(sim.interner.intern("Americans"));
        peer.set_type_ref_for_test(sim.interner.intern("E1"));
        peer.mark_live_contact_with(missing_passenger_id);
        sim.substrate.entities.insert(peer);

        drop_payload(
            &mut sim,
            aircraft_id,
            &rules,
            &mut crate::sim::world::FrameEffects::default(),
        );

        assert!(chute_sounds(&sim.sound_events).is_empty());
        assert_eq!(
            cargo(&sim.substrate.entities, aircraft_id),
            vec![missing_passenger_id]
        );
        assert!(
            !sim.substrate
                .entities
                .get(peer_id)
                .unwrap()
                .has_live_contact_with(missing_passenger_id),
            "attach-failed retry should clear stale peer radio contacts"
        );
    }

    #[test]
    fn cargo_departure_paradrop_preserves_early_state_and_unwinds_reveal_failure() {
        use crate::sim::movement::locomotor::LocomotorState;
        for post_attach in [false, true] {
            let mut sim = Simulation::new();
            let rules = drop_test_rules();
            insert_loaded_paradrop_pair(&mut sim, 1, 2);
            let mut loco = LocomotorState::from_object_type(rules.object("E1").unwrap(), 0);
            loco.set_layer_for_test(MovementLayer::Bridge);
            {
                let passenger = sim.substrate.entities.get_mut(2).unwrap();
                passenger.locomotor = Some(loco);
                passenger.lifecycle.set_object_alive_for_test(post_attach);
                passenger.lifecycle.set_cell_marked_for_test(post_attach);
            }
            let mut peer = GameEntity::test_default(9, "E1", "Americans", 30, 30);
            peer.mark_live_contact_with(2);
            sim.substrate.entities.insert(peer);
            {
                let aircraft = sim.substrate.entities.get_mut(1).unwrap();
                aircraft.set_gunner_selection_for_test(99, -1);
                let cargo = aircraft.passenger_role_mut_for_test().cargo_mut().unwrap();

                let real = cargo.passengers()[0];
                cargo.set_passengers_for_test(vec![real, 1234]);
                cargo.set_passenger_sizes_for_test(vec![7.0, 3.0]);
            }
            let held = serde_json::to_value(
                sim.substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .passenger_role()
                    .cargo(),
            )
            .unwrap();
            let rng_before = sim.scenario_rng.state();
            drop_payload(
                &mut sim,
                1,
                &rules,
                &mut crate::sim::world::FrameEffects::default(),
            );
            let aircraft = sim.substrate.entities.get(1).unwrap();
            assert_eq!(
                serde_json::to_value(aircraft.passenger_role().cargo()).unwrap(),
                held
            );
            assert_eq!(aircraft.current_weapon_number(), 99);
            assert_eq!(ammo(&sim.substrate.entities, 1), 4);
            let passenger = sim.substrate.entities.get(2).unwrap();
            assert_eq!(passenger.passenger_role().inside_transport_id(), Some(1));
            assert!(passenger.lifecycle.in_limbo());
            assert_eq!(passenger.lifecycle.cell_marked(), post_attach);
            assert!(!passenger.seldom.in_logic_vector.is_member());
            assert!(!passenger.is_falling_down());
            assert_eq!(
                passenger.locomotor.as_ref().unwrap().layer(),
                MovementLayer::Bridge
            );
            assert_eq!(
                sim.substrate
                    .entities
                    .get(9)
                    .unwrap()
                    .has_live_contact_with(2),
                !post_attach
            );

            let gattling_owner = crate::sim::combat::gattling::gattling_sound_owner(2);
            assert!(
                sim.sound_events.iter().all(|event| match event {
                    SimSoundEvent::ObjectSoundDetached { owner: 2 } => true,
                    SimSoundEvent::GattlingLoopRelease { owner } => *owner == gattling_owner,
                    _ => false,
                }),
                "post_attach={post_attach}: {:?}",
                sim.sound_events
            );
            assert!(chute_sounds(&sim.sound_events).is_empty());
            if !post_attach {
                assert_eq!(sim.scenario_rng.state(), rng_before);
            }
            if post_attach {
                sim.substrate
                    .entities
                    .get_mut(2)
                    .unwrap()
                    .lifecycle
                    .set_cell_marked_for_test(false);
                drop_payload(
                    &mut sim,
                    1,
                    &rules,
                    &mut crate::sim::world::FrameEffects::default(),
                );
                let cargo = sim
                    .substrate
                    .entities
                    .get(1)
                    .unwrap()
                    .passenger_role()
                    .cargo()
                    .unwrap();
                assert_eq!(cargo.passengers(), vec![1234]);
                assert_eq!(cargo.passenger_sizes(), vec![3.0]);
                assert_eq!(cargo.total_size(), 3);
                let passenger = sim.substrate.entities.get(2).unwrap();
                assert!(passenger.is_falling_down());
                assert!(
                    passenger.lifecycle.cell_marked()
                        && passenger.seldom.in_logic_vector.is_member()
                );
                assert!(!passenger.passenger_role().is_inside_transport());
                assert_eq!(chute_sounds(&sim.sound_events).len(), 1);
            }
        }
    }
}
