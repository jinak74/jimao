use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::anim_class::anim_absolute_coord;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::destroy_anim;
use crate::sim::combat::{EntityDamageEvent, RAD_NO_ATTACKER, ReceiverCallFlags};
use crate::sim::house_state::HouseState;
use crate::sim::rng::SimRng;
use crate::sim::world::can_undeploy_building_runtime;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::rng_state;

const RULES: &str = "\
[General]
AICaptureNormal=75,5,5,15
AICaptureWounded=15,40,40,5
AICaptureLowPower=15,5,75,5
AICaptureLowMoney=15,75,5,5
AICaptureLowMoneyMark=2000
AICaptureWoundedMark=.25
[CombatDamage]
OverloadCount=3,6,10,50
OverloadDamage=0,50,100,500
OverloadFrames=30,60,60,60
ControlledAnimationType=MINDANIM
C4Warhead=Super
[AudioVisual]
YuriMindControlSound=YuriMindControl
MindClearedSound=MindCleared
MasterMindOverloadDeathSound=MasterMindOverloadVoice
[InfantryTypes]
0=YURI
1=E1
2=DOG
[VehicleTypes]
0=MIND
1=HTNK
2=AMCV
3=TRNS
[AircraftTypes]
[BuildingTypes]
0=YAPSYT
1=GAPOWR
2=GACNST
3=BIOR
[Warheads]
0=Controller
1=Super
2=KILLWH
[YURI]
Strength=100
Speed=4
Sight=6
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
Primary=MindControl
ImmuneToPsionics=yes
[E1]
Strength=125
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[DOG]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
ImmuneToPsionics=yes
[MIND]
Strength=500
Speed=4
ROT=5
Sight=6
Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}
Primary=MultipleMindControlTank
ImmuneToPsionics=yes
[HTNK]
Strength=400
Speed=4
[YAPSYT]
Strength=1000
Primary=MultipleMindControlTower
ImmuneToPsionics=yes
[GAPOWR]
Strength=750
ImmuneToPsionics=no
[AMCV]
Strength=1000
Speed=4
DeploysInto=GACNST
[GACNST]
Strength=1000
ConstructionYard=yes
UndeploysInto=AMCV
ImmuneToPsionics=no
[BIOR]
Strength=900
Passengers=5
[TRNS]
Strength=300
Speed=4
Passengers=5
SizeLimit=2
[MindControl]
Damage=1
ROF=200
Range=7
Speed=100
Projectile=PsychicControl
Warhead=Controller
[MultipleMindControlTank]
Damage=3
ROF=10
Range=6
Speed=100
InfiniteMindControl=yes
Projectile=PsychicControl
Warhead=Controller
[MultipleMindControlTower]
Damage=3
ROF=100
Range=7
Projectile=PsychicControl
Warhead=Controller
[PsychicControl]
Inviso=yes
[Controller]
MindControl=yes
Verses=100%,100%,100%,100%,100%,100%,0%,0%,0%,100%,100%
[Super]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[KILLWH]
Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%
[Clear]
Buildable=yes
";

const ART: &str = "\
[YAPSYT]
Foundation=2x2
[GACNST]
Foundation=4x4
[BIOR]
Foundation=2x2
[MINDANIM]
LoopCount=-1
Rate=300
[GAPOWR]
Foundation=2x2
Height=3
";

fn rules() -> RuleSet {
    rules_from(RULES)
}

fn rules_from(text: &str) -> RuleSet {
    let mut rules = RuleSet::from_ini_with_fixed_art_and_sounds_for_test(
        &IniFile::from_str(text),
        &IniFile::from_str(ART),
        &["YuriMindControl", "MindCleared", "MasterMindOverloadVoice"],
    )
    .expect("mind control rules");
    let mut art = crate::rules::art_data::ArtRegistry::from_ini(&IniFile::from_str(ART));
    art.bind_anim_frame_count_for_test("MINDANIM", 8);
    rules.replace_art_registry_for_test(art);
    rules
}

fn sim(seed: u64) -> Simulation {
    let mut sim = Simulation::with_seed(seed);
    for (name, side, human) in [
        ("YuriCountry", 2, false),
        ("Americans", 0, true),
        ("Russians", 1, false),
    ] {
        let id = sim.interner.intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, human, 0, 10));
    }
    sim
}

fn spawn(sim: &mut Simulation, rules: &RuleSet, kind: &str, owner: &str, rx: u16, ry: u16) -> u64 {
    sim.spawn_object_at_height(kind, owner, rx, ry, 0, 0, rules)
        .unwrap_or_else(|| panic!("{kind} spawns"))
}

fn owner(sim: &Simulation, id: u64) -> String {
    let entity = sim.substrate.entities.get(id).expect("entity");
    sim.interner.resolve(entity.owner()).to_string()
}

fn victims(sim: &Simulation, controller: u64) -> Vec<u64> {
    sim.substrate
        .entities
        .get(controller)
        .and_then(|entity| entity.capture_manager())
        .map(|manager| manager.victims().collect())
        .unwrap_or_default()
}

fn voc_sounds(rules: &RuleSet, sim: &Simulation) -> Vec<String> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt { sound_id, .. } => Some(sound_id.name_in(rules).to_string()),
            _ => None,
        })
        .collect()
}

fn voc_cells(rules: &RuleSet, sim: &Simulation) -> Vec<(String, u16, u16)> {
    sim.sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt {
                sound_id, rx, ry, ..
            } => Some((sound_id.name_in(rules).to_string(), *rx, *ry)),
            _ => None,
        })
        .collect()
}

fn queued_mission(sim: &Simulation, id: u64) -> Option<MissionType> {
    sim.substrate.entities.get(id)?.mission.queued().known()
}

fn fate_draw(replay: &mut SimRng) {
    let _roll = replay.next_range_i32_inclusive(1, 100);
}

#[test]
fn a_network_disguised_ring_is_hidden_per_viewer_whoever_is_local() {
    let rules = rules();
    let ring_for = |local: &str| {
        let mut sim = sim(7);
        let target = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        attach_control_ring(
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
            target,
            "MINDANIM",
            &rules,
        );
        sim.session
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
        sim.session
            .set_current_house_for_test(sim.interner.get(local));
        let tree = sim.interner.intern("TREE01");
        let entity = sim.substrate.entities.get_mut(target).unwrap();
        entity
            .seldom
            .disguise
            .as_mut()
            .unwrap()
            .acquire(1, Some(tree), None);
        let ring = entity.seldom.mind_control.ring_anim.unwrap();
        update_disguise_ring_visibility(&mut sim.substrate, &sim.session, &sim.houses, target);
        (sim, ring)
    };
    let (owner_client, ring) = ring_for("Americans");
    let (other_client, _) = ring_for("Russians");
    let americans = owner_client.interner.get("Americans");
    let russians = owner_client.interner.get("Russians");
    let anim = owner_client.anim(ring).unwrap();
    assert!(!anim.hidden_for(americans));
    assert!(anim.hidden_for(russians));
    assert_eq!(owner_client.state_hash(), other_client.state_hash());
}

#[test]
fn capture_takes_the_target_and_records_its_house() {
    let rules = rules();
    let mut sim = sim(3);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let health = sim.substrate.entities.get(gi).unwrap().health.current();
    let mut replay = sim.scenario_rng.clone();
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    fate_draw(&mut replay);

    assert_eq!(owner(&sim, gi), "YuriCountry");
    let entity = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(entity.seldom.mind_control.controller(), Some(yuri));
    assert_eq!(entity.health.current(), health);
    let manager = sim
        .substrate
        .entities
        .get(yuri)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert_eq!(manager.victims().collect::<Vec<_>>(), [gi]);
    assert_eq!(
        manager.original_owner(gi),
        Some(sim.interner.get("Americans").unwrap())
    );

    let ring = entity.seldom.mind_control.ring_anim.expect("ring anim");
    let anim = sim.anim(ring).expect("live ring");
    assert_eq!(sim.interner.resolve(anim.type_id()), "MINDANIM");
    assert_eq!(anim.owner_entity(), Some(gi));
    let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    assert_eq!(
        anim_absolute_coord(
            &sim.substrate.entities,
            &sim.substrate.anims,
            sim.resolved_terrain.as_ref(),
            ring
        )
        .unwrap()
        .z,
        location.z + 0x8C
    );

    assert_eq!(queued_mission(&sim, gi), Some(MissionType::Hunt));
    assert_eq!(sim.scenario_rng.state(), replay.state());
}

