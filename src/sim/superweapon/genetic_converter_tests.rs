use super::{OBSERVED, Observed, launch};
use crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
use crate::rules::{ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::anim_class::{AnimRemap, AnimWorldCoord};
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::components::DriveCoord;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::CellListInsertion;
use crate::sim::superweapon::chronosphere_tests::{
    charge_super, click, place, retail_rules_binding, step, world_with,
};
use crate::sim::world::{SimSoundEvent, Simulation};
use serde_json::Value;
use std::collections::BTreeSet;

const MUTATOR: &str = "GeneticConverterSpecial";

const RULES: &str = "\
[General]\nIonBlast=RING1\nInfantryMutate=GENDEATH\nAnimToInfantry=BRUTE\n\
[SpecialWeapons]\nMutateWarhead=Mutate\nMutateExplosionWarhead=MutateExplosion\n\
[InfantryTypes]\n0=E1\n1=BRUTE\n2=DOG\n\
[VehicleTypes]\n0=MTNK\n\
[AircraftTypes]\n[BuildingTypes]\n0=GAPILL\n\
[SuperWeaponTypes]\n0=GeneticConverterSpecial\n\
[GeneticConverterSpecial]\nType=GeneticConverter\nRechargeTime=5\n\
[E1]\nStrength=125\nArmor=none\nSpeed=4\n\
[BRUTE]\nStrength=200\nArmor=plate\nSpeed=4\n\
[DOG]\nStrength=100\nArmor=none\nSpeed=8\nNotHuman=yes\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\n\
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
[GAPILL]\nStrength=400\nArmor=concrete\n\
[Warheads]\n0=Mutate\n1=MutateExplosion\n\
[Mutate]\nInfDeath=9\nVerses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n\
[MutateExplosion]\nInfDeath=9\nCellSpread=5\nPercentAtMax=1\n\
Verses=100%,100%,100%,0%,0%,0%,0%,0%,0%,0%,0%\n";

fn rules(extra: &str) -> RuleSet {
    let mut ini = crate::sim::arena_fixture::clear_ground_ini(RULES);
    ini.merge(&IniFile::from_str(extra));
    let mut rules = RuleSet::from_ini(&ini).expect("genetic mutator fixture rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(
        "[RING1]\nRate=900\n[GENDEATH]\nRate=900\nMakeInfantry=0\n",
    ));
    art.bind_anim_frame_count_for_test("RING1", 15);
    art.bind_anim_frame_count_for_test("GENDEATH", 20);
    rules.replace_art_registry_for_test(art);
    rules
}

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn coord(value: &Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

fn events<'a>(row: &'a Value, name: &'a str) -> impl Iterator<Item = &'a Value> + 'a {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(move |event| event[0] == name)
}

fn anims_of<'a>(sim: &'a Simulation, name: &str) -> Vec<&'a crate::sim::anim_class::AnimObject> {
    let Some(type_id) = sim.interner.get(name) else {
        return Vec::new();
    };
    sim.substrate
        .anims
        .iter()
        .map(|(_, anim)| anim)
        .filter(|anim| anim.type_id() == type_id)
        .collect()
}

#[test]
fn a_walk_damages_only_the_infantry_of_the_block() {
    let mut rules = rules("");
    rules.general.mutate_explosion = false;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let infantry = place(&mut sim, &rules, "E1", (40, 40), 0, false, false);
    let tank = place(&mut sim, &rules, "MTNK", (41, 40), 0, false, false);
    let building = sim
        .spawn_object_at_height("GAPILL", "Americans", 39, 40, 0, 0, &rules)
        .unwrap();
    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    OBSERVED.set(Some(Vec::new()));
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let observed = OBSERVED.take().unwrap();
    let damaged: Vec<u64> = observed
        .iter()
        .filter_map(|call| match call {
            Observed::ReceiveDamage(_, event) => Some(event.target_id),
            Observed::AreaDamage(..) => None,
        })
        .collect();
    assert_eq!(damaged, vec![infantry]);
    for id in [tank, building] {
        let object = sim.substrate.entities.get(id).unwrap();
        assert!(!object.death.is_dying() && object.health.current() > 0);
    }
}

#[test]
fn npatch_a_refused_make_infantry_creation_is_freed() {
    let mut rules = rules("");
    rules.set_npatch_for_test(true);
    let (rules, mut sim, americans) = world_with(rules, 64, &[((40, 41), 2)]);

    sim.substrate.raw_cell_occupation.mark_ground(
        40,
        41,
        crate::sim::cell_kernel::INFANTRY_OCCUPATION_VEHICLE_BIT,
    );
    let anim = super::super::spawn_super_anim(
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
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        &rules,
        "GENDEATH",
        [10340, 10556, 208],
    )
    .expect("the MakeInfantry anim");
    sim.substrate.set_anim_owner_house(anim, americans);
    sim.substrate
        .anims
        .get_mut(anim)
        .unwrap()
        .runtime_mut_for_test()
        .current_frame = 11;

    let ends = sim.anim_make_infantry(
        anim,
        0,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!ends, "the refused Unlimbo keeps the anim for its retry");
    assert_eq!(
        sim.anim(anim).unwrap().runtime().current_frame,
        10,
        "the stage steps back one for the next completed frame"
    );
    assert!(
        !sim.substrate
            .entities
            .values()
            .any(|entity| entity.lifecycle.in_limbo()),
        "the failed creation is freed, not left in limbo"
    );
}

