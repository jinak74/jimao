use super::MegaMission;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{Health, TargetKind};
use crate::sim::components::NavTargetRef;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::mega_mission::foot_assign_target_command;
use crate::sim::mission::state::MissionTestFixture;
use crate::sim::mission::{MissionDispatchTimer, MissionId, MissionType};
use crate::sim::movement::locomotor::LocomotorState;
use crate::sim::world::{FrameEffects, Simulation};
use serde_json::Value;

const OWNER: u64 = 1;

const DESTINATION_A: i64 = 0x2000_3000;
const DESTINATION_B: i64 = 0x2000_3100;
const TARGET_A: i64 = 0x2000_4000;
const TARGET_B: i64 = 0x2000_4100;
const TARGET_C: i64 = 0x2000_4200;
const CELL_A: (u16, u16) = (10, 12);
const CELL_B: (u16, u16) = (20, 22);

const DESTINATION_OBJECT: u64 = 5;

const DELETED_OBJECT: u64 = 999;

fn cell(token: i64) -> Option<(u16, u16)> {
    match token {
        DESTINATION_A => Some(CELL_A),
        DESTINATION_B => Some(CELL_B),
        _ => None,
    }
}

fn destination(token: i64) -> Option<Option<TargetKind>> {
    match token {
        0 => Some(None),
        DESTINATION_A | DESTINATION_B => cell(token).map(|(rx, ry)| Some(TargetKind::Cell(rx, ry))),
        TARGET_A | TARGET_B | TARGET_C => target(token),
        _ => None,
    }
}

fn target(token: i64) -> Option<Option<TargetKind>> {
    match token {
        0 => Some(None),
        TARGET_A => Some(Some(TargetKind::Entity(2))),
        TARGET_B => Some(Some(TargetKind::Entity(3))),
        TARGET_C => Some(Some(TargetKind::Entity(4))),
        DESTINATION_B => Some(Some(TargetKind::Cell(CELL_B.0, CELL_B.1))),
        _ => None,
    }
}

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

fn mega_mission(state: &Value, unread_mission: Option<i64>) -> Option<MegaMission> {
    let attack_move = match int(&state["saved_mission"]) {
        -1 => false,
        29 => true,
        unread if Some(unread) == unread_mission => false,
        _ => return None,
    };
    Some(MegaMission::for_test(
        attack_move,
        destination(int(&state["saved_destination"]))?,
        target(int(&state["saved_target"]))?,
        int(&state["engaged"]) != 0,
    ))
}

fn mission(raw: i64) -> Option<MissionId> {
    matches!(raw, -1 | 0 | 1 | 2 | 5).then(|| MissionId::from_raw(raw as i32))
}

fn rules() -> RuleSet {
    let mut ini = String::from("[VehicleTypes]\n");
    let mut sections = String::new();
    let mut infantry = String::from("[InfantryTypes]\n");
    for (index, (primary, prevent)) in [(0, 0), (1, 0), (0, 1), (1, 1)].into_iter().enumerate() {
        for (list, letter) in [(&mut ini, 'U'), (&mut infantry, 'I')] {
            let name = format!("{letter}{primary}{prevent}");
            list.push_str(&format!("{index}={name}\n"));
            sections.push_str(&format!("[{name}]\nStrength=100\n"));
            if primary == 1 {
                sections.push_str("Primary=Gun\n");
            }
            if prevent == 1 {
                sections.push_str("PreventAttackMove=yes\n");
            }
        }
    }
    ini.push_str(&infantry);
    ini.push_str(&sections);
    ini.push_str("[Gun]\nDamage=1\nROF=10\nRange=4\n");
    RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap()
}

