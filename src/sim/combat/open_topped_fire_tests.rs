use crate::headless_scenario::HeadlessScenario;
use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::world::{SimFrameOutput, TickLane};

struct Fortress {
    scenario: HeadlessScenario,
    bfrt: u64,

    gis: Vec<u64>,
    cell: (u16, u16),
}

fn retail_dustbowl_battle_fortress() -> Fortress {
    retail_dustbowl_battle_fortress_boarded(5)
}

fn retail_dustbowl_battle_fortress_boarded(riders: u16) -> Fortress {
    let dir = std::env::var("RA2_DIR")
        .ok()
        .filter(|path| !path.trim().is_empty())
        .map(std::path::PathBuf::from)
        .unwrap_or_else(|| {
            crate::test_fixture::game_config()
                .expect("set RA2_DIR or provide config.toml for this ignored test")
                .paths
                .ra2_dir
        });
    let mut scenario =
        crate::headless_scenario::load(&dir, "Dustbowl.mmx", 0x00C0_FFEE).expect("Dustbowl loads");
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut scenario.runtime;
    let rules = &resources.rules;
    for (name, side) in [("Americans", 0), ("Russians", 1)] {
        let house = sim.interner.intern(name);
        sim.houses.get_or_register_for_test(house, || {
            HouseState::new(house, side, None, true, 10_000, 10)
        });
    }
    let (bfrt, x, y) = (40..100_u16)
        .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let grid = sim.path_grid()?;
            let terrain = sim.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x - 2..=x + 12).all(|cx| {
                (y - 1..=y + 4).all(|cy| {
                    terrain.cell(cx, cy).is_some_and(|cell| cell.level == level)
                        && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                })
            });
            if !open {
                return None;
            }
            let bfrt = sim.spawn_object("BFRT", "Americans", x, y, 0, rules)?;
            Some((bfrt, x, y))
        })
        .expect("open level ground for the fight");

    for (plant, owner) in [("GAPOWR", "Americans"), ("NAPOWR", "Russians")] {
        (20..120_u16)
            .flat_map(|py| (20..120_u16).map(move |px| (px, py)))
            .filter(|&(px, py)| px.abs_diff(x).max(py.abs_diff(y)) >= 16)
            .find_map(|(px, py)| sim.spawn_object(plant, owner, px, py, 0, rules))
            .unwrap_or_else(|| panic!("room for {plant}"));
    }
    for (house, ally) in [
        ("AMERICANS", "PLAYER"),
        ("PLAYER", "AMERICANS"),
        ("RUSSIANS", "PLAYER"),
        ("PLAYER", "RUSSIANS"),
    ] {
        sim.house_alliances_mut_for_test()
            .entry(house.to_string())
            .or_default()
            .insert(ally.to_string());
    }
    sim.resolve_type_handles(rules);
    let mut fortress = Fortress {
        scenario,
        bfrt,
        gis: Vec::new(),
        cell: (x, y),
    };
    for _ in 0..riders {
        let rider = board_infantry(&mut fortress, "E1");
        fortress.gis.push(rider);
    }
    fortress
}

fn board_infantry(fortress: &mut Fortress, kind: &str) -> u64 {
    let (x, y) = fortress.cell;
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut fortress.scenario.runtime;
    let rider = sim
        .spawn_object_with_overlay_registry(
            kind,
            "Americans",
            x - 2,
            y + 2,
            0,
            &resources.rules,
            resources.rules.overlay_registry(),
        )
        .unwrap_or_else(|| panic!("{kind} spawns"));
    sim.resolve_type_handles(&resources.rules);
    let enter = order(
        fortress,
        Command::clicked_mission(rider, MissionType::Enter, TargetKind::Entity(fortress.bfrt)),
    );
    retail_frame(&mut fortress.scenario, vec![enter]);
    for _ in 0..300 {
        if fortress
            .scenario
            .sim()
            .substrate
            .entities
            .get(rider)
            .is_some_and(|entity| {
                entity.passenger_role().open_transport_id() == Some(fortress.bfrt)
            })
        {
            return rider;
        }
        retail_frame(&mut fortress.scenario, Vec::new());
    }
    panic!("{kind} must finish player-ordered boarding");
}