#[test]
fn attached_animation_retirement_clears_only_the_matching_control_ring() {
    let rules = rules();
    let mut sim = sim(3);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let first = sim
        .substrate
        .entities
        .get(gi)
        .unwrap()
        .seldom
        .mind_control
        .ring_anim
        .unwrap();
    attach_control_ring(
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
        gi,
        "MINDANIM",
        &rules,
    );
    let current = sim
        .substrate
        .entities
        .get(gi)
        .unwrap()
        .seldom
        .mind_control
        .ring_anim
        .unwrap();
    assert_ne!(first, current);
    destroy_anim(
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
        first,
        &rules,
    );
    let captive = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(captive.seldom.mind_control.ring_anim, Some(current));
    assert!(
        captive.is_parachuted(),
        "the other attached Anim still counts"
    );
    destroy_anim(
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
        current,
        &rules,
    );
    let captive = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(captive.seldom.mind_control.ring_anim, None);
    assert_eq!(captive.seldom.mind_control.controller(), Some(yuri));
    assert!(!captive.is_parachuted());
    assert_eq!(victims(&sim, yuri), [gi]);
}

#[test]
fn mind_controlling_a_building_announces_its_capture_and_its_release() {
    fn captures(sim: &Simulation) -> Vec<(String, String, bool)> {
        sim.sound_events
            .iter()
            .filter_map(|event| match event {
                SimSoundEvent::BuildingCaptured {
                    old_owner,
                    new_owner,
                    radar,
                    ..
                } => Some((
                    sim.interner.resolve(*old_owner).to_string(),
                    sim.interner.resolve(*new_owner).to_string(),
                    radar.is_some(),
                )),
                _ => None,
            })
            .collect()
    }
    let rules = rules();
    let mut sim = sim(25);
    let effects = crate::sim::world::FrameEffects::default;
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let soldier = spawn(&mut sim, &rules, "E1", "Americans", 11, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 14, 10);
    let now = sim.session.binary_frame();
    let _ =
        sim.substrate
            .mission_assign_exact(plant, MissionId::from_known(MissionType::Guard), now);

    assert!(sim.capture_unit(yuri, soldier, &rules, None, &mut effects()));
    assert_eq!(captures(&sim), [], "a unit's ChangeOwner announces nothing");

    assert!(sim.capture_unit(yuri, plant, &rules, None, &mut effects()));
    let taken = ("Americans".to_string(), "YuriCountry".to_string(), true);
    assert_eq!(captures(&sim), [taken.clone()]);

    assert!(sim.free_unit(yuri, plant, &rules, None, &mut effects()));
    let returned = ("YuriCountry".to_string(), "Americans".to_string(), true);
    assert_eq!(captures(&sim), [taken, returned]);
}

#[test]
fn a_single_link_controller_releases_its_victim_first() {
    let rules = rules();
    let mut sim = sim(5);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let second = spawn(&mut sim, &rules, "E1", "Americans", 12, 12);
    assert!(sim.capture_unit(
        yuri,
        first,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let ring = sim
        .substrate
        .entities
        .get(first)
        .unwrap()
        .seldom
        .mind_control
        .ring_anim
        .unwrap();
    let mut replay = sim.scenario_rng.clone();
    sim.sound_events.clear_for_test();

    assert!(sim.capture_unit(
        yuri,
        second,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    fate_draw(&mut replay);

    assert_eq!(owner(&sim, first), "Americans");
    let released = sim.substrate.entities.get(first).unwrap();
    assert!(!released.seldom.mind_control.is_mind_controlled());
    assert!(released.seldom.mind_control.ring_anim.is_none());
    assert!(sim.anim(ring).is_none_or(|anim| {
        !anim.in_logic_vector() && sim.substrate.pending_delete.contains_object(&ring)
    }));
    assert_eq!(voc_sounds(&rules, &sim), ["MindCleared"]);
    assert_eq!(victims(&sim, yuri), [second]);
    assert_eq!(owner(&sim, second), "YuriCountry");
    assert_eq!(sim.scenario_rng.state(), replay.state());
}

#[cfg(not(feature = "phobos"))]
#[test]
fn an_infinite_single_link_controller_still_replaces_its_victim() {
    let rules = rules_from(&RULES.replacen(
        "[MindControl]\nDamage=1\n",
        "[MindControl]\nDamage=1\nInfiniteMindControl=yes\n",
        1,
    ));
    let mut sim = sim(5);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let second = spawn(&mut sim, &rules, "E1", "Americans", 12, 12);
    for target in [first, second] {
        assert!(sim.capture_unit(
            yuri,
            target,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
    }
    assert_eq!(victims(&sim, yuri), [second]);
    assert_eq!(owner(&sim, first), "Americans");
}

#[test]
fn can_capture_gates() {
    let rules = rules();
    let mut sim = sim(7);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 20, 20);
    let own = spawn(&mut sim, &rules, "E1", "YuriCountry", 11, 11);
    let dog = spawn(&mut sim, &rules, "DOG", "Americans", 12, 11);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 13, 11);
    let tank = spawn(&mut sim, &rules, "HTNK", "Russians", 14, 11);
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            yuri,
            own,
            &rules
        ),
        "own house"
    );
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            yuri,
            dog,
            &rules
        ),
        "ImmuneToPsionics"
    );
    assert!(can_capture(
        &sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame(),
        yuri,
        gi,
        &rules
    ));

    sim.house_alliances_mut_for_test()
        .entry("YURICOUNTRY".to_string())
        .or_default()
        .insert("RUSSIANS".to_string());
    sim.house_alliances_mut_for_test()
        .entry("RUSSIANS".to_string())
        .or_default()
        .insert("YURICOUNTRY".to_string());
    assert!(
        can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            yuri,
            tank,
            &rules
        ),
        "an allied tank"
    );

    crate::sim::superweapon::invulnerability::apply_invulnerability(
        sim.substrate.entities.get_mut(tank).unwrap(),
        sim.session.binary_frame(),
        100,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
    );
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            yuri,
            tank,
            &rules
        ),
        "Iron Curtain"
    );

    assert!(sim.capture_unit(
        tower,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            yuri,
            gi,
            &rules
        ),
        "already controlled"
    );

    let other = spawn(&mut sim, &rules, "E1", "Americans", 15, 11);
    assert!(sim.capture_unit(
        yuri,
        other,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let third = spawn(&mut sim, &rules, "E1", "Americans", 16, 11);
    assert!(can_capture(
        &sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame(),
        yuri,
        third,
        &rules
    ));

    for x in 17..19 {
        let extra = spawn(&mut sim, &rules, "E1", "Americans", x, 11);
        assert!(sim.capture_unit(
            tower,
            extra,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
    }
    let manager = sim
        .substrate
        .entities
        .get(tower)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert!(manager.is_full(manager.count()));
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            tower,
            third,
            &rules
        ),
        "full"
    );

    let seller = spawn(&mut sim, &rules, "E1", "Americans", 19, 12);
    let now = sim.session.binary_frame();
    let _ = sim.substrate.mission_assign_exact(
        seller,
        MissionId::from_known(MissionType::Selling),
        now,
    );
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            yuri,
            seller,
            &rules
        ),
        "Selling"
    );
}

