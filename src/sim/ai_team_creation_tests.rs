use std::hash::{DefaultHasher, Hasher};

use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use crate::sim::rng::SimRng;
use crate::sim::superweapon::charge_nearly_full;
use crate::sim::team_script_vm::{TeamScriptDefinition, TeamTaskForceDefinition};
use crate::sim::timer::CdTimer;
use crate::util::native_x87::{NativeF32Bits, NativeF64Bits};
use serde_json::Value;

pub(crate) fn dword(value: &Value) -> i32 {
    value.as_i64().unwrap() as u32 as i32
}

pub(crate) fn dwords(value: &Value) -> Vec<i32> {
    value.as_array().unwrap().iter().map(dword).collect()
}

pub(crate) fn flag(value: &Value) -> bool {
    value.as_bool().unwrap()
}

pub(crate) fn index(value: &Value) -> usize {
    usize::try_from(value.as_u64().unwrap()).unwrap()
}

pub(crate) fn events<'a>(row: &'a Value, kind: &str) -> Vec<&'a Value> {
    row["events"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|event| event[0] == kind)
        .collect()
}

pub(crate) fn native_draws(row: &Value) -> Vec<(i32, i32, i32)> {
    events(row, "draw")
        .into_iter()
        .map(|draw| {
            assert_eq!(draw[1], 0x218, "a draw off the Scenario RNG");
            (dword(&draw[2]), dword(&draw[3]), dword(&draw[4]))
        })
        .collect()
}

pub(crate) struct Draws {
    answers: std::vec::IntoIter<i32>,
    pub(crate) asked: Vec<(i32, i32, i32)>,
}

impl Draws {
    pub(crate) fn new(row: &Value) -> Self {
        Self {
            answers: dwords(&row["answers"]).into_iter(),
            asked: Vec::new(),
        }
    }

    pub(crate) fn draw(&mut self, low: i32, high: i32) -> i32 {
        let value = self.answers.next().expect("an answer for every draw");
        self.asked.push((low, high, value));
        value
    }
}

pub(crate) fn ai_trigger(
    id: InternedId,
    primary: InternedId,
    secondary: Option<InternedId>,
    weight: NativeF64Bits,
) -> TeamAiTriggerDefinition {
    TeamAiTriggerDefinition {
        id,
        tokens: Default::default(),
        display_name: String::new(),
        enabled: true,
        primary_team_type: Some(primary),
        owner: Some(TeamAiTriggerOwner::All),
        threshold: 0,
        condition: -1,
        object_type: None,
        comparison_mask: [0; 32],
        weights: [weight; 3],
        multiplayer: true,
        side: 0,
        storage_flag_d1: false,
        secondary_team_type: secondary,
        difficulty_enabled: [true; 3],
        source: TeamAiDefinitionSource::FixedAimd,
    }
}

struct SelectorFixture {
    sim: Simulation,
    rules: RuleSet,
    owner: InternedId,
    enemy: InternedId,
    team_types: Vec<InternedId>,
    triggers: Vec<InternedId>,
    teams: Vec<u64>,
}

