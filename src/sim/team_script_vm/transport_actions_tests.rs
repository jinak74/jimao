use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::team_ai_ini::TeamAiIniRegistry;
use crate::sim::house_state::HouseState;
use crate::sim::passenger::PassengerRole;
use crate::sim::pathfinding::PathGrid;
use crate::sim::team_script_vm::{TeamScriptMember, member_type_identity};
use crate::sim::trigger_runtime::classify_map_triggers;
use crate::sim::trigger_runtime::initialize_trigger_definitions;
use crate::sim::trigger_runtime::install_team_ai_registry;
use crate::sim::world::ConcealOutcome;
use crate::sim::world::intern_rule_type_ids;

#[test]
#[ignore = "slow; CI runs it"]
fn sov02_discovered_battle_fortresses_focus_then_load_after_reload() {
    use crate::map::map_file::MapFile;
    use crate::rules::process_owner::NativeScenarioRulesPrefix;
    use crate::sim::campaign_carry_over::CampaignCarryOver;
    use crate::sim::snapshot::GameSnapshot;
    use crate::sim::trigger_runtime::TriggerEffect;
    use crate::sim::world::{TickLane, UninitContext};

    let Some((_, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let map = MapFile::from_bytes(assets.get_ref("SOV02SMD.MAP").unwrap()).unwrap();
    let named = assets.resolve_ref("SOV02SMD.INI").map(|_| {
        crate::rules::retail_sources::select_ini(&assets, "SOV02SMD.INI")
            .unwrap()
            .ini
    });
    let (rules, _, _, _) = crate::rules::retail_ini_fixture::retail_rules_owner(&assets)
        .load_scenario(
            NativeScenarioRulesPrefix::Campaign(named.as_ref()),
            &map.ini,
        )
        .unwrap()
        .into_parts();
    let registry =
        TeamAiIniRegistry::load_retail(&assets, &map.ini, RulePolicy::stock_campaign()).unwrap();
    let roster =
        crate::map::houses::parse_house_roster(&map.ini, &rules.color_schemes, Some(&rules));
    let mut sim = Simulation::with_seed(0x6E9ACF);
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    sim.session
        .initialize_campaign_startup(1, 2, None, 0, CampaignCarryOver::CLEARED, None)
        .unwrap();
    crate::sim::scenario_bootstrap::initialize_map_roster_houses(
        &mut sim,
        &roster,
        &rules,
        Some(&map.ini),
    );
    crate::sim::scenario_bootstrap::initialize_campaign_current_house(
        &mut sim.session,
        &mut sim.houses,
        &map.ini,
    );
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    initialize_trigger_definitions(
        &sim.session,
        &mut sim.trigger_runtime,
        &map,
        &registry,
        None,
        None,
        None,
    );
    let mut placements: Vec<_> = map
        .entities
        .iter()
        .filter(|entity| {
            entity.trigger_tag.as_deref() == Some("07831C2C")
                && matches!(entity.type_id.as_str(), "BFRT" | "E1")
        })
        .cloned()
        .collect();
    assert_eq!(placements.len(), 4);
    for (index, entity) in placements.iter_mut().enumerate() {
        entity.cell_x = 10 + (index % 2) as u16;
        entity.cell_y = 10 + (index / 2) as u16;
    }
    assert_eq!(sim.spawn_from_map(&placements, Some(&rules)), 4);
    classify_map_triggers(
        &sim.interner,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.houses,
        &mut sim.trigger_runtime,
        &rules,
    );
    sim.session.publish_started();
    let members: Vec<_> = sim
        .entities()
        .values()
        .map(|entity| entity.stable_id())
        .collect();
    assert!(sim.discover_techno(
        members[0],
        sim.session.current_house().unwrap(),
        UninitContext::new(&rules),
    ));
    let types = ["098F40EC", "0990A93C"].map(|name| sim.interner.get(name).unwrap());
    let mut cameras = Vec::new();
    for _ in 0..100 {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        cameras.extend(output.trigger_effects.into_iter().filter(|effect| {
            matches!(
                effect,
                TriggerEffect::CameraAtCoord {
                    velocity: Some(4),
                    ..
                }
            )
        }));
        for id in types {
            if let Some(team) = sim.team_script_vm.first_team_of_type(id) {
                assert!(team.refusal().is_none(), "{:?}", team.refusal());
            }
        }
        if types.iter().all(|&id| {
            sim.team_script_vm
                .first_team_of_type(id)
                .is_some_and(|team| team.cursor() >= 1)
        }) {
            break;
        }
    }
    for id in types {
        assert!(
            sim.team_script_vm.first_team_of_type(id).is_some(),
            "stock discovery enables the timed CreateTeam action"
        );
    }
    assert_eq!(
        cameras.len(),
        2,
        "each formed team focuses once before Load14"
    );
    let teams = types.map(|id| sim.team_script_vm.first_team_of_type(id).unwrap().id());
    let bytes = GameSnapshot::save_validated(&sim, 0, 0, "sov02_camera_arena", 0);
    let mut sim = GameSnapshot::load_validated(&bytes, 0, 0, sim.session.map_name())
        .unwrap()
        .sim;
    sim.restore_after_snapshot_load().unwrap();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    for _ in 0..250 {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .unwrap();
        assert!(
            !output.trigger_effects.iter().any(|effect| matches!(
                effect,
                TriggerEffect::CameraAtCoord {
                    velocity: Some(4),
                    ..
                }
            )),
            "completed Script34 does not replay after loading"
        );
        if teams
            .iter()
            .all(|&id| sim.team_script_vm.team(id).unwrap().cursor() >= 3)
        {
            break;
        }
    }
    for team in teams {
        let state = sim.team_script_vm.team(team).unwrap();
        assert!(
            state.cursor() >= 3,
            "Load14 and Flash50 finish before Guard5"
        );
        assert!(state.refusal().is_none());
        let transport = state.members().next().unwrap();
        assert_eq!(
            sim.entities()
                .get(transport)
                .unwrap()
                .passenger_role()
                .cargo()
                .unwrap()
                .passengers()
                .len(),
            1
        );
        sim.destroy_team(team, &rules, &mut FrameEffects::default());
        assert!(sim.team_script_vm.team(team).is_none());
        assert!(
            sim.entities()
                .get(transport)
                .unwrap()
                .lifecycle
                .object_alive()
        );
    }
}

const RULES: &str = "\
[InfantryTypes]
0=E1
[VehicleTypes]
0=APC
[BuildingTypes]
0=GAPOWR
[E1]
Strength=125
Speed=4
Size=1
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[APC]
Strength=300
Speed=6
ROT=5
Passengers=2
SizeLimit=2
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[GAPOWR]
Strength=750
[Enter]
Recruitable=no
[Unload]
Recruitable=no
";

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    grid: PathGrid,
    owner: InternedId,
}

impl Fixture {

    fn new(script: &[(i32, i32)], returns: bool) -> Self {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &crate::sim::arena_fixture::clear_ground_ini(RULES),
            &IniFile::from_str("[GAPOWR]\nFoundation=2x2\n"),
        )
        .expect("transport action rules");
        let mut sim = Simulation::with_seed(0x6ED200);
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, false, 0, 10));
        let grid = crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let lines: String = script
            .iter()
            .enumerate()
            .map(|(line, (action, argument))| format!("{line}={action},{argument}\n"))
            .collect();
        let aimd = IniFile::from_str(&format!(
            "[TeamTypes]\n0=CARRY\n\
             [CARRY]\nScript=CARRY_S\nTaskForce=CARRY_TF\nTransportsReturnOnUnload={}\n\
             Autocreate=yes\nAreTeamMembersRecruitable=no\n\
             [ScriptTypes]\n0=CARRY_S\n[CARRY_S]\n{lines}\
             [TaskForces]\n0=CARRY_TF\n[CARRY_TF]\n0=1,APC\n1=2,E1\n",
            if returns { "yes" } else { "no" },
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &aimd,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        install_team_ai_registry(
            &mut sim.interner,
            &mut sim.team_script_vm,
            &mut sim.trigger_runtime,
            &registry,
            &rules,
        );
        Self {
            sim,
            rules,
            grid,
            owner,
        }
    }

    fn spawn(&mut self, name: &str, rx: u16, ry: u16) -> u64 {
        self.sim
            .spawn_object_at_height(name, "Russians", rx, ry, 0, 0, &self.rules)
            .unwrap_or_else(|| panic!("{name} spawns"))
    }

    fn team(&mut self, members: &[u64]) -> u64 {
        let candidates: Vec<TeamScriptMember> = members
            .iter()
            .map(|&entity_id| TeamScriptMember {
                entity_id,
                member_type: member_type_identity(
                    self.sim.substrate.entities.get(entity_id).unwrap(),
                ),
            })
            .collect();
        let team_type = self.sim.interner.intern("CARRY");
        self.sim
            .team_script_vm
            .create_team_from_type(self.owner, team_type, &candidates, 0)
    }

    fn load(&mut self, transport: u64, count: usize) -> Vec<u64> {
        (0..count)
            .map(|index| {
                let passenger = self.spawn("E1", 2 + index as u16, 2);
                assert_eq!(
                    self.sim.techno_limbo_with_rules(passenger, &self.rules),
                    ConcealOutcome::Concealed
                );
                let entity = self.sim.substrate.entities.get_mut(transport).unwrap();
                entity
                    .passenger_role_mut_for_test()
                    .cargo_mut()
                    .expect("transport cargo")
                    .board_forced_chain(&[(passenger, 1.0)]);
                self.sim
                    .substrate
                    .entities
                    .get_mut(passenger)
                    .unwrap()
                    .set_passenger_role_for_test(PassengerRole::inside_for_test(transport, false));
                passenger
            })
            .collect()
    }

    fn tick(&mut self) {
        let commands = self.sim.take_due_commands();
        self.sim
            .advance_tick(&commands, Some(&self.rules), Some(&self.grid), None, 33);
    }

    fn run_past(&mut self, team: u64, line: i32, frames: usize) {
        for _ in 0..frames {
            if self.cursor(team) > line {
                return;
            }
            self.tick();
        }
    }

    fn cursor(&self, team: u64) -> i32 {
        self.sim
            .team_script_vm
            .team(team)
            .map_or(i32::MIN, |team| team.cursor())
    }

    fn members(&self, team: u64) -> Vec<u64> {
        self.sim
            .team_script_vm
            .team(team)
            .map(|team| team.members().collect())
            .unwrap_or_default()
    }

    fn contact(&self, id: u64) -> Option<u64> {
        self.sim
            .substrate
            .entities
            .get(id)?
            .seldom
            .radio_contacts
            .slot(0)
    }

    fn cargo(&self, transport: u64) -> Vec<u64> {
        self.sim
            .substrate
            .entities
            .get(transport)
            .and_then(|entity| entity.passenger_role().cargo())
            .map(|cargo| cargo.passengers().to_vec())
            .unwrap_or_default()
    }

    fn entity(&self, id: u64) -> &GameEntity {
        self.sim.substrate.entities.get(id).unwrap()
    }
}

