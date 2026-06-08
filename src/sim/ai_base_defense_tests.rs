use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::ai_buildable::country_bit;
use crate::sim::base_plan::BasePlanNode;
use crate::sim::house_state::{HouseDifficulty, HouseState};
use serde_json::Value;

fn int(value: &Value) -> i64 {
    value.as_i64().unwrap()
}

fn ints(value: &Value) -> Vec<i32> {
    value
        .as_array()
        .unwrap()
        .iter()
        .map(|value| int(value) as i32)
        .collect()
}

fn cell(value: &Value) -> (i16, i16) {
    (int(&value[0]) as i16, int(&value[1]) as i16)
}

fn rect(value: &Value) -> (i32, i32, i32, i32) {
    let parts = ints(value);
    (parts[0], parts[1], parts[2], parts[3])
}

fn grid_with(bounds: (i32, i32, i32, i32), cells: &[i32]) -> CoverageGrid {
    let mut grid = CoverageGrid::new(bounds);
    grid.cells_mut().copy_from_slice(cells);
    grid
}

struct Draws<'a> {
    label: &'a str,
    draws: Vec<Vec<i32>>,
    next: usize,
}

impl<'a> Draws<'a> {
    fn new(label: &'a str, draws: Vec<Vec<i32>>) -> Self {
        Self {
            label,
            draws,
            next: 0,
        }
    }

    fn draw(&mut self, low: i32, high: i32) -> i32 {
        let Some(draw) = self.draws.get(self.next) else {
            panic!("{}: native made no draw {}", self.label, self.next);
        };
        assert_eq!([low, high], draw[..2], "{}: draw {}", self.label, self.next);
        self.next += 1;
        draw[2]
    }

    fn finish(&self) {
        assert_eq!(
            self.next,
            self.draws.len(),
            "{}: native drew more",
            self.label
        );
    }
}

fn force_values(values: &Value) -> ForceValues {
    let [infantry, vehicles, air] = ints(values)[..] else {
        panic!("three values");
    };
    ForceValues {
        infantry,
        vehicles,
        air,
    }
}

type DefenseTypeRow = (
    &'static str,
    [i32; 3],
    bool,
    &'static str,
    i32,
    &'static str,
);

const DEFENSE_TYPES: [DefenseTypeRow; 14] = [
    ("YARD", [0, 0, 0], false, "C3", 1, ""),
    ("POWR", [0, 0, 0], false, "C3", 1, ""),
    ("TECH", [0, 0, 0], false, "C3", 1, ""),
    ("WALLT", [0, 0, 0], false, "C3", 1, ""),
    ("PILL", [0, 10, 25], true, "C3", 1, "POWR"),
    ("SAM", [25, 0, 0], true, "C3", 1, "POWR"),
    ("TESL", [0, 25, 25], true, "C3", 3, "TECH"),
    ("GGUN", [25, 10, 25], true, "C3", 1, ""),
    ("FORN", [25, 25, 25], true, "C1", 1, ""),
    ("HITK", [0, 25, 0], true, "C3", 11, ""),
    ("BUNK", [0, 25, 10], true, "C3", 1, "POWER"),
    ("NEGA", [-5, 30, 0], true, "C3", 1, ""),
    ("WALLD", [40, 40, 40], false, "C3", 1, ""),
    ("TECHD", [0, 0, 0], true, "C3", 1, ""),
];

const DEFENSE_AI: &str = "AlliedBaseDefenses=PILL,SAM,TESL,GGUN,FORN,HITK,BUNK,NEGA\n\
    SovietBaseDefenses=BUNK,PILL,SAM,PILL\nThirdBaseDefenses=GGUN\n\
    BuildPower=POWR\nBuildRefinery=YARD\nBuildBarracks=YARD\nBuildWeapons=YARD\n\
    BuildRadar=TECH\nBuildTech=TECH\n";

const DEFENSE_COUNTRIES: &str = "[Countries]\n0=C0\n1=C1\n2=C2\n3=C3\n\
    [C0]\nParentCountry=C0\n[C1]\nParentCountry=C1\n\
    [C2]\nParentCountry=C2\n[C3]\nParentCountry=C3\n";

