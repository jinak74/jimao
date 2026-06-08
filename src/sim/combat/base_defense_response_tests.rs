use super::*;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ini_parser::IniFile;
use crate::rules::object_type::ObjectCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiDefinitionSource;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::intern::{test_intern, test_interner};
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::team_script_vm::{
    TeamMemberTypeIdentity, TeamScriptAction, TeamScriptDefinition, TeamScriptMember,
    TeamTaskForceDefinition, TeamTaskForceEntry, TeamTypeDefinition,
};
use crate::sim::timer::CdTimer;

fn clear_terrain(width: u16, height: u16) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(
        width,
        height,
        crate::map::resolved_terrain::test_clear_cell,
    )
}

#[test]
fn gsi_04_05_response_delay_is_the_native_ftol() {
    assert_eq!(response_delay_frames(0.25), 225);
    assert_eq!(response_delay_frames(-0.25), -225);
}

fn response_world(frame: u32, attacker_at: (u16, u16)) -> Simulation {
    let mut sim = Simulation::new();
    sim.session.set_binary_frame_for_test(frame);
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    for (name, side) in [("Victim", 0), ("Enemy", 1)] {
        let id = test_intern(name);
        sim.houses
            .register(HouseState::new(id, side, None, false, 0, 10));
    }
    let victim = GameEntity::test_default_of_category(
        1,
        "VICTIM",
        "Victim",
        4,
        attacker_at.1,
        EntityCategory::Structure,
    );
    sim.substrate.entities.insert(victim);
    let mut attacker =
        GameEntity::test_default(2, "ATTACKER", "Enemy", attacker_at.0, attacker_at.1);
    attacker.lifecycle.set_in_limbo_for_test(false);
    attacker.lifecycle.set_cell_marked_for_test(true);
    sim.substrate.entities.insert(attacker);
    sim
}

fn with_clear_map(sim: &mut Simulation) {
    let terrain = clear_terrain(8, 8);
    let path_grid = PathGrid::from_resolved_terrain(&terrain);
    *sim.zone_grid = Some(ZoneGrid::build_with_terrain(&path_grid, &terrain, &[], 8, 8).into());
    *sim.resolved_terrain = Some(terrain);
    sim.session.set_map_width_for_test(8);
    sim.session.set_map_height_for_test(8);
    sim.set_playfield_bounds_for_test(Some(crate::map::playfield::PlayfieldBounds {
        base: 8,
        off_fc: 0,
        off_100: 0,
        off_104: 8,
        off_108: 8,
    }));
    sim.set_playfield_size_height_for_test(Some(8));
}

fn response_defender(id: u64, type_name: &str, x: u16) -> GameEntity {
    let mut entity = GameEntity::test_default(id, type_name, "Victim", x, 0);
    entity.locomotor = Some(
        crate::sim::movement::locomotor::LocomotorState::for_test_kind(
            crate::rules::locomotor_type::LocomotorKind::Drive,
        ),
    );
    assert!(
        entity
            .locomotor
            .as_mut()
            .unwrap()
            .install_drive_state_for_test(Some(Default::default()))
    );
    entity
}

fn respond(sim: &mut Simulation, rules: &RuleSet) {
    *sim.interner = test_interner();
    respond_to_base_attack(
        sim,
        rules,
        1,
        2,
        &mut crate::sim::world::FrameEffects::default(),
    );
}