fn ordered(entity: &GameEntity) -> Option<MissionType> {
    let queued = entity.mission.queued();
    if queued == MissionId::NONE {
        entity.mission.current().known()
    } else {
        queued.known()
    }
}

#[test]
fn the_passengers_are_sent_aboard_one_per_update_and_leave_the_team() {
    let mut f = Fixture::new(&[(14, 0), (43, 0), (2, 0)], false);
    let apc = f.spawn("APC", 16, 10);
    let first = f.spawn("E1", 12, 10);
    let second = f.spawn("E1", 12, 12);
    assert!(crate::sim::passenger::can_enter_transport(
        f.sim.playfield_bounds(),
        &f.sim.substrate.occupancy,
        &f.sim.substrate.entities,
        &f.sim.interner,
        &f.sim.type_tech_levels,
        &f.sim.house_alliances,
        &f.sim.houses,
        f.sim.resolved_terrain.as_ref(),
        &f.sim.ares_tunnels,
        &f.rules,
        first,
        apc,
    ));
    let team = f.team(&[apc, first, second]);
    assert_eq!(f.members(team), [apc, first, second]);

    for _ in 0..5 {
        f.tick();
        if f.contact(first).is_some() {
            break;
        }
    }
    assert_eq!(f.contact(first), Some(apc));
    let entity = f.entity(first);
    assert_eq!(ordered(entity), Some(MissionType::Enter));
    assert_eq!(entity.navigation.nav_com(), Some(NavTargetRef::object(apc)));

    for _ in 0..5 {
        f.tick();
    }
    assert!(f.cargo(apc).is_empty(), "the first is still walking in");
    assert_eq!(f.contact(second), None);
    assert_ne!(
        ordered(f.entity(second)),
        Some(MissionType::Enter),
        "no one else is ordered while the transport holds a contact"
    );

    f.run_past(team, 1, 900);
    assert_eq!(f.cursor(team), 2, "actions 14 and 43 are finished");
    assert_eq!(f.members(team), [apc], "the passengers left the team");
    let mut aboard = f.cargo(apc);
    aboard.sort_unstable();
    assert_eq!(aboard, [first, second]);
    assert!(f.sim.team_script_vm.team(team).unwrap().refusal().is_none());
    assert_eq!(f.entity(apc).archive_target(), None);
}

