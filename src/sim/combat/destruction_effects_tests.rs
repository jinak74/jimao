use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::present_effect_anims;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::house_state::HouseState;
use crate::sim::rng::SimRng;
use crate::sim::world::cell_objects;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::map_size_diamond;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::rng_state;

const RULES: &str = "\
[General]
AlliedCrew=E1
Engineer=ENGINEER
AlliedSurvivorDivisor=500
RefundPercent=50%
[InfantryTypes]
0=E1
1=ENGINEER
[VehicleTypes]
0=PLAIN
1=APOC
2=VETBOOM
3=AMMOBOOM
4=EMPTYBOOM
5=SHIP
6=SKIFF
7=SUB
[AircraftTypes]
0=JET
[BuildingTypes]
0=PLANT
1=HALL
2=SHED
3=DEPOT
4=STATUE
[Warheads]
0=KILLWH
1=Super
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[ENGINEER]
Strength=75
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[PLAIN]
Strength=100
Explosion=EXPA,EXPB,EXPC
DestroyAnim=DESTA
[APOC]
Strength=100
Explodes=yes
Explosion=EXPA,EXPB,EXPC
[VETBOOM]
Strength=100
VeteranAbilities=EXPLODES
Explosion=EXPA,EXPB,EXPC
[AMMOBOOM]
Strength=100
Explodes=yes
Ammo=3
Explosion=EXPA,EXPB,EXPC
[EMPTYBOOM]
Strength=100
Explodes=yes
Ammo=0
Explosion=EXPA,EXPB,EXPC
[SHIP]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Weight=4
Explosion=EXPA,EXPB,EXPC
[SKIFF]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Weight=1
Explosion=EXPA,EXPB,EXPC
[SUB]
Strength=100
Naval=yes
Speed=6
SpeedType=Float
MovementZone=Water
Locomotor={2BEA74E1-7CCA-11d3-BE14-00104B62A16C}
Underwater=yes
Weight=4
Explosion=EXPA,EXPB,EXPC
[JET]
Strength=100
Explosion=EXPA,EXPB
DestroyAnim=DESTA
[PLANT]
Strength=100
Explosion=EXPA,EXPB
DestroyAnim=DESTA
[HALL]
Strength=100
DestroyAnim=DESTA
[SHED]
Strength=100
[STATUE]
Strength=100
DestroyAnim=DESTA
[DEPOT]
Strength=100
Cost=800
Crewed=yes
Explosion=EXPA,EXPB
DestroyAnim=DESTA
[KILLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
Tiberium=yes
ProneDamage=100%
Sparky=no
InfDeath=2
PenetratesBunker=yes
AnimList=XGRYSML1,XGRYSML2,EXPLOSML,XGRYMED1,XGRYMED2,EXPLOMED,EXPLOLRG,TWLT070
";

const ART: &str = "\
[PLANT]
Foundation=2x2
[HALL]
Foundation=1x1
[SHED]
Foundation=1x1
[STATUE]
Foundation=1x1
Palette=lib
[DEPOT]
Foundation=2x2
[EXPA]
End=10
[EXPB]
End=10
[EXPC]
End=10
[DESTA]
End=10
";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(text: &str) -> RuleSet {
    rules_with_art(text, ART)
}

fn rules_with_art(text: &str, art_text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
        &IniFile::from_str(text),
        &IniFile::from_str(art_text),
    )
    .expect("death anim rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(art_text));
    for name in ["EXPA", "EXPB", "EXPC", "DESTA"] {
        art.bind_anim_frame_count_for_test(name, 10);
    }
    rules.install_art_fixture(art);
    rules
}

fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    let owner = sim.interner.intern("Americans");
    sim.houses
        .register(HouseState::new(owner, 0, None, false, 0, 10));
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, "Americans", rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn anims(sim: &Simulation) -> Vec<(String, AnimWorldCoord, i32, u32, i32)> {
    sim.substrate
        .anims
        .iter()
        .map(|(_, anim)| {
            (
                sim.interner.resolve(anim.type_id()).to_string(),
                anim.world_coord(),
                anim.runtime().delay_remaining,
                anim.draw_flags(),
                anim.z_adjust(),
            )
        })
        .collect()
}

fn pick(rng: &mut SimRng, list: &[&str]) -> String {
    list[(rng.next_u32() % list.len() as u32) as usize].to_string()
}

#[test]
fn a_destroyed_building_explodes_per_foundation_cell_then_plays_its_destroy_anim() {
    let rules = rules();
    for seed in 1..=4 {
        let mut sim = sim(seed);
        let plant = spawn(&mut sim, &rules, "PLANT", 10, 20);
        let location = position_world_coord(&sim.substrate.entities.get(plant).unwrap().position);
        let mut replay = sim.scenario_rng.clone();
        let mut marks = Vec::new();
        let mut recorded = Vec::new();
        sim.building_destruction_effects(
            &rules,
            plant,
            false,
            &mut recorded,
            |_, request| marks.push(request),
            &mut FrameEffects::empty(),
        );

        let mut expected = Vec::new();
        for (rx, ry) in crate::sim::crew_survival::foundation_cells(10, 20, &"2x2".into()) {
            let (x, y) = super::super::inviso_scatter::random_direction_coord(
                crate::map::cell_index::CellGrid::Retail,
                &mut replay,
                i32::from(rx) * 256 + 0x80,
                i32::from(ry) * 256 + 0x80,
                0x40,
                super::super::inviso_scatter::RandomDirectionSnap::Preserve,
            );
            let delay = replay.next_range_u32_inclusive(0, 3) as i32;
            let anim = pick(&mut replay, &["EXPA", "EXPB"]);
            let coord = AnimWorldCoord {
                x,
                y,
                z: location.z,
            };
            expected.push((anim, coord, delay, 0x600, 0));
        }
        let destroy = pick(&mut replay, &["DESTA"]);
        let corner = AnimWorldCoord {
            x: location.x - 0x80,
            y: location.y - 0x80,
            z: location.z,
        };
        expected.push((destroy, corner, 0, 0x600, 0));

        assert_eq!(anims(&sim), expected, "seed {seed}");
        assert_eq!(sim.scenario_rng.state(), replay.state(), "seed {seed}");
        assert!(matches!(
            marks.as_slice(),
            [SmudgeSpawnRequest::BuildingCenter {
                rx: 10,
                ry: 20,
                foundation_w: 2,
                foundation_h: 2,
                ..
            }]
        ));
    }
}