#[test]
fn armed_victim_can_skip_base_defense_without_writing_the_attacker_cooldown() {
    let rules = RuleSet::from_ini(&IniFile::from_str(concat!(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=-1\n",
        "[VehicleTypes]\n0=ATTACKER\n[ATTACKER]\nStrength=100\nThreatPosed=50\n",
        "[BuildingTypes]\n0=VICTIM\n[VICTIM]\nStrength=100\nPrimary=GUN\n",
        "[GUN]\nDamage=10\nRange=5\nWarhead=HE\n[HE]\n"
    )))
    .unwrap();
    let campaign_calls_for_help =
        RulePolicy::stock_campaign().with_uses_campaign_base_defense(false);
    for (mode, policy, responds) in [
        (
            ScenarioGameMode::Campaign,
            RulePolicy::stock_campaign(),
            false,
        ),
        (
            ScenarioGameMode::Skirmish,
            RulePolicy::stock_multiplayer(),
            true,
        ),
        (ScenarioGameMode::Campaign, campaign_calls_for_help, true),
    ] {
        let mut sim = response_world(41, (5, 0));
        sim.session.install_admission(mode, None, policy);
        let before = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown();
        respond(&mut sim, &rules);
        let after = sim
            .substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown();
        assert_eq!(
            after,
            if responds {
                CdTimer::started(41, 225)
            } else {
                before
            },
            "{mode:?}"
        );
    }
}

#[test]
fn retail_player_control_on_a_building_hit_suppresses_only_campaign_ai_response() {
    use crate::sim::combat::{EntityDamageEvent, ReceiverCallFlags};

    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules().unwrap();
    let map =
        crate::map::map_file::MapFile::from_bytes(assets.get_ref("ALL01UMD.MAP").unwrap()).unwrap();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let control = roster
        .houses
        .iter()
        .find(|house| house.name == "Alliance")
        .unwrap()
        .player_control
        .unwrap();
    assert!(control);

    for (mode, player_control, responds) in [
        (ScenarioGameMode::Campaign, false, true),
        (ScenarioGameMode::Campaign, control, false),
        (ScenarioGameMode::Skirmish, control, true),
    ] {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x708080);
        sim.session.set_game_mode(mode);
        let owner = sim.interner.intern("Russians");
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .assign_player_control(player_control);
        let victim = sim
            .spawn_object("GAPOWR", "Russians", 10, 10, 0, &rules)
            .unwrap();
        let attacker = sim
            .spawn_object("E1", "Americans", 15, 10, 0, &rules)
            .unwrap();
        let defender = sim
            .spawn_object("MTNK", "Russians", 12, 10, 0, &rules)
            .unwrap();
        let health = sim.substrate.entities.get(victim).unwrap().health.current();
        let source = sim.interner.get("Americans").unwrap();
        let warhead = sim.interner.intern("HE");
        sim.commit_direct_damage_receiver(
            &rules,
            None,
            EntityDamageEvent::direct_receiver(
                victim,
                20,
                0,
                attacker,
                Some(source),
                warhead,
                ReceiverCallFlags {
                    ignore_defenses: false,
                    arg6: false,
                },
            ),
            &mut FrameEffects::default(),
        );
        assert!(sim.substrate.entities.get(victim).unwrap().health.current() < health);
        let defender = sim.substrate.entities.get(defender).unwrap();
        assert_eq!(
            defender.archive_target(),
            responds.then_some(TargetKind::Entity(victim)),
            "{mode:?}, PlayerControl={player_control}"
        );
        assert_eq!(
            defender.attack_target.target(),
            responds.then_some(TargetKind::Entity(attacker))
        );
    }
}