#[test]
fn unloaded_passengers_rejoin_the_team() {
    let mut f = Fixture::new(&[(8, 0), (2, 0)], false);
    let apc = f.spawn("APC", 16, 10);
    let passengers = f.load(apc, 2);
    let team = f.team(&[apc]);
    f.run_past(team, 0, 600);
    assert_eq!(f.cursor(team), 1, "action 8 is finished");
    assert!(f.cargo(apc).is_empty());
    assert_eq!(f.members(team), [passengers[0], passengers[1], apc]);
    for &passenger in &passengers {
        assert!(!f.entity(passenger).lifecycle.in_limbo());
    }
}

fn retail_team_ai() -> Option<(RuleSet, Simulation)> {
    use crate::rules::retail_ini_fixture::retail_ini;
    let rules = crate::rules::retail_ini_fixture::retail_unlayered_rules()?;
    let aimd = retail_ini("aimd.ini").expect("retail AIMD");
    let registry = TeamAiIniRegistry::from_sources(
        &aimd,
        &IniFile::from_str(""),
        RulePolicy::stock_multiplayer(),
    );
    let mut sim = Simulation::new();
    intern_rule_type_ids(&mut sim.interner, &rules);
    sim.resolve_type_handles(&rules);
    install_team_ai_registry(
        &mut sim.interner,
        &mut sim.team_script_vm,
        &mut sim.trigger_runtime,
        &registry,
        &rules,
    );
    Some((rules, sim))
}

