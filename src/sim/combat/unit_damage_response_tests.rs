use super::unit_damage_response::{CrushCharge, crush_distance};
use crate::rules::retail_ini_fixture::retail_unlayered_rules;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::world_receiver::{ReceiverRun, commit_entities};
use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};
use crate::sim::components::NavTargetRef;
use crate::sim::house_state::HouseDifficulty;
use crate::sim::miner::{CargoBale, ResourceType};
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::world::Simulation;

#[test]
fn retail_harvesters_carry_tiberium_pips() {
    use crate::rules::object_type::PipScale::{None, Tiberium};
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    assert_eq!(rules.combat_damage.crush, 460);
    assert_eq!(rules.general.iq_auto_crush, 2);
    let miners: Vec<_> = rules
        .vehicle_ids
        .iter()
        .filter_map(|id| {
            let object = rules.object(id)?;
            (object.harvester || object.weeder).then_some((
                id.as_str(),
                object.weeder,
                object.pip_scale,
                object.storage,
            ))
        })
        .collect();
    assert_eq!(
        miners,
        [
            ("HARV", false, Tiberium, 40),
            ("HORV", false, None, 0),
            ("CMON", false, None, 0),
            ("CMIN", false, Tiberium, 20),
            ("SMON", false, None, 0),
        ]
    );
}

