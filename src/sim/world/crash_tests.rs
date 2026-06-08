use super::lifecycle_tests::{insert_entity, install_common_raw_terrain};
use super::{PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation};
use crate::map::entities::EntityCategory;
use crate::rules::{armor::armor_index, ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::components::DriveCoord;
use crate::sim::movement::FacingClass;
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::rng::SimRng;
use crate::sim::world::cell_content::next_cell_object;
use crate::sim::world::crash::aircraft_crash_smoke;
use crate::sim::world::lifecycle::logic_objects::destroy_unfired_projectile;
use crate::sim::world::object_entry::aircraft_can_enter;
use crate::sim::world::sim_construction::intern_rule_type_ids;
use crate::sim::world::sim_construction::resolve_type_handles;
use crate::sim::world::sim_object_admission::construct_projectile;
use crate::sim::world::sim_state_access::retain_process_state_for_load;
use crate::util::fixed_math::SimFixed;

fn retail_aircraft_receiver_scene() -> Option<(Simulation, RuleSet, u64)> {
    let rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;
    let aircraft_type = rules.object("ORCA").unwrap();
    assert!(aircraft_type.landable && !aircraft_type.crashable);
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 1);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    crate::sim::arena_fixture::flood(
        &mut sim,
        &rules,
        32,
        (14..=16).flat_map(|y| {
            (14..=16)
                .filter_map(move |x| (!matches!((x, y), (14, 14) | (15, 15))).then_some((x, y)))
        }),
    );
    let aircraft = sim
        .spawn_object("ORCA", "Americans", 14, 14, 0, &rules)
        .unwrap();
    assert!(sim.substrate.entities.get(aircraft).unwrap().is_voxel());
    assert_eq!(
        crate::sim::movement::air_movement::current_fly_height(
            sim.substrate.entities.get(aircraft).unwrap(),
            sim.resolved_terrain.as_ref(),
        ),
        0
    );
    assert_eq!(
        sim.substrate.raw_cell_occupation.ground_bits(14, 14) & 0x40,
        0x40
    );
    Some((sim, rules, aircraft))
}

#[test]
fn retail_landed_aircraft_clears_occupancy_before_the_next_victims_passenger_scatter() {
    use crate::sim::combat::{RAD_NO_ATTACKER, world_receiver};
    use crate::sim::components::NavTargetRef;
    use crate::sim::passenger::{BoardingArm, board_passenger};
    use crate::sim::projectile::ProjectileCoord;
    use crate::sim::world::FrameEffects;

    let Some((mut sim, rules, aircraft)) = retail_aircraft_receiver_scene() else {
        return;
    };
    let transport = sim
        .spawn_object("HTK", "Americans", 15, 15, 0, &rules)
        .unwrap();
    let passenger = sim
        .spawn_object("E1", "Americans", 17, 15, 0, &rules)
        .unwrap();
    assert!(board_passenger(
        &mut sim,
        &rules,
        passenger,
        transport,
        BoardingArm::InfantryTransport,
        None,
        &mut FrameEffects::default()
    ));
    let attacker_house = sim.interner.intern("Russians");
    let warhead_id = sim.interner.intern("NUKE");
    world_receiver::apply_area_damage(
        &mut sim,
        &rules,
        None,
        ProjectileCoord {
            x: 3712,
            y: 3712,
            z: 0,
        },
        600,
        rules.warhead("NUKE").unwrap(),
        true,
        (RAD_NO_ATTACKER, Some(attacker_house), warhead_id),
        &mut FrameEffects::default(),
    );
    assert!(
        !sim.substrate
            .entities
            .get(aircraft)
            .unwrap()
            .lifecycle
            .object_alive()
    );
    let survivor = sim.substrate.entities.get(passenger).unwrap();
    assert!(survivor.lifecycle.object_alive() && !survivor.lifecycle.in_limbo());
    assert_eq!(
        survivor.navigation.nav_com(),
        Some(NavTargetRef::cell(14, 14))
    );
    let walk = survivor.locomotor.as_ref().unwrap();
    assert_eq!(walk.walk_is_moving(), Some(true));
    assert_eq!(
        walk.walk_destination(),
        Some(DriveCoord {
            x: 3712,
            y: 3712,
            z: 0
        })
    );
}