#[test]
fn the_retail_transport_scripts_run_ported_actions() {
    let Some((_, sim)) = retail_team_ai() else {
        return;
    };
    let vm = &sim.team_script_vm;
    for ares_way in [false, true] {
        let mut transport_teams = 0;
        let mut first_unported = std::collections::BTreeMap::new();
        for team_type in vm.team_types.values() {
            let actions = &vm.scripts[&team_type.script_id].actions;
            if actions.iter().any(|action| action.action_id == 14) {
                transport_teams += 1;
                assert!(
                    actions
                        .iter()
                        .all(|action| action_is_ported(action.action_id, ares_way))
                );
            }
            if let Some(action) = actions
                .iter()
                .find(|action| !action_is_ported(action.action_id, ares_way))
            {
                *first_unported.entry(action.action_id).or_insert(0) += 1;
            }
        }
        assert_eq!(vm.team_types.len(), 163);
        assert_eq!(transport_teams, 16);
        assert!(first_unported.is_empty(), "{first_unported:?}");
    }
}

#[test]
fn the_retail_deploy_teams_bring_members_action_9_deploys() {
    let Some((rules, sim)) = retail_team_ai() else {
        return;
    };
    let vm = &sim.team_script_vm;
    let mut teams: Vec<(&str, Vec<(&str, i32, bool, bool)>)> = vm
        .team_types
        .values()
        .filter(|team_type| {
            vm.scripts[&team_type.script_id]
                .actions
                .iter()
                .any(|action| action.action_id == 9)
        })
        .map(|team_type| {
            let members = vm.task_forces[&team_type.task_force_id]
                .entries
                .iter()
                .map(|entry| {
                    let name = sim.interner.resolve(entry.member_type.id);
                    let object = rules.object(name).expect("member type");
                    let yard = object
                        .deploys_into
                        .as_deref()
                        .and_then(|building| rules.object(building))
                        .is_some_and(|building| building.construction_yard);
                    (name, entry.count, yard, object.is_simple_deployer)
                })
                .collect();
            (sim.interner.resolve(team_type.id), members)
        })
        .collect();
    teams.sort();
    assert_eq!(
        teams,
        [
            ("043F29AC-G", vec![("AMCV", 1, true, false)]),
            ("043F83EC-G", vec![("SMCV", 1, true, false)]),
            ("043F89AC-G", vec![("PCV", 1, true, false)]),
            ("07C3092C-G", vec![("SCHP", 2, false, true)]),
            ("07C460CC-G", vec![("SCHP", 2, false, true)]),
        ]
    );
}