fn arena(rules: &RuleSet) -> Simulation {
    crate::sim::arena_fixture::rival_arena(rules, 0x7438F0)
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, cell: (u16, u16)) -> u64 {
    sim.spawn_object(kind, owner, cell.0, cell.1, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn hit(sim: &mut Simulation, rules: &RuleSet, target: u64, source: u64, damage: i32) {
    hit_with(sim, rules, target, source, damage, false);
}

fn hit_with(
    sim: &mut Simulation,
    rules: &RuleSet,
    target: u64,
    source: u64,
    damage: i32,
    ignore_defenses: bool,
) {
    hit_by(sim, rules, "SA", target, source, damage, ignore_defenses);
}

fn hit_by(
    sim: &mut Simulation,
    rules: &RuleSet,
    warhead: &str,
    target: u64,
    source: u64,
    damage: i32,
    ignore_defenses: bool,
) {
    let owner = sim
        .substrate
        .entities
        .get(source)
        .map(|entity| entity.owner());
    let warhead = sim.interner.intern(warhead);
    let flags = ReceiverCallFlags {
        ignore_defenses,
        arg6: false,
    };
    let event =
        EntityDamageEvent::direct_receiver(target, damage, 0, source, owner, warhead, flags);
    commit_entities(
        sim,
        &mut ReceiverRun::default(),
        &[event],
        None,
        rules,
        None,
        &mut Vec::new(),
    );
}

fn queued(sim: &Simulation, id: u64) -> MissionId {
    sim.substrate.entities.get(id).unwrap().mission.queued()
}

fn nav_com(sim: &Simulation, id: u64) -> Option<NavTargetRef> {
    sim.substrate.entities.get(id).unwrap().navigation.nav_com()
}

const MOVE: MissionId = MissionId::from_known(MissionType::Move);
const ENTER: MissionId = MissionId::from_known(MissionType::Enter);

#[test]
fn computer_crusher_charges_a_crushable_attacker() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let charge = |damage: i32, setup: &dyn Fn(&mut Simulation, u64, u64) -> u64| {
        let mut sim = arena(&rules);
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (11, 10));
        let source = setup(&mut sim, rhino, gi);
        let health = |sim: &Simulation| sim.substrate.entities.get(rhino).unwrap().health.current();
        let before = health(&sim);
        hit(&mut sim, &rules, rhino, source, damage);
        assert_eq!(damage == 0, health(&sim) == before);
        nav_com(&sim, rhino) == Some(NavTargetRef::Object { id: source })
            && queued(&sim, rhino) == MOVE
    };
    let unchanged = |_: &mut Simulation, _: u64, gi: u64| gi;
    assert!(charge(10, &unchanged));
    assert!(
        charge(0, &unchanged),
        "a hit that does no damage reaches it"
    );
    assert!(!charge(10, &|sim, _, gi| {
        let owner = sim.interner.get("Russians").unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_is_human_for_test(true);
        gi
    }));
    assert!(!charge(10, &|sim, rhino, gi| {
        let owner = sim.interner.get("Russians").unwrap();
        let script = sim.interner.intern("Script");
        sim.team_script_vm
            .create_team(owner, script, vec![rhino], 0);
        gi
    }));
    assert!(!charge(10, &|sim, _, gi| {
        *sim.house_alliances_mut_for_test() = crate::map::houses::HouseAllianceMap::from([(
            "RUSSIANS".to_string(),
            std::collections::BTreeSet::from(["AMERICANS".to_string()]),
        )]);
        gi
    }));
    assert!(!charge(10, &|sim, _, _| {
        spawn(sim, &rules, "E1", "Americans", (12, 10))
    }));
    assert!(!charge(10, &|sim, _, _| {
        spawn(sim, &rules, "MTNK", "Americans", (10, 11))
    }));
    assert!(!charge(10, &|sim, _, gi| {
        let owner = sim.interner.get("Russians").unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_difficulty_for_test(HouseDifficulty::Easy);
        gi
    }));
    assert!(!charge(10, &|sim, _, gi| {
        let owner = sim.interner.get("Russians").unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_current_iq_for_test(1);
        gi
    }));
    assert!(!charge(10, &|sim, rhino, gi| {
        sim.substrate
            .entities
            .get_mut(rhino)
            .unwrap()
            .seldom
            .tether
            .set_for_test(Some(gi));
        gi
    }));

    let lone = |health: Option<i32>, source_present: bool| {
        let mut sim = arena(&rules);
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (11, 10));
        if let Some(health) = health {
            sim.substrate
                .entities
                .get_mut(rhino)
                .unwrap()
                .health
                .set_for_test(health);
        }
        let source = if source_present {
            gi
        } else {
            super::receiver_call::RAD_NO_ATTACKER
        };
        hit(&mut sim, &rules, rhino, source, 10);
        sim.substrate
            .entities
            .get(rhino)
            .map(|rhino| (rhino.health.current(), rhino.mission.queued()))
    };
    let (health, mission) = lone(None, false).unwrap();
    assert!(health < rules.object("HTNK").unwrap().strength);
    assert_ne!(mission, MOVE);
    assert!(lone(Some(1), true).is_none_or(|(health, mission)| health == 0 && mission != MOVE));
}

#[test]
fn gassed_computer_fortress_charges_the_chaos_drone() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let mut sim = arena(&rules);
    let fortress = spawn(&mut sim, &rules, "BFRT", "Russians", (10, 10));
    let drone = spawn(&mut sim, &rules, "CAOS", "Americans", (11, 10));
    hit_by(
        &mut sim,
        &rules,
        "PsychGasCreate",
        fortress,
        drone,
        600,
        false,
    );
    let unit = sim.substrate.entities.get(fortress).unwrap();
    assert!(unit.berserk.is_active());
    assert_eq!(
        unit.health.current(),
        rules.object("BFRT").unwrap().strength
    );
    assert_eq!(
        nav_com(&sim, fortress),
        Some(NavTargetRef::Object { id: drone })
    );
    assert_eq!(queued(&sim, fortress), MOVE);
}