#[test]
fn a_dog_dies_with_die1_instead_of_mutating() {
    let mut rules = rules("");
    rules.general.mutate_explosion = false;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let dog = place(&mut sim, &rules, "DOG", (40, 40), 0, false, false);
    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let dog = sim.substrate.entities.get(dog).unwrap();
    assert!(!dog.death.is_dying() && dog.lifecycle.object_alive());
    assert_eq!(dog.health.current(), 0);
    assert!(anims_of(&sim, "GENDEATH").is_empty());
}

fn retail_rules() -> Option<RuleSet> {
    retail_rules_binding(&[("RING1", 15), ("GENDEATH", 20)])
}

fn until_mutants_end(sim: &mut Simulation, rules: &RuleSet, frames: usize) {
    for _ in 0..frames {
        if anims_of(sim, "GENDEATH").is_empty() {
            return;
        }
        step(sim, rules);
    }
    panic!("the InfantryMutate anims outlived {frames} frames");
}

fn brutes(sim: &Simulation) -> Vec<(u64, InternedId, (u16, u16))> {
    sim.substrate
        .entities
        .values()
        .filter(|entity| {
            sim.interner.resolve(entity.type_ref()) == "BRUTE" && !entity.lifecycle.in_limbo()
        })
        .map(|entity| {
            (
                entity.stable_id(),
                entity.owner(),
                (entity.position.rx(), entity.position.ry()),
            )
        })
        .collect()
}

#[test]
fn retail_mutator_turns_conscripts_into_the_players_brutes() {
    let Some(rules) = retail_rules() else {
        return;
    };
    assert!(rules.general.mutate_explosion);
    assert_eq!(rules.general.mutate_explosion_warhead, "MutateExplosion");
    assert_eq!(rules.general.infantry_death_anim(9), Some("GENDEATH"));
    assert_eq!(rules.general.anim_to_infantry, vec!["BRUTE".to_string()]);
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let conscripts: Vec<u64> = [(40, 40), (40, 40), (41, 40), (40, 42)]
        .into_iter()
        .map(|(x, y)| {
            sim.spawn_object_at_height("E2", "Russians", x, y, 0, 0, &rules)
                .unwrap()
        })
        .collect();
    let dog = sim
        .spawn_object_at_height("DOG", "Russians", 39, 41, 0, 0, &rules)
        .unwrap();
    let cells: Vec<(u16, u16)> = conscripts
        .iter()
        .map(|&id| {
            let entity = sim.substrate.entities.get(id).unwrap();
            (entity.position.rx(), entity.position.ry())
        })
        .collect();
    charge_super(&mut sim, americans, MUTATOR);
    click(&mut sim, &rules, americans, MUTATOR, (40, 40));

    assert!(sim.sound_events.iter().any(|event| matches!(
        event,
        SimSoundEvent::SuperWeaponLaunched { owner, world, .. }
            if *owner == americans && world.to_cell_sub_z().0 == 40 && world.to_cell_sub_z().1 == 40
    )));
    for &id in &conscripts {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .is_none_or(|entity| !entity.lifecycle.object_alive())
        );
    }
    let mutants = anims_of(&sim, "GENDEATH");
    assert_eq!(mutants.len(), 4);
    assert!(
        mutants
            .iter()
            .all(|anim| anim.owner_house() == Some(americans))
    );
    let dog = sim.substrate.entities.get(dog).unwrap();
    assert_eq!(dog.health.current(), 0);
    assert_eq!(dog.mission_leaf.as_infantry().unwrap().doing(), 11);

    until_mutants_end(&mut sim, &rules, 600);
    let brutes = brutes(&sim);
    assert_eq!(brutes.len(), 4);
    let mut standing: Vec<(u16, u16)> = brutes.iter().map(|&(_, _, at)| at).collect();
    standing.sort_unstable();
    let mut expected = cells.clone();
    expected.sort_unstable();
    assert_eq!(standing, expected);
    for (id, owner, _) in brutes {
        assert_eq!(owner, americans);
        let brute = sim.substrate.entities.get(id).unwrap();
        assert_ne!(
            brute.mission.queued(),
            MissionId::from_known(MissionType::Hunt)
        );
        assert_ne!(
            brute.mission.current(),
            MissionId::from_known(MissionType::Hunt)
        );
    }
}