#[test]
fn the_controllers_death_frees_its_captives_newest_first() {
    let rules = rules();
    let mut sim = sim(11);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let human = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let computer = spawn(&mut sim, &rules, "E1", "Russians", 12, 12);
    assert!(sim.capture_unit(
        mind,
        human,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(sim.capture_unit(
        mind,
        computer,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let mut replay = sim.scenario_rng.clone();
    sim.sound_events.clear_for_test();

    let warhead = sim.interner.intern("KILLWH");
    let hit = EntityDamageEvent::direct_receiver(
        mind,
        100_000,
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

    fate_draw(&mut replay);

    assert_eq!(owner(&sim, human), "Americans");
    assert_eq!(owner(&sim, computer), "Russians");
    assert!([human, computer].iter().all(|&id| {
        !sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .mind_control
            .is_mind_controlled()
    }));

    assert_eq!(
        voc_cells(&rules, &sim),
        [
            ("MindCleared".to_string(), 12, 12),
            ("MindCleared".to_string(), 12, 10),
        ]
    );
    assert_eq!(sim.scenario_rng.state(), replay.state());
}

#[test]
fn a_captives_death_drops_its_node_silently() {
    let rules = rules();
    let mut sim = sim(13);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 20, 20);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        tower,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.sound_events.clear_for_test();
    sim.uninit_with_rules(gi, &rules);
    assert!(victims(&sim, tower).is_empty());
    assert!(voc_sounds(&rules, &sim).is_empty());
}

#[test]
fn a_removed_foot_controller_frees_its_captives() {
    let rules = rules();
    let mut sim = sim(15);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.uninit_with_rules(yuri, &rules);
    assert_eq!(owner(&sim, gi), "Americans");
    assert!(
        !sim.substrate
            .entities
            .get(gi)
            .unwrap()
            .seldom
            .mind_control
            .is_mind_controlled()
    );
}

#[test]
fn a_computer_building_guards_without_a_fate_roll() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = rules();
    let mut sim = sim(1);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Russians", 14, 10);
    let mut replay = sim.scenario_rng.clone();
    sim.decide_unit_fate(
        yuri,
        plant,
        &rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let entity = sim.substrate.entities.get(plant).unwrap();
    assert!(
        entity.mission.queued().known() == Some(MissionType::Guard)
            || entity.mission.current().known() == Some(MissionType::Guard)
    );
    assert_eq!(sim.scenario_rng.next_u32(), replay.next_u32(), "no roll");
}

#[test]
fn a_captive_sent_to_a_bio_reactor_does_not_hunt() {
    let mut rules = rules_from(&RULES.replace(
        "[BIOR]\nStrength=900\nPassengers=5",
        "[BIOR]\nStrength=900\nPassengers=5\nInfantryAbsorb=yes\nSizeLimit=15",
    ));
    rules.mind_control.ai_capture = std::array::from_fn(|_| vec![0, 0, 100, 0]);
    let mut sim = sim(39);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let reactor = spawn(&mut sim, &rules, "BIOR", "YuriCountry", 16, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let mut replay = sim.scenario_rng.clone();

    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    fate_draw(&mut replay);

    let entity = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(queued_mission(&sim, gi), Some(MissionType::Enter));
    assert!(entity.seldom.building_entry.should_enter_absorber());
    assert_eq!(
        entity.navigation.nav_com(),
        Some(crate::sim::components::NavTargetRef::object(reactor))
    );

    assert_eq!(entity.seldom.radio_contacts.slot(0), Some(reactor));
    assert_eq!(sim.scenario_rng.state(), replay.state());
}

#[test]
fn ai_grinder_choice_preserves_the_seek_and_its_single_decision_draw() {
    for (kind, has_grinder) in [("E1", true), ("HTNK", true), ("E1", false)] {
        let mut rules = rules_from(&RULES.replace(
            "[BIOR]\nStrength=900\nPassengers=5",
            "[BIOR]\nStrength=900\nPassengers=5\nGrinding=yes",
        ));
        rules.mind_control.ai_capture = std::array::from_fn(|_| vec![0, 100]);
        let mut sim = sim(39);
        let controller = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
        let grinder = has_grinder.then(|| spawn(&mut sim, &rules, "BIOR", "YuriCountry", 16, 10));
        let captive = spawn(&mut sim, &rules, kind, "Americans", 12, 10);
        let mut expected_rng = sim.scenario_rng.clone();
        assert!(sim.capture_unit(
            controller,
            captive,
            &rules,
            None,
            &mut FrameEffects::default()
        ));
        fate_draw(&mut expected_rng);
        assert_eq!(sim.scenario_rng.state(), expected_rng.state());
        assert_eq!(
            queued_mission(&sim, captive),
            Some(if has_grinder {
                MissionType::Eaten
            } else {
                MissionType::Hunt
            }),
            "{kind}, grinder={has_grinder}"
        );
        assert_eq!(
            sim.entities().get(captive).unwrap().navigation.nav_com(),
            grinder.map(crate::sim::components::NavTargetRef::object)
        );
    }
}

#[test]
fn a_mastermind_frame_copies_into_the_cached_node_buffer() {
    let rules = rules();
    let mut sim = sim(20);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        mind,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.substrate
        .update_capture_manager(mind, |manager| manager.overload_countdown = 5);
    let cached_nodes = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(mind)
            .and_then(|entity| entity.capture_manager())
            .expect("the derived cache remains installed")
            .nodes
            .as_ptr()
    };
    let before = cached_nodes(&sim);

    sim.capture_manager_update(
        mind,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );

    let manager = sim.substrate.capture_manager(mind).expect("manager");
    assert_eq!(manager.overload_countdown, 4);
    assert_eq!(manager.victims().collect::<Vec<_>>(), [gi]);
    assert_eq!(
        sim.substrate
            .entities
            .get(mind)
            .and_then(|entity| entity.capture_manager()),
        Some(manager)
    );
    assert_eq!(
        cached_nodes(&sim),
        before,
        "the copy reuses the node buffer"
    );
}

#[test]
fn overload_pip_counter_obeys_finite_and_non_damaging_update_gates() {
    let rules = rules();
    for (kind, counter, countdown, expected_counter, expected_countdown) in [
        ("YURI", 3, 7, 3, 7),
        ("MIND", 3, 7, 2, 6),
        ("MIND", 3, 0, 2, 30),
        ("MIND", 0, 7, 0, 6),
        ("MIND", -1, 7, -1, 6),
    ] {
        let mut sim = sim(20);
        let controller = spawn(&mut sim, &rules, kind, "YuriCountry", 10, 10);
        sim.substrate.update_capture_manager(controller, |manager| {
            manager.overload_pip_countdown = counter;
            manager.overload_countdown = countdown;
        });
        let before = (
            sim.main_rng.native_state_hex(),
            sim.scenario_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex(),
        );
        sim.capture_manager_update(
            controller,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        let manager = sim
            .substrate
            .entities
            .get(controller)
            .unwrap()
            .capture_manager()
            .unwrap();
        assert_eq!(
            manager.overload_pip_countdown, expected_counter,
            "{kind} {counter}/{countdown}"
        );
        assert_eq!(
            manager.overload_countdown, expected_countdown,
            "{kind} {counter}/{countdown}"
        );
        assert_eq!(
            manager.overload_pip_state(manager.count()),
            None,
            "no captive overload"
        );
        assert_eq!(
            (
                sim.main_rng.native_state_hex(),
                sim.scenario_rng.native_state_hex(),
                sim.mapgen_rng.native_state_hex(),
            ),
            before
        );
    }
}

#[test]
fn mind_control_state_round_trips_and_is_hashed() {
    let rules = rules();
    let mut sim = sim(21);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.substrate.update_capture_manager(yuri, |manager| {
        manager.overload_countdown = 7;
        manager.overload_sound_played = true;

        manager.overload_pip_countdown = 5;
    });

    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "mind_control", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("mind-control links resolve");
    assert_eq!(victims(&restored, yuri), [gi]);
    let americans = restored.interner.get("Americans").unwrap();
    let manager = restored
        .substrate
        .entities
        .get(yuri)
        .unwrap()
        .capture_manager()
        .unwrap();
    assert_eq!(manager.original_owner(gi), Some(americans));
    assert_eq!(
        (
            manager.overload_countdown,
            manager.overload_sound_played,
            manager.overload_pip_countdown,
        ),
        (7, true, 5)
    );
    let entity = restored.substrate.entities.get(gi).unwrap();
    assert_eq!(entity.seldom.mind_control.controller(), Some(yuri));
    assert!(entity.seldom.mind_control.ring_anim.is_some());

    let linked = restored.state_hash();
    {
        let entity = restored.substrate.entities.get_mut(yuri).unwrap();
        entity.capture_manager_mut().unwrap().overload_pip_countdown = 4;
    }
    assert_ne!(restored.state_hash(), linked, "the pip countdown is hashed");
    {
        let entity = restored.substrate.entities.get_mut(yuri).unwrap();
        entity.capture_manager_mut().unwrap().overload_pip_countdown = 5;
    }
    assert_eq!(restored.state_hash(), linked);
    restored
        .substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .seldom
        .mind_control = MindControlLink::default();
    assert_ne!(restored.state_hash(), linked, "the victim link is hashed");
    restored
        .substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .seldom
        .mind_control = MindControlLink::controlled_by_for_test(yuri);
    let without_ring = restored.state_hash();
    let entity = restored.substrate.entities.get_mut(yuri).unwrap();
    entity.capture_manager_mut().unwrap().pointer_expired(gi);
    assert_ne!(restored.state_hash(), without_ring, "the nodes are hashed");
}

fn arena(seed: u64, rules: &RuleSet) -> (Simulation, crate::sim::pathfinding::PathGrid) {
    let mut sim = sim(seed);
    let grid = crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    (sim, grid)
}

#[test]
fn an_attack_order_captures_without_damage() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(23, &rules);
    let mind = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let health = sim.substrate.entities.get(gi).unwrap().health.current();

    let owner_id = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner_id,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: mind,
            target_id: gi,
        },
    ));
    for _ in 0..90 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        if sim
            .substrate
            .entities
            .get(gi)
            .is_some_and(|entity| entity.seldom.mind_control.is_mind_controlled())
        {
            break;
        }
    }
    let captive = sim.substrate.entities.get(gi).unwrap();
    assert_eq!(
        captive.seldom.mind_control.controller(),
        Some(mind),
        "captured"
    );
    assert_eq!(owner(&sim, gi), "YuriCountry");
    assert_eq!(captive.health.current(), health, "no damage");
    assert!(
        sim.substrate
            .entities
            .get(mind)
            .unwrap()
            .attack_target
            .target()
            .is_none()
    );
    assert_eq!(victims(&sim, mind), [gi]);
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_rules_bind_the_stock_controllers() {
    let patch = IniFile::from_str(
        "[AudioVisual]\nYuriMindControlSound=Unknown\nMindClearedSound=Unknown\n\
         MasterMindOverloadDeathSound=Unknown\n[E1]\nMindClearedSound=Unknown\n",
    );
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_with_map_patch(&patch)
    else {
        return;
    };
    let mut rules = retail.rules;
    let limits = |kind: &str| {
        init_capture_manager(rules.object(kind).unwrap(), &rules)
            .map(|manager| (manager.max_control, manager.infinite))
    };
    assert_eq!(limits("YURI"), Some((1, false)));
    assert_eq!(limits("YURIPR"), Some((1, false)));

    assert_eq!(limits("PTROOP"), Some((1, false)));
    assert_eq!(limits("MIND"), Some((3, true)));
    assert_eq!(limits("YAPSYT"), Some((3, false)));
    assert_eq!(limits("E1"), None);

    let mind_control = &rules.mind_control;
    assert_eq!(mind_control.controlled_anim.as_deref(), Some("MINDANIM"));
    assert_eq!(mind_control.overload_count, [3, 6, 10, 50]);
    assert_eq!(mind_control.overload_damage, [0, 50, 100, 500]);
    assert_eq!(mind_control.overload_frames, [30, 60, 60, 60]);
    assert_eq!(
        mind_control.ai_capture_table(CaptureReason::Normal),
        [75, 5, 5, 15]
    );
    assert_eq!(mind_control.ai_capture_low_money_mark, 2000);
    assert_eq!(mind_control.ai_capture_wounded_mark, 0.25);
    assert!(mind_control.mind_cleared_sound.is_some());
    assert!(mind_control.mind_control_sound.is_some());
    assert!(mind_control.overload_sound.is_some());

    for (kind, immune) in [
        ("HARV", true),
        ("CMIN", true),
        ("SMIN", true),
        ("E1", false),
        ("GAPOWR", false),
    ] {
        assert_eq!(
            rules.object(kind).unwrap().immune_to_psionics,
            immune,
            "{kind}"
        );
    }
    let frames = crate::assets::shp_file::ShpFile::frame_count_from_bytes(
        &crate::rules::retail_ini_fixture::retail_archive_bytes("MINDANIM.SHP").unwrap(),
    )
    .unwrap();
    rules.bind_anim_frame_count_for_test("MINDANIM", i32::from(frames));
    let mut sim = sim(37);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(yuri, gi, &rules, None, &mut FrameEffects::default()));
    let ring = sim
        .substrate
        .entities
        .get(gi)
        .unwrap()
        .seldom
        .mind_control
        .ring_anim
        .unwrap();
    sim.sound_events.clear_for_test();
    let rng = sim.scenario_rng.native_state_hex();
    assert!(sim.free_unit(yuri, gi, &rules, None, &mut FrameEffects::default()));
    assert_eq!(voc_sounds(&rules, &sim), ["MindCleared"]);
    assert_eq!(owner(&sim, gi), "Americans");
    assert!(
        sim.substrate
            .entities
            .get(gi)
            .unwrap()
            .seldom
            .mind_control
            .ring_anim
            .is_none()
    );
    assert!(sim.anim(ring).is_none_or(|anim| !anim.in_logic_vector()));
    assert_eq!(sim.scenario_rng.native_state_hex(), rng);
}