#[test]
fn damaged_computer_miner_heads_for_its_refinery() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let strength = rules.object("HARV").unwrap().strength;
    let retreat = |bales: usize, health: i32, setup: &dyn Fn(&mut Simulation, u64, u64)| {
        let mut sim = arena(&rules);
        let refinery = spawn(&mut sim, &rules, "NAREFN", "Russians", (14, 4));
        let miner = spawn(&mut sim, &rules, "HARV", "Russians", (12, 12));
        let tank = spawn(&mut sim, &rules, "MTNK", "Americans", (12, 14));
        let entity = sim.substrate.entities.get_mut(miner).unwrap();
        entity.health.set_for_test(health);
        sim.substrate.update_miner(miner, |record| {
            record.set_cargo_for_test(vec![
                CargoBale {
                    tiberium_type: crate::rules::tiberium_type::TiberiumTypeId(0),
                    resource_type: ResourceType::Ore,
                    value: 25,
                };
                bales
            ]);
        });
        setup(&mut sim, miner, refinery);
        hit(&mut sim, &rules, miner, tank, 1);
        let contact = sim
            .substrate
            .entities
            .get(miner)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0);
        (queued(&sim, miner) == ENTER, contact == Some(refinery))
    };
    let alone = |_: &mut Simulation, _: u64, _: u64| {};
    assert_eq!(retreat(10, strength / 2, &alone), (true, true));
    assert_eq!(retreat(0, strength / 2, &alone), (false, false));
    assert_eq!(retreat(10, strength - 10, &alone), (false, false));
    let in_contact = |sim: &mut Simulation, miner: u64, refinery: u64| {
        let entity = sim.substrate.entities.get_mut(miner).unwrap();
        entity.seldom.radio_contacts.insert(refinery).unwrap();
    };
    assert_eq!(retreat(10, strength / 2, &in_contact), (false, true));
    let nearer_garefn = |sim: &mut Simulation, _: u64, _: u64| {
        spawn(sim, &rules, "GAREFN", "Russians", (6, 12));
    };
    assert_eq!(retreat(10, strength / 2, &nearer_garefn), (true, true));
}

#[test]
fn vehicle_inside_its_war_factory_takes_no_hit() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    let health_after = |ignore_defenses: bool| {
        let mut sim = arena(&rules);
        let factory = spawn(&mut sim, &rules, "NAWEAP", "Russians", (14, 14));
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (10, 12));
        let inside = (15, 15);
        assert_eq!(
            sim.substrate.occupancy.first_building_on_layer(
                inside.0,
                inside.1,
                crate::sim::movement::locomotor::MovementLayer::Ground
            ),
            Some(factory)
        );
        let entity = sim.substrate.entities.get_mut(rhino).unwrap();
        entity.position.set_rx_for_test(inside.0);
        entity.position.set_ry_for_test(inside.1);
        entity.seldom.radio_contacts.insert(factory).unwrap();
        let before = entity.health.current();
        hit_with(&mut sim, &rules, rhino, gi, 50, ignore_defenses);
        before - sim.substrate.entities.get(rhino).unwrap().health.current()
    };
    assert_eq!(health_after(false), 0);
    assert!(health_after(true) > 0);
}

#[test]
fn damage_starts_the_radar_combat_flash() {
    let Some(rules) = retail_unlayered_rules() else {
        return;
    };
    assert_eq!(
        (
            rules.general.flash_frame_time,
            rules.general.radar_combat_flash_time
        ),
        (7, 49)
    );
    let flash = |damage: i32| {
        let mut sim = arena(&rules);
        let rhino = spawn(&mut sim, &rules, "HTNK", "Russians", (10, 10));
        let gi = spawn(&mut sim, &rules, "E1", "Americans", (11, 10));
        let frame = sim.session.binary_frame() as i32;
        hit(&mut sim, &rules, rhino, gi, damage);
        sim.substrate
            .entities
            .get(rhino)
            .map(|rhino| rhino.seldom.radar_combat_flash.remaining(frame))
    };
    assert_eq!(flash(10), Some(49));
    assert_eq!(flash(0), Some(0), "a hit that does no damage");
    assert_eq!(flash(-10), Some(0), "a heal at full health");
    assert_eq!(flash(10_000), Some(49), "a killing hit");
}
