use super::*;

#[path = "wall_replacement_retail_tests.rs"]
mod replacement_retail_tests;
use crate::rules::ini_parser::IniFile;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::infantry_entry::InfantryEntryArgs;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::native_identity::native_identity_cursor;
use crate::sim::overlay_grid::damage_wall_overlay_with_terrain;
use crate::sim::rng::SimRng;
use crate::sim::world::entry_test_fixture;
use crate::sim::world::sim_frame_upkeep::hash_state_every;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::world::sim_state_access::overlay_cell_mut_for_test;
use crate::sim::world::techno_ai::batch_target_scans;

const RULES: &str = "[BuildingTypes]\n1=WALLB\n[WALLB]\nWall=yes\nFoundation=1x1\nStrength=300\n\
     [InfantryTypes]\n2=WALLI\n3=WOODI\n\
     [WALLI]\nSpeedType=Foot\nStrength=100\nPrimary=WALLGUN\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [WOODI]\nSpeedType=Foot\nStrength=100\nPrimary=WOODGUN\n\
     Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
     [VehicleTypes]\n0=TRUCK\n1=WALLV\n2=WOODV\n\
     [TRUCK]\nSpeedType=Wheel\nStrength=100\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [WALLV]\nSpeedType=Wheel\nStrength=100\nPrimary=WALLGUN\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [WOODV]\nSpeedType=Wheel\nStrength=100\nPrimary=WOODGUN\n\
     Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
     [WALLGUN]\nDamage=10\nROF=20\nRange=5\nProjectile=TESTPROJ\nWarhead=WALLWH\n\
     [WOODGUN]\nDamage=10\nROF=20\nRange=5\nProjectile=TESTPROJ\nWarhead=WOODWH\n\
     [TESTPROJ]\nAG=yes\n\
     [Warheads]\n2=WALLWH\n3=WOODWH\n\
     [WALLWH]\nWall=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
     [WOODWH]\nWood=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n\
     [O2]\nWall=yes\nStrength=300\n\
     [O3]\nWall=yes\nArmor=wood\nStrength=100\n";

const ENGINEER: u64 = 90;
const TRUCK: u64 = 91;
const WALLI: u64 = 92;
const WOODI: u64 = 93;
const WALLV: u64 = 94;
const WOODV: u64 = 95;

fn wall_fixture() -> (
    Simulation,
    RuleSet,
    crate::rules::overlay_types::OverlayTypeRegistry,
) {
    let (mut sim, rules, registry) = entry_test_fixture::fixture_with_rules_and_fixed_art(
        RULES,
        &IniFile::from_str("[WALLB]\nToOverlay=O2\n[O2]\nDamageLevels=3\n"),
    );
    let owner = sim.intern("Americans");
    for (id, name, category, kind) in [
        (
            ENGINEER,
            "ENGINEER",
            EntityCategory::Infantry,
            LocomotorKind::Walk,
        ),
        (TRUCK, "TRUCK", EntityCategory::Unit, LocomotorKind::Drive),
        (
            WALLI,
            "WALLI",
            EntityCategory::Infantry,
            LocomotorKind::Walk,
        ),
        (
            WOODI,
            "WOODI",
            EntityCategory::Infantry,
            LocomotorKind::Walk,
        ),
        (WALLV, "WALLV", EntityCategory::Unit, LocomotorKind::Drive),
        (WOODV, "WOODV", EntityCategory::Unit, LocomotorKind::Drive),
    ] {
        let mut mover = GameEntity::test_default(id, name, "Americans", 15, 15);
        mover.set_owner_for_test(owner);
        mover.set_type_ref_for_test(sim.intern(name));
        mover.set_category_for_test(category);
        mover.set_in_playfield(true);
        mover.locomotor = Some(LocomotorState::for_test_kind(kind));
        sim.substrate.entities.insert(mover);
    }
    (sim, rules, registry)
}

fn map_wall(sim: &mut Simulation, overlay: u8, data: u8) {
    sim.overlay_grid
        .as_mut()
        .unwrap()
        .place_overlay(16, 15, overlay, data);
    overlay_cell_mut_for_test(sim.resolved_terrain.as_ref(), &mut sim.overlay_grid, 16, 15)
        .overlay_id = Some(overlay);
}

fn entry(sim: &Simulation, rules: &RuleSet, id: u64) -> Result<u8, String> {
    let cell = sim
        .resolved_terrain
        .as_ref()
        .unwrap()
        .native_cell_identity((16, 15));
    foot_can_enter(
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
        id,
        cell,
        InfantryEntryArgs::REPAIR,
        rules,
    )
}