#[test]
fn a_controlled_mcv_cannot_deploy_and_a_controlled_yard_cannot_repack() {
    let rules = rules();
    let mut sim = sim(27);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    sim.session.game_options_mut_for_test().mcv_redeploy = true;
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let mcv = spawn(&mut sim, &rules, "AMCV", "Americans", 12, 10);
    let free = spawn(&mut sim, &rules, "AMCV", "Americans", 12, 30);
    assert!(
        sim.deploy_mcv(
            free,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ),
        "an MCV deploys here"
    );
    assert!(sim.capture_unit(
        yuri,
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.substrate
        .entities
        .get_mut(mcv)
        .unwrap()
        .seldom
        .mcv_deploy_pending
        .set_for_test(true);
    sim.sound_events.clear_for_test();
    assert!(!sim.deploy_mcv(
        mcv,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(
        !sim.substrate
            .entities
            .get(mcv)
            .unwrap()
            .seldom
            .mcv_deploy_pending
            .is_pending(),
        "the refusal clears the pending deploy"
    );
    assert!(
        !sim.sound_events
            .iter()
            .any(|event| matches!(event, SimSoundEvent::CannotDeployHere { .. })),
        "refused, not blocked"
    );
    assert_eq!(owner(&sim, mcv), "YuriCountry");

    let prime = spawn(&mut sim, &rules, "YURI", "Americans", 20, 20);
    let stolen = spawn(&mut sim, &rules, "GACNST", "Russians", 22, 20);
    let own = spawn(&mut sim, &rules, "GACNST", "Americans", 22, 26);
    for yard in [stolen, own] {
        let now = sim.session.binary_frame();
        let _ = sim.substrate.mission_assign_exact(
            yard,
            MissionId::from_known(MissionType::Guard),
            now,
        );
    }
    assert!(sim.capture_unit(
        prime,
        stolen,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(owner(&sim, stolen), "Americans");
    assert!(!can_undeploy_building_runtime(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        stolen,
        false,
        &rules
    ));
    assert!(can_undeploy_building_runtime(
        &sim.substrate.entities,
        &sim.interner,
        &sim.session,
        &sim.houses,
        own,
        false,
        &rules
    ));
}

#[test]
fn selling_a_psychic_tower_frees_its_captives() {
    let mut rules = rules();
    rules.set_buildup_control_for_test("YAPSYT", [0, 25, 2]);
    let mut sim = sim(29);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 20, 20);

    sim.visit_building_operational(
        tower,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    assert!(
        sim.substrate
            .entities
            .get(tower)
            .unwrap()
            .building
            .building_last_operational
            .is_operational()
    );
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        tower,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.sound_events.clear_for_test();

    assert!(crate::sim::production::sell_building_now_for_test(
        &mut sim, &rules, tower
    ));
    assert_eq!(owner(&sim, gi), "Americans");
    assert!(
        !sim.substrate
            .entities
            .get(gi)
            .unwrap()
            .seldom
            .mind_control
            .is_mind_controlled()
    );
    assert_eq!(voc_sounds(&rules, &sim), ["MindCleared"]);
    let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "sold_tower", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
        .expect("snapshot")
        .sim;
    restored
        .restore_after_snapshot_load()
        .expect("no captive keeps a removed controller");
}

#[test]
fn a_building_mid_construction_cannot_be_captured() {
    let rules = rules();
    let mut sim = sim(31);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Americans", 14, 10);
    let now = sim.session.binary_frame();
    let _ =
        sim.substrate
            .mission_assign_exact(plant, MissionId::from_known(MissionType::Guard), now);
    sim.substrate
        .entities
        .get_mut(plant)
        .unwrap()
        .install_building_up(
            crate::sim::components::BuildingUp::completing_in_ticks(27, 0),
            0,
        );
    assert!(!can_capture(
        &sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame(),
        yuri,
        plant,
        &rules
    ));
    sim.substrate
        .entities
        .get_mut(plant)
        .unwrap()
        .finish_building_construction_for_test();
    assert!(can_capture(
        &sim.substrate.entities,
        &sim.interner,
        sim.session.binary_frame(),
        yuri,
        plant,
        &rules
    ));
}

#[test]
fn a_released_captive_resumes_its_attack_move() {
    use crate::sim::components::NavTargetRef;
    use crate::sim::mission::MissionType;
    let rules = rules();
    let mut sim = sim(33);

    let yuri_house = sim.interner.intern("YuriCountry");
    sim.houses
        .get_mut(&yuri_house)
        .unwrap()
        .set_is_human_for_test(true);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let captive = sim.substrate.entities.get_mut(gi).unwrap();
    captive.seldom.mega_mission = crate::sim::mission::mega_mission::MegaMission::attack_move(
        Some(crate::sim::combat::TargetKind::Cell(30, 30)),
    );

    captive.mission_leaf.set_foot_idle_entry_latch(0);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let captive = sim.substrate.entities.get(gi).unwrap();
    assert!(captive.seldom.mega_mission.is_attack_move());
    assert_eq!(captive.navigation.nav_com(), None);
    assert_eq!(
        captive.mission.effective().known(),
        Some(MissionType::Guard)
    );

    sim.substrate
        .entities
        .get_mut(gi)
        .unwrap()
        .mission_leaf
        .set_foot_idle_entry_latch(0);
    assert!(sim.free_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(owner(&sim, gi), "Americans");
    let freed = sim.substrate.entities.get(gi).unwrap();
    assert!(freed.seldom.mega_mission.is_attack_move());
    assert_eq!(freed.navigation.nav_com(), Some(NavTargetRef::cell(30, 30)));
    assert_eq!(freed.mission.effective().known(), Some(MissionType::Move));
}

#[test]
fn a_captive_boarding_an_absorber_is_freed_first() {
    let mut rules = rules_from(&RULES.replace(
        "[BIOR]\nStrength=900\nPassengers=5",
        "[BIOR]\nStrength=900\nPassengers=5\nInfantryAbsorb=yes\nSizeLimit=15",
    ));

    rules.mind_control.ai_capture = std::array::from_fn(|_| vec![0, 0, 100, 0]);
    let mut sim = sim(35);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let reactor = spawn(&mut sim, &rules, "BIOR", "YuriCountry", 14, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 13, 10);
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert_eq!(
        sim.substrate
            .entities
            .get(gi)
            .unwrap()
            .seldom
            .radio_contacts
            .slot(0),
        Some(reactor)
    );
    sim.sound_events.clear_for_test();

    let now = sim.session.binary_frame();
    let gi_entity = sim.substrate.entities.get_mut(gi).unwrap();
    assert!(crate::sim::mission::authority::commence_entity_mission(
        gi_entity, now
    ));
    gi_entity.position.set_rx_for_test(14);
    sim.per_cell_process(
        gi,
        crate::sim::movement::PerCellReason::Arrival,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();

    let entity = sim.substrate.entities.get(gi).unwrap();
    assert!(!entity.seldom.mind_control.is_mind_controlled());
    assert_eq!(owner(&sim, gi), "Americans");
    assert!(entity.passenger_role().is_inside_transport());
    assert!(victims(&sim, yuri).is_empty());
    assert_eq!(voc_sounds(&rules, &sim), ["MindCleared"]);
}

#[test]
fn a_unit_transport_refuses_captives_and_their_controllers() {
    let rules = rules();
    let mut sim = sim(37);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let transport = spawn(&mut sim, &rules, "TRNS", "YuriCountry", 11, 11);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let own = spawn(&mut sim, &rules, "E1", "YuriCountry", 12, 12);
    let admits = |sim: &Simulation, pax: u64| {
        crate::sim::passenger::can_enter_transport(
            sim.playfield_bounds(),
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            &sim.type_tech_levels,
            &sim.house_alliances,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.ares_tunnels,
            &rules,
            pax,
            transport,
        )
    };
    assert!(admits(&sim, own));
    assert!(admits(&sim, yuri));
    assert!(sim.capture_unit(
        yuri,
        gi,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    assert!(!admits(&sim, gi), "a captive");
    assert!(!admits(&sim, yuri), "its controller");
}

#[test]
fn an_iron_curtained_target_refuses_the_capture_at_fire_time() {
    use crate::sim::command::{Command, CommandEnvelope};
    let rules = rules();
    let (mut sim, grid) = arena(39, &rules);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let gi = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    crate::sim::superweapon::invulnerability::apply_invulnerability(
        sim.substrate.entities.get_mut(gi).unwrap(),
        sim.session.binary_frame(),
        1000,
        crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain,
    );
    let health = sim.substrate.entities.get(gi).unwrap().health.current();

    let owner_id = sim.interner.intern("Americans");
    sim.queue_command(CommandEnvelope::new(
        owner_id,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: yuri,
            target_id: gi,
        },
    ));
    let mut attacked = false;
    let mut dropped = false;
    for _ in 0..120 {
        let commands = sim.take_due_commands();
        sim.advance_tick(&commands, Some(&rules), Some(&grid), None, 33);
        let targeting = sim
            .substrate
            .entities
            .get(yuri)
            .unwrap()
            .attack_target
            .target()
            .is_some();
        attacked |= targeting;
        if attacked && !targeting {
            dropped = true;
            break;
        }
    }
    assert!(dropped, "the Yuri took the order and then dropped it");
    let target = sim.substrate.entities.get(gi).unwrap();
    assert!(!target.seldom.mind_control.is_mind_controlled());
    assert_eq!(owner(&sim, gi), "Americans");
    assert_eq!(target.health.current(), health);
}

#[test]
fn a_killing_overload_frees_the_captives_before_the_sparks() {
    let rules = rules();
    let mut sim = sim(41);
    let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let captives: Vec<u64> = (0..4)
        .map(|x| spawn(&mut sim, &rules, "E1", "Russians", 12 + x, 10))
        .collect();
    for &gi in &captives {
        assert!(sim.capture_unit(
            mind,
            gi,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default()
        ));
    }

    sim.substrate
        .entities
        .get_mut(mind)
        .unwrap()
        .health
        .set_for_test(50);
    for _ in 0..30 {
        sim.capture_manager_update(
            mind,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    let mut replay = sim.scenario_rng.clone();
    sim.capture_manager_update(
        mind,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    for _ in &captives {
        fate_draw(&mut replay);
    }
    for _ in 0..10 {
        let _ = replay.next_range_i32_inclusive(-200, 200);
    }
    assert_eq!(sim.scenario_rng.state(), replay.state());
    assert!(captives.iter().all(|&gi| owner(&sim, gi) == "Russians"));
    assert!(
        sim.substrate
            .entities
            .get(mind)
            .is_none_or(|entity| !entity.lifecycle.object_alive())
    );
}

#[test]
fn control_link_timer_selection_ports_cleanup_and_snapshot_share_the_manager() {
    use crate::rules::art_data::ArtRegistry;
    use crate::sim::world::{FrameEffects, UninitContext};
    let input = IniFile::from_str(
        &RULES
            .replace(
                "[CombatDamage]",
                "[CombatDamage]\nMindControlAttackLineFrames=20",
            )
            .replace("[E1]", "[E1]\nLeptonMindControlOffset=90"),
    );
    let art = IniFile::from_str(
        "[MIND]\nPrimaryFireFLH=0,0,5\nAlternateFLH0=0,0,20\nAlternateFLH1=0,0,40\n",
    );
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&input, &art).unwrap();
    rules.install_art_data(ArtRegistry::from_ini(&art));
    let mut sim = sim(31);
    let house = sim.interner.get("YuriCountry").unwrap();
    sim.houses
        .get_mut(&house)
        .unwrap()
        .set_is_human_for_test(true);
    sim.session.set_binary_frame_for_test(100);
    let controller = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    let second = spawn(&mut sim, &rules, "HTNK", "Russians", 14, 10);
    assert!(sim.capture_unit(
        controller,
        first,
        &rules,
        None,
        &mut FrameEffects::default()
    ));
    assert!(sim.capture_unit(
        controller,
        second,
        &rules,
        None,
        &mut FrameEffects::default()
    ));
    let rng = rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng);
    let lines = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.session.binary_frame(),
        controller,
        &rules,
    );
    assert_eq!(lines.len(), 2);
    assert_eq!(
        (
            lines[0].from.z,
            lines[0].to.z,
            lines[1].from.z,
            lines[1].to.z
        ),
        (40, 70, 20, 90)
    );
    assert!(lines.iter().all(|line| line.owner == house));
    assert_eq!(
        rng_state(&sim.scenario_rng, &sim.main_rng, &sim.mapgen_rng),
        rng,
        "read-only coordinates do not draw RNG"
    );
    sim.session.set_binary_frame_for_test(119);
    assert_eq!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .len(),
        2
    );
    let terrain = crate::map::resolved_terrain::test_grid(
        32,
        32,
        crate::map::resolved_terrain::test_clear_cell,
    );
    let mut file_world = sim.clone();
    *file_world.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(32, 32));
    file_world.install_resolved_terrain_for_new_map(terrain.clone());
    let bytes =
        crate::sim::snapshot::GameSnapshot::save_validated(&file_world, 0, 0, "control links", 0);
    let saved = crate::sim::snapshot::GameSnapshot::load(&bytes).unwrap();
    assert_eq!(
        capture_link_coordinates(
            &saved.sim.substrate.entities,
            &saved.sim.interner,
            &saved.sim.terrain_objects,
            saved.sim.resolved_terrain.as_ref(),
            &saved.sim.shared_cell_dummy,
            saved.sim.session.binary_frame(),
            controller,
            &rules
        ),
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
    );

    let (restored, _) = saved
        .restore_player_world(
            crate::sim::world::SnapshotProcessState::Live(&sim),
            &rules,
            terrain,
            Default::default(),
            crate::sim::snapshot::PlayerSaveCells::FixtureBaseline,
        )
        .unwrap();
    assert!(
        capture_link_coordinates(
            &restored.substrate.entities,
            &restored.interner,
            &restored.terrain_objects,
            restored.resolved_terrain.as_ref(),
            &restored.shared_cell_dummy,
            restored.session.binary_frame(),
            controller,
            &rules
        )
        .is_empty()
    );
    assert_eq!(
        restored
            .entities()
            .get(first)
            .unwrap()
            .seldom
            .mind_control
            .controller(),
        Some(controller),
    );
    sim.session.set_binary_frame_for_test(120);
    assert!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .is_empty()
    );
    sim.substrate
        .entities
        .get_mut(first)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    let selected = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.session.binary_frame(),
        controller,
        &rules,
    );
    assert_eq!(selected.len(), 1);
    assert_eq!(
        selected[0].from.z, 20,
        "filtering must retain the original node port"
    );
    sim.substrate
        .entities
        .get_mut(controller)
        .unwrap()
        .seldom
        .selection
        .set_selected_for_test(true);
    assert_eq!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .len(),
        2
    );
    sim.free_unit(
        controller,
        first,
        &rules,
        None,
        &mut FrameEffects::default(),
    );
    assert_eq!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .len(),
        1
    );
    sim.uninit_with_context(second, UninitContext::new(&rules));
    assert!(
        capture_link_coordinates(
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            sim.session.binary_frame(),
            controller,
            &rules
        )
        .is_empty()
    );
}

#[test]
fn yuri_prime_building_capture_and_release_request_atlas_refresh() {
    use crate::sim::command::{Command, CommandEnvelope};
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 79);
    let yuri = spawn(&mut sim, &rules, "YURIPR", "Americans", 10, 10);
    let plant = spawn(&mut sim, &rules, "GAPOWR", "Russians", 14, 10);
    let americans = sim.interner.intern("Americans");
    let body_before = sim.entities().get(plant).unwrap().building_body_state();
    sim.queue_command(CommandEnvelope::new(
        americans,
        sim.session.tick() + 1,
        Command::Attack {
            attacker_id: yuri,
            target_id: plant,
        },
    ));
    let mut captured = None;
    for _ in 0..90 {
        let commands = sim.take_due_commands();
        let tick = sim.advance_tick(&commands, Some(&rules), None, None, 67);
        if sim.entities().get(plant).unwrap().owner() == americans {
            captured = Some(tick);
            break;
        }
        assert!(!tick.ownership_changed);
    }
    let tick = captured.expect("the stock SuperMindControl shot captures the power plant");
    assert!(
        tick.ownership_changed,
        "refresh the captured building before its first draw"
    );
    assert!(
        !tick.spawned_entities,
        "capture does not rely on another entity spawning"
    );
    let building = sim.entities().get(plant).unwrap();
    assert_eq!(building.seldom.mind_control.controller(), Some(yuri));
    assert_eq!(building.building_body_state(), body_before);
    assert_eq!(
        crate::sim::building_art::building_image(building, rules.has_buildup("GAPOWR")),
        crate::sim::building_art::BuildingImage::Body,
    );
    assert!(
        !sim.advance_tick(&[], Some(&rules), None, None, 67)
            .ownership_changed
    );

    sim.free_all_captures(yuri, &rules, None, &mut FrameEffects::default());
    assert_eq!(owner(&sim, plant), "Russians");
    assert!(
        sim.advance_tick(&[], Some(&rules), None, None, 67)
            .ownership_changed,
        "the original owner's colour must also refresh on release"
    );
    assert!(
        !sim.advance_tick(&[], Some(&rules), None, None, 67)
            .ownership_changed,
        "a consumed ownership change must not refresh every frame"
    );
}

#[cfg(feature = "phobos")]
fn enhanced_rules(replacements: &[(&str, &str)]) -> RuleSet {
    let mut text = RULES.to_owned();
    for (from, to) in replacements {
        assert!(text.contains(from), "fixture anchor {from:?}");
        text = text.replace(from, to);
    }
    rules_from(&text)
}

#[cfg(feature = "phobos")]
#[test]
fn mind_control_size_limits_finite_capacity_and_release_victim() {
    let rules = enhanced_rules(&[
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
        ),
        (
            "[YAPSYT]\nStrength=1000\n",
            "[YAPSYT]\nStrength=1000\nMindControl.IgnoreSize=no\n",
        ),
    ]);
    {
        let mut sim = sim(7);
        let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 10, 10);
        let first = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
        let second = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        let gi = spawn(&mut sim, &rules, "E1", "Americans", 13, 10);
        assert!(sim.capture_unit(tower, first, &rules, None, &mut FrameEffects::default()));
        assert_eq!(
            capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &rules),
            Some(2)
        );
        assert!(
            !can_capture(
                &sim.substrate.entities,
                &sim.interner,
                sim.session.binary_frame(),
                tower,
                second,
                &rules
            ),
            "2 + 2 > 3"
        );
        assert!(
            can_capture(
                &sim.substrate.entities,
                &sim.interner,
                sim.session.binary_frame(),
                tower,
                gi,
                &rules
            ),
            "2 + 1 <= 3"
        );
        assert!(sim.capture_unit(tower, gi, &rules, None, &mut FrameEffects::default()));
        assert_eq!(
            capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &rules),
            Some(3)
        );
        assert!(
            !can_capture(
                &sim.substrate.entities,
                &sim.interner,
                sim.session.binary_frame(),
                tower,
                second,
                &rules
            ),
            "full at size 3"
        );
    }

    let release = enhanced_rules(&[
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
        ),
        (
            "[YAPSYT]\nStrength=1000\n",
            "[YAPSYT]\nStrength=1000\nMindControl.IgnoreSize=no\n\
             MultiMindControl.ReleaseVictim=yes\n",
        ),
    ]);
    let mut sim = sim(7);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
    let second = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
    assert!(sim.capture_unit(tower, first, &rules, None, &mut FrameEffects::default()));
    assert!(sim.capture_unit(tower, second, &release, None, &mut FrameEffects::default()));
    assert_eq!(
        victims(&sim, tower),
        vec![second],
        "ReleaseVictim frees the oldest node until the size fits"
    );
    assert_eq!(
        capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &release),
        Some(2)
    );
}

