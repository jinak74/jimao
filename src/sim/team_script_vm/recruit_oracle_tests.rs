use serde_json::Value;

use super::actions::{
    TargetBuilding, attack_check_frame, gather_seed_cell, guard_frames, own_building_pick,
    regroup_seed_cell, target_building_pick,
};
use super::membership::{RecruitCandidate, entry_short, recruit_pick};
use super::team_ai::{CenterSample, center_of, center_sample};
use super::*;
use crate::map::entities::EntityCategory;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::quarry_mask;
use crate::sim::game_entity::GameEntity;
use crate::sim::world::Simulation;
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::lepton_to_cell_packed;

fn int(value: &Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

fn xy(value: &Value) -> [i32; 2] {
    [int(&value[0]), int(&value[1])]
}

fn xyz(value: &Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

fn index(value: &Value) -> u64 {
    value.as_u64().unwrap()
}

fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

fn recalc_fixture(row: &Value) -> (Simulation, RuleSet, u64) {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("OWNER");
    let script = sim.interner.intern("SCRIPT");
    let task_force = sim.interner.intern("TASKFORCE");
    let team_type = sim.interner.intern("TEAMTYPE");
    let member_type = TeamMemberTypeIdentity {
        category: ObjectCategory::Infantry,
        id: sim.interner.intern("E1"),
    };
    let vm = &mut sim.team_script_vm;
    vm.register_script(TeamScriptDefinition {
        id: script,
        source: TeamAiDefinitionSource::FixedAimd,
        actions: Vec::new(),
    });
    vm.register_task_force(TeamTaskForceDefinition {
        id: task_force,
        source: TeamAiDefinitionSource::FixedAimd,
        group: -1,
        entries: row["entries"]
            .as_array()
            .unwrap()
            .iter()
            .map(|count| TeamTaskForceEntry {
                member_type,
                count: int(count),
            })
            .collect(),
    });
    vm.register_team_type(TeamTypeDefinition {
        id: team_type,
        script_id: script,
        task_force_id: task_force,
        priority: 0,
        is_base_defense: false,
        suicide: false,
        aggressive: false,
        combined_movement_zone: MovementZone::Normal,
        base_zone_relation_enforced: true,
        transport_crossing_required: false,
    });
    let metadata = vm.team_type_ini.get_mut(&team_type).unwrap();
    metadata.reinforce = flag(&row["reinforce"]);
    metadata.guard_slower = flag(&row["guard_slower"]);
    let team_id = vm
        .construct_team(team_type, owner, TeamLimitScope::PerHouse, 0, false, None)
        .unwrap();
    let team = vm.teams.get_mut(&team_id).unwrap();
    team.members = (1..=index(&row["total"]))
        .map(|id| TeamMember {
            id,
            initiated: false,
        })
        .collect();
    team.has_been_full = flag(&row["has_been"]);
    team.under_strength = flag(&row["under"]);
    team.full_strength = false;
    team.reforming = false;
    team.altered = true;
    team.just_altered = true;
    team.zone = Some(TeamTarget::Cell { x: 1, y: 1 });
    (sim, rules, team_id)
}

fn center_member(id: u64, row: &Value) -> GameEntity {
    let [x, y, _] = xyz(&row["xyz"]);
    let mut entity = GameEntity::test_default(id, "E1", "OWNER", (x >> 8) as u16, (y >> 8) as u16);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(x & 0xFF));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(y & 0xFF));
    entity
        .lifecycle
        .set_object_alive_for_test(flag(&row["active"]));
    entity.health.set_for_test(int(&row["health"]));
    entity.lifecycle.set_in_limbo_for_test(flag(&row["limbo"]));
    entity.set_in_playfield(flag(&row["in_playfield"]));
    entity.set_category_for_test(if flag(&row["aircraft"]) {
        EntityCategory::Aircraft
    } else {
        EntityCategory::Infantry
    });
    entity
}

fn ares_plays() -> bool {
    crate::rules::ares_switch::ares_way()
}

fn ares_clamps(points: impl IntoIterator<Item = [i32; 2]>, to: [i32; 2]) -> bool {
    ares_plays()
        && points.into_iter().any(|point| {
            let dx = i64::from(point[0].wrapping_sub(to[0]));
            let dy = i64::from(point[1].wrapping_sub(to[1]));
            dx * dx + dy * dy > i64::from(i32::MAX)
        })
}