fn fixture(row: &Value, owner_type: &str, unread_mission: Option<i64>) -> Option<Simulation> {
    let input = &row["input"];
    let state = &input["state"];
    let category = match input["family"].as_str().unwrap() {
        "unit" => EntityCategory::Unit,
        "infantry" => EntityCategory::Infantry,
        other => panic!("family {other}"),
    };
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("Owner");
    let enemy = sim.interner.intern("Enemy");
    let type_ref = sim.interner.intern(owner_type);
    let mut entity = GameEntity::new_at_frame_zero_for_test(
        OWNER,
        5,
        5,
        0,
        0,
        owner,
        Health::new(100),
        type_ref,
        category,
        0,
        0,
        category != EntityCategory::Infantry,
    );
    entity.mission.apply_test_fixture(MissionTestFixture {
        current: mission(int(&state["mission"]))?,
        suspended: MissionId::NONE,
        queued: mission(int(&state["queued_mission"]))?,
        movement_bypass_latch: 0,
        handler_state: 0,
        mission_start_frame: 0,
        ai_counter: 0,
        dispatch_timer: MissionDispatchTimer::at_frame(0),
    });

    let mut locomotor = LocomotorState::for_test_kind(match category {
        EntityCategory::Unit => LocomotorKind::Drive,
        _ => LocomotorKind::Walk,
    });
    if category == EntityCategory::Unit {
        assert!(locomotor.install_drive_state_for_test(Some(Default::default())));
    }
    entity.locomotor = Some(locomotor);
    entity
        .attack_target
        .set_for_test(target(int(&state["current_target"]))?);
    entity.seldom.mega_mission = mega_mission(state, unread_mission)?;
    sim.substrate.entities.insert(entity);
    let target_type = sim.interner.intern("U00");
    for id in 2..=4 {
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_zero_for_test(
                id,
                30 + id as u16,
                30,
                0,
                0,
                enemy,
                Health::new(100),
                target_type,
                EntityCategory::Unit,
                0,
                0,
                true,
            ));
    }
    Some(sim)
}

fn queued_mission(row: &Value) -> Option<MissionType> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .find(|event| event["name"] == "queue_mission")
        .map(|event| {
            assert_eq!(event["args"][1], 1, "commence_now");
            MissionId::from_raw(int(&event["args"][0]) as i32)
                .known()
                .unwrap()
        })
}

fn compare_after(sim: &Simulation, row: &Value, unread_mission: Option<i64>, context: &str) {
    let expected = mega_mission(&row["after"], unread_mission)
        .unwrap_or_else(|| panic!("{context}: after state"));
    assert_eq!(
        crate::sim::mission::mega_mission::mega_mission(&sim.substrate.entities, OWNER),
        expected,
        "{context}: fields"
    );
    let state = &row["input"]["state"];
    let entity = sim.substrate.entities.get(OWNER).unwrap();
    let before = [
        mission(int(&state["mission"])).unwrap(),
        mission(int(&state["queued_mission"])).unwrap(),
    ];
    match queued_mission(row) {

        Some(queued) => {
            let queued = MissionId::from_known(queued);
            if !before.contains(&queued) {
                assert!(
                    entity.mission.queued() == queued || entity.mission.current() == queued,
                    "{context}: queued {queued:?}"
                );
            }
        }
        None => assert_eq!(
            [entity.mission.current(), entity.mission.queued()],
            before,
            "{context}: no queue"
        ),
    }

    for event in row["events"].as_array().unwrap() {
        match event["name"].as_str().unwrap() {
            "assign_destination" => {
                let destination = destination(int(&event["args"][0]))
                    .unwrap_or_else(|| panic!("{context}: destination token"));
                assert_eq!(
                    entity.navigation.nav_com(),
                    destination.map(NavTargetRef::from),
                    "{context}: Set_Destination"
                );
            }
            "assign_target" => {
                let target = target(int(&event["args"][0]))
                    .unwrap_or_else(|| panic!("{context}: target token"));
                assert_eq!(
                    entity.attack_target.target(),
                    target,
                    "{context}: Assign_Target"
                );
            }
            _ => {}
        }
    }
}