#[cfg(feature = "phobos")]
#[test]
fn mind_control_ignore_size_true_keeps_node_count() {
    let rules = enhanced_rules(&[(
        "[HTNK]\nStrength=400\nSpeed=4\n",
        "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
    )]);
    let mut sim = sim(7);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 10, 10);
    let tanks: Vec<u64> = (0..4_u16)
        .map(|index| spawn(&mut sim, &rules, "HTNK", "Americans", 11 + index, 10))
        .collect();
    for &tank in &tanks[..3] {
        assert!(sim.capture_unit(tower, tank, &rules, None, &mut FrameEffects::default()));
    }
    assert_eq!(
        capture_effective_count(&sim.substrate.entities, &sim.interner, tower, &rules),
        Some(3)
    );
    assert!(
        !can_capture(
            &sim.substrate.entities,
            &sim.interner,
            sim.session.binary_frame(),
            tower,
            tanks[3],
            &rules
        ),
        "IgnoreSize defaults to yes: the node count fills at 3"
    );
}

#[cfg(feature = "phobos")]
#[test]
fn multi_mind_control_release_victim_frees_at_node_capacity() {
    let base = enhanced_rules(&[]);
    let release = enhanced_rules(&[(
        "[YAPSYT]\nStrength=1000\n",
        "[YAPSYT]\nStrength=1000\nMultiMindControl.ReleaseVictim=yes\n",
    )]);
    let mut sim = sim(7);
    let tower = spawn(&mut sim, &base, "YAPSYT", "YuriCountry", 10, 10);
    let tanks: Vec<u64> = (0..4_u16)
        .map(|index| spawn(&mut sim, &base, "HTNK", "Americans", 11 + index, 10))
        .collect();
    for &tank in &tanks[..3] {
        assert!(sim.capture_unit(tower, tank, &base, None, &mut FrameEffects::default()));
    }
    assert!(sim.capture_unit(
        tower,
        tanks[3],
        &release,
        None,
        &mut FrameEffects::default()
    ));
    assert_eq!(
        victims(&sim, tower),
        vec![tanks[1], tanks[2], tanks[3]],
        "the oldest node is released at count capacity"
    );
}