#[test]
fn a_wall_built_in_play_refuses_a_mover_that_cannot_shoot_it() {
    let (mut sim, rules, registry) = wall_fixture();
    for id in [ENGINEER, TRUCK] {
        assert_eq!(entry(&sim, &rules, id), Ok(0));
    }
    assert!(
        sim.spawn_object_at_height_with_overlay_registry(
            "WALLB",
            "Americans",
            16,
            15,
            0,
            0,
            &rules,
            &registry,
        )
        .is_some()
    );

    for id in [ENGINEER, TRUCK] {
        assert_eq!(entry(&sim, &rules, id), Ok(7), "{id}");
    }
}

#[test]
fn a_map_wall_destroyed_in_play_admits_movers_again() {
    let (mut sim, rules, registry) = wall_fixture();
    map_wall(&mut sim, 2, 0);
    for id in [ENGINEER, TRUCK] {
        assert_eq!(entry(&sim, &rules, id), Ok(7), "{id}");
    }
    let destroyed = damage_wall_overlay_with_terrain(
        sim.overlay_grid.as_mut().unwrap(),
        &registry,
        sim.resolved_terrain.as_mut(),
        16,
        15,
        -1,
        &mut SimRng::new(1),
    );
    assert_eq!(destroyed.destroyed_cells, vec![(16, 15)]);
    for id in [ENGINEER, TRUCK] {
        assert_eq!(entry(&sim, &rules, id), Ok(0), "{id}");
    }
}

#[test]
fn a_mover_that_can_shoot_a_wall_prices_it_by_its_owner() {
    let (mut sim, rules, _) = wall_fixture();
    map_wall(&mut sim, 2, 0);

    for id in [WALLI, WALLV] {
        assert_eq!(entry(&sim, &rules, id), Ok(5), "{id}");
    }
    let owner = sim.intern("Americans");
    sim.overlay_grid
        .as_mut()
        .unwrap()
        .set_wall_owner(16, 15, owner);
    for id in [WALLI, WALLV] {
        assert_eq!(entry(&sim, &rules, id), Ok(4), "{id}");
    }

    let other = sim.intern("Russians");
    sim.overlay_grid
        .as_mut()
        .unwrap()
        .set_wall_owner(16, 15, other);
    sim.house_alliances_mut_for_test()
        .entry("RUSSIANS".into())
        .or_default()
        .insert("AMERICANS".into());
    for id in [WALLI, WALLV] {
        assert_eq!(entry(&sim, &rules, id), Ok(5), "{id}");
    }
    sim.house_alliances_mut_for_test()
        .entry("AMERICANS".into())
        .or_default()
        .insert("RUSSIANS".into());
    for id in [WALLI, WALLV] {
        assert_eq!(entry(&sim, &rules, id), Ok(4), "{id}");
    }
}

#[test]
fn only_a_unit_takes_the_wood_route_against_a_wooden_wall() {
    let (mut sim, rules, _) = wall_fixture();
    map_wall(&mut sim, 3, 0);

    assert_eq!(entry(&sim, &rules, WOODV), Ok(5));

    assert_eq!(entry(&sim, &rules, WOODI), Ok(7));
    map_wall(&mut sim, 2, 0);
    assert_eq!(entry(&sim, &rules, WOODV), Ok(7));
}

#[test]
fn infantry_ignores_a_wall_at_its_last_damage_stage() {
    let (mut sim, rules, _) = wall_fixture();

    map_wall(&mut sim, 2, 0x30);
    for id in [WALLI, ENGINEER] {
        assert_eq!(entry(&sim, &rules, id), Ok(0), "{id}");
    }

    assert_eq!(entry(&sim, &rules, WALLV), Ok(5));
    map_wall(&mut sim, 2, 0x20);
    assert_eq!(entry(&sim, &rules, ENGINEER), Ok(7));
}

#[test]
fn the_land_row_refuses_after_the_wall_arm() {
    let (mut sim, rules, _) = wall_fixture();
    map_wall(&mut sim, 2, 0);
    assert_eq!(entry(&sim, &rules, WALLI), Ok(5));

    sim.resolved_terrain
        .as_mut()
        .unwrap()
        .cell_mut_for_test(16, 15)
        .unwrap()
        .speed_costs
        .foot = Some(crate::rules::terrain_rules::test_speed_percent(0));
    assert_eq!(entry(&sim, &rules, WALLI), Ok(7));
}