fn int(value: &serde_json::Value) -> i32 {
    i32::try_from(value.as_i64().unwrap()).unwrap()
}

fn flag(value: &serde_json::Value) -> bool {
    value.as_bool().unwrap()
}

fn point(value: &serde_json::Value) -> [i32; 3] {
    [int(&value[0]), int(&value[1]), int(&value[2])]
}

const ORACLE_RULES: &str = "\
[InfantryTypes]
0=I0
1=I2
2=ID
[VehicleTypes]
0=U0
1=U1
2=U2
3=U5
4=UN
5=UD
6=US
7=UDS
[AircraftTypes]
0=A0
1=A2
[BuildingTypes]
0=BD
[Clear]
Buildable=yes
[ID]
Strength=100
Speed=4
Deployer=yes
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[UD]
Strength=300
Speed=6
DeploysInto=BD
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[US]
Strength=300
Speed=6
IsSimpleDeployer=yes
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[UDS]
Strength=300
Speed=6
DeploysInto=BD
IsSimpleDeployer=yes
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[BD]
Strength=1000
[I0]
Strength=100
Speed=4
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[I2]
Strength=100
Speed=4
Passengers=2
Locomotor={4A582744-9839-11D1-B709-00A024DDAFD1}
[U0]
Strength=300
Speed=6
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[U1]
Strength=300
Speed=6
Passengers=1
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[U2]
Strength=300
Speed=6
Passengers=2
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[U5]
Strength=300
Speed=6
Passengers=5
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[UN]
Strength=300
Speed=6
Passengers=-1
Locomotor={4A582741-9839-11D1-B709-00A024DDAFD1}
[A0]
Strength=100
Speed=12
Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}
[A2]
Strength=100
Speed=12
Passengers=2
Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}
";

const ORACLE_ART: &str = "[BD]\nFoundation=2x1\n";

fn deploy_type(member: &serde_json::Value) -> &'static str {
    let class = member["class"].as_str().unwrap();
    match (class, flag(&member["deploys"]), flag(&member["simple"])) {
        ("unit", false, false) => "U0",
        ("unit", true, false) => "UD",
        ("unit", false, true) => "US",
        ("unit", true, true) => "UDS",
        ("infantry", ..) if flag(&member["deployer"]) => "ID",
        _ => oracle_type(class, 0),
    }
}

fn oracle_type(class: &str, passengers: i32) -> &'static str {
    match (class, passengers) {
        ("infantry", 0) => "I0",
        ("infantry", 2) => "I2",
        ("unit", 0) => "U0",
        ("unit", 1) => "U1",
        ("unit", 2) => "U2",
        ("unit", 5) => "U5",
        ("unit", -1) => "UN",
        ("aircraft", 0) => "A0",
        ("aircraft", 2) => "A2",
        other => panic!("no oracle type for {other:?}"),
    }
}