fn retail_frame(scenario: &mut HeadlessScenario, orders: Vec<CommandEnvelope>) -> SimFrameOutput {
    scenario
        .runtime
        .advance_frame(
            &orders,
            crate::headless_scenario::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("retail frame")
}

fn spawn_enemy(fortress: &mut Fortress, kind: &str, cell: (u16, u16)) -> u64 {
    let crate::sim::runtime::SimRuntime {
        simulation: sim,
        resources,
    } = &mut fortress.scenario.runtime;
    let id = sim
        .spawn_object(kind, "Russians", cell.0, cell.1, 0, &resources.rules)
        .expect("enemy spawns");
    sim.resolve_type_handles(&resources.rules);
    id
}

fn order(fortress: &Fortress, payload: Command) -> CommandEnvelope {
    let sim = fortress.scenario.sim();
    CommandEnvelope::new(
        sim.interner.get("Americans").expect("Americans house"),
        sim.session.tick() + 1,
        payload,
    )
}

fn distance(fortress: &Fortress, a: u64, b: u64) -> i32 {
    let entities = &fortress.scenario.sim().substrate.entities;
    let [a, b] = [a, b].map(|id| {
        let coord = position_world_coord(&entities.get(id).expect("object lives").position);
        [coord.x, coord.y, coord.z]
    });
    crate::util::native_x87::distance_3d_leptons(a, b)
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_battle_fortress_riders_fire_from_its_ports() {
    let mut fortress = retail_dustbowl_battle_fortress();
    let (x, y) = fortress.cell;
    let (bfrt, gis) = (fortress.bfrt, fortress.gis.clone());
    {
        let sim = fortress.scenario.sim();
        let transport = sim.substrate.entities.get(bfrt).unwrap();
        let cargo = transport.passenger_role().cargo().expect("a transport");
        assert_eq!(
            cargo.passengers(),
            gis.iter().rev().copied().collect::<Vec<_>>()
        );
        for &id in &gis {
            let gi = sim.substrate.entities.get(id).unwrap();
            assert_eq!(gi.passenger_role().inside_transport(), Some((bfrt, true)));
            assert!(gi.lifecycle.in_limbo());
            assert_eq!(gi.mission.current().known(), Some(MissionType::Guard));
            assert!(gi.attack_target.target().is_none());

            assert_eq!(
                (gi.position.rx(), gi.position.ry()),
                (transport.position.rx(), transport.position.ry()),
                "GI {id} boards in the Fortress's cell"
            );
        }
    }
    let enemy = spawn_enemy(&mut fortress, "TANY", (x + 4, y + 4));
    let reach = distance(&fortress, bfrt, enemy);
    assert!((1408..1792).contains(&reach), "{reach}");

    let (ports, bfrt_z) = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &fortress.scenario.runtime;
        let rules = &resources.rules;
        let object = rules.object("BFRT").unwrap();
        let transport = sim.substrate.entities.get(bfrt).unwrap();
        let ports: [crate::rules::flh::Flh; 5] =
            std::array::from_fn(|port| object.alternate_fire_flh(port));
        (
            ports,
            crate::sim::movement::ground_pose::object_world_z_leptons(
                transport,
                sim.resolved_terrain.as_ref(),
            ),
        )
    };
    let mut first_volley = None;
    let mut shots = Vec::new();
    for frame in 0..300 {
        let output = retail_frame(&mut fortress.scenario, Vec::new());
        let sim = fortress.scenario.sim();
        for event in &output.fire_events {
            assert_ne!(event.attacker_id, bfrt, "the Fortress is out of range");
            assert!(gis.contains(&event.attacker_id));
            assert_eq!(sim.interner.resolve(event.weapon_id), "Para");
            shots.push((frame, event.attacker_id, event.fire_coord));
        }
        let Some(target) = sim.substrate.entities.get(enemy) else {
            break;
        };
        if first_volley.is_none() && !output.fire_events.is_empty() {
            first_volley = Some((output.fire_events.len(), 200 - target.health.current()));
        }
        if target.health.current() == 0 || !target.lifecycle.object_alive() {
            break;
        }
    }

    let (volley, damage) = first_volley.expect("the riders fire");
    println!("first volley: {volley} shots, {damage} damage");
    assert_eq!(
        damage,
        30 * volley as i32,
        "ftol(25 * 1.2f) a shot at SSA 100%"
    );
    let sim = fortress.scenario.sim();
    let mut firing_ports = std::collections::BTreeSet::new();
    for &(frame, rider, coord) in &shots {
        let cargo = sim
            .substrate
            .entities
            .get(bfrt)
            .unwrap()
            .passenger_role()
            .cargo()
            .unwrap();
        let port = cargo
            .passengers()
            .iter()
            .position(|&id| id == rider)
            .unwrap();

        firing_ports.insert(port);
        let flh = ports[port];
        let gi = sim.substrate.entities.get(rider).unwrap();
        let own = crate::sim::movement::ground_pose::position_world_coord(&gi.position);
        println!("frame {frame}: rider {rider} port {port} FLH {flh:?} fires from {coord:?}");
        assert_eq!(coord.z, bfrt_z + flh.height, "port {port} height");
        assert_ne!(
            (coord.x, coord.y),
            (own.x, own.y),
            "port {port} is off-centre"
        );
    }
    assert_eq!(
        firing_ports,
        (0..5).collect(),
        "all five boarded riders fire from their own ports"
    );
    assert!(
        sim.substrate
            .entities
            .get(enemy)
            .is_none_or(|target| !target.lifecycle.object_alive() || target.health.current() == 0),
        "the riders kill Tanya"
    );

    let experience = |id: u64| {
        f32::from_bits(
            sim.substrate
                .entities
                .get(id)
                .unwrap()
                .veterancy
                .raw()
                .bits(),
        )
    };
    assert!(experience(bfrt) > 0.0, "the kill pays the Fortress");
    for &id in &gis {
        assert_eq!(experience(id), 0.0, "not the rider");
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_battle_fortress_orders_reach_its_riders() {
    let mut fortress = retail_dustbowl_battle_fortress();
    let (x, y) = fortress.cell;
    let (bfrt, gis) = (fortress.bfrt, fortress.gis.clone());
    let apocalypse = spawn_enemy(&mut fortress, "APOC", (x + 12, y));
    let targets = |fortress: &Fortress| -> Vec<Option<TargetKind>> {
        gis.iter()
            .map(|&id| {
                let entities = &fortress.scenario.sim().substrate.entities;
                entities.get(id).unwrap().attack_target.target()
            })
            .collect()
    };

    let attack = order(
        &fortress,
        Command::Attack {
            attacker_id: bfrt,
            target_id: apocalypse,
        },
    );
    retail_frame(&mut fortress.scenario, vec![attack]);
    assert_eq!(
        targets(&fortress),
        vec![Some(TargetKind::Entity(apocalypse)); 5],
        "the order reaches every rider"
    );
    retail_frame(&mut fortress.scenario, Vec::new());
    assert_eq!(targets(&fortress), vec![None; 5], "out of reach on Guard");
    for &id in &gis {
        let gi = fortress.scenario.sim().substrate.entities.get(id).unwrap();
        assert_eq!(gi.mission.current().known(), Some(MissionType::Guard));
    }

    let mut previous = distance(&fortress, bfrt, apocalypse);
    let (mut moved, mut passed_own_range, mut stop) = (false, false, None);
    for frame in 0..600 {
        retail_frame(&mut fortress.scenario, Vec::new());
        let now = distance(&fortress, bfrt, apocalypse);
        let transport = fortress
            .scenario
            .sim()
            .substrate
            .entities
            .get(bfrt)
            .unwrap();
        let moving = crate::sim::movement::motion_query::is_moving(&transport) == Some(true);
        moved |= moving;
        passed_own_range |= moving && now < 1408;
        if moved && !moving {
            stop = Some((frame, previous, now));
            break;
        }
        previous = now;
    }
    let (frame, before, at) = stop.expect("the Fortress stops");
    println!("stopped at frame {frame}: {before} -> {at} leptons");
    assert!(passed_own_range, "drives on inside its own 5.5 cells");

    let rest = fortress
        .scenario
        .sim()
        .substrate
        .entities
        .get(bfrt)
        .map(|transport| position_world_coord(&transport.position))
        .unwrap();
    assert_eq!(
        (rest.x % 256, rest.y % 256),
        (128, 128),
        "rests on a centre"
    );
    assert!(
        (1024 - 256..1024).contains(&at),
        "stops at the riders' M60 range: {at}"
    );

    let passive = |fortress: &Fortress| {
        gis.iter().all(|&id| {
            let gi = fortress.scenario.sim().substrate.entities.get(id).unwrap();
            gi.passive_scan.acquired()
                && gi.attack_target.target() == Some(TargetKind::Entity(apocalypse))
        })
    };
    for _ in 0..120 {
        if passive(&fortress) {
            break;
        }
        retail_frame(&mut fortress.scenario, Vec::new());
    }
    assert!(passive(&fortress), "the riders re-acquire it in reach");

    let stop_order = order(&fortress, Command::Stop { entity_id: bfrt });
    retail_frame(&mut fortress.scenario, vec![stop_order]);
    assert_eq!(targets(&fortress), vec![None; 5], "Stop clears the riders");
    let transport = fortress
        .scenario
        .sim()
        .substrate
        .entities
        .get(bfrt)
        .unwrap();
    assert!(transport.attack_target.target().is_none());
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_battle_fortress_riders_force_fire_at_the_ground() {
    let mut fortress = retail_dustbowl_battle_fortress();
    let (x, y) = fortress.cell;
    let (bfrt, gis) = (fortress.bfrt, fortress.gis.clone());
    let targets = |fortress: &Fortress| -> Vec<Option<TargetKind>> {
        gis.iter()
            .map(|&id| {
                let entities = &fortress.scenario.sim().substrate.entities;
                entities.get(id).unwrap().attack_target.target()
            })
            .collect()
    };
    for (cells, kept) in [(8, false), (6, true)] {
        let cell = TargetKind::Cell(x + cells, y);
        let force = order(
            &fortress,
            Command::ForceAttackCell {
                attacker_id: bfrt,
                target_rx: x + cells,
                target_ry: y,
            },
        );
        retail_frame(&mut fortress.scenario, vec![force]);
        assert_eq!(targets(&fortress), vec![Some(cell); 5], "{cells} cells");
        let output = retail_frame(&mut fortress.scenario, Vec::new());
        let expected = if kept { Some(cell) } else { None };
        assert_eq!(targets(&fortress), vec![expected; 5], "{cells} cells");
        if kept {
            let mut fired = output
                .fire_events
                .iter()
                .any(|event| gis.contains(&event.attacker_id) && event.target == cell);
            for _ in 0..60 {
                if fired {
                    break;
                }
                let output = retail_frame(&mut fortress.scenario, Vec::new());
                fired = output
                    .fire_events
                    .iter()
                    .any(|event| gis.contains(&event.attacker_id) && event.target == cell);
            }
            assert!(fired, "the riders fire at the ground {cells} cells away");
        }
        let stop = order(&fortress, Command::Stop { entity_id: bfrt });
        retail_frame(&mut fortress.scenario, vec![stop]);
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_battle_fortress_rider_walks_in_and_stays_put() {
    let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
    let (x, y) = fortress.cell;
    let bfrt = fortress.bfrt;
    let gi = {
        let crate::sim::runtime::SimRuntime {
            simulation: sim,
            resources,
        } = &mut fortress.scenario.runtime;
        let id = sim
            .spawn_object_with_overlay_registry(
                "E1",
                "Americans",
                x - 2,
                y + 2,
                0,
                &resources.rules,
                resources.rules.overlay_registry(),
            )
            .expect("GI spawns");
        sim.resolve_type_handles(&resources.rules);
        id
    };
    let enter = order(
        &fortress,
        Command::clicked_mission(gi, MissionType::Enter, TargetKind::Entity(bfrt)),
    );
    retail_frame(&mut fortress.scenario, vec![enter]);
    let inside = |fortress: &Fortress| {
        fortress
            .scenario
            .sim()
            .substrate
            .entities
            .get(gi)
            .unwrap()
            .passenger_role()
            .inside_transport()
            .is_some_and(|(_, open)| open == true)
    };
    let mut frames = 0;
    while !inside(&fortress) {
        assert!(frames < 300, "the GI boards");
        retail_frame(&mut fortress.scenario, Vec::new());
        frames += 1;
    }
    println!("boarded after {frames} frames");
    let arrival = position_world_coord(
        &fortress
            .scenario
            .sim()
            .substrate
            .entities
            .get(gi)
            .unwrap()
            .position,
    );
    for frame in 0..60 {
        retail_frame(&mut fortress.scenario, Vec::new());
        let sim = fortress.scenario.sim();
        let [rider, transport] =
            [gi, bfrt].map(|id| sim.substrate.entities.get(id).expect("object lives"));
        assert!(inside(&fortress), "frame {frame}: still inside");
        assert!(rider.lifecycle.in_limbo(), "frame {frame}: in limbo");
        assert_eq!(
            position_world_coord(&rider.position),
            arrival,
            "frame {frame}: a stationary carrier retains the arrival subcell"
        );
        assert_eq!(
            rider.passenger_role().open_transport_id(),
            Some(transport.stable_id())
        );
        for cx in x - 3..=x + 1 {
            for cy in y - 1..=y + 3 {
                assert!(
                    !sim.substrate.occupancy.contains_entity(cx, cy, gi),
                    "frame {frame}: the rider is listed in ({cx}, {cy})"
                );
                assert_eq!(
                    sim.substrate.raw_cell_occupation.ground_bits(cx, cy) & 0x1F,
                    0,
                    "frame {frame}: infantry occupation left at ({cx}, {cy})"
                );
            }
        }
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_battle_fortress_player_boarding_retires_walking_speed() {
    for kind in ["E1", "GGI", "GHOST", "CLEG"] {
        let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
        let rider = board_infantry(&mut fortress, kind);
        let actor = fortress
            .scenario
            .sim()
            .substrate
            .entities
            .get(rider)
            .unwrap();
        println!(
            "{kind} speed={:?} nav={:?} doing={:?}",
            actor.foot_speed.applied_fraction(),
            actor.navigation.nav_com(),
            actor.mission_leaf.as_infantry().map(|leaf| leaf.doing())
        );
        assert_eq!(
            actor.foot_speed.applied_fraction(),
            crate::util::fixed_math::SIM_ZERO,
            "{kind} must stop before boarding conceals its ordinary movement tail"
        );
    }
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_battle_fortress_permitted_stock_riders_emit_their_weapons() {
    let cases = [
        ("E1", "Para"),
        ("E2", "M1Carbine"),
        ("SHK", "ElectricBolt"),
        ("GHOST", "MP5"),
        ("YURI", "MindControl"),
        ("DESO", "RadBeamWeapon"),
        ("CTECH", "Pistola"),
        ("WEEDGUY", "NukeCarrier"),
        ("CLEG", "NeutronRifle"),
        ("CCOMAND", "ChronoMP5"),
        ("PTROOP", "MindControl"),
        ("YURIPR", "SuperPsiWave"),
        ("SNIPE", "AWP"),
        ("ALL", "AlligatorBite"),
        ("TANY", "DoublePistols"),
        ("FLAKT", "FlakGuyGun"),
        ("VLADIMIR", "Pistola"),
        ("PENTGEN", "Pistola"),
        ("SSRV", "Pistola"),
        ("CIVA", "Pistola"),
        ("CIVB", "Pistola"),
        ("CIVC", "Pistola"),
        ("POLARB", "BearBite"),
        ("JOSH", "ChimpBite"),
        ("GGI", "MissileLauncher"),
        ("INIT", "PsychicJab"),
        ("BORIS", "AKM"),
        ("VIRUS", "Virusgun"),
        ("CLNT", "CLINTGUN"),
        ("ARND", "TERMIGUN"),
        ("STLN", "STALGUN"),
        ("SLAV", "SHOVEL"),
        ("MUMY", "Mummysmash"),
    ];
    for (kind, expected_weapon) in cases {
        let mut fortress = retail_dustbowl_battle_fortress_boarded(0);
        let rider = board_infantry(&mut fortress, kind);
        let (x, y) = fortress.cell;
        let target = if kind == "YURIPR" {

            TargetKind::Cell(x, y)
        } else {
            let enemy = spawn_enemy(
                &mut fortress,
                if matches!(kind, "YURI" | "PTROOP" | "CLEG" | "MUMY") {
                    "MTNK"
                } else {
                    "E2"
                },
                (
                    x + if matches!(kind, "YURI" | "PTROOP" | "CLEG") {
                        6
                    } else {
                        1
                    },
                    y,
                ),
            );
            TargetKind::Entity(enemy)
        };
        let command = match target {
            TargetKind::Entity(target_id) => Command::Attack {
                attacker_id: fortress.bfrt,
                target_id,
            },
            TargetKind::Cell(rx, ry) => Command::ForceAttackCell {
                attacker_id: fortress.bfrt,
                target_rx: rx,
                target_ry: ry,
            },
        };
        let envelope = order(&fortress, command);
        let mut output = retail_frame(&mut fortress.scenario, vec![envelope]);
        let mut fired = None;
        for _ in 0..180 {
            if let Some(event) = output
                .fire_events
                .iter()
                .find(|event| event.attacker_id == rider)
            {
                fired = Some(
                    fortress
                        .scenario
                        .sim()
                        .interner
                        .resolve(event.weapon_id)
                        .to_string(),
                );
                break;
            }
            output = retail_frame(&mut fortress.scenario, Vec::new());
        }
        assert_eq!(
            fired.as_deref(),
            Some(expected_weapon),
            "{kind} must fire its own weapon from BFRT"
        );
        if let TargetKind::Entity(target_id) = target {
            if matches!(kind, "YURI" | "PTROOP") {
                for _ in 0..20 {
                    if fortress
                        .scenario
                        .sim()
                        .substrate
                        .entities
                        .get(target_id)
                        .is_some_and(|victim| {
                            victim.seldom.mind_control.controller() == Some(rider)
                        })
                    {
                        break;
                    }
                    retail_frame(&mut fortress.scenario, Vec::new());
                }
                let sim = fortress.scenario.sim();
                let victim = sim.substrate.entities.get(target_id).unwrap();
                assert_eq!(
                    victim.seldom.mind_control.controller(),
                    Some(rider),
                    "{kind} captures through its own manager"
                );
                assert_eq!(
                    victim.owner(),
                    sim.substrate.entities.get(rider).unwrap().owner()
                );
            }
        }
    }
}

#[test]
fn retail_battle_fortress_forbidden_weapons_do_not_gain_transport_permission() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    for weapon in [
        "DefuseKit",
        "MakeupKit",
        "BadTeeth",
        "GoodTeeth",
        "Punch",
        "Smash",
        "TerrorBomb",
        "IvanBomber",
        "Mummypunch",
    ] {
        assert!(
            !retail.rules.weapon(weapon).unwrap().fire_in_transport,
            "{weapon}"
        );
    }

    let scanner = retail.rules.weapon("VirtualScanner").unwrap();
    assert!(scanner.fire_in_transport);
    assert!(scanner.never_use);
}
