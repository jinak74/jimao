use std::collections::BTreeMap;

use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::movement::FacingClass;
use crate::sim::movement::turret::{body_facing_to_turret, facing_update};
use crate::sim::power_system::PowerState;
use crate::sim::world::Simulation;
use crate::sim::world::path_grid_snapshot;
use crate::sim::world::rebuild_logic_membership;

#[test]
fn retail_ifv_retargets_its_turret_during_an_unfinished_turn() {
    use crate::sim::command::{Command, CommandEnvelope};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(rules, 0x736f78);
    sim.session.game_options_mut_for_test().short_game = false;
    let ifv = sim
        .spawn_object("FV", "Americans", 12, 12, 0, rules)
        .unwrap();
    let first = sim
        .spawn_object("MTNK", "Russians", 15, 12, 0, rules)
        .unwrap();
    let second = sim
        .spawn_object("MTNK", "Russians", 9, 12, 0, rules)
        .unwrap();
    let owner = sim.substrate.entities.get(ifv).unwrap().owner();
    sim.refresh_object_sight(
        ifv,
        rules,
        0,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let actor = sim.substrate.entities.get(ifv).unwrap();
    let obj = rules.object("FV").unwrap();
    let weapon = super::combat_weapon::current_weapon(
        actor,
        obj,
        &sim.substrate.entities,
        rules,
        &sim.interner,
    )
    .unwrap();
    let projectile = weapon
        .projectile
        .as_deref()
        .and_then(|id| rules.projectile(id))
        .unwrap();
    assert!(projectile.rot > 0, "the real selected IFV weapon is homing");

    let advance = |sim: &mut Simulation, order: Option<Command>| {
        let orders: Vec<_> = order
            .into_iter()
            .map(|payload| CommandEnvelope::new(owner, sim.session.tick() + 1, payload))
            .collect();
        let grid = path_grid_snapshot(&sim.path_grid);
        let output = sim.advance_tick(&orders, Some(rules), grid.as_deref(), None, 67);
        assert!(output.frame_committed, "the ordinary frame advances");
        output
    };

    advance(
        &mut sim,
        Some(Command::Attack {
            attacker_id: ifv,
            target_id: first,
        }),
    );
    advance(&mut sim, None);
    let actor = sim.substrate.entities.get(ifv).unwrap();
    let first_aim = crate::sim::movement::turret::facing_toward_target(
        actor,
        &TargetKind::Entity(first),
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
    )
    .unwrap();
    assert_eq!(
        actor.barrel_facing.as_ref().unwrap().destination(),
        first_aim
    );
    assert!(actor.turret_rotation_latch.is_set());
    assert!(
        actor
            .barrel_facing
            .as_ref()
            .unwrap()
            .is_rotating(sim.session.binary_frame())
    );

    advance(
        &mut sim,
        Some(Command::Attack {
            attacker_id: ifv,
            target_id: second,
        }),
    );
    let actor = sim.substrate.entities.get(ifv).unwrap();
    assert_eq!(
        actor.attack_target.target(),
        Some(TargetKind::Entity(second))
    );
    assert!(
        actor.turret_rotation_latch.is_set(),
        "retargeting did not clear the live latch"
    );
    assert!(
        actor
            .barrel_facing
            .as_ref()
            .unwrap()
            .is_rotating(sim.session.binary_frame())
    );
    let expected = crate::sim::movement::turret::facing_toward_target(
        actor,
        &TargetKind::Entity(second),
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
    )
    .unwrap();
    assert_ne!(expected, first_aim);
    assert_eq!(
        super::fire_error_world::FireSubject {
            occupancy: &sim.substrate.occupancy,
            entities: &sim.substrate.entities,
            voxel_anims: &sim.substrate.voxel_anims,
            interner: &sim.interner,
            terrain_objects: &sim.terrain_objects,
            session: &sim.session,
            alliances: &sim.house_alliances,
            active_wave_links: &sim.active_wave_links,
            houses: &sim.houses,
            terrain: sim.resolved_terrain.as_ref(),
            overlays: sim.overlay_grid.as_ref(),
            power_states: &sim.power_states,
            rules,
            fog: None,
            firer: actor,
            obj,
            target: Some(TargetKind::Entity(second)),
            weapon_index: 0,
        }
        .fire_error(true),
        super::fire_error::FireError::Facing
    );
    advance(&mut sim, None);
    assert_eq!(
        sim.substrate
            .entities
            .get(ifv)
            .unwrap()
            .barrel_facing
            .as_ref()
            .unwrap()
            .destination(),
        expected,
        "Fire_At_Target re-aims before Facing_Update's latched aiming arm",
    );
}

fn rules_with_mtnk_rot(rot: u32) -> RuleSet {
    let ini_str: String = format!(
        "[VehicleTypes]\n0=MTNK\n\n\
[InfantryTypes]\n0=ENGI\n\n\
[BuildingTypes]\n0=GAPILE\n\n\
[AircraftTypes]\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\nROT={rot}\nTurret=yes\n\n\
[ENGI]\nStrength=75\nArmor=none\nSpeed=4\n\n\
[GAPILE]\nStrength=300\nArmor=heavy\n\n\
[105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n"
    );
    let ini: IniFile = IniFile::from_str(&ini_str);
    RuleSet::from_ini(&ini).expect("rules_with_mtnk_rot should parse")
}

fn spawn_turreted(sim: &mut Simulation, stable_id: u64, rx: u16, ry: u16, rot_byte: u8) {
    let mut entity = GameEntity::test_default(stable_id, "MTNK", "Americans", rx, ry);
    entity.barrel_facing = Some(FacingClass::new(body_facing_to_turret(0), rot_byte));
    sim.substrate.entities.insert(entity);
    use_test_interner(sim);
    assert!(matches!(
        sim.reveal(stable_id),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
}

fn spawn_target(sim: &mut Simulation, stable_id: u64, rx: u16, ry: u16) {
    let entity = GameEntity::test_default(stable_id, "GAPILE", "Soviet", rx, ry);
    sim.substrate.entities.insert(entity);
    use_test_interner(sim);
    assert!(matches!(
        sim.reveal(stable_id),
        crate::sim::world::RevealOutcome::Revealed { .. }
    ));
}

fn use_test_interner(sim: &mut Simulation) {
    *sim.interner = crate::sim::intern::test_interner();
}

#[test]
fn unit_authoritative_fire_kills_target_via_advance_tick() {

    let mut sim = Simulation::new();
    spawn_turreted(&mut sim, 1, 5, 5, 100);
    spawn_target(&mut sim, 2, 5, 8);
    let rules = rules_with_mtnk_rot(100);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));

    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .mark_live_contact_with(2);
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .mark_live_contact_with(1);
    let start_hp = sim.substrate.entities.get(2).unwrap().health.current();
    let mut fired = false;
    let mut target_gone = false;
    for _ in 0..400 {
        sim.advance_tick(&[], Some(&rules), None, None, 67);
        match sim.substrate.entities.get(2) {
            Some(t) => {
                if t.health.current() < start_hp {
                    fired = true;
                }
            }
            None => {
                target_gone = true;
                break;
            }
        }
    }
    assert!(fired, "the Unit should have fired and damaged the target");
    assert!(
        target_gone,
        "repeated fire should have killed and despawned the target"
    );
    let survivor = sim.substrate.entities.get(1).unwrap();
    assert!(survivor.attack_target.target().is_none());
    assert!(!survivor.has_live_contact_with(2));
}

fn run_combat_direct(
    sim: &mut Simulation,
    rules: &RuleSet,
) -> crate::sim::combat::CombatTickResult {
    let live_order = sim.live_object_order_snapshot();
    crate::sim::combat::tick_combat_with_fog(
        &mut sim.substrate.entities,
        &mut sim.substrate.occupancy,
        rules,
        &mut sim.interner,
        None,
        &BTreeMap::<InternedId, PowerState>::new(),
        None,
        None,
        None,
        None,
        sim.session.tick(),
        67,
        sim.session.binary_frame(),
        &live_order,
        None,
        &mut sim.scenario_rng,
    )
}

#[test]
fn save_load_round_trip_on_kill_tick() {

    use crate::sim::snapshot::GameSnapshot;
    let mut sim = Simulation::new();
    spawn_turreted(&mut sim, 1, 5, 5, 100);
    spawn_target(&mut sim, 2, 5, 8);
    let rules = rules_with_mtnk_rot(100);
    sim.substrate
        .entities
        .get_mut(1)
        .unwrap()
        .attack_target
        .set_for_test(Some(TargetKind::Entity(2)));
    let toward_target = {
        let e = sim.substrate.entities.get(1).unwrap();
        facing_update(
            e,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &rules,
            &sim.interner,
            sim.session.binary_frame(),
        )
        .turret_destination
        .expect("turreted")
    };
    sim.substrate.entities.get_mut(1).unwrap().barrel_facing =
        Some(FacingClass::new(toward_target, 100));
    sim.substrate
        .entities
        .get_mut(2)
        .unwrap()
        .health
        .set_for_test(10);

    sim.advance_tick(&[], Some(&rules), None, None, 67);

    *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
    let hash_before = sim.state_hash();
    let bytes = GameSnapshot::save(&sim, 0, 0, "test_map", 0);
    let mut restored = GameSnapshot::load(&bytes).expect("load").sim;
    rebuild_logic_membership(
        &mut restored.substrate,
        &mut restored.terrain_objects,
        &mut restored.projectiles,
        &mut restored.waves,
        restored.smudge_grid.as_ref(),
    );
    assert_eq!(
        restored.state_hash(),
        hash_before,
        "kill-tick save/load must restore an identical state hash"
    );
}

fn facing_from_5_5_to_5_9() -> u16 {
    crate::sim::movement::turret::facing_toward_lepton(
        5,
        5,
        crate::util::fixed_math::SimFixed::from_num(128),
        crate::util::fixed_math::SimFixed::from_num(128),
        5,
        9,
        crate::util::fixed_math::SimFixed::from_num(128),
        crate::util::fixed_math::SimFixed::from_num(128),
    )
}

fn rules_with_homing_projectile(projectile_rot: u32) -> RuleSet {
    let ini_str: String = format!(
        "[VehicleTypes]\n0=MTNK\n\n\
[InfantryTypes]\n\n\
[BuildingTypes]\n0=GAPILE\n\n\
[AircraftTypes]\n\n\
[Projectiles]\n0=Homer\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\nROT=5\nTurret=yes\n\n\
[GAPILE]\nStrength=300\nArmor=heavy\n\n\
[Homer]\nROT={projectile_rot}\n\n\
[105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\nProjectile=Homer\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,0%,0%\n"
    );
    let ini: IniFile = IniFile::from_str(&ini_str);
    RuleSet::from_ini(&ini).expect("homing fixture should parse")
}

#[test]
fn gsi_08_03_homing_projectile_widens_the_fire_tolerance_to_0x1000() {

    fn fires_at_offset(rules: &RuleSet, offset: u16) -> bool {
        let mut sim = Simulation::new();
        spawn_turreted(&mut sim, 1, 5, 5, 5);
        spawn_target(&mut sim, 2, 5, 9);
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        sim.substrate.entities.get_mut(1).unwrap().barrel_facing = Some(FacingClass::new(
            facing_from_5_5_to_5_9().wrapping_add(offset),
            5,
        ));
        !run_combat_direct(&mut sim, rules)
            .consequences
            .fire_events()
            .is_empty()
    }

    let straight = rules_with_homing_projectile(0);
    let homing = rules_with_homing_projectile(30);
    assert!(
        fires_at_offset(&straight, 0x0800),
        "0x0800 itself passes - the native JGE skips the error return"
    );
    assert!(
        !fires_at_offset(&straight, 0x0801),
        "a straight-flying projectile is refused one unit past 0x0800"
    );
    assert!(
        fires_at_offset(&homing, 0x0801),
        "a homing projectile widens the slack"
    );
    assert!(
        fires_at_offset(&homing, 0x1000),
        "all the way to 0x1000 inclusive"
    );
    assert!(!fires_at_offset(&homing, 0x1001), "and no further");
}