fn assert_retail_wall_fire_profile(
    profile_path: &'static str,
    wall_name: &str,
    native_path: &'static str,
) {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};

    let Some((root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    if !crate::test_fixture::RECORDED_STOCK_START_IDS {
        return;
    }
    let profile = crate::test_fixture::json(profile_path);
    let native = crate::test_fixture::json(native_path);
    let launch: crate::skirmish_launch::SkirmishLaunchSession =
        serde_json::from_value(profile["launch"].clone()).unwrap();
    let map_name = launch.selected_map_file.as_deref().unwrap().to_owned();
    let selected =
        crate::map::source::load_map_by_name_or_path_with_assets(&root, &map_name, &assets)
            .unwrap();
    assert_eq!(
        serde_json::to_value(selected.source).unwrap()["source_sha256"],
        "7a390de363f79743dd54897a49302869a795f839f3387ff03e8c0b70a519e17e",
        "physical XMP source, including loose-file precedence"
    );
    let mut scene = crate::headless_scenario::load_session(
        &root,
        &map_name,
        profile["seed"].as_u64().unwrap() as u32,
        launch,
    )
    .unwrap();

    batch_path_searches(&mut scene.runtime.simulation.path_batch);
    batch_target_scans(&mut scene.runtime.simulation.scan_batch);

    hash_state_every(
        &mut scene.runtime.simulation.state_hash_interval,
        std::num::NonZeroU64::MAX,
    );
    let initial_hash = scene.sim().state_hash();
    let owner = scene.sim().session.current_house().unwrap();
    let orders: Vec<_> = profile["commands"]
        .as_array()
        .unwrap()
        .iter()
        .map(|record| {
            assert_eq!(record["owner"], "JIM-OBSERVER");
            CommandEnvelope::new(
                owner,
                record["issue_after_step"].as_u64().unwrap(),
                serde_json::from_value::<Command>(record["payload"].clone()).unwrap(),
            )
        })
        .collect();
    let (attacker_id, source) = orders
        .iter()
        .find_map(|order| match order.payload {
            Command::ForceAttackCell {
                attacker_id,
                target_rx,
                target_ry,
            } => Some((attacker_id, (target_rx, target_ry))),
            _ => None,
        })
        .expect("the profile must exercise an ordinary Cell attack");
    let tank = scene.sim().entities().get(attacker_id).unwrap();
    assert_eq!(scene.sim().resolve(tank.type_ref()), "MTNK");
    assert_eq!(tank.owner(), owner);
    let registry = scene.runtime.resources.rules.overlay_registry();
    let wall = registry.id_for_name(wall_name).unwrap();
    let flags = registry.flags(wall).unwrap();
    let native_type = native["cases"][0]["input"]["wall_types"]
        .as_array()
        .unwrap()
        .iter()
        .find(|row| row["index"].as_u64() == Some(u64::from(wall)))
        .unwrap();
    assert_eq!(native_type["name"], wall_name);
    assert!(flags.wall);
    assert_eq!(flags.armor_is_wood, native_type["armor"] == 6);
    assert_eq!(
        i64::from(flags.strength),
        native_type["strength"].as_i64().unwrap()
    );
    assert_eq!(
        i64::from(flags.damage_levels),
        native_type["damage_levels"].as_i64().unwrap()
    );
    let damage_levels = flags.damage_levels;
    if wall_name == "GAWALL" {
        let rules = &scene.runtime.resources.rules;
        let building = rules.object(wall_name).unwrap();

        assert!(building.wall);
        assert_eq!((building.cost, building.tech_level), (100, 1));
        assert_eq!(building.image, "GAWALL");
        assert_eq!(
            building.prerequisite,
            [crate::rules::prerequisite::Prerequisite::Building(
                rules.building_type_index("GAPILE").unwrap(),
            )]
        );
        assert!(building.prerequisite_override.is_empty());
        let foundation = crate::rules::foundation::foundation_def(building.foundation.name());
        assert_eq!((foundation.width, foundation.height), (1, 1));
        assert_eq!(building.to_overlay.as_deref(), Some("GAWALL"));
        assert_eq!(
            building
                .to_overlay
                .as_deref()
                .and_then(|name| registry.id_for_name(name)),
            Some(wall)
        );
        assert_eq!(
            rules.production.wall_build_speed_coefficient,
            crate::util::native_x87::NativeF64Bits::from_bits(3.0_f64.to_bits())
        );
    }
    let weapon = scene.runtime.resources.rules.weapon("105mm").unwrap();
    assert_eq!(weapon.damage, 65);

    let rearm = u64::try_from(weapon.rof).unwrap() + 3;
    assert_eq!(weapon.warhead.as_deref(), Some("AP"));
    let warhead = scene.runtime.resources.rules.warhead("AP").unwrap();
    assert!(warhead.wall && warhead.wood && !warhead.wall_absolute_destroyer);
    let initial = scene
        .sim()
        .overlay_grid
        .as_ref()
        .unwrap()
        .cell(source.0, source.1);
    let paid_wall = wall_name == "GAWALL";
    assert_eq!(initial.overlay_id, (!paid_wall).then_some(wall));
    assert_eq!(initial.overlay_data, if paid_wall { 0 } else { 5 });
    let cell = scene
        .sim()
        .resolved_terrain
        .as_ref()
        .unwrap()
        .cell(source.0, source.1)
        .unwrap();
    assert_eq!((cell.level, cell.slope_type), (4, 0));
    let mut source_present = !paid_wall;
    let mut partial_seen = false;
    let mut inline_child_admission_seen = false;
    let mut first_partial_at = None;
    let mut shot_frames = Vec::new();
    let mut removed_at = None;
    let mut shots = 0;
    let mut shots_at_removal = None;
    let patch: Vec<_> = profile["terrain_cells"]
        .as_array()
        .unwrap()
        .iter()
        .map(|at| {
            (
                at[0].as_u64().unwrap() as u16,
                at[1].as_u64().unwrap() as u16,
            )
        })
        .collect();

    let profile_ticks = profile["ticks"].as_u64().unwrap();
    let mut step = 0;
    while step < 4 * profile_ticks && removed_at.is_none_or(|at| step < at + rearm) {
        step += 1;
        let before: Vec<_> = patch
            .iter()
            .map(|&(x, y)| *scene.sim().overlay_grid.as_ref().unwrap().cell(x, y))
            .collect();
        let due: Vec<_> = orders
            .iter()
            .filter(|order| order.execute_tick == step - 1)
            .cloned()
            .collect();
        let output = scene
            .runtime
            .advance_frame(
                &due,
                22,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(output.tick.frame_committed);
        for _ in output
            .fire_events
            .iter()
            .filter(|event| event.attacker_id == attacker_id)
        {
            shots += 1;
            shot_frames.push(step);
        }
        let sim = scene.sim();
        let grid = sim.overlay_grid.as_ref().unwrap();
        for (&at, old) in patch.iter().zip(&before) {
            let now = grid.cell(at.0, at.1);
            if now == old {
                continue;
            }
            if damage_levels == 3
                && old.overlay_id == Some(wall)
                && old.overlay_data >> 4 == 1
                && now.overlay_id == Some(wall)
                && now.overlay_data >> 4 == 2
            {
                inline_child_admission_seen |=
                    patch.iter().zip(&before).any(|(&neighbor, prior)| {
                        at.0.abs_diff(neighbor.0) + at.1.abs_diff(neighbor.1) == 1
                            && prior.overlay_id == Some(wall)
                            && prior.overlay_data < 0x10
                    });
            }
            if now.overlay_id.is_none() {

                assert!(output.overlay_updates.iter().all(|e| (e.rx, e.ry) != at));
            } else {
                let updates: Vec<_> = output
                    .overlay_updates
                    .iter()
                    .filter(|e| (e.rx, e.ry) == at)
                    .collect();
                assert!(
                    !updates.is_empty(),
                    "live frame publication for {at:?} at {step}"
                );

                for update in updates {
                    assert_eq!(Some(update.overlay_id), now.overlay_id);
                    assert_eq!(update.frame, now.overlay_data);
                }
            }
        }
        let live = grid.cell(source.0, source.1);
        if live.overlay_id == Some(wall) {
            source_present = true;
            if paid_wall {
                assert_eq!(live.wall_owner, Some(owner), "paid wall retains its owner");
            }
        }
        if live.overlay_id == Some(wall) && live.overlay_data >> 4 != 0 {
            partial_seen = true;
            first_partial_at.get_or_insert(step);
        }
        if source_present && live.overlay_id.is_none() && removed_at.is_none() {
            assert!(
                partial_seen,
                "ordinary fire first damages the connected source"
            );
            assert!(
                sim.entities()
                    .get(attacker_id)
                    .unwrap()
                    .attack_target
                    .target()
                    .is_none(),
                "AreaDamage4896BA restores targets synchronously after wall cleanup"
            );
            assert!(sim.dirty_cells.radar().contains(&source));
            assert!(sim.dirty_cells.tactical_for_test().contains(&source));
            removed_at = Some(step);
            shots_at_removal = Some(shots);
        }
    }
    println!(
        "authored_fence_integration initial_hash={initial_hash} partial={first_partial_at:?} removed={removed_at:?} shot_frames={shot_frames:?}"
    );
    assert!(removed_at.is_some(), "ordinary AP fire opens the fence");
    if paid_wall {

        if !scene.runtime.resources.rules.ares() {
            assert!(
                inline_child_admission_seen,
                "ordinary AP reaches stage two beside a pristine same-type child"
            );
        }
        let house = scene.sim().houses.get(&owner).unwrap();
        assert_eq!(house.economy().credits(), 8500);
        assert_eq!(house.economy().spent_credits(), 1500);
    }
    assert!(shots >= 2, "the real weapon reaches repeated impacts");
    assert_eq!(
        Some(shots),
        shots_at_removal,
        "the tank stops firing at the expired Cell target"
    );
    let tank = scene.sim().entities().get(attacker_id).unwrap();
    assert!(tank.attack_target.target().is_none());
    assert_eq!(
        tank.mission.current().known(),
        Some(crate::rules::mission_data::MissionType::Guard)
    );
}