#[test]
fn gsi_04_05_zero_budget_still_suspends_low_priority_teams_before_scan_exit() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nSuspendPriority=1\nSuspendDelay=2\n\
         [AI]\nComputerBaseDefenseResponse=0\n\
         [VehicleTypes]\n0=ATTACKER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=100\n\
         [VICTIM]\nStrength=100\nArmor=wood\n",
    ))
    .expect("zero-budget response fixture");
    let mut sim = response_world(9, (6, 4));
    let victim_owner = test_intern("Victim");
    let member_type = test_intern("DEFENDER");
    let script_id = test_intern("LOW_SCRIPT");
    let task_force_id = test_intern("LOW_TASK_FORCE");
    let team_type_id = test_intern("LOW_TEAM");
    let teams = &mut sim.team_script_vm;
    let member_identity = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: member_type,
    };
    teams.register_script(TeamScriptDefinition {
        id: script_id,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: vec![TeamScriptAction {
            action_id: 2,
            argument: 0,
        }],
    });
    teams.register_task_force(TeamTaskForceDefinition {
        id: task_force_id,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: vec![TeamTaskForceEntry {
            member_type: member_identity,
            count: 1,
        }],
    });
    teams.register_team_type(TeamTypeDefinition {
        id: team_type_id,
        script_id,
        task_force_id,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: crate::rules::locomotor_type::MovementZone::Fly,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let team_id = teams.create_team_from_type(
        victim_owner,
        team_type_id,
        &[TeamScriptMember {
            entity_id: 99,
            member_type: member_identity,
        }],
        0,
    );
    *sim.scenario_rng = SimRng::new(0x0405);
    let rng_before = sim.scenario_rng.logical_state();

    respond(&mut sim, &rules);

    assert!(sim.team_script_vm.team(team_id).unwrap().member_count() == 0);
    assert_eq!(
        sim.team_script_vm
            .team(team_id)
            .unwrap()
            .response_suspension_state(),
        (true, true, true, 9, 1800)
    );
    assert_eq!(sim.scenario_rng.logical_state(), rng_before);
    assert_eq!(
        sim.substrate
            .entities
            .get(2)
            .unwrap()
            .seldom
            .base_defense_response
            .cooldown,
        CdTimer::from_raw(-1, 0)
    );
}

#[test]
fn gsi_04_05_positive_transaction_queues_in_order_and_arms_only_on_overshoot() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
         [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         [VICTIM]\nStrength=100\nArmor=wood\n\
         [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
         [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("positive response fixture");
    let mut sim = response_world(41, (5, 0));
    with_clear_map(&mut sim);
    sim.substrate
        .entities
        .insert(response_defender(3, "DEFENDER", 2));
    sim.substrate
        .entities
        .insert(response_defender(4, "DEFENDER", 3));
    let seed = 0x504F_5349;
    *sim.scenario_rng = SimRng::new(seed);
    let mut expected_rng = SimRng::new(seed);
    let expected_missions = [
        response_mission(expected_rng.next_range_u32_inclusive(0, 99), false),
        response_mission(expected_rng.next_range_u32_inclusive(0, 99), false),
    ];

    respond(&mut sim, &rules);

    for (id, expected_mission) in [3_u64, 4].into_iter().zip(expected_missions) {
        let responder = sim.substrate.entities.get(id).unwrap();
        let expected_mission = match expected_mission {
            ResponseMission::Rescue => MissionType::Rescue,
            ResponseMission::AreaGuard => MissionType::AreaGuard,
        };
        assert_eq!(
            responder.mission.queued(),
            MissionId::from_known(expected_mission)
        );
        assert_eq!(responder.archive_target(), Some(TargetKind::Entity(1)));
        assert_eq!(
            responder.attack_target.target(),
            Some(TargetKind::Entity(2))
        );
    }
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
    let attacker = sim.substrate.entities.get(2).unwrap();
    assert_eq!(
        attacker.seldom.base_defense_response.cooldown,
        CdTimer::started(41, 225)
    );
}

#[test]
fn gsi_04_05_a_negative_budget_starts_the_cooldown_without_an_assignment() {
    for (response, defender_threat, expected_cooldown) in [
        (1, 50, CdTimer::from_raw(-1, 0)),
        (1, 51, CdTimer::started(41, 225)),
        (-1, 50, CdTimer::started(41, 225)),
    ] {
        let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse={response}\n\
             [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n\
             [BuildingTypes]\n0=VICTIM\n\
             [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
             [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed={defender_threat}\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
             [VICTIM]\nStrength=100\nArmor=wood\n\
             [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
             [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        )))
        .expect("engaged defender fixture");
        let mut sim = response_world(41, (5, 0));
        with_clear_map(&mut sim);
        let mut defender = response_defender(3, "DEFENDER", 2);
        defender
            .attack_target
            .set_for_test(Some(TargetKind::Entity(2)));
        sim.substrate.entities.insert(defender);
        *sim.scenario_rng = SimRng::new(0x0405);
        let rng_before = sim.scenario_rng.logical_state();

        respond(&mut sim, &rules);

        assert_eq!(sim.scenario_rng.logical_state(), rng_before);
        let entities = &sim.substrate.entities;
        assert_eq!(entities.get(3).unwrap().archive_target(), None);
        assert_eq!(
            entities
                .get(2)
                .unwrap()
                .seldom
                .base_defense_response
                .cooldown,
            expected_cooldown,
            "response {response}, defender ThreatPosed {defender_threat}"
        );
    }
}

#[test]
fn gsi_04_05_the_scan_takes_the_victim_house_s_objects_through_ownership_changes() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
         [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         [VICTIM]\nStrength=100\nArmor=wood\n\
         [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
         [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("positive response fixture");
    let mut sim = response_world(41, (5, 0));
    with_clear_map(&mut sim);
    let (victim_house, enemy) = (test_intern("Victim"), test_intern("Enemy"));

    for (id, x, owner) in [
        (3, 3, enemy),
        (4, 2, enemy),
        (5, 6, victim_house),
        (6, 1, victim_house),
    ] {
        let mut defender = response_defender(id, "DEFENDER", x);
        defender.set_owner_for_test(owner);
        sim.substrate.entities.insert(defender);
    }
    sim.substrate.entities.change_owner(4, victim_house);
    sim.substrate.entities.change_owner(5, enemy);
    let seed = 0x504F_5349;
    *sim.scenario_rng = SimRng::new(seed);
    let mut expected_rng = SimRng::new(seed);
    for _ in 0..2 {
        expected_rng.next_range_u32_inclusive(0, 99);
    }

    respond(&mut sim, &rules);

    let target_of = |id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .attack_target
            .target()
    };
    for (id, responds) in [(3, false), (4, true), (5, false), (6, true)] {
        assert_eq!(
            target_of(id),
            responds.then_some(TargetKind::Entity(2)),
            "defender {id}"
        );
    }
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
}

#[test]
fn gsi_04_05_a_defender_whose_weapon_zero_is_illegal_is_not_recruited() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[General]\nBaseDefenseDelay=.25\n[AI]\nComputerBaseDefenseResponse=3\n\
         [VehicleTypes]\n0=ATTACKER\n1=DEFENDER\n2=SEAGUARD\n\
         [BuildingTypes]\n0=VICTIM\n\
         [ATTACKER]\nStrength=100\nArmor=heavy\nCost=50\nThreatPosed=50\n\
         [DEFENDER]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         [SEAGUARD]\nStrength=100\nArmor=heavy\nCost=100\nThreatPosed=100\nSpeed=4\nMovementZone=Normal\nPrimary=DEFENDERGUN\n\
         LandTargeting=1\n\
         [VICTIM]\nStrength=100\nArmor=wood\n\
         [DEFENDERGUN]\nDamage=10\nRange=5\nWarhead=DEFENDERWH\n\
         [DEFENDERWH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("illegal responder fixture");
    let mut sim = response_world(41, (5, 0));
    with_clear_map(&mut sim);
    sim.substrate
        .entities
        .insert(response_defender(3, "SEAGUARD", 2));
    sim.substrate
        .entities
        .insert(response_defender(4, "DEFENDER", 3));
    let seed = 0x504F_5349;
    *sim.scenario_rng = SimRng::new(seed);
    let mut expected_rng = SimRng::new(seed);
    expected_rng.next_range_u32_inclusive(0, 99);

    respond(&mut sim, &rules);

    let target_of = |id: u64| {
        sim.substrate
            .entities
            .get(id)
            .unwrap()
            .attack_target
            .target()
    };
    assert_eq!(target_of(3), None);
    assert_eq!(target_of(4), Some(TargetKind::Entity(2)));
    assert_eq!(
        sim.scenario_rng.logical_state(),
        expected_rng.logical_state()
    );
}

#[test]
fn gsi_04_05_draw_boundary_and_strict_budget_overshoot_are_literal() {
    assert_eq!(response_mission(65, false), ResponseMission::Rescue);
    assert_eq!(response_mission(66, false), ResponseMission::AreaGuard);
    assert_eq!(response_mission(0, true), ResponseMission::AreaGuard);

    assert_eq!(add_assigned_threat(0, 100, 100), (100, false));
    assert_eq!(add_assigned_threat(100, 1, 100), (101, true));
    assert_eq!(add_assigned_threat(i32::MAX, 1, -1), (i32::MIN, false));
}

#[test]
fn gsi_04_05_is_armed_reads_one_slot_not_the_whole_weapon_array() {
    let rules = RuleSet::from_ini(&IniFile::from_str(
        "[InfantryTypes]\n0=ARMED\n1=UNARMED\n\
         [VehicleTypes]\n0=GUNNER\n1=TURRETNOGUN\n\
         [WeaponTypes]\n0=Gun\n\
         [ARMED]\nStrength=100\nArmor=none\nCost=100\nPrimary=Gun\n\
         [UNARMED]\nStrength=100\nArmor=none\nCost=100\n\
         [GUNNER]\nStrength=100\nArmor=none\nCost=100\nTurretCount=4\nWeaponCount=2\n\
         Weapon1=Gun\nWeapon2=Gun\n\
         [TURRETNOGUN]\nStrength=100\nArmor=none\nCost=100\nTurretCount=4\nWeaponCount=0\n\
         Primary=Gun\n\
         [Gun]\nDamage=10\nROF=10\nRange=5\nWarhead=WH\n\
         [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
    ))
    .expect("is_armed fixture");

    let armed = GameEntity::test_default(1, "ARMED", "Armed", 1, 1);
    let unarmed = GameEntity::test_default(2, "UNARMED", "Unarmed", 2, 1);
    let gunner = GameEntity::test_default(3, "GUNNER", "Gunner", 3, 1);

    let turret_no_gun = GameEntity::test_default(4, "TURRETNOGUN", "Empty turret", 4, 1);

    let mut entities = EntityStore::new();
    let interner = test_interner();
    assert!(is_armed(
        &armed,
        rules.object("ARMED").expect("ARMED"),
        &entities,
        &rules,
        &interner
    ));
    assert!(!is_armed(
        &unarmed,
        rules.object("UNARMED").expect("UNARMED"),
        &entities,
        &rules,
        &interner,
    ));
    assert!(is_armed(
        &gunner,
        rules.object("GUNNER").expect("GUNNER"),
        &entities,
        &rules,
        &interner
    ));
    assert!(!is_armed(
        &turret_no_gun,
        rules.object("TURRETNOGUN").expect("TURRETNOGUN"),
        &entities,
        &rules,
        &interner,
    ));

    entities.insert(armed.clone());
    entities.insert(unarmed.clone());
    let mut candidate = GameEntity::test_default(9, "ARMED", "Responder", 9, 9);

    candidate
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(1)));
    assert_eq!(
        current_target_disposition(&candidate, 99, &entities, &rules, &interner),
        ExistingTargetDisposition::OtherArmedTarget
    );

    candidate
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(2)));
    assert_eq!(
        current_target_disposition(&candidate, 99, &entities, &rules, &interner),
        ExistingTargetDisposition::NoneOrUnarmed
    );

    candidate
        .attack_target
        .set_for_test(Some(crate::sim::combat::TargetKind::Entity(99)));
    assert_eq!(
        current_target_disposition(&candidate, 99, &entities, &rules, &interner),
        ExistingTargetDisposition::RequestedAttacker
    );
}