fn lifted_impact_scene(kind: &str, overrides: &str) -> (Simulation, RuleSet, u64, u64, u64) {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(
        "[AircraftTypes]\n0=DROP_AIR\n[VehicleTypes]\n0=DROP_UNIT\n1=OBSERVER\n2=HOLDER\n\
         [Warheads]\n0=DropC4\n1=DropCrush\n\
         [DROP_AIR]\nStrength=150\nArmor=light\nSpeed=8\nLandable=yes\n\
         Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\nJumpjetCrash=10\n\
         [DROP_UNIT]\nStrength=150\nArmor=light\nSpeed=5\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [OBSERVER]\nStrength=2000\nArmor=none\nSpeed=5\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [HOLDER]\nStrength=2000\nSpeed=5\nPrimary=DropWeapon\n\
         Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
         [CombatDamage]\nDeathWeapon=DropWeapon\nCrushWarhead=DropCrush\nC4Warhead=DropC4\n\
         FallingDamageMultiplier=1\nCurrentStrengthDamage=yes\n\
         [DropWeapon]\nDamage=1\nRange=1\nProjectile=Invisible\nWarhead=DropC4\n\
         [Invisible]\nInviso=yes\n\
         [DropC4]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=100%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [DropCrush]\nCellSpread=1\nPercentAtMax=1\n\
         Verses=0%,0%,0%,0%,0%,0%,0%,0%,0%,0%,0%\n\
         [Clear]\nTrack=100%\nWheel=100%\nHover=100%\n",
    );
    ini.merge(&IniFile::from_str(overrides));
    let rules = RuleSet::from_ini(&ini).unwrap();

    assert_eq!(
        rules.weapon("DropWeapon").unwrap().projectile.as_deref(),
        Some("Invisible")
    );
    for (name, verses) in [("DropC4", 1.0), ("DropCrush", 0.0)] {
        let warhead = rules.warhead(name).unwrap();
        assert_eq!(warhead.cell_spread_f64, 1.0);
        assert_eq!(warhead.percent_at_max_f64, 1.0);

        let multiplier = |armor| f64::from_bits(warhead.interaction(armor).multiplier().bits());
        assert_eq!(multiplier(armor_index("none")), verses);
        assert_eq!(multiplier(armor_index("light")), 0.0);
    }
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 31);
    intern_rule_type_ids(&mut sim.interner, &rules);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    let falling = sim
        .spawn_object(kind, "Russians", 10, 16, 0, &rules)
        .unwrap();
    let observer = sim
        .spawn_object("OBSERVER", "Russians", 11, 16, 0, &rules)
        .unwrap();
    let holder = sim
        .spawn_object("HOLDER", "Americans", 18, 16, 0, &rules)
        .unwrap();
    assert_eq!(
        rules.combat_damage.death_weapon.as_deref(),
        Some("DropWeapon")
    );
    (sim, rules, falling, observer, holder)
}