fn selector_fixture(row: &Value) -> SelectorFixture {
    let mut rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    rules.general.total_ai_team_cap = dwords(&row["cap"]);
    rules.general.maximum_ai_defensive_teams = dwords(&row["max_defense"]);
    let mut sim = Simulation::new();
    sim.session
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let owner = sim.interner.intern("H0");
    let enemy = sim.interner.intern("H1");
    for name in [owner, enemy] {
        sim.houses
            .register(HouseState::new(name, 0, None, false, 0, 10));
    }
    sim.houses.reorder_for_test(&[owner, enemy]);
    let house = sim.houses.get_mut(&owner).unwrap();
    house.set_difficulty_for_test(HouseDifficulty::from_native(dword(&row["difficulty"])).unwrap());
    house.team_creation_mut().ratio = dword(&row["ratio"]);
    house.set_ai_triggers_active(flag(&row["active"]));
    house.set_enemy_house_for_test(flag(&row["enemy"]).then_some(enemy));
    let script = sim.interner.intern("SCRIPT");
    let task_force = sim.interner.intern("TASKFORCE");
    sim.team_script_vm.register_script(TeamScriptDefinition {
        id: script,
        actions: Vec::new(),
        source: TeamAiDefinitionSource::FixedAimd,
    });
    sim.team_script_vm
        .register_task_force(TeamTaskForceDefinition {
            id: task_force,
            group: -1,
            entries: Vec::new(),
            source: TeamAiDefinitionSource::FixedAimd,
        });
    let mut team_types = Vec::new();
    for (slot, base_defense) in row["team_types"].as_array().unwrap().iter().enumerate() {
        let id = sim.interner.intern(&format!("TEAMTYPE{slot}"));
        sim.team_script_vm.register_team_type(TeamTypeDefinition {
            id,
            script_id: script,
            task_force_id: task_force,
            priority: 0,
            is_base_defense: flag(base_defense),
            suicide: false,
            aggressive: false,
            combined_movement_zone: MovementZone::Normal,
            base_zone_relation_enforced: false,
            transport_crossing_required: false,
        });
        team_types.push(id);
    }
    let mut teams = Vec::new();
    for team in row["teams"].as_array().unwrap() {
        let team_owner = if team.get("ours").is_none_or(flag) {
            owner
        } else {
            enemy
        };
        let team_type = team_types[index(&team["type"])];
        let created = dword(&team["created"]);
        let vm = &mut sim.team_script_vm;
        teams.push(if team.get("formed").is_some_and(flag) {
            vm.create_team_from_type(team_owner, team_type, &[], created)
        } else {
            vm.construct_team(
                team_type,
                team_owner,
                TeamLimitScope::PerHouse,
                created,
                false,
                None,
            )
            .unwrap()
        });
    }
    let mut triggers = Vec::new();
    for (slot, trigger) in row["triggers"].as_array().unwrap().iter().enumerate() {
        let id = sim.interner.intern(&format!("TRIGGER{slot}"));
        let weight = u64::from_str_radix(trigger[2].as_str().unwrap(), 16).unwrap();
        sim.team_script_vm.register_ai_trigger(ai_trigger(
            id,
            team_types[index(&trigger[0])],
            trigger[1]
                .as_u64()
                .map(|second| team_types[second as usize]),
            NativeF64Bits::from_bits(weight),
        ));
        triggers.push(id);
    }
    SelectorFixture {
        sim,
        rules,
        owner,
        enemy,
        team_types,
        triggers,
        teams,
    }
}

#[test]
fn an_infinite_ready_percent_loads_as_the_fpu_loads_it() {
    let percent = |text: &str| {
        RuleSet::from_ini(&IniFile::from_str(&format!(
            "[General]\nAIMinorSuperReadyPercent={text}\n"
        )))
        .unwrap()
        .general
        .ai_minor_super_ready_percent
    };
    assert!(!charge_nearly_full(0, 100, percent("1e999")));
    assert!(charge_nearly_full(100, 100, percent("-1e999")));
}

fn rng_digest(rng: &SimRng) -> u64 {
    let mut hasher = DefaultHasher::new();
    rng.hash_state(&mut hasher);
    hasher.finish()
}

#[test]
fn ares_trigger_side_tokens_admit_any_registered_side() {
    assert!(super::side_admits(0, 3, true), "token 0 is unrestricted");
    assert!(
        super::side_admits(4, 3, true),
        "token 4 selects side index 3"
    );
    assert!(!super::side_admits(4, 2, true));
    assert!(!super::side_admits(1, 3, true));
    assert!(super::side_admits(3, 2, true));
}

#[test]
fn a_non_finite_saved_weight_draws_as_zero() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    let owner = sim.interner.intern("H0");
    let [broken, kept, broken_team, kept_team] =
        ["BROKEN", "KEPT", "BROKENTEAM", "KEPTTEAM"].map(|name| sim.interner.intern(name));
    let nan = NativeF64Bits::from_bits(f64::NAN.to_bits());
    sim.team_script_vm
        .register_ai_trigger(ai_trigger(broken, broken_team, None, nan));
    sim.team_script_vm.register_ai_trigger(ai_trigger(
        kept,
        kept_team,
        None,
        NativeF64Bits::from_bits(3.0f64.to_bits()),
    ));
    let mut asked = Vec::new();
    let picked = draw_ai_trigger(
        &mut sim,
        &rules,
        owner,
        None,
        false,
        |_, _, _, _| true,
        |_, low, high| {
            asked.push((low, high));
            high
        },
    );
    assert_eq!((asked, picked), (vec![(1, 3)], vec![kept_team]));
}