#[test]
fn retail_computer_mutator_leaves_hunting_brutes() {
    let Some(rules) = retail_rules() else {
        return;
    };
    let (rules, mut sim, americans) = world_with(rules, 64, &[]);
    let russians = sim.interner.intern("Russians");
    sim.houses
        .get_mut(&russians)
        .unwrap()
        .set_enemy_house_for_test(Some(americans));
    for (x, y) in [(30, 30), (31, 30), (30, 31), (31, 31)] {
        sim.spawn_object_at_height("E1", "Americans", x, y, 0, 0, &rules)
            .unwrap();
    }
    let sw_type = charge_super(&mut sim, russians, MUTATOR);

    super::super::ai_fire::try_fire(
        &mut sim,
        &rules,
        russians,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    assert!(!sim.super_weapons[&russians][&sw_type].is_ready);
    assert!(!anims_of(&sim, "GENDEATH").is_empty());
    until_mutants_end(&mut sim, &rules, 600);
    let brutes = brutes(&sim);
    assert!(!brutes.is_empty());
    for (id, owner, _) in brutes {
        assert_eq!(owner, russians);
        let brute = sim.substrate.entities.get(id).unwrap();
        let hunt = MissionId::from_known(MissionType::Hunt);
        assert!(brute.mission.queued() == hunt || brute.mission.current() == hunt);
    }
}

#[test]
fn an_infantryman_above_the_ground_is_not_mutated() {
    let mut rules = rules("");
    rules.general.mutate_explosion = false;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let grounded = place(&mut sim, &rules, "E1", (40, 40), 0, false, false);
    let raised = place(&mut sim, &rules, "E1", (41, 40), 0, false, false);
    {
        let entity = sim.substrate.entities.get_mut(raised).unwrap();
        entity.position.put_location(DriveCoord {
            x: 41 * 256 + 128,
            y: 40 * 256 + 128,
            z: 1,
        });
    }
    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let entity = sim.substrate.entities.get(raised).unwrap();
    assert!(entity.lifecycle.object_alive() && !entity.death.is_dying());
    assert_eq!(entity.health.current(), 125);
    assert!(
        sim.substrate
            .entities
            .get(grounded)
            .is_none_or(|entity| !entity.lifecycle.object_alive())
    );
    assert_eq!(anims_of(&sim, "GENDEATH").len(), 1);
}

#[test]
fn a_fourth_infantryman_at_a_full_cells_centre_mutates() {
    use crate::sim::movement::ground_pose;
    let mut rules = rules("");
    rules.general.mutate_explosion = true;
    let (rules, mut sim, owner) = world_with(rules, 64, &[]);
    let spawn = |sim: &mut Simulation, (x, y): (u16, u16)| {
        sim.spawn_object_at_height("E1", "Americans", x, y, 0, 0, &rules)
            .unwrap()
    };
    let fourth = spawn(&mut sim, (41, 40));
    let three: Vec<u64> = (0..3).map(|_| spawn(&mut sim, (40, 40))).collect();
    let spots: BTreeSet<Option<u8>> = three
        .iter()
        .map(|&id| sim.substrate.entities.get(id).unwrap().sub_cell())
        .collect();
    assert_eq!(spots, BTreeSet::from([Some(2), Some(3), Some(4)]));

    let [x, y] =
        ground_pose::position_world_xy(&sim.substrate.entities.get(fourth).unwrap().position);
    assert!(Simulation::object_raw_receiver_at(
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        fourth,
        DriveCoord { x, y, z: 0 },
        false,
        rules.ares_form()
    ));
    let occupancy = &mut sim.substrate.occupancy;
    occupancy.move_entity(
        41,
        40,
        40,
        40,
        fourth,
        MovementLayer::Ground,
        Some(0),
        CellListInsertion::PrependNonBuilding,
    );
    for &id in &three {
        let spot = sim.substrate.entities.get(id).unwrap().sub_cell();
        let occupancy = &mut sim.substrate.occupancy;
        occupancy.remove(40, 40, id);
        occupancy.add(
            40,
            40,
            id,
            MovementLayer::Ground,
            spot,
            CellListInsertion::PrependNonBuilding,
        );
    }
    let centre = DriveCoord {
        x: 40 * 256 + 128,
        y: 40 * 256 + 128,
        z: 0,
    };
    {
        let entity = sim.substrate.entities.get_mut(fourth).unwrap();
        entity.position.put_location(centre);
        entity.set_sub_cell(Some(0));
    }
    assert!(Simulation::object_raw_receiver_at(
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        fourth,
        centre,
        true,
        rules.ares_form()
    ));
    let listed: Vec<u64> = sim
        .substrate
        .occupancy
        .get(40, 40)
        .unwrap()
        .iter_layer(MovementLayer::Ground)
        .map(|occupant| occupant.entity_id)
        .collect();
    assert_eq!(listed.len(), 4);
    assert_eq!(listed.last(), Some(&fourth));

    let sw_type = charge_super(&mut sim, owner, MUTATOR);
    assert!(launch(
        &mut sim,
        &rules,
        owner,
        40,
        40,
        sw_type,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));

    let doing = sim
        .substrate
        .entities
        .get(fourth)
        .and_then(|entity| entity.mission_leaf.as_infantry())
        .map(|leaf| leaf.doing());
    assert_eq!(anims_of(&sim, "GENDEATH").len(), 4, "fourth: {doing:?}");
    for &id in three.iter().chain([&fourth]) {
        assert!(
            sim.substrate
                .entities
                .get(id)
                .is_none_or(|entity| !entity.lifecycle.object_alive()),
            "{id} mutated and is gone"
        );
    }
}