#[test]
fn lifted_aircraft_impact_uses_two_c4_blasts_and_unlifted_notice_is_empty() {
    use crate::sim::world::FrameEffects;
    for (kind, lifted, remaining) in [
        ("DROP_AIR", true, 1700),
        ("DROP_UNIT", true, 1850),
        ("DROP_AIR", false, 2000),
    ] {
        let (mut sim, rules, falling, observer, holder) = lifted_impact_scene(kind, "");
        let before_locomotor = sim
            .substrate
            .entities
            .get(falling)
            .unwrap()
            .locomotor
            .clone();
        if lifted {
            let entity = sim.substrate.entities.get_mut(falling).unwrap();
            entity.lift.set_swap_active_for_test(true);
            entity
                .seldom
                .drop_credit
                .set_being_manipulated_for_test(true);
            entity
                .seldom
                .drop_credit
                .set_manipulated_by_for_test(Some(holder));
        }
        let next_id = sim.next_stable_object_id();
        assert!(!sim.jumpjet_crash_impact(falling, &rules, None, &mut FrameEffects::default()));
        assert_eq!(
            sim.substrate
                .entities
                .get(observer)
                .unwrap()
                .health
                .current(),
            remaining,
            "{kind}, lifted={lifted}: the first blast remains independently visible"
        );
        let entity = sim.substrate.entities.get(falling).unwrap();
        assert_eq!(
            entity.lifecycle.object_alive(),
            !lifted,
            "{kind}, lifted={lifted}"
        );
        assert!(
            sim.projectiles.is_empty(),
            "both temporary bullets were destroyed"
        );
        if !lifted {
            assert_eq!(entity.health.current(), 150);
            assert_eq!(sim.next_stable_object_id(), next_id);
            assert_eq!(entity.locomotor, before_locomotor);
        }
    }
}

const START: i32 = 52 * 256 + 128;

fn int(input: &serde_json::Value, name: &str, default: i64) -> i64 {
    input[name].as_i64().unwrap_or(default)
}

fn f32_hex(value: &serde_json::Value) -> f64 {
    f64::from(f32::from_bits(
        u32::from_str_radix(value.as_str().unwrap(), 16).unwrap(),
    ))
}

struct JumpjetFall {

    heights: Vec<i32>,

    impact_frame: usize,
    crash_sound_frames: Vec<usize>,
    impact_sounds: usize,

    impact_booms: usize,
}

fn fall_to_the_impact(sim: &mut Simulation, rules: &RuleSet) -> JumpjetFall {
    let grid = crate::sim::pathfinding::PathGrid::test_all_passable(70, 70);
    let boom = sim.interner.intern("BOOM");
    let mut fall = JumpjetFall {
        heights: Vec::new(),
        impact_frame: 0,
        crash_sound_frames: Vec::new(),
        impact_sounds: 0,
        impact_booms: 0,
    };
    for frame in 1..40 {
        sim.sound_events.clear_for_test();
        let booms_before = sim
            .substrate
            .anims
            .iter()
            .filter(|(_, anim)| anim.type_id() == boom)
            .count();
        sim.advance_tick(&[], Some(rules), Some(&grid), None, 67);
        if sim.sound_events.iter().any(|event| {
            matches!(
                event,
                super::SimSoundEvent::AnimationStarted { anim_id: 1, .. }
            )
        }) {
            fall.crash_sound_frames.push(frame);
        }
        fall.impact_sounds += sim
            .sound_events
            .iter()
            .filter(|event| {
                matches!(event, super::SimSoundEvent::VocAt { sound_id, .. }
                    if sound_id.name_in(&rules) == "TypeLand" || sound_id.name_in(&rules) == "RulesLand")
            })
            .count();
        match sim.substrate.entities.get(1) {
            Some(entity) if entity.lifecycle.object_alive() => {
                assert!(entity.crash.is_crashing() && entity.health.current() == 0);
                fall.heights
                    .push(entity.position.exact_z_leptons().expect("exact Z"));
            }
            _ => {
                fall.impact_frame = frame;
                fall.impact_booms = sim
                    .substrate
                    .anims
                    .iter()
                    .filter(|(_, anim)| anim.type_id() == boom)
                    .count()
                    - booms_before;
                return fall;
            }
        }
    }
    panic!("the wreck never reached the ground: {:?}", fall.heights);
}