#[test]
fn a_single_destroy_anim_still_draws_and_no_lists_draw_nothing() {
    let rules = rules();
    let mut sim = sim(7);
    let hall = spawn(&mut sim, &rules, "HALL", 10, 20);
    let shed = spawn(&mut sim, &rules, "SHED", 20, 20);

    let mut replay = sim.scenario_rng.clone();
    let mut recorded = Vec::new();
    sim.building_destruction_effects(
        &rules,
        hall,
        false,
        &mut recorded,
        |_, _| {},
        &mut FrameEffects::empty(),
    );
    let _pick = replay.next_u32();
    assert_eq!(sim.scenario_rng.state(), replay.state());
    assert_eq!(anims(&sim).len(), 1);

    let before = sim.scenario_rng.state();
    let mut recorded = Vec::new();
    sim.building_destruction_effects(
        &rules,
        shed,
        false,
        &mut recorded,
        |_, _| {},
        &mut FrameEffects::empty(),
    );
    assert!(recorded.is_empty());
    assert_eq!(sim.scenario_rng.state(), before);
    assert_eq!(anims(&sim).len(), 1);
}

#[test]
fn a_dying_vehicle_plays_its_explosion_then_its_destroy_anim() {
    let rules = rules();
    for seed in 1..=4 {
        let mut sim = sim(seed);
        let unit = spawn(&mut sim, &rules, "PLAIN", 12, 12);
        let location = position_world_coord(&sim.substrate.entities.get(unit).unwrap().position);
        let coord = AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        };
        let mut replay = sim.scenario_rng.clone();
        let mut recorded = Vec::new();
        sim.unit_death_explosion(
            &rules,
            unit,
            &mut recorded,
            None,
            &mut FrameEffects::empty(),
        );
        let explosion = pick(&mut replay, &["EXPA", "EXPB", "EXPC"]);
        let destroy = pick(&mut replay, &["DESTA"]);
        assert_eq!(
            anims(&sim),
            vec![
                (explosion, coord, 0, 0x600, 0),
                (destroy, coord, 0, 0x600, 0)
            ],
            "seed {seed}"
        );
        assert_eq!(sim.scenario_rng.state(), replay.state());
    }
}

#[test]
fn a_death_frames_vehicle_dies_without_its_explosion() {
    let rules = rules_with_art(RULES, &format!("{ART}[PLAIN]\nDeathFrames=4\n"));
    let mut sim = sim(1);
    let unit = spawn(&mut sim, &rules, "PLAIN", 12, 12);
    kill(&mut sim, &rules, unit);
    assert_eq!(anims(&sim), vec![]);
    assert!(
        sim.substrate
            .entities
            .get(unit)
            .is_none_or(|entity| !entity.lifecycle.object_alive()),
        "UnInit at the killing hit"
    );
}

#[test]
fn an_exploding_vehicle_with_ammo_dies_with_its_last_explosion() {
    let rules = rules();
    for (kind, veteran, last) in [
        ("APOC", false, true),
        ("AMMOBOOM", false, true),
        ("EMPTYBOOM", false, false),
        ("VETBOOM", false, false),
        ("VETBOOM", true, true),
    ] {
        for seed in 1..=3 {
            let mut sim = sim(seed);
            let unit = spawn(&mut sim, &rules, kind, 12, 12);
            if veteran {
                sim.substrate
                    .entities
                    .get_mut(unit)
                    .unwrap()
                    .veterancy
                    .set_veteran();
            }
            let mut replay = sim.scenario_rng.clone();
            let mut recorded = Vec::new();
            sim.unit_death_explosion(
                &rules,
                unit,
                &mut recorded,
                None,
                &mut FrameEffects::empty(),
            );
            let picked = pick(&mut replay, &["EXPA", "EXPB", "EXPC"]);
            let expected = if last { "EXPC".to_string() } else { picked };
            let played: Vec<_> = anims(&sim).into_iter().map(|anim| anim.0).collect();
            assert_eq!(
                played,
                vec![expected],
                "{kind} veteran {veteran} seed {seed}"
            );
            assert_eq!(sim.scenario_rng.state(), replay.state());
        }
    }
}

#[test]
fn a_dying_aircraft_plays_one_explosion_and_no_destroy_anim() {
    let rules = rules();
    let mut sim = sim(3);
    let jet = spawn(&mut sim, &rules, "JET", 12, 12);
    let mut replay = sim.scenario_rng.clone();
    let mut recorded = Vec::new();
    aircraft_death_explosion(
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
        &sim.receiver_fixture,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.houses,
        &sim.effect_anims,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        jet,
        &mut recorded,
    );
    let explosion = pick(&mut replay, &["EXPA", "EXPB"]);
    let played: Vec<_> = anims(&sim).into_iter().map(|anim| anim.0).collect();
    assert_eq!(played, vec![explosion]);
    assert_eq!(sim.scenario_rng.state(), replay.state());
}

fn kill(sim: &mut Simulation, rules: &RuleSet, id: u64) {
    kill_with(sim, rules, id, "KILLWH", RAD_NO_ATTACKER, None);
}