#[cfg(feature = "phobos")]
#[test]
fn mind_control_ignore_size_false_drives_the_overload_count() {
    let rules = enhanced_rules(&[
        (
            "[HTNK]\nStrength=400\nSpeed=4\n",
            "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
        ),
        (
            "[MIND]\nStrength=500\n",
            "[MIND]\nStrength=500\nMindControl.IgnoreSize=no\n",
        ),
    ]);
    {
        let mut sim = sim(7);
        let mind = spawn(&mut sim, &rules, "MIND", "YuriCountry", 10, 10);
        let first = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
        let second = spawn(&mut sim, &rules, "HTNK", "Americans", 12, 10);
        assert!(sim.capture_unit(mind, first, &rules, None, &mut FrameEffects::default()));
        assert!(sim.capture_unit(mind, second, &rules, None, &mut FrameEffects::default()));
        assert_eq!(
            capture_effective_count(&sim.substrate.entities, &sim.interner, mind, &rules),
            Some(4)
        );
        let manager = sim
            .substrate
            .entities
            .get(mind)
            .unwrap()
            .capture_manager()
            .unwrap();
        assert_eq!(manager.overload_pip_state(4), Some(false));
    }

    let nodes_only = enhanced_rules(&[(
        "[HTNK]\nStrength=400\nSpeed=4\n",
        "[HTNK]\nStrength=400\nSpeed=4\nMindControlSize=2\n",
    )]);
    let mut sim = sim(7);
    let mind = spawn(&mut sim, &nodes_only, "MIND", "YuriCountry", 10, 10);
    let first = spawn(&mut sim, &nodes_only, "HTNK", "Americans", 11, 10);
    let second = spawn(&mut sim, &nodes_only, "HTNK", "Americans", 12, 10);
    assert!(sim.capture_unit(mind, first, &nodes_only, None, &mut FrameEffects::default()));
    assert!(sim.capture_unit(
        mind,
        second,
        &nodes_only,
        None,
        &mut FrameEffects::default()
    ));
    assert_eq!(
        capture_effective_count(&sim.substrate.entities, &sim.interner, mind, &nodes_only),
        Some(2)
    );
}