fn shoot_down(sim: &mut Simulation, rules: &RuleSet, shooter: u64) {
    use crate::sim::combat::combat_aoe::AreaDamageReceiver;
    let soviets = sim.interner.intern("Soviets");
    let warhead = sim.interner.intern("CrashWH");
    let hit =
        crate::sim::combat::EntityDamageEvent::area(1, 400, 0, shooter, Some(soviets), warhead);
    sim.commit_noncombat_aoe_receivers(
        rules,
        None,
        &[AreaDamageReceiver::Entity(hit)],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

#[test]
#[ignore = "requires a retail RA2/YR install (RA2_DIR or config.toml)"]
fn retail_dustbowl_flak_shoots_down_a_nighthawk_and_a_kirov() {
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::house_state::HouseState;
    use crate::sim::movement::air_movement::current_fly_height;
    use crate::sim::passenger::PassengerRole;
    use std::collections::{BTreeMap, BTreeSet};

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
    for (name, side, human) in [("Americans", 0, true), ("Russians", 1, false)] {
        let house = sim.interner.intern(name);
        sim.houses.get_or_register_for_test(house, || {
            HouseState::new(house, side, None, human, 10_000, 10)
        });
    }

    let local = sim.interner.intern("Americans");
    sim.session.install_current_house(Some(local));

    let (nighthawk, kirov, destination) = (40..100_u16)
        .flat_map(|y| (40..100_u16).map(move |x| (x, y)))
        .find_map(|(x, y)| {
            let grid = sim.path_grid()?;
            let terrain = sim.resolved_terrain.as_ref()?;
            let level = terrain.cell(x, y)?.level;
            let open = (x - 4..=x + 16).all(|cx| {
                (y - 2..=y + 3).all(|cy| {
                    terrain.cell(cx, cy).is_some_and(|cell| cell.level == level)
                        && grid.cell(cx, cy).is_some_and(|cell| cell.ground_walkable)
                })
            });
            if !open {
                return None;
            }
            for (plant, owner, px) in [
                ("GAPOWR", "Americans", x - 4),
                ("NAPOWR", "Russians", x + 14),
            ] {
                sim.spawn_object(plant, owner, px, y - 2, 0, &resources.rules)?;
            }
            let nighthawk = sim.spawn_object("SHAD", "Americans", x, y, 64, &resources.rules)?;
            let kirov = sim.spawn_object("ZEP", "Americans", x, y + 2, 64, &resources.rules)?;
            for (fx, fy) in [(x + 8, y - 1), (x + 8, y + 1), (x + 9, y)] {
                sim.spawn_object("HTK", "Russians", fx, fy, 192, &resources.rules)?;
            }
            Some((nighthawk, kirov, (x + 12, y)))
        })
        .expect("open level ground for the fight");
    let riders: Vec<u64> = (0..2)
        .map(|_| {
            let rider = sim
                .construct_object_limbo_at_height(
                    "E1",
                    "Americans",
                    0,
                    0,
                    0,
                    0,
                    &resources.rules,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .expect("a GI");
            sim.substrate
                .entities
                .get_mut(rider)
                .unwrap()
                .set_passenger_role_for_test(PassengerRole::inside_for_test(nighthawk, false));
            sim.substrate
                .entities
                .get_mut(nighthawk)
                .unwrap()
                .passenger_role_mut_for_test()
                .cargo_mut()
                .expect("the Nighthawk carries")
                .board_forced_chain(&[(rider, 1.0)]);
            rider
        })
        .collect();
    sim.substrate
        .entities
        .get_mut(kirov)
        .unwrap()
        .health
        .set_for_test(1);
    resolve_type_handles(&mut sim.interner, &mut sim.rule_handles, &resources.rules);
    let americans = sim.interner.intern("Americans");
    let russians = sim.interner.intern("Russians");
    let intern_all = |sim: &mut Simulation, names: &[String]| -> BTreeSet<_> {
        names.iter().map(|name| sim.interner.intern(name)).collect()
    };
    let explosions = intern_all(
        sim,
        &resources
            .rules
            .object("SHAD")
            .expect("retail SHAD")
            .explosion_anims,
    );
    let bomb_anims = intern_all(
        sim,
        &resources
            .rules
            .warhead("BlimpHE")
            .expect("retail BlimpHE")
            .anim_list,
    );
    let orders: Vec<_> = [nighthawk, kirov]
        .into_iter()
        .map(|entity_id| {
            CommandEnvelope::new(
                americans,
                sim.session.tick() + 1,
                Command::Move {
                    entity_id,
                    target_rx: destination.0,
                    target_ry: destination.1,
                },
            )
        })
        .collect();
    scenario
        .runtime
        .advance_frame(
            &orders,
            crate::headless_scenario::SIM_TICK_MS,
            super::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("the order frame");

    let logic = scenario.sim().substrate.logic.as_slice();
    let slot = |id| logic.iter().position(|&live| live == id);
    assert_eq!(slot(kirov), slot(nighthawk).map(|slot| slot + 1));

    #[derive(Default)]
    struct Wreck {
        crash_frame: Option<i32>,
        impact_frame: Option<i32>,
        heights: Vec<i32>,
        impact_anims: Vec<String>,
    }
    let mut wrecks: BTreeMap<u64, Wreck> = BTreeMap::new();
    let mut sounds = Vec::new();
    let mut riders_killed_by_crash = None;
    for frame in 1..=1500 {
        let anims_before: BTreeSet<_> = scenario
            .sim()
            .substrate
            .anims
            .iter()
            .map(|(id, _)| *id)
            .collect();
        let output = scenario
            .runtime
            .advance_frame(
                &[],
                crate::headless_scenario::SIM_TICK_MS,
                super::TickLane::Ordinary,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("a retail frame");
        let sim = scenario.sim();
        for event in &output.sound_events {
            match event {
                super::SimSoundEvent::VocAt { sound_id, .. } => {
                    sounds.push((
                        frame,
                        sound_id
                            .name_in(&scenario.runtime.resources.rules)
                            .to_string(),
                    ));
                }
                super::SimSoundEvent::AnimationStarted {
                    anim_id, sound_id, ..
                } if *anim_id == nighthawk || *anim_id == kirov => {
                    sounds.push((
                        frame,
                        sound_id
                            .name_in(&scenario.runtime.resources.rules)
                            .to_string(),
                    ));
                }
                _ => {}
            }
        }
        for id in [nighthawk, kirov] {
            let wreck = wrecks.entry(id).or_default();
            if wreck.impact_frame.is_some() {
                continue;
            }
            let Some(entity) = sim
                .substrate
                .entities
                .get(id)
                .filter(|entity| entity.lifecycle.object_alive())
            else {
                assert!(wreck.crash_frame.is_some(), "{id} left before crashing");
                wreck.impact_frame = Some(frame);
                wreck.impact_anims = sim
                    .substrate
                    .anims
                    .iter()
                    .filter(|(anim_id, _)| !anims_before.contains(anim_id))
                    .map(|(_, anim)| sim.interner.resolve(anim.type_id()).to_string())
                    .collect();
                continue;
            };
            if !entity.crash.is_crashing() {
                continue;
            }
            let height = current_fly_height(entity, sim.resolved_terrain.as_ref());
            if wreck.crash_frame.is_none() {
                wreck.crash_frame = Some(frame);
                assert!(height > 0, "{id} shot down in the air");
                assert_eq!(entity.health.current(), 0);
                assert_eq!(entity.seldom.kill_record.killer(), Some(russians));
                if id == nighthawk {
                    riders_killed_by_crash = Some(sim.houses[&russians].stats().units_killed());
                    assert!(
                        entity
                            .passenger_role()
                            .cargo()
                            .is_some_and(|cargo| cargo.passengers().is_empty()),
                        "the riders died with the Nighthawk"
                    );
                }
            }
            wreck.heights.push(height);
        }
        if wrecks.values().all(|wreck| wreck.impact_frame.is_some()) {
            break;
        }
    }
    println!("sounds: {sounds:?}");
    let sim = scenario.sim();
    for rider in &riders {
        assert!(
            sim.substrate
                .entities
                .get(*rider)
                .is_none_or(|rider| !rider.lifecycle.object_alive())
        );
    }
    assert!(
        riders_killed_by_crash.is_some_and(|kills| kills >= 2),
        "the flak holds both riders' kills at the Nighthawk's death"
    );

    let nighthawk_gone = wrecks[&nighthawk]
        .impact_frame
        .expect("the Nighthawk reached the ground");
    for (id, drop, crashing, voice, impact_cue) in [
        (
            nighthawk,
            50,
            "BlackOpsDie",
            "BlackOpsVoiceDie",
            "GenAircraftCrash",
        ),
        (kirov, 18, "KirovDie", "KirovVoiceDie", "KirovCrash"),
    ] {
        let wreck = &wrecks[&id];
        println!(
            "{crashing}: crashed at {:?}, impact at {:?}, heights {:?}, impact anims {:?}",
            wreck.crash_frame, wreck.impact_frame, wreck.heights, wreck.impact_anims
        );
        let crash_frame = wreck.crash_frame.expect("shot down");
        let impact_frame = wreck.impact_frame.expect("reached the ground");

        for (index, pair) in wreck.heights.windows(2).enumerate().skip(1) {
            let frame = crash_frame + index as i32 + 1;
            let fell = if id == kirov && frame == nighthawk_gone {
                0
            } else {
                drop
            };
            assert_eq!(pair[0] - pair[1], fell, "{crashing}: {:?}", wreck.heights);
        }
        assert!(wreck.heights.last().is_some_and(|&last| last <= drop));
        let heard = |name: &str| {
            sounds
                .iter()
                .filter(|(_, sound)| sound == name)
                .map(|(frame, _)| *frame)
                .collect::<Vec<_>>()
        };

        assert_eq!(heard(crashing), vec![crash_frame + 1], "{sounds:?}");
        assert_eq!(heard(voice), vec![crash_frame + 1], "{sounds:?}");
        assert!(heard(impact_cue).is_empty(), "no Jumpjet impact sound");
        assert!(impact_frame > crash_frame);
    }
    let impact_anims = |id: u64, set: &BTreeSet<crate::sim::intern::InternedId>| {
        wrecks[&id]
            .impact_anims
            .iter()
            .filter(|name| {
                sim.interner
                    .get(name)
                    .is_some_and(|name| set.contains(&name))
            })
            .count()
    };
    assert!(
        impact_anims(nighthawk, &explosions) >= 1,
        "the Nighthawk explodes once more"
    );
    assert!(
        impact_anims(kirov, &bomb_anims) >= 1,
        "the Kirov's BlimpBomb detonates at the impact"
    );
}

#[test]
fn campaign_player_controlled_house_hears_voice_crashing() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[AircraftTypes]\n0=ORCA\n[ORCA]\nStrength=150\nVoiceCrashing=OrcaFalls\n",
    ))
    .unwrap();
    let mut orca = crate::sim::game_entity::GameEntity::test_default_of_category(
        1,
        "ORCA",
        "Americans",
        10,
        10,
        EntityCategory::Aircraft,
    );
    orca.crash.set_crashing_for_test(true);
    let mut sim = Simulation::with_seed(0);
    *sim.interner = crate::sim::intern::test_interner();
    let mut house = crate::sim::house_state::HouseState::new(orca.owner(), 0, None, false, 0, 10);
    house.set_player_control_for_test(true);
    sim.houses.register(house);
    sim.substrate.entities.insert(orca);
    Simulation::crash_edge_sounds(
        &sim.interner,
        &mut sim.substrate,
        &mut sim.sound_events,
        &sim.session,
        &sim.houses,
        1,
        &rules,
    );
    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        super::SimSoundEvent::VocAt { sound_id, audible_to: None, .. } if sound_id.name_in(&rules) == "OrcaFalls"
    )));
}