fn kill_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    warhead: &str,
    attacker: u64,
    house: Option<InternedId>,
) {
    let warhead = sim.interner.intern(warhead);
    let hit = EntityDamageEvent::direct_receiver(
        id,
        100_000,
        0,
        attacker,
        house,
        warhead,
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        rules,
        None,
        &[hit],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

fn water_cell_sim(rules: &RuleSet, water: bool) -> Simulation {
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::rules::terrain_rules::SpeedCostProfile;

    let open = SpeedCostProfile {
        foot: Some(crate::util::native_x87::NativeF32Bits::ONE),
        track: Some(crate::util::native_x87::NativeF32Bits::ONE),
        wheel: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float: Some(crate::util::native_x87::NativeF32Bits::ONE),
        amphibious: Some(crate::util::native_x87::NativeF32Bits::ONE),
        float_beach: Some(crate::util::native_x87::NativeF32Bits::ONE),
        hover: Some(crate::util::native_x87::NativeF32Bits::ONE),
        winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
    };
    let mut sim = sim(9);
    let cells = (0..20_u16)
        .flat_map(|y| (0..20_u16).map(move |x| (x, y)))
        .map(|(x, y)| {
            let mut cell = test_flat_cell(x, y);
            cell.speed_costs = open;
            cell.base_speed_costs = open;
            if (x, y) == (12, 12) {
                cell.level = 2;
                cell.land_type = if water {
                    LandType::Water.as_index()
                } else {
                    LandType::Clear.as_index()
                };
                cell.base_land_type = cell.land_type;
            }
            cell
        })
        .collect();
    sim.install_resolved_terrain_for_new_map(ResolvedTerrainGrid::from_cells(20, 20, cells));
    sim.set_playfield_bounds_for_test(Some(crate::sim::cell_rect::PlayfieldBounds {
        base: 20,
        off_fc: -128,
        off_100: -128,
        off_104: 256,
        off_108: 256,
    }));
    sim.set_playfield_size_height_for_test(Some(20));
    assert!(sim.rebuild_dynamic_navigation(rules));
    sim
}

fn drop_at_height(sim: &mut Simulation, id: u64, bomb: bool, height: i32) {
    let entity = sim.substrate.entities.get_mut(id).unwrap();

    entity.position.set_exact_z_leptons_for_test(Some(
        2 * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS + height,
    ));
    if bomb {
        entity.begin_bomb_fall();
        entity.finish_fall();
        assert!(entity.was_dropped_as_bomb(), "landing retains +8F");
    }
}

#[test]
fn a_low_dropped_bomb_over_water_fires_no_death_weapon() {
    let text = RULES
        .replace("1=ENGINEER\n", "1=ENGINEER\n2=BYSTANDER\n")
        .replace(
            "[APOC]\nStrength=100\nExplodes=yes\n",
            "[APOC]\nStrength=100\nExplodes=yes\nDeathWeapon=BOOMW\nPassengers=1\n",
        )
        + "\n[BYSTANDER]\nStrength=125\nSpeed=4\n\
           Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}\n\
           [BOOMW]\nDamage=50\nWarhead=BOOMWH\n\
           [BOOMWH]\nCellSpread=2\nPercentAtMax=100%\n\
           Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let rules = rules_from(&text);
    for (bomb, height, water, fires) in [
        (true, 0, true, false),
        (true, 10, true, false),
        (true, 11, true, true),
        (false, 0, true, true),
        (true, 0, false, true),
    ] {
        let case = format!("bomb={bomb} height={height} water={water}");
        let mut sim = water_cell_sim(&rules, water);
        let apoc = spawn(&mut sim, &rules, "APOC", 12, 12);
        let bystander = spawn(&mut sim, &rules, "BYSTANDER", 13, 12);
        let rider = spawn(&mut sim, &rules, "E1", 11, 12);
        assert!(crate::sim::passenger::board_passenger(
            &mut sim,
            &rules,
            rider,
            apoc,
            crate::sim::passenger::BoardingArm::InfantryTransport,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        drop_at_height(&mut sim, apoc, bomb, height);

        kill(&mut sim, &rules, apoc);

        assert_eq!(
            sim.substrate
                .entities
                .get(bystander)
                .unwrap()
                .health
                .current()
                < 125,
            fires,
            "death weapon: {case}"
        );

        if !rules.ares() {
            assert!(
                sim.substrate
                    .entities
                    .get(rider)
                    .is_none_or(|rider| !rider.lifecycle.object_alive()),
                "passenger: {case}"
            );
        }
    }
}

#[test]
fn low_dropped_bombs_use_class_water_splashes_without_debris() {
    let text = RULES
        .replace("[General]\n", "[General]\nWake=EXPA\n")
        .replace("1=ENGINEER\n", "1=ENGINEER\n2=ROCKET\n")
        .replace(
            "[PLAIN]\nStrength=100\nExplosion=EXPA,EXPB,EXPC\nDestroyAnim=DESTA",
            "[PLAIN]\nStrength=100\nExplosion=DESTA\nMaxDebris=2\nMinDebris=1\nDebrisAnims=DESTA",
        )
        + "\n[CombatDamage]\nSplashList=EXPC,EXPB\n\
           [ROCKET]\nStrength=100\nJumpJet=yes\nCrashable=yes\nSpeed=4\n\
           Locomotor={92612C46-F71F-11d1-AC9F-006008055BB5}\n";
    let rules = rules_from(&text);
    for (kind, bomb, height, water, splash) in [
        ("PLAIN", true, 10, true, Some(("EXPB", 5))),
        ("PLAIN", true, 0, true, Some(("EXPB", 5))),
        ("PLAIN", false, 0, true, None),
        ("PLAIN", true, 11, true, None),
        ("PLAIN", true, 0, false, None),
        ("E1", true, 10, true, Some(("EXPC", 3))),
        ("E1", true, 0, true, Some(("EXPC", 3))),
        ("ROCKET", true, 0, true, Some(("EXPC", 3))),
        ("ROCKET", true, 10, true, Some(("EXPC", 3))),
        ("SHIP", true, 0, true, None),
    ] {
        let mut sim = water_cell_sim(&rules, water);
        let id = spawn(&mut sim, &rules, kind, 12, 12);
        drop_at_height(&mut sim, id, bomb, height);
        let raw = position_world_coord(&sim.substrate.entities.get(id).unwrap().position);
        let before = sim.scenario_rng.state();
        kill(&mut sim, &rules, id);
        let played = anims(&sim);
        if let Some((name, lift)) = splash {
            assert_eq!(
                played,
                vec![
                    (
                        "EXPA".to_string(),
                        AnimWorldCoord {
                            x: raw.x,
                            y: raw.y,
                            z: raw.z
                        },
                        0,
                        0x600,
                        0,
                    ),
                    (
                        name.to_string(),
                        AnimWorldCoord {
                            x: raw.x,
                            y: raw.y,
                            z: raw.z + lift
                        },
                        0,
                        0x600,
                        0,
                    ),
                ],
                "{kind} bomb={bomb} height={height} water={water}",
            );

            if kind != "ROCKET" {
                assert_eq!(sim.scenario_rng.state(), before, "no selection draw");
            }
            if kind == "ROCKET" && height > 0 {
                let entity = sim.substrate.entities.get(id).unwrap();
                assert!(
                    entity.crash.is_crashing(),
                    "common Crashable tail follows splash"
                );
                assert!(entity.lifecycle.object_alive());
                assert_eq!(entity.health.current(), 0);
                assert!(!entity.death.is_dying());
                assert!(!sim.substrate.pending_delete.contains_object(&id));
                continue;
            }
            assert!(
                !sim.substrate
                    .entities
                    .get(id)
                    .unwrap()
                    .lifecycle
                    .object_alive()
            );
            assert!(sim.substrate.pending_delete.contains_object(&id));
        } else if kind == "SHIP" {
            assert!(played.is_empty(), "ship sinking precedes water splash");
            let ship = sim.substrate.entities.get(id).unwrap();
            assert!(ship.sinking.is_active());
            assert_eq!(ship.health.current(), 1);
        } else {
            assert!(
                played.len() >= 2,
                "debris plus ordinary explosion: {played:?}"
            );
            assert!(played.iter().all(|anim| anim.0 == "DESTA"));
            assert_ne!(sim.scenario_rng.state(), before, "debris/explosion draw");
        }
    }
}

#[test]
fn infantry_death_anims_are_built_inline_and_the_virus_takes_the_killers_house() {
    let text = RULES
        .replace(
            "[General]\n",
            "[General]\nInfantryExplode=EXPA\nInfantryVirus=EXPB\n",
        )
        .replace("1=Super\n", "1=Super\n2=BLASTWH\n3=VIRUSWH\n")
        + "[BLASTWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nInfDeath=3\n\
[VIRUSWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nInfDeath=8\n";
    let rules = rules_from(&text);
    let owners = |sim: &Simulation| -> Vec<Option<String>> {
        sim.substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                anim.owner_house()
                    .map(|house| sim.interner.resolve(house).to_string())
            })
            .collect()
    };
    let world = || {
        let mut sim = sim(5);
        let russians = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(russians, 1, None, false, 0, 10));
        (sim, russians)
    };

    let (mut sim, _) = world();
    let victim = spawn(&mut sim, &rules, "E1", 12, 12);
    let [x, y] = crate::sim::movement::ground_pose::position_world_xy(
        &sim.substrate.entities.get(victim).unwrap().position,
    );
    kill_with(&mut sim, &rules, victim, "BLASTWH", RAD_NO_ATTACKER, None);
    let location = AnimWorldCoord { x, y, z: 0 };
    assert_eq!(
        anims(&sim),
        vec![("EXPA".to_string(), location, 0, 0x600, 0)]
    );
    assert_eq!(owners(&sim), vec![None]);

    let (mut sim, _) = world();
    let victim = spawn(&mut sim, &rules, "E1", 12, 12);
    let killer = sim
        .spawn_object_at_height("E1", "Russians", 14, 12, 0, 0, &rules)
        .unwrap();
    kill_with(&mut sim, &rules, victim, "VIRUSWH", killer, None);
    assert_eq!(
        anims(&sim),
        vec![("EXPB".to_string(), location, 0, 0x600, 0)]
    );
    assert_eq!(owners(&sim), vec![Some("Russians".to_string())]);

    let (mut sim, russians) = world();
    let victim = spawn(&mut sim, &rules, "E1", 12, 12);
    kill_with(
        &mut sim,
        &rules,
        victim,
        "VIRUSWH",
        RAD_NO_ATTACKER,
        Some(russians),
    );
    assert_eq!(owners(&sim), vec![Some("Russians".to_string())]);
}

#[test]
fn gsi_08_11_killing_hits_play_the_types_death_anims() {
    let rules = rules();
    let mut sim = sim(5);
    let unit = spawn(&mut sim, &rules, "PLAIN", 12, 12);
    kill(&mut sim, &rules, unit);
    let played: Vec<_> = anims(&sim).into_iter().map(|anim| anim.0).collect();
    assert_eq!(played.len(), 2, "{played:?}");
    assert!(["EXPA", "EXPB", "EXPC"].contains(&played[0].as_str()));
    assert_eq!(played[1], "DESTA");

    let mut sim = self::sim(5);
    let plant = spawn(&mut sim, &rules, "PLANT", 10, 20);
    kill(&mut sim, &rules, plant);
    let played: Vec<_> = anims(&sim).into_iter().map(|anim| anim.0).collect();
    assert_eq!(played.len(), 5, "{played:?}");
    assert!(
        played[..4]
            .iter()
            .all(|name| name == "EXPA" || name == "EXPB")
    );
    assert_eq!(played[4], "DESTA");
    assert!(
        anims(&sim)[..4].iter().all(|anim| anim.2 <= 3),
        "per-cell delays come from RandomRanged(0, 3)"
    );
    assert!(
        anims(&sim)
            .iter()
            .all(|anim| (anim.3, anim.4) == (0x600, 0))
    );
}

#[test]
fn a_custom_palette_building_gives_its_destroy_anim_the_palette_scheme() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::sim::anim_class::AnimRemap;
    let mut rules = rules();
    let palette_root = TestDirectory::new("destroy-anim-palette");
    std::fs::write(palette_root.path().join("LIBTEM.PAL"), [0u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(palette_root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    let remaps = |kind: &str| {
        let mut sim = sim(5);
        let building = spawn(&mut sim, &rules, kind, 10, 20);
        kill(&mut sim, &rules, building);
        let owner = sim.interner.intern("Americans");
        let remaps: Vec<_> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| {
                (
                    sim.interner.resolve(anim.type_id()).to_string(),
                    anim.remap(),
                )
            })
            .collect();
        (remaps, owner, sim.interner.get("lib"))
    };
    let (statue, owner, palette) = remaps("STATUE");
    assert_eq!(
        statue,
        [(
            "DESTA".to_string(),
            Some(AnimRemap::ExtraBuildingScheme {
                house: owner,
                palette: palette.unwrap()
            })
        )]
    );
    let (hall, owner, _) = remaps("HALL");
    assert_eq!(
        hall,
        [(
            "DESTA".to_string(),
            rules.ares().then_some(AnimRemap::House(owner))
        )]
    );
}

#[test]
fn a_killed_building_draws_its_death_anims_before_its_survivors() {
    let rules = rules();
    let mut survivors = 0;
    for seed in 1..=6 {
        let mut sim = sim(seed);
        let depot = spawn(&mut sim, &rules, "DEPOT", 10, 20);
        let location = position_world_coord(&sim.substrate.entities.get(depot).unwrap().position);
        let before = sim.substrate.entities.keys_sorted();
        let mut replay = sim.scenario_rng.clone();
        kill(&mut sim, &rules, depot);

        let cells: Vec<_> =
            crate::sim::crew_survival::foundation_cells(10, 20, &"2x2".into()).collect();
        let mut expected = Vec::new();
        for &(rx, ry) in &cells {
            let (x, y) = super::super::inviso_scatter::random_direction_coord(
                crate::map::cell_index::CellGrid::Retail,
                &mut replay,
                i32::from(rx) * 256 + 0x80,
                i32::from(ry) * 256 + 0x80,
                0x40,
                super::super::inviso_scatter::RandomDirectionSnap::Preserve,
            );
            let delay = replay.next_range_u32_inclusive(0, 3) as i32;
            let anim = pick(&mut replay, &["EXPA", "EXPB"]);
            let coord = AnimWorldCoord {
                x,
                y,
                z: location.z,
            };
            expected.push((anim, coord, delay, 0x600, 0));
        }
        let corner = AnimWorldCoord {
            x: location.x - 0x80,
            y: location.y - 0x80,
            z: location.z,
        };
        expected.push((pick(&mut replay, &["DESTA"]), corner, 0, 0x600, 0));

        let mut owed = 1;
        let mut healths = Vec::new();
        for _ in &cells {
            if owed > 0 && replay.next_range_u32_inclusive(0, 2) == 1 {
                let _engineer = replay.next_range_u32_inclusive(0, 99);
                let _constructor = replay.next_u32();
                let _row = replay.next_range_u32(4);
                healths.push(replay.next_range_i32_inclusive(5, 125));
                let _scatter = replay.next_range_u32_inclusive(0, 4);
                owed -= 1;
            }
        }

        assert_eq!(anims(&sim), expected, "seed {seed}");
        assert_eq!(sim.scenario_rng.state(), replay.state(), "seed {seed}");

        let death_anim_ids: Vec<_> = sim.substrate.anims.iter().map(|(id, _)| *id).collect();
        let logic = sim.logic_order();
        for survivor in sim.substrate.entities.values().filter(|entity| {
            !before.contains(&entity.stable_id())
                && entity.category() == crate::map::entities::EntityCategory::Infantry
        }) {
            let survivor_slot = logic
                .iter()
                .position(|id| *id == survivor.stable_id())
                .unwrap();
            assert!(
                death_anim_ids.iter().all(|id| {
                    *id < survivor.stable_id()
                        && logic.iter().position(|live| live == id).unwrap() < survivor_slot
                }),
                "seed {seed}: death Anim constructors precede survivor {}",
                survivor.stable_id()
            );
        }
        let crew: Vec<_> = sim
            .substrate
            .entities
            .keys_sorted()
            .into_iter()
            .filter(|id| !before.contains(id))
            .map(|id| sim.substrate.entities.get(id).unwrap().health.current())
            .collect();
        assert_eq!(crew, healths, "seed {seed}");
        survivors += crew.len();
    }
    assert!(survivors > 0, "the seeds exercise a survivor");
}

#[test]
fn a_sinking_ships_damage_smoke_stops_at_its_kill_presented_or_shared() {
    let ship = "[SHIP]\nStrength=100\nDamageParticleSystems=Sys\n";
    let rules = rules_from(&format!(
        "{}[AudioVisual]\nConditionYellow=0.5\nConditionRed=0.25\n[Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=10\n\
         [ParticleSystems]\n0=Sys\n[Sys]\nBehavesLike=Smoke\nHoldsWhat=Puff\n",
        RULES.replace("[SHIP]\nStrength=100\n", ship)
    ));
    for presented in [false, true] {
        let mut sim = water_cell_sim(&rules, true);
        if presented {
            present_effect_anims(&mut sim.effect_anims);
        }
        let ship = spawn(&mut sim, &rules, "SHIP", 12, 12);
        let hit = EntityDamageEvent::direct_receiver(
            ship,
            60,
            0,
            RAD_NO_ATTACKER,
            None,
            sim.interner.intern("KILLWH"),
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        sim.commit_noncombat_aoe_hits(&rules, None, &[hit], &mut FrameEffects::default());
        let shared = sim.substrate.entities.get(ship).unwrap();
        let shared = shared.seldom.damage_smoke_system_id.system();
        let smoke = if presented {
            assert_eq!(shared, None);
            sim.particle_systems().presented_damage_smoke(ship)
        } else {
            shared
        }
        .expect("the yellow hit smokes");
        assert_eq!(
            sim.particle_systems().get(smoke).unwrap().owner_entity(),
            Some(ship)
        );

        kill(&mut sim, &rules, ship);
        assert!(
            sim.substrate
                .entities
                .get(ship)
                .unwrap()
                .sinking
                .is_active()
        );
        let smoke = sim.particle_systems().get(smoke).unwrap();
        assert_eq!(smoke.owner_entity(), None, "presented {presented}");
        assert!(smoke.done_spawning(), "presented {presented}");
    }
}

fn retail_building(
    kind: &str,
    seed: u64,
) -> Option<(Simulation, RuleSet, crate::sim::pathfinding::PathGrid, u64)> {
    let mut rules = crate::rules::retail_ini_fixture::retail_battle_rules()?.rules;

    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()?;
    let mut roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&rules);
    roots.extend(
        rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.clone()),
    );
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    let mut sim = crate::sim::arena_fixture::rival_arena_with_size(&rules, seed, 48);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let grid = path_grid_snapshot(&sim.path_grid)
        .map(|grid| (*grid).clone())
        .unwrap();
    let id = sim
        .spawn_object(kind, "Russians", 24, 24, 0, &rules)
        .unwrap_or_else(|| panic!("{kind} spawns"));
    Some((sim, rules, grid, id))
}

fn kill_retail(sim: &mut Simulation, rules: &RuleSet, id: u64, ignore_defenses: bool) {
    let warhead = sim.interner.intern("Super");
    assert!(rules.warhead("Super").is_some());
    let hit = EntityDamageEvent::direct_receiver(
        id,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        warhead,
        ReceiverCallFlags {
            ignore_defenses,
            arg6: false,
        },
    );
    sim.commit_noncombat_aoe_hits(
        rules,
        None,
        &[hit],
        &mut crate::sim::world::FrameEffects::default(),
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn stock_oil_derrick_submits_nested_death_sound_before_building_crumble() {
    use crate::sim::world::{ClientWorld, FrameEffects, SimSoundEvent, SoundBoundary};
    use std::cell::{Cell, RefCell};

    #[derive(Default)]
    struct Heard {
        delivered: Cell<usize>,
        cues: RefCell<Vec<SimSoundEvent>>,
    }
    impl SoundBoundary for Heard {
        fn consume(&mut self, _: ClientWorld<'_>, rules: &RuleSet, events: &[SimSoundEvent]) {
            for event in &events[self.delivered.get()..] {
                let name = match event {
                    SimSoundEvent::VocAt { sound_id, .. }
                    | SimSoundEvent::VocAtCoord { sound_id, .. } => sound_id,
                    SimSoundEvent::EntityDied { die_sound_id, .. } => die_sound_id,
                    _ => continue,
                };
                if matches!(name.name_in(rules), "ConscriptDie" | "BuildingGenericDie") {
                    self.cues.borrow_mut().push(event.clone());
                }
            }
            self.delivered.set(events.len());
        }
        fn delivered(&self) -> usize {
            self.delivered.get()
        }
    }

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("DryHeat.MAP")
    else {
        return;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let mut rules = retail.rules;
    let mut roots = crate::rules::effect_asset_catalog::tolerant_anim_class_roots(&rules);
    roots.extend(
        rules
            .general
            .damage_fire_types
            .iter()
            .map(|anim| anim.name.clone()),
    );
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    rules.bind_effect_assets(&assets, "TEM", "TEMPERATE");
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 7);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    let neutral = sim.intern("Neutral");
    sim.houses
        .register(HouseState::new(neutral, 0, None, false, 0, 10));
    let oil = sim
        .spawn_object("CAOILD", "Neutral", 14, 12, 0, &rules)
        .unwrap();
    let victim = sim
        .spawn_object("E2", "Russians", 16, 12, 0, &rules)
        .unwrap();
    let location = crate::sim::movement::ground_pose::object_location(
        sim.entities().get(oil).unwrap(),
        sim.resolved_terrain.as_ref(),
    );
    let hit = EntityDamageEvent::direct_receiver(
        oil,
        100_000,
        0,
        RAD_NO_ATTACKER,
        None,
        sim.intern("Super"),
        ReceiverCallFlags {
            ignore_defenses: false,
            arg6: false,
        },
    );
    sim.take_sound_events_for_test();
    let mut heard = Heard::default();
    sim.commit_direct_damage_receiver(&rules, None, hit, &mut FrameEffects::for_sound(&mut heard));
    let inline = heard.cues.borrow().len();

    heard.consume(sim.client_world(), &rules, sim.sound_events());
    assert!(
        sim.entities()
            .get(victim)
            .is_none_or(|entity| entity.health.current() <= 0),
        "the stock OilExplosion kills the nearby full-health Conscript"
    );
    let cues = heard.cues.borrow();
    assert!(
        matches!(cues.as_slice(), [
        SimSoundEvent::VocAt { sound_id: child, .. },
        SimSoundEvent::VocAtCoord { sound_id: parent, coordinate, flags: 0 },
    ] if child.name_in(&rules) == "ConscriptDie" && parent.name_in(&rules) == "BuildingGenericDie"
        && *coordinate == location),
        "unexpected death cue order/API: {cues:?}"
    );
    assert_eq!(
        inline, 2,
        "both native calls submit before their receiver returns"
    );
}

fn infantry_ids(sim: &Simulation) -> Vec<u64> {
    sim.substrate
        .entities
        .keys_sorted()
        .into_iter()
        .filter(|&id| {
            sim.substrate.entities.get(id).is_some_and(|entity| {
                entity.category() == crate::map::entities::EntityCategory::Infantry
            })
        })
        .collect()
}

fn outlives(sim: &Simulation, id: u64) -> bool {
    sim.substrate.entities.get(id).is_some_and(|building| {
        building.lifecycle.object_alive()
            && building.health.current() == 0
            && !building.death.is_dying()
    })
}

fn retired(sim: &Simulation, id: u64) -> bool {
    sim.substrate
        .entities
        .get(id)
        .is_none_or(|building| building.death.is_dying())
}

fn tick(sim: &mut Simulation, rules: &RuleSet, grid: &crate::sim::pathfinding::PathGrid) {
    let commands = sim.take_due_commands();
    sim.advance_tick(&commands, Some(rules), Some(grid), None, 33);
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_nuclear_reactor_outlives_its_killing_blow_and_sends_a_second_crew_round() {
    let mut second_round = 0;
    for seed in 1..=4 {
        let Some((mut sim, rules, grid, reactor)) = retail_building("NANRCT", seed) else {
            return;
        };
        let stage = sim
            .substrate
            .entities
            .get(reactor)
            .unwrap()
            .native_stage()
            .value();
        kill_retail(&mut sim, &rules, reactor, false);
        assert!(outlives(&sim, reactor), "seed {seed}: alive at Health 0");

        let clock = sim.substrate.entities.get(reactor).unwrap().native_stage();
        assert_eq!((clock.value(), clock.rate()), (stage, 0));
        assert!(
            !sim.substrate
                .entities
                .get(reactor)
                .unwrap()
                .building
                .no_survivor
                .is_set()
        );
        let before = infantry_ids(&sim);
        tick(&mut sim, &rules, &grid);
        assert!(retired(&sim, reactor), "seed {seed}: its Update retires it");
        second_round += infantry_ids(&sim)
            .iter()
            .filter(|id| !before.contains(id))
            .count();
    }
    assert!(second_round > 0, "the seeds exercise a second crew round");
}

#[test]
#[ignore = "slow; CI runs it"]
fn an_ignore_defenses_kill_leaves_a_reactor_no_survivor_in_either_round() {
    for seed in 1..=4 {
        let Some((mut sim, rules, grid, reactor)) = retail_building("NANRCT", seed) else {
            return;
        };
        let before = infantry_ids(&sim);
        kill_retail(&mut sim, &rules, reactor, true);
        assert!(outlives(&sim, reactor));
        assert!(
            sim.substrate
                .entities
                .get(reactor)
                .unwrap()
                .building
                .no_survivor
                .is_set()
        );
        tick(&mut sim, &rules, &grid);
        assert!(retired(&sim, reactor));
        assert_eq!(infantry_ids(&sim), before, "seed {seed}: no crew");
    }
}

#[test]
fn a_power_plant_dies_with_its_killing_blow() {
    let Some((mut sim, rules, _, plant)) = retail_building("NAPOWR", 1) else {
        return;
    };
    kill_retail(&mut sim, &rules, plant, false);
    assert!(retired(&sim, plant));
}

#[test]
fn a_power_plant_killed_while_selling_outlives_the_blow_until_its_update() {
    let Some((mut sim, rules, grid, plant)) = retail_building("NAPOWR", 1) else {
        return;
    };
    let now = sim.session.binary_frame();
    sim.substrate
        .mission_assign_exact(
            plant,
            crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Selling),
            now,
        )
        .unwrap();
    kill_retail(&mut sim, &rules, plant, false);
    assert!(outlives(&sim, plant));
    tick(&mut sim, &rules, &grid);
    assert!(retired(&sim, plant));
}

#[test]
fn palette_binding_missing_file_keeps_destroy_anim_unremapped() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    let art = IniFile::from_str(ART);
    let mut layers = RulesLayerStack::new(IniFile::from_str(RULES));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[STATUE]\nImage=EMPTY\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("DESTA", 10);
    rules.install_art_data(registry);
    let root = TestDirectory::new("destroy-anim-missing-palette");
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    assert_eq!(
        rules.object("STATUE").unwrap().custom_palette_name(),
        Some("lib")
    );
    let mut sim = sim(5);
    let building = spawn(&mut sim, &rules, "STATUE", 10, 20);
    kill(&mut sim, &rules, building);
    let remaps: Vec<_> = sim
        .substrate
        .anims
        .iter()
        .map(|(_, anim)| (sim.interner.resolve(anim.type_id()), anim.remap()))
        .collect();
    let owner = sim.interner.get("Americans").unwrap();
    assert_eq!(
        remaps,
        [(
            "DESTA",
            rules
                .ares()
                .then_some(crate::sim::anim_class::AnimRemap::House(owner))
        )]
    );
}

#[test]
fn palette_binding_failed_request_does_not_shadow_or_inherit_loaded_group() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
    use crate::sim::anim_class::AnimRemap;
    let root_rules = RULES.replace(
        "[HALL]\nStrength=100\nDestroyAnim=DESTA",
        "[HALL]\nStrength=100\nDestroyAnim=DESTA\nImage=MISS",
    );
    let art = IniFile::from_str(&format!("{ART}\n[MISS]\nPalette=missing\n[EMPTY]\n"));
    let mut layers = RulesLayerStack::new(IniFile::from_str(&root_rules));
    layers.push(
        RulesLayerKind::Scenario,
        IniFile::from_str("[HALL]\nImage=EMPTY\n"),
    );
    let processed = layers.process_with_fixed_art(&art).unwrap();
    let mut rules = RuleSet::from_processed_rules(&processed).unwrap();
    let mut registry = crate::rules::art_data::ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("DESTA", 10);
    rules.install_art_data(registry);
    let root = TestDirectory::new("retained-missing-plus-valid-palette");
    std::fs::write(root.path().join("LIBTEM.PAL"), [0u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    assert_eq!(rules.object("HALL").unwrap().image, "EMPTY");
    assert_eq!(
        rules.object("HALL").unwrap().custom_palette_name(),
        Some("missing")
    );
    assert_eq!(
        rules.object("STATUE").unwrap().custom_palette_name(),
        Some("lib")
    );

    let (name, _palette) = rules
        .load_extra_building_palette(&assets, "tem", None)
        .unwrap();
    assert_eq!(name, "lib");
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    for (kind, loaded) in [("HALL", false), ("STATUE", true)] {
        assert_eq!(
            rules
                .loaded_custom_palette_name(rules.object(kind).unwrap())
                .is_some(),
            loaded
        );
        let mut sim = sim(5);
        let owner = sim.interner.intern("Americans");
        let building = spawn(&mut sim, &rules, kind, 10, 20);
        kill(&mut sim, &rules, building);
        let remaps: Vec<_> = sim
            .substrate
            .anims
            .iter()
            .map(|(_, anim)| (sim.interner.resolve(anim.type_id()), anim.remap()))
            .collect();
        assert_eq!(
            remaps,
            [(
                "DESTA",
                if loaded {
                    Some(AnimRemap::ExtraBuildingScheme {
                        house: owner,
                        palette: sim.interner.get("lib").unwrap(),
                    })
                } else {
                    rules.ares().then_some(AnimRemap::House(owner))
                }
            )],
            "{kind}"
        );
    }
}

#[test]
fn destroy_anim_retains_each_loaded_palette_and_house_fallback_after_save() {
    use crate::assets::asset_manager::{AssetManager, test_support::TestDirectory};
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::anim_class::AnimRemap;
    let mut ini = IniFile::from_str(RULES);
    ini.merge(&IniFile::from_str(
        "[BuildingTypes]\n5=NORMAL\n[HALL]\nImage=FIRST\n\
         [SHED]\nImage=MISSING\nDestroyAnim=DESTA\n\
         [NORMAL]\nStrength=100\nDestroyAnim=DESTA\n",
    ));
    let art = IniFile::from_str(&format!(
        "{ART}\n[FIRST]\nPalette=first\nTerrainPalette=yes\nFoundation=1x1\n\
         [MISSING]\nPalette=absent\nFoundation=1x1\n[NORMAL]\nFoundation=1x1\n"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&ini, &art).unwrap();
    let mut registry = ArtRegistry::from_ini(&art);
    registry.bind_anim_frame_count_for_test("DESTA", 10);
    rules.install_art_data(registry);
    let root = TestDirectory::new("destroy-anim-per-type-palettes");
    std::fs::write(root.path().join("FIRSTTEM.PAL"), [1u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    let one_group_hash = rules.simulation_config_hash();
    std::fs::write(root.path().join("LIBTEM.PAL"), [2u8; 768]).unwrap();
    let assets = AssetManager::from_loose_root_for_test(root.path());
    rules.bind_effect_assets(&assets, "tem", "TEMPERATE");
    assert_eq!(
        one_group_hash != rules.simulation_config_hash(),
        rules.ares()
    );
    assert!(rules.art().get("FIRST").unwrap().terrain_palette);

    let mut sim = sim(5);
    let owner = sim.interner.get("Americans").unwrap();

    let first = sim.interner.intern("FIRST");
    let lib = sim.interner.intern("lib");
    let fallback = rules.ares().then_some(AnimRemap::House(owner));
    let expected = [
        Some(AnimRemap::ExtraBuildingScheme {
            house: owner,
            palette: first,
        }),
        if rules.ares() {
            Some(AnimRemap::ExtraBuildingScheme {
                house: owner,
                palette: lib,
            })
        } else {
            None
        },
        fallback,
        fallback,
    ];
    for (index, kind) in ["HALL", "STATUE", "SHED", "NORMAL"].into_iter().enumerate() {
        let building = spawn(&mut sim, &rules, kind, 10 + index as u16 * 3, 20);
        kill(&mut sim, &rules, building);
        sim.flush_pending_delete();
        assert!(
            sim.entities().get(building).is_none(),
            "donor {kind} retired"
        );
    }
    let remaps: Vec<_> = sim.anims().map(|(_, anim)| anim.remap()).collect();
    assert_eq!(remaps, expected);
    let bytes = crate::util::save_codec::serialize(&sim).unwrap();
    let restored: Simulation = crate::util::save_codec::deserialize(&bytes).unwrap();
    assert_eq!(
        restored
            .anims()
            .map(|(_, anim)| anim.remap())
            .collect::<Vec<_>>(),
        expected
    );
    assert_eq!(restored.interner.resolve(first), "FIRST");
    assert_eq!(restored.interner.resolve(lib), "lib");
    let id = *sim.anims().next().unwrap().0;
    let before = sim.state_hash();
    sim.substrate.anims.set_anim_remap(
        id,
        AnimRemap::ExtraBuildingScheme {
            house: owner,
            palette: lib,
        },
    );
    assert_ne!(
        sim.state_hash(),
        before,
        "the frozen palette enters simulation hashing"
    );
}

#[test]
fn destroy_smoke_picks_once_from_the_reversed_smoke_types() {
    let shed =
        "[SHED]\nStrength=100\nDestroyParticleSystems=SmkA,Spk,SmkB\nDestroySmokeOffset=10,20,30\n";
    let rules = rules_from(&format!(
        "{}[Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=10\n\
         [ParticleSystems]\n0=SmkA\n1=Spk\n2=SmkB\n\
         [SmkA]\nBehavesLike=Smoke\nHoldsWhat=Puff\n\
         [Spk]\nBehavesLike=Spark\nHoldsWhat=Puff\n\
         [SmkB]\nBehavesLike=Smoke\nHoldsWhat=Puff\n",
        RULES.replace("[SHED]\nStrength=100\n", shed)
    ));
    let mut sim = sim(1);
    let shed = spawn(&mut sim, &rules, "SHED", 20, 20);
    let location = position_world_coord(&sim.substrate.entities.get(shed).unwrap().position);
    let mut replay = sim.scenario_rng.clone();
    let pass = |sim: &mut Simulation| {
        sim.building_destruction_effects(
            &rules,
            shed,
            false,
            &mut Vec::new(),
            |_, _| {},
            &mut FrameEffects::empty(),
        );
    };
    pass(&mut sim);
    let pick = replay.next_range_u32_inclusive(0, 1) as usize;
    assert_eq!(sim.scenario_rng.state(), replay.state());
    let link = sim.substrate.entities.get(shed).unwrap();
    let link = link
        .building
        .destroy_smoke_particle_system
        .system()
        .unwrap();
    let sys = sim.particle_systems().get(link).unwrap();
    assert_eq!(
        rules.particle_system_type(sys.type_id()).name,
        ["SmkB", "SmkA"][pick]
    );
    assert_eq!(sys.owner_entity(), Some(shed));
    assert_eq!(
        sys.coords(),
        glam::IVec3::new(location.x + 10, location.y + 20, location.z + 30)
    );

    let systems = sim.particle_systems().len();
    pass(&mut sim);
    assert_eq!(sim.scenario_rng.state(), replay.state());
    assert_eq!(sim.particle_systems().len(), systems);
}

#[test]
fn a_yellow_hit_slows_the_natural_particle_system() {
    let shed = "[SHED]\nStrength=100\nNaturalParticleSystem=Sys\n";
    let rules = rules_from(&format!(
        "{}[AudioVisual]\nConditionYellow=0.5\nConditionRed=0.25\n[Particles]\n0=Puff\n[Puff]\nBehavesLike=Smoke\nMaxEC=10\n\
         [ParticleSystems]\n0=Sys\n[Sys]\nBehavesLike=Smoke\nHoldsWhat=Puff\n",
        RULES.replace("[SHED]\nStrength=100\n", shed)
    ));
    let mut sim = sim(3);
    let shed = spawn(&mut sim, &rules, "SHED", 20, 20);
    let system = sim.substrate.entities.get(shed).unwrap();
    let system = system.building.natural_particle_system.system().unwrap();

    let start = crate::util::native_x87::NativeF32Bits::from_bits(0x3F99_999A);
    sim.substrate
        .particle_systems
        .get_mut(system)
        .unwrap()
        .set_spawn_timer_for_test(start);
    let hit = |sim: &mut Simulation, damage: i32| {
        let hit = EntityDamageEvent::direct_receiver(
            shed,
            damage,
            0,
            RAD_NO_ATTACKER,
            None,
            sim.interner.intern("KILLWH"),
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
        );
        sim.commit_noncombat_aoe_hits(&rules, None, &[hit], &mut FrameEffects::default());
        sim.particle_systems().get(system).unwrap().spawn_timer()
    };
    assert_eq!(hit(&mut sim, 10), start, "still green");
    assert_eq!(hit(&mut sim, 50).bits(), 0x3FE6_6667, "now yellow");
}