#[cfg(feature = "phobos")]
#[test]
fn mind_control_range_limit_frees_only_distant_victims() {
    let rules = enhanced_rules(&[(
        "[YAPSYT]\nStrength=1000\n",
        "[YAPSYT]\nStrength=1000\nMindControlRangeLimit=1.5\n",
    )]);
    {
        let mut sim = sim(7);
        let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 5, 5);
        let near = spawn(&mut sim, &rules, "HTNK", "Americans", 6, 5);
        let far = spawn(&mut sim, &rules, "HTNK", "Americans", 20, 20);
        assert!(sim.capture_unit(tower, near, &rules, None, &mut FrameEffects::default()));
        assert!(sim.capture_unit(tower, far, &rules, None, &mut FrameEffects::default()));
        sim.apply_mind_control_range_limit(near, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            sim.substrate
                .entities
                .get(near)
                .unwrap()
                .seldom
                .mind_control
                .controller,
            Some(tower),
            "one cell stays inside 1.5 cells"
        );
        sim.apply_mind_control_range_limit(far, &rules, None, &mut FrameEffects::default());
        assert_eq!(
            sim.substrate
                .entities
                .get(far)
                .unwrap()
                .seldom
                .mind_control
                .controller,
            None,
            "fifteen cells leave the controller range"
        );
        assert_eq!(victims(&sim, tower), vec![near]);
    }

    let mut sim = sim(7);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 5, 5);
    let far = spawn(&mut sim, &rules, "HTNK", "Americans", 20, 20);
    assert!(sim.capture_unit(tower, far, &rules, None, &mut FrameEffects::default()));
    sim.advance_tick(&[], Some(&rules), None, None, 67);
    assert_eq!(
        sim.substrate
            .entities
            .get(far)
            .unwrap()
            .seldom
            .mind_control
            .controller,
        None,
        "the early update frees the out-of-range victim"
    );
}