const ORACLE_ARCHIVE: crate::sim::combat::TargetKind = crate::sim::combat::TargetKind::Cell(3, 3);

struct OracleTeam {
    sim: Simulation,
    rules: RuleSet,
    team: u64,
    members: Vec<u64>,
    zone: u64,
}

impl OracleTeam {
    fn new(row: &serde_json::Value, action: i32) -> Self {
        let entries: String = row
            .get("entries")
            .and_then(serde_json::Value::as_array)
            .map(|entries| {
                entries
                    .iter()
                    .enumerate()
                    .map(|(slot, entry)| {
                        let name = oracle_type(entry[0].as_str().unwrap(), int(&entry[1]));
                        format!("{slot}=1,{name}\n")
                    })
                    .collect()
            })
            .unwrap_or_default();
        let returns = row.get("returns").is_some_and(flag);
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(ORACLE_RULES),
            &IniFile::from_str(ORACLE_ART),
        )
        .expect("oracle rules");
        if let Some(stray) = row.get("stray") {
            rules.general.stray = int(stray);
        }
        let mut sim = Simulation::with_seed(0x6EF110);
        let owner = sim.interner.intern("Russians");
        sim.houses
            .register(HouseState::new(owner, 1, None, false, 0, 10));
        crate::sim::arena_fixture::flat_arena(&mut sim, &rules);
        let aimd = IniFile::from_str(&format!(
            "[TeamTypes]\n0=ROW\n\
             [ROW]\nScript=ROW_S\nTaskForce=ROW_TF\nTransportsReturnOnUnload={}\n\
             [ScriptTypes]\n0=ROW_S\n[ROW_S]\n0={action},0\n\
             [TaskForces]\n0=ROW_TF\n[ROW_TF]\n{entries}",
            if returns { "yes" } else { "no" },
        ));
        let registry = TeamAiIniRegistry::from_sources(
            &aimd,
            &IniFile::from_str(""),
            RulePolicy::stock_multiplayer(),
        );
        intern_rule_type_ids(&mut sim.interner, &rules);
        sim.resolve_type_handles(&rules);
        install_team_ai_registry(
            &mut sim.interner,
            &mut sim.team_script_vm,
            &mut sim.trigger_runtime,
            &registry,
            &rules,
        );
        let deploy = action == 9;
        let place = |sim: &mut Simulation, name: &str, slot: u16, [x, y, z]: [i32; 3]| {
            let (rx, ry) = if deploy {
                ((x / 256) as u16, (y / 256) as u16)
            } else {
                (1 + 2 * slot, 30)
            };
            let id = sim
                .spawn_object_at_height(name, "Russians", rx, ry, 0, 0, &rules)
                .unwrap_or_else(|| panic!("{name} spawns"));
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity
                .position
                .put_location(crate::sim::components::DriveCoord { x, y, z });
            id
        };
        let zone = place(
            &mut sim,
            "I0",
            15,
            row.get("zone").map_or([0x80, 0x80, 0], point),
        );
        assert_eq!(
            sim.substrate.entities.get(zone).unwrap().category(),
            EntityCategory::Infantry,
            "the radio rows' contact is an infantryman"
        );
        let mut members = Vec::new();
        for (slot, member) in row["members"].as_array().unwrap().iter().enumerate() {
            let passengers = int(&member["passengers"]);
            let name = if deploy {
                deploy_type(member)
            } else {
                oracle_type(member["class"].as_str().unwrap(), passengers)
            };
            let [x, y, z] = point(&member["xyz"]);
            let id = place(&mut sim, name, slot as u16, [x, y, z]);
            if deploy && flag(&member["deploys"]) && !flag(&member["can_place"]) {
                sim.spawn_object(
                    "BD",
                    "Russians",
                    (x / 256 + 1) as u16,
                    (y / 256) as u16,
                    0,
                    &rules,
                )
                .expect("the blocking building spawns");
            }
            if flag(&member["on_building"]) {
                sim.substrate.occupancy.add(
                    (x / 256) as u16,
                    (y / 256) as u16,
                    u64::MAX - slot as u64,
                    MovementLayer::Ground,
                    None,
                    crate::sim::occupancy::CellListInsertion::AppendBuilding,
                );
            }
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            entity
                .lifecycle
                .set_object_alive_for_test(flag(&member["active"]));
            entity.health.set_for_test(int(&member["health"]));
            entity
                .lifecycle
                .set_in_limbo_for_test(flag(&member["limbo"]));
            let count = usize::try_from(int(&member["count"])).unwrap();
            if count > 0 {
                let mut cargo = crate::sim::passenger::PassengerCargo::new(
                    u32::try_from(passengers.max(0)).unwrap(),
                    0.0,
                );
                cargo.set_passengers_for_test(vec![u64::MAX; count]);
                cargo.set_passenger_sizes_for_test(vec![1.0; count]);
                entity.set_passenger_role_for_test(PassengerRole::transport(cargo));
            }
            entity
                .navigation
                .set_nav_com_for_test(flag(&member["nav"]).then(|| NavTargetRef::cell(1, 1)));
            entity
                .mission
                .set_current_for_test(MissionId::from_raw(int(&member["mission"])), 0);
            if flag(&member["radio"]) {
                entity.seldom.radio_contacts.insert(zone);
            }
            entity.set_archive_target(flag(&member["archive"]).then_some(ORACLE_ARCHIVE));
            entity
                .attack_target
                .set_for_test(Some(crate::sim::combat::TargetKind::Cell(2, 2)));
            members.push(id);
        }
        let script = sim.interner.intern("ROW_S");
        let team = sim
            .team_script_vm
            .create_team(owner, script, members.clone(), 0);
        let team_type = sim.interner.intern("ROW");
        let task_force = sim.interner.intern("ROW_TF");
        let state = sim.team_script_vm.teams.get_mut(&team).unwrap();
        state.team_type_id = Some(team_type);
        state.task_force_id = Some(task_force);
        state.zone = Some(TeamTarget::Object(zone));
        for (record, member) in state
            .members
            .iter_mut()
            .zip(row["members"].as_array().unwrap())
        {
            record.initiated = flag(&member["initiated"]);
        }
        Self {
            sim,
            rules,
            team,
            members,
            zone,
        }
    }

    fn finished(&self) -> bool {
        self.sim.team_script_vm.teams[&self.team].advance_pending
    }

    fn check(&self, row: &serde_json::Value, case: usize, loading: bool) {
        let state = &self.sim.team_script_vm.teams[&self.team];
        assert_eq!(
            self.finished(),
            int(&row["finished"]) != 0,
            "case {case}: finished"
        );
        let count = self.members.len();
        let (mut mission, mut destination, mut removed) =
            (vec![None; count], vec![None; count], vec![false; count]);
        let (mut untargeted, mut commenced) = (vec![false; count], vec![false; count]);
        let mut cells = Vec::new();
        let slot = |value: &serde_json::Value| usize::try_from(value.as_u64().unwrap()).unwrap();
        for event in row["events"].as_array().unwrap() {
            match event[0].as_str().unwrap() {
                "queue_mission" => mission[slot(&event[1])] = Some(int(&event[2])),
                "assign_destination" => destination[slot(&event[1])] = Some(event[2].clone()),
                "remove_member" => removed[slot(&event[1])] = true,
                "set_target" => {
                    assert_eq!(int(&event[2]), 0, "case {case}: only Assign_Target(NULL)");
                    untargeted[slot(&event[1])] = true;
                }
                "commence" => commenced[slot(&event[1])] = true,
                "cell_at" => cells.push(point(&event[1])),
                _ => {}
            }
        }
        let initiated = |index: usize| int(&row["initiated"][index]) != 0;
        let remaining: Vec<usize> = (0..count).filter(|&index| !removed[index]).collect();
        let head_initiated =
            remaining.len() < count && !remaining.iter().any(|&index| initiated(index));
        for (index, &id) in self.members.iter().enumerate() {
            let member = &row["members"][index];
            let at = format!("case {case} member {index}");
            let entity = self.sim.substrate.entities.get(id).unwrap();
            let record = state.members.iter().find(|record| record.id == id);
            assert_eq!(record.is_none(), removed[index], "{at}: removed");
            if let Some(record) = record {
                assert_eq!(
                    record.initiated,
                    initiated(index) || (head_initiated && remaining.first() == Some(&index)),
                    "{at}: +0x689"
                );
            }
            let skip_orders = removed[index]
                && matches!(
                    entity.category(),
                    EntityCategory::Infantry | EntityCategory::Aircraft
                );

            let had_contact = flag(&member["radio"]);
            let sent_to_member = destination[index]
                .as_ref()
                .and_then(serde_json::Value::as_u64)
                .is_some();
            let breaks = had_contact
                && member["class"] == "unit"
                && int(&member["passengers"]) > 0
                && sent_to_member;
            assert!(
                entity
                    .seldom
                    .radio_contacts
                    .iter_live()
                    .all(|contact| contact == self.zone),
                "{at}: the zone's infantryman is the only contact"
            );
            assert_eq!(
                entity.seldom.radio_contacts.contains(self.zone),
                had_contact && !breaks,
                "{at}: contact with the zone"
            );

            let pending_entry = if member["class"] == "unit"
                && entity.seldom.radio_contacts.is_empty()
                && mission[index] == Some(MissionType::Enter as i32)
            {
                destination[index]
                    .as_ref()
                    .and_then(serde_json::Value::as_u64)
                    .map(|target| target as usize)
                    .filter(|&target| row["members"][target]["class"] == "unit")
                    .map(|target| self.members[target])
            } else {
                None
            };
            if !skip_orders {
                let nav = match &destination[index] {
                    None => flag(&member["nav"]).then(|| NavTargetRef::cell(1, 1)),
                    Some(serde_json::Value::Null) => None,
                    Some(serde_json::Value::String(target)) if target == "zone" => {
                        Some(NavTargetRef::object(self.zone))
                    }
                    Some(serde_json::Value::String(target)) if target == "cell" => {
                        Some(NavTargetRef::cell(3, 3))
                    }
                    Some(target) => Some(NavTargetRef::object(self.members[slot(target)])),
                };
                assert_eq!(entity.pending_entry(), pending_entry, "{at}: pending entry");
                assert_eq!(
                    entity.navigation.nav_com(),
                    nav.filter(|_| pending_entry.is_none()),
                    "{at}: NavCom"
                );
                assert_eq!(
                    entity.attack_target.target(),
                    (!untargeted[index]).then_some(crate::sim::combat::TargetKind::Cell(2, 2)),
                    "{at}: target"
                );

                if commenced[index] {
                    assert_eq!(
                        (entity.mission.current(), entity.mission.queued()),
                        (
                            MissionId::from_raw(mission[index].unwrap()),
                            MissionId::NONE
                        ),
                        "{at}: commenced"
                    );
                }
                match mission[index] {
                    Some(mission) => assert_eq!(
                        ordered(entity),
                        MissionId::from_raw(mission).known(),
                        "{at}: mission"
                    ),
                    None if !removed[index] => {
                        assert_eq!(entity.mission.queued(), MissionId::NONE, "{at}: no order")
                    }
                    None => {}
                }
            }
            let [x, y, z] = point(&member["xyz"]);
            let archive = row["archive"][index]
                .as_str()
                .filter(|_| pending_entry.is_none())
                .map(|_| {
                    if loading && cells.contains(&[x, y, z]) {
                        crate::sim::combat::TargetKind::Cell((x / 256) as u16, (y / 256) as u16)
                    } else {
                        ORACLE_ARCHIVE
                    }
                });
            assert_eq!(entity.archive_target(), archive, "{at}: archive");
        }
    }
}