fn defense_building_types() -> String {
    let mut text = String::from("[BuildingTypes]\n");
    for (index, (name, ..)) in DEFENSE_TYPES.iter().enumerate() {
        text += &format!("{index}={name}\n");
    }
    for (name, [air, armor, infantry], defense, owner, tech, prerequisite) in DEFENSE_TYPES {
        text += &format!(
            "[{name}]\nStrength=500\nAntiAirValue={air}\nAntiArmorValue={armor}\n\
             AntiInfantryValue={infantry}\nIsBaseDefense={defense}\nOwner={owner}\nTechLevel={tech}\n"
        );
        if !prerequisite.is_empty() {
            text += &format!("Prerequisite={prerequisite}\n");
        }
    }
    text
}

fn defense_rules(wall_tower: Option<&str>) -> RuleSet {
    let mut text = String::from("[General]\n");
    if let Some(wall_tower) = wall_tower {
        text += &format!("WallTower={wall_tower}\n");
    }

    if crate::rules::ares_switch::ares_way() {
        text += "PrerequisitePower=POWR\n";
    }
    text += &format!(
        "[AI]\n{DEFENSE_AI}{DEFENSE_COUNTRIES}[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n{}",
        defense_building_types()
    );
    RuleSet::from_ini(&IniFile::from_str(&text)).unwrap()
}

fn node(value: &Value) -> BasePlanNode {
    BasePlanNode {
        type_or_control: int(&value[0]) as i32,
        packed_cell: pack_base_plan_cell(int(&value[1]) as i32, int(&value[2]) as i32),
        filled: false,
        retry_count: 0,
    }
}

fn check_choice(row: &Value, choice: &DefenseChoice, nodes: Vec<BasePlanNode>) -> bool {
    let mut plan = crate::sim::base_plan::BasePlanState::default();
    plan.set_nodes_for_test(nodes);
    let label = row["label"].as_str().unwrap();
    let events = row["events"].as_array().unwrap();
    let draw_events = events
        .iter()
        .filter(|event| event[0] == "draw")
        .map(|event| {
            event.as_array().unwrap()[1..]
                .iter()
                .map(|v| int(v) as i32)
                .collect()
        })
        .collect();
    let mut draws = Draws::new(label, draw_events);
    let pick = choice.pick(|low, high| draws.draw(low, high));
    draws.finish();
    let site_calls: Vec<&Value> = events.iter().filter(|event| event[0] == "site").collect();
    let index = int(&row["index"]) as usize;
    let placed = match pick {
        None => {
            assert!(site_calls.is_empty(), "{label}: native searched a site");
            false
        }
        Some(pick) => {
            let [call] = site_calls[..] else {
                panic!("{label}: native made {} site calls", site_calls.len());
            };
            assert_eq!(
                (
                    i64::from(pick.place.base_plan_type_index),
                    int(&call[2]),
                    i64::from(pick.argument)
                ),
                (int(&call[1]), 0x0050_5FD0, int(&call[3])),
                "{label}: site search"
            );
            assert_eq!(
                pick.grid.cells(),
                ints(&call[4]).as_slice(),
                "{label}: grid"
            );
            let site = cell(&row["site"]);
            if site == (0, 0) {
                false
            } else {
                plan.place_defense(
                    index,
                    pick.defense.base_plan_type_index,
                    pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
                );
                true
            }
        }
    };
    assert_eq!(i64::from(placed), int(&row["result"]), "{label}");
    let after: Vec<BasePlanNode> = row["nodes_after"]
        .as_array()
        .unwrap()
        .iter()
        .map(node)
        .collect();
    assert_eq!(plan.nodes(), after.as_slice(), "{label}");
    assert_eq!(int(&row["grid_after"]), 0, "{label}");
    placed
}

fn row_nodes(row: &Value) -> Vec<BasePlanNode> {
    row["nodes"].as_array().unwrap().iter().map(node).collect()
}