#[cfg(feature = "phobos")]
#[test]
fn mind_control_link_visibility_uses_type_then_global() {
    let rules = enhanced_rules(&[(
        "[YAPSYT]\nStrength=1000\n",
        "[YAPSYT]\nStrength=1000\nMindControlLink.VisibleToHouse=team\n",
    )]);
    let mut sim = sim(7);
    let tower = spawn(&mut sim, &rules, "YAPSYT", "YuriCountry", 10, 10);
    let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
    assert!(sim.capture_unit(tower, tank, &rules, None, &mut FrameEffects::default()));
    let links = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.session.binary_frame(),
        tower,
        &rules,
    );
    assert_eq!(links.len(), 1);
    assert_eq!(
        links[0].visible_to.bits(),
        crate::rules::phobos_shields::AffectedHouse::OWNER.bits()
            | crate::rules::phobos_shields::AffectedHouse::ALLIES.bits()
    );

    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 14, 10);
    let other = spawn(&mut sim, &rules, "HTNK", "Americans", 15, 10);
    assert!(sim.capture_unit(yuri, other, &rules, None, &mut FrameEffects::default()));
    let links = capture_link_coordinates(
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.session.binary_frame(),
        yuri,
        &rules,
    );
    assert_eq!(
        links[0].visible_to,
        crate::rules::phobos_shields::AffectedHouse::ALL,
        "an unset type inherits the global All"
    );
}

#[cfg(feature = "phobos")]
#[test]
fn warhead_mind_control_anim_overrides_the_global_ring() {
    let rules = enhanced_rules(&[
        (
            "ControlledAnimationType=MINDANIM\n",
            "ControlledAnimationType=GLOBALANIM\n",
        ),
        (
            "[InfantryTypes]",
            "[Animations]\n0=MINDANIM\n[InfantryTypes]",
        ),
        (
            "[Controller]\nMindControl=yes\n",
            "[Controller]\nMindControl=yes\nMindControl.Anim=MINDANIM\n",
        ),
    ]);
    {
        let mut sim = sim(7);
        let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
        let tank = spawn(&mut sim, &rules, "HTNK", "Americans", 11, 10);
        let warhead = sim.interner.intern("Controller");
        let detonation = crate::sim::projectile::ProjectileDetonation {
            projectile_id: 0,
            source_id: yuri,
            target: crate::sim::projectile::ProjectileTarget::Entity(tank),
            impact: crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
            payload: crate::sim::projectile::ProjectilePayload::new(1, warhead, None, false),
            reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
        };
        sim.mind_control_detonation(detonation, &rules, None, &mut FrameEffects::default());
        let ring = sim
            .substrate
            .entities
            .get(tank)
            .unwrap()
            .seldom
            .mind_control
            .ring_anim
            .expect("the warhead override constructs its ring");
        assert_eq!(
            sim.interner.resolve(sim.anim(ring).unwrap().type_id()),
            "MINDANIM"
        );
    }

    let fallback = enhanced_rules(&[
        (
            "[InfantryTypes]",
            "[Animations]\n0=MINDANIM\n[InfantryTypes]",
        ),
        (
            "[Controller]\nMindControl=yes\n",
            "[Controller]\nMindControl=yes\nMindControl.Anim=UNKNOWN\n",
        ),
    ]);
    let mut fallback_sim = sim(7);
    let yuri = spawn(&mut fallback_sim, &fallback, "YURI", "YuriCountry", 10, 10);
    let tank = spawn(&mut fallback_sim, &fallback, "HTNK", "Americans", 11, 10);
    let warhead = fallback_sim.interner.intern("Controller");
    let detonation = crate::sim::projectile::ProjectileDetonation {
        projectile_id: 0,
        source_id: yuri,
        target: crate::sim::projectile::ProjectileTarget::Entity(tank),
        impact: crate::sim::projectile::ProjectileCoord::new(0, 0, 0),
        payload: crate::sim::projectile::ProjectilePayload::new(1, warhead, None, false),
        reason: crate::sim::projectile::ProjectileDetonationReason::ReachedTarget,
    };
    fallback_sim.mind_control_detonation(detonation, &fallback, None, &mut FrameEffects::default());
    let ring = fallback_sim
        .substrate
        .entities
        .get(tank)
        .unwrap()
        .seldom
        .mind_control
        .ring_anim
        .expect("an unknown override falls back to the global ring");
    assert_eq!(
        fallback_sim
            .interner
            .resolve(fallback_sim.anim(ring).unwrap().type_id()),
        "MINDANIM"
    );
}

#[test]
fn a_captured_selected_unit_of_the_local_player_is_deselected() {
    let rules = rules();
    let mut sim = sim(3);
    let local = sim.interner.get("Americans");
    sim.session.set_current_house_for_test(local);
    let mut captured = Vec::new();
    for (owner, ry) in [("Americans", 10), ("Russians", 14)] {
        let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, ry);
        let victim = spawn(&mut sim, &rules, "E1", owner, 12, ry);
        sim.substrate
            .entities
            .get_mut(victim)
            .unwrap()
            .seldom
            .selection
            .select();
        let mut effects = crate::sim::world::FrameEffects::default();
        assert!(sim.capture_unit(yuri, victim, &rules, None, &mut effects));
        captured.push(victim);
    }
    let selected = |id| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .seldom
            .selection
            .is_selected()
    };
    assert!(
        !selected(captured[0]),
        "the local player's captive leaves the selection"
    );
    assert!(
        selected(captured[1]),
        "only the local player's selection changes"
    );
}

#[test]
fn ra2_mind_control_capacity_is_one_regardless_of_damage() {
    let mut rules = rules_from(&RULES.replace("Damage=1\nROF=200", "Damage=10\nROF=200"));

    rules.set_ra2_for_test(true);

    for kind in ["YURI", "MIND", "YAPSYT"] {
        let manager = init_capture_manager(rules.object(kind).unwrap(), &rules).unwrap();
        assert_eq!(manager.max_control, 1, "{kind}: RA2 capacity is one");
        assert!(!manager.infinite, "{kind}: RA2 never infinite");
    }

    rules.set_ra2_for_test(false);
    let mind = init_capture_manager(rules.object("MIND").unwrap(), &rules).unwrap();
    assert_eq!(mind.max_control, 3, "YR keeps weapon Damage as capacity");
    assert!(mind.infinite, "YR keeps InfiniteMindControl");
    let yuri = init_capture_manager(rules.object("YURI").unwrap(), &rules).unwrap();
    assert_eq!(yuri.max_control, 10, "YR reads the edited Damage=10");
}

#[test]
fn npatch_the_mind_clear_sound_names_only_the_involved_parties() {
    let mut rules = rules();
    rules.set_npatch_for_test(true);
    let mut sim = sim(5);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    let victim = spawn(&mut sim, &rules, "E1", "Americans", 12, 10);
    assert!(sim.capture_unit(
        yuri,
        victim,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    sim.sound_events.clear_for_test();
    assert!(sim.free_unit(
        yuri,
        victim,
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default()
    ));
    let audiences: Vec<Vec<String>> = sim
        .sound_events
        .iter()
        .filter_map(|event| match event {
            SimSoundEvent::VocAt {
                audible_to: Some(houses),
                ..
            } => Some(
                houses
                    .iter()
                    .map(|house| sim.interner.resolve(*house).to_string())
                    .collect(),
            ),
            _ => None,
        })
        .collect();
    assert_eq!(audiences.len(), 1, "the removal sound carries a filter");
    assert_eq!(
        audiences[0].len(),
        2,
        "exactly the controller and the victim's owner"
    );
    assert!(audiences[0].contains(&"YuriCountry".to_string()));
    assert!(audiences[0].contains(&"Americans".to_string()));
}

#[test]
fn capture_manager_store_owns_mutations_and_clears_both_copies() {
    let rules = rules();
    let mut sim = sim(20);
    let yuri = spawn(&mut sim, &rules, "YURI", "YuriCountry", 10, 10);
    assert!(sim.substrate.capture_manager(yuri).is_some());

    sim.substrate.update_capture_manager(yuri, |manager| {
        manager.overload_countdown = 7;
    });
    assert_eq!(
        sim.substrate
            .capture_manager(yuri)
            .unwrap()
            .overload_countdown,
        7
    );
    assert_eq!(
        sim.substrate
            .entities
            .get(yuri)
            .unwrap()
            .capture_manager()
            .unwrap()
            .overload_countdown,
        7
    );

    sim.substrate.remove_capture_manager(yuri);
    assert!(sim.substrate.capture_manager(yuri).is_none());
    assert!(
        sim.substrate
            .entities
            .get(yuri)
            .unwrap()
            .capture_manager()
            .is_none()
    );
}
