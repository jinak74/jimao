use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use serde::Deserialize;
use serde_json::Value;

use super::SidebarTab;
use super::cameo_order::{
    Cameo, CameoId, CameoKey, CameoRequestState, CameoStrips, pending_production_affordability,
    pending_production_prediction_rate, pending_production_smoothed_stage,
};
use crate::rules::ini_parser::IniFile;
use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};
use crate::rules::ruleset::{HouseCostFactors, RuleSet};
use crate::sim::intern::StringInterner;
use crate::util::native_x87::NativeF32Bits;

impl CameoStrips {

    pub(crate) fn reconcile_fixture(
        &mut self,
        candidates: &[Cameo],
        rows: usize,
        recheck: bool,
        ares: bool,
    ) -> super::cameo_order::CameoReconcile {
        let additions: Vec<_> = candidates
            .iter()
            .filter_map(|item| match item.id {
                CameoId::Object(id) if item.available => Some(id),
                _ => None,
            })
            .collect();
        self.reconcile(candidates, rows, recheck, &additions, ares)
    }
}

fn pending_e2(state: &Value) -> &Value {
    state["entries"]
        .as_array()
        .unwrap()
        .iter()
        .find(|entry| entry["name"] == "E2")
        .unwrap()
}

fn pending_clock_strip() -> (CameoStrips, CameoId) {
    let mut interner = StringInterner::new();
    let id = CameoId::Object(interner.intern("E2"));
    let mut strips = CameoStrips::default();
    strips.insert(
        &Cameo {
            id,
            tab: SidebarTab::Infantry,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: "E2".into(),
            },
        },
        false,
    );
    (strips, id)
}

fn assert_pending_clock(strips: &CameoStrips, id: CameoId, native: &Value, context: &Value) {
    let state = match native["request_state"].as_u64().unwrap() {
        0 => None,
        1 => Some(CameoRequestState::Started),
        2 => Some(CameoRequestState::Held),
        _ => panic!("selected original request domain: {context}"),
    };
    assert_eq!(strips.request_state(id), state, "{context}");
    if state.is_some() {
        let clock = strips.request_clock(id).unwrap();
        assert_eq!(
            clock.value(),
            native["predicted_stage"].as_i64().unwrap() as i32,
            "{context}"
        );
        assert_eq!(
            clock.rate(),
            native["predicted_rate"].as_i64().unwrap() as i32,
            "{context}"
        );
        assert_eq!(
            clock.timer().start_frame(),
            native["prediction_timer"]["start"].as_i64().unwrap() as i32,
            "{context}"
        );
        assert_eq!(
            clock.timer().duration(),
            native["prediction_timer"]["duration"].as_i64().unwrap() as i32,
            "{context}"
        );
    }
}

#[derive(Deserialize)]
struct NativeType {
    id: String,
    kind: i32,
    side: i32,
    tech_level: i32,
    cost: i32,
    ui_name: String,
    considered_aircraft: bool,
    naval: bool,
    build_cat: i32,
    recharge_frames: i32,
    free_unit: Option<String>,
}

struct Fixture {
    types: Vec<NativeType>,
    rules: RuleSet,
    interner: StringInterner,
    side: i32,
    factors: HouseCostFactors,
}

fn factor_bits(values: &Value) -> [NativeF32Bits; 5] {
    let values = values.as_array().unwrap();
    assert_eq!(values.len(), 5);
    std::array::from_fn(|slot| {
        NativeF32Bits::from_bits((values[slot].as_f64().unwrap() as f32).to_bits())
    })
}

impl Fixture {
    fn new(context: &Value) -> Self {
        let types: Vec<NativeType> = serde_json::from_value(context["types"].clone()).unwrap();

        let mut ini = String::from("[General]\nSeparateAircraft=yes\n");
        for (kind, section) in [
            (7, "BuildingTypes"),
            (16, "InfantryTypes"),
            (40, "VehicleTypes"),
            (3, "AircraftTypes"),
        ] {
            writeln!(ini, "[{section}]").unwrap();
            for (index, item) in types.iter().filter(|item| item.kind == kind).enumerate() {
                writeln!(ini, "{index}={}", item.id).unwrap();
            }
        }
        for item in types
            .iter()
            .filter(|item| !matches!(item.kind, 31 | 32 | 57))
        {
            writeln!(ini, "[{}]\nCost={}", item.id, item.cost).unwrap();
            if item.build_cat == 5 {
                writeln!(ini, "BuildCat=Combat").unwrap();
            }
            if let Some(free) = &item.free_unit {
                writeln!(ini, "FreeUnit={free}").unwrap();
            }
        }
        let mut interner = StringInterner::new();
        for item in &types {
            interner.intern(&item.id);
        }
        Self {
            types,
            rules: RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap(),
            interner,
            side: context["current_side"].as_i64().unwrap() as i32,
            factors: HouseCostFactors {
                country: context
                    .get("country")
                    .map_or([NativeF32Bits::ONE; 5], factor_bits),
                factory_plant: context
                    .get("plant")
                    .map_or([NativeF32Bits::ONE; 5], factor_bits),
            },
        }
    }

    fn candidates(&self) -> Vec<Cameo> {
        self.types
            .iter()
            .map(|item| {
                let id = self.interner.get(&item.id).unwrap();
                if matches!(item.kind, 31 | 32 | 57) {
                    Cameo {
                        id: CameoId::SuperWeapon(id),
                        tab: SidebarTab::Defense,
                        available: true,
                        key: CameoKey::SuperWeapon {
                            recharge_frames: item.recharge_frames,
                            name: item.ui_name.clone(),
                        },
                    }
                } else {
                    let vehicle = matches!(item.kind, 3 | 40);
                    Cameo {
                        id: CameoId::Object(id),
                        tab: match item.kind {
                            7 if item.build_cat == 5 => SidebarTab::Defense,
                            7 => SidebarTab::Building,
                            16 => SidebarTab::Infantry,
                            3 | 40 => SidebarTab::Vehicle,
                            kind => panic!("uncovered native kind {kind}"),
                        },
                        available: true,
                        key: CameoKey::Techno {
                            own_side: item.side == self.side,
                            considered_aircraft: vehicle && item.considered_aircraft,
                            naval: vehicle && item.naval,
                            tech_level: item.tech_level,
                            cost: self
                                .rules
                                .cost_of(self.rules.object(&item.id).unwrap(), Some(&self.factors)),
                            name: item.ui_name.clone(),
                        },
                    }
                }
            })
            .collect()
    }

    fn name(&self, id: CameoId) -> &str {
        match id {
            CameoId::Object(id) | CameoId::SuperWeapon(id) => self.interner.resolve(id),
        }
    }

    fn assert_order(&self, strips: &CameoStrips, expected: &Value, label: &str) {
        for tab in SidebarTab::all() {
            let actual: Vec<_> = strips
                .items(tab)
                .iter()
                .map(|item| self.name(item.id))
                .collect();
            assert_eq!(
                serde_json::json!(actual),
                expected[tab.tab_index()],
                "{label}, {tab:?}"
            );
        }
    }

    fn assert_costs(&self, expected: &Value) {
        for (name, value) in expected.as_object().unwrap() {
            assert_eq!(
                self.rules
                    .cost_of(self.rules.object(name).unwrap(), Some(&self.factors)),
                value.as_i64().unwrap() as i32,
                "original Cost_Of for {name} with {:?}",
                self.factors,
            );
        }
    }

    fn assert_comparisons(&self, cases: &Value) {
        let candidates = self.candidates();
        let by_name: HashMap<_, _> = candidates
            .iter()
            .map(|item| (self.name(item.id), &item.key))
            .collect();
        for case in cases.as_array().unwrap() {
            let left = case["left"].as_str().unwrap();
            let right = case["right"].as_str().unwrap();
            assert_eq!(
                by_name[left].inserts_before(by_name[right]),
                case["before_or_equal"].as_bool().unwrap(),
                "original CompareItems: {left} versus {right}",
            );
        }
    }
}

fn replay_history(context: &Value) {
    let mut fixture = Fixture::new(context);
    let mut candidates = fixture.candidates();
    let mut strips = CameoStrips::default();
    let mut unavailable = HashSet::new();
    if let Some(costs) = context.get("initial_native_costs") {
        fixture.assert_costs(costs);
    }
    if let Some(initial) = context["initial_adds"].as_array() {
        for name in initial {
            let item = candidates
                .iter()
                .find(|item| fixture.name(item.id) == name.as_str().unwrap())
                .unwrap();
            assert!(strips.insert(item, false));
        }
        fixture.assert_order(
            &strips,
            &context["initial_order"],
            "initial capacity admissions",
        );
    }
    for (index, step) in context["steps"].as_array().unwrap().iter().enumerate() {
        let action = step["action"].as_str().unwrap();
        let label = format!("{} step {index}: {action}", context["id"]);
        match action {
            "add" => {
                let name = step["id"].as_str().unwrap();
                let item = candidates
                    .iter()
                    .find(|item| fixture.name(item.id) == name)
                    .unwrap();
                assert_eq!(
                    strips.insert(item, false),
                    step["accepted"].as_bool().unwrap(),
                    "{label}, {name}"
                );
            }
            "plant_factors" => {
                fixture.factors.factory_plant = factor_bits(&step["values"]);
                fixture.assert_costs(&step["native_costs"]);
                candidates = fixture.candidates();
                strips.refresh_keys(&candidates);
            }
            "factory_available" | "can_build" | "super_granted" => {
                let name = step["id"].as_str().unwrap();
                let id = candidates
                    .iter()
                    .find(|item| fixture.name(item.id) == name)
                    .unwrap()
                    .id;
                let available = step["value"]
                    .as_bool()
                    .unwrap_or_else(|| step["value"].as_i64().unwrap() != 0);
                if available {
                    unavailable.remove(&id);
                } else {
                    unavailable.insert(id);
                }
            }
            "recalculate" => {
                let tab = step["tab"].as_u64().unwrap() as usize;
                strips.retain(
                    3,
                    |id| {
                        let item = candidates.iter().find(|item| item.id == id).unwrap();
                        item.tab.tab_index() != tab || !unavailable.contains(&id)
                    },
                    false,
                );
            }
            "init_clear" => strips = CameoStrips::default(),
            other => panic!("uncovered native history action {other}"),
        }
        if let Some(order) = step.get("order") {
            fixture.assert_order(&strips, order, &label);
        }
    }
}

#[test]
fn native_tab_transitions_follow_add_cameo_and_recalculate() {
    let mut interner = StringInterner::new();
    let unit = interner.intern("TABVEHICLE");
    let building = interner.intern("TABSTRUCTURE");
    let cameo = |id, tab| Cameo {
        id: CameoId::Object(id),
        tab,
        available: true,
        key: CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost: 100,
            name: "Test Type".to_string(),
        },
    };

    let mut strips = CameoStrips::default();
    let first = strips.reconcile_fixture(&[cameo(unit, SidebarTab::Vehicle)], 3, true, false);
    assert_eq!(
        first.transitions().tab_button_disabled(SidebarTab::Vehicle),
        Some(false)
    );
    assert_eq!(
        first.transitions().active_tab_destination(),
        Some(SidebarTab::Vehicle)
    );

    let populated = [
        cameo(unit, SidebarTab::Vehicle),
        cameo(building, SidebarTab::Building),
    ];
    let second = strips.reconcile_fixture(&populated, 3, true, false);
    assert_eq!(
        second
            .transitions()
            .tab_button_disabled(SidebarTab::Building),
        Some(false)
    );
    assert_eq!(second.transitions().active_tab_destination(), None);

    let mut pruned = populated;
    pruned[0].available = false;
    let third = strips.reconcile_fixture(&pruned, 3, true, false);
    assert_eq!(
        third.transitions().tab_button_disabled(SidebarTab::Vehicle),
        Some(true)
    );
    assert_eq!(
        third
            .transitions()
            .tab_button_disabled(SidebarTab::Building),
        None
    );
    assert_eq!(
        third.transitions().active_tab_destination(),
        Some(SidebarTab::Building)
    );
    assert_eq!(strips.first_populated_tab(), Some(SidebarTab::Building));

    let fourth = strips.reconcile_fixture(&[cameo(building, SidebarTab::Building)], 3, true, false);
    assert_eq!(
        fourth
            .transitions()
            .tab_button_disabled(SidebarTab::Vehicle),
        None
    );
    assert_eq!(fourth.transitions().active_tab_destination(), None);
}

fn eleven_vehicle_strips() -> CameoStrips {
    let mut interner = StringInterner::new();
    let entries = (0..11)
        .map(|i| Cameo {
            id: CameoId::Object(interner.intern(&format!("U{i}"))),
            tab: SidebarTab::Vehicle,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100,
                name: format!("U{i}"),
            },
        })
        .collect();
    CameoStrips::from_retained([vec![], vec![], vec![], entries], [0; 4])
}

#[test]
fn scroll_arrows_queue_a_page_and_roll_one_row_per_visit() {

    let mut strips = eleven_vehicle_strips();
    let tab = SidebarTab::Vehicle;

    assert!(
        !strips.queue_scroll(tab, false, 4, 4),
        "R-UP at the top scolds"
    );
    assert!(strips.queue_scroll(tab, true, 4, 4));
    let mut rows = Vec::new();
    for _ in 0..4 {
        strips.step_pending_scroll(4);
        rows.push(strips.scroll_row(tab));
    }
    assert_eq!(rows, [1, 2, 2, 2], "one row per visit, stopping at the end");
    assert!(
        !strips.has_pending_scroll(),
        "the blocked remainder is dropped"
    );
    assert!(
        !strips.queue_scroll(tab, true, 4, 4),
        "R-DN at the end scolds"
    );
    assert!(strips.queue_scroll(tab, false, 4, 4));
    strips.step_pending_scroll(4);
    assert_eq!(strips.scroll_row(tab), 1);
}

#[test]
fn scroll_commands_queue_one_row_each_until_the_next_visit() {

    let mut strips = eleven_vehicle_strips();
    let tab = SidebarTab::Vehicle;
    for _ in 0..3 {
        assert!(strips.queue_scroll(tab, true, 4, 1));
    }
    assert_eq!(strips.scroll_row(tab), 0, "StripClass::AI moves the strip");
    let mut rows = Vec::new();
    for _ in 0..3 {
        strips.step_pending_scroll(4);
        rows.push(strips.scroll_row(tab));
    }
    assert_eq!(rows, [1, 2, 2], "the row past the end is dropped");
    assert!(!strips.has_pending_scroll());
}

#[test]
fn the_observers_arrows_move_one_house_of_two_rows() {

    let mut strips = CameoStrips::default();
    strips.set_observer_entries(Some(5));
    let tab = SidebarTab::Building;
    assert!(
        strips.queue_scroll(tab, true, 6, 6),
        "one House is left below"
    );
    strips.step_pending_scroll(6);
    assert_eq!(strips.scroll_row(tab), 1, "a page moves one House");
    assert!(strips.queue_scroll(tab, true, 6, 6));
    strips.step_pending_scroll(6);
    assert_eq!(strips.scroll_row(tab), 2);
    assert!(
        !strips.queue_scroll(tab, true, 6, 6),
        "the last House shows"
    );

    assert!(strips.queue_scroll(tab, false, 10, 1));
    strips.step_pending_scroll(10);
    assert_eq!(strips.scroll_row(tab), 2);
    assert!(!strips.has_pending_scroll());
}

#[test]
fn an_ares_strip_admits_and_flashes_entries_past_the_native_limit() {
    let mut interner = StringInterner::new();
    let ids: Vec<_> = (0..120)
        .map(|index| interner.intern(&format!("CAMEO{index}")))
        .collect();
    let cameo = |id| Cameo {
        id: CameoId::Object(id),
        tab: SidebarTab::Vehicle,
        available: true,
        key: CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost: 100,
            name: "Test Type".to_string(),
        },
    };
    let mut strips = CameoStrips::default();
    for id in &ids {
        assert!(strips.insert(&cameo(*id), true));
    }
    assert!(
        !strips.insert(&cameo(ids[0]), true),
        "an identity enters once"
    );
    assert_eq!(strips.items(SidebarTab::Vehicle).len(), ids.len());

    let index_of = |id: CameoId| match id {
        CameoId::Object(id) => ids.iter().position(|known| *known == id).map(|i| i as i32),
        CameoId::SuperWeapon(_) => None,
    };
    strips.flash_type_index(SidebarTab::Vehicle, 119, 30, 1000, index_of, true);
    let (deadlines, _) = strips.saved_flash();
    let at = strips
        .items(SidebarTab::Vehicle)
        .iter()
        .position(|item| item.id == CameoId::Object(ids[119]))
        .unwrap();
    assert_eq!(deadlines[SidebarTab::Vehicle.tab_index()][at], 1030);
}

fn costed_vehicle_cameos(count: usize) -> Vec<Cameo> {
    let mut interner = StringInterner::new();
    (0..count)
        .map(|i| Cameo {
            id: CameoId::Object(interner.intern(&format!("U{i}"))),
            tab: SidebarTab::Vehicle,
            available: true,
            key: CameoKey::Techno {
                own_side: true,
                considered_aircraft: false,
                naval: false,
                tech_level: 1,
                cost: 100 + i as i32,
                name: format!("U{i}"),
            },
        })
        .collect()
}

#[test]
fn an_equal_key_enters_before_the_existing_cameo_unless_ares_lower_bounds_it() {
    let mut interner = StringInterner::new();
    let mut twin = |name: &str| Cameo {
        id: CameoId::Object(interner.intern(name)),
        tab: SidebarTab::Vehicle,
        available: true,
        key: CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost: 100,
            name: "Twin".to_string(),
        },
    };
    let (first, second) = (twin("FIRST"), twin("SECOND"));
    for ares in [false, true] {
        let mut strips = CameoStrips::default();
        assert!(strips.insert(&first, ares));
        assert!(strips.insert(&second, ares));
        let order: Vec<_> = strips
            .items(SidebarTab::Vehicle)
            .iter()
            .map(|item| item.id)
            .collect();
        let expected = if ares {
            [first.id, second.id]
        } else {
            [second.id, first.id]
        };
        assert_eq!(order, expected);
    }
}

#[test]
fn ares_recalculate_keeps_the_top_cameo_row_where_native_jumps() {
    for ares in [false, true] {
        let after = |removed: &str| {
            let cameos = costed_vehicle_cameos(12);
            let gone = cameos.iter().find(|c| c.key.name() == removed).unwrap().id;
            let mut strips =
                CameoStrips::from_retained([vec![], vec![], vec![], cameos], [0, 0, 0, 2]);
            strips.retain(2, |id| id != gone, ares);
            strips.scroll_row(SidebarTab::Vehicle)
        };
        let (later, earlier) = if ares { (2, 2) } else { (3, 3) };
        assert_eq!(after("U11"), later);
        assert_eq!(after("U0"), earlier);
    }
}

fn priced_vehicle_cameo(id: crate::sim::intern::InternedId, cost: i32) -> Cameo {
    Cameo {
        id: CameoId::Object(id),
        tab: SidebarTab::Vehicle,
        available: true,
        key: CameoKey::Techno {
            own_side: true,
            considered_aircraft: false,
            naval: false,
            tech_level: 1,
            cost,
            name: "Test Type".to_string(),
        },
    }
}

#[test]
fn an_unmatched_index_zero_flash_lights_the_first_empty_record() {
    let mut interner = StringInterner::new();
    let ids: Vec<_> = (0..3)
        .map(|index| interner.intern(&format!("CAMEO{index}")))
        .collect();
    let mut strips = CameoStrips::default();
    assert!(strips.insert(&priced_vehicle_cameo(ids[1], 100), false));
    assert!(strips.insert(&priced_vehicle_cameo(ids[2], 200), false));

    let index_of = |id: CameoId| match id {
        CameoId::Object(id) => ids
            .iter()
            .position(|known| *known == id)
            .map(|i| i as i32 + 1),
        CameoId::SuperWeapon(_) => None,
    };
    strips.flash_type_index(SidebarTab::Vehicle, 0, 30, 1000, index_of, false);
    strips.set_frame(1001);
    assert!(strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2));
    assert!(!strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 3));

    strips.retain(4, |id| id != CameoId::Object(ids[1]), false);
    assert!(
        strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2),
        "a removal leaves the lit record where it was"
    );
    assert!(strips.insert(&priced_vehicle_cameo(ids[0], 50), false));
    assert!(strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2));
    assert!(strips.insert(&priced_vehicle_cameo(ids[1], 100), false));
    assert!(
        !strips.empty_slot_flash_darkened(SidebarTab::Vehicle, 2),
        "the insert at count 2 overwrites the lit record"
    );
    assert!(
        strips
            .items(SidebarTab::Vehicle)
            .iter()
            .all(|entry| !strips.flash_darkened(entry.id)),
        "the new entry's deadline starts at zero (6A87DA)"
    );
}

#[test]
fn a_lit_empty_record_survives_save_and_load() {
    let mut interner = StringInterner::new();
    let id = interner.intern("CAMEO1");
    let mut strips = CameoStrips::default();
    assert!(strips.insert(&priced_vehicle_cameo(id, 100), false));
    strips.flash_type_index(SidebarTab::Vehicle, 0, 30, 1000, |_| Some(1), false);
    let (deadlines, redraw_until) = strips.saved_flash();
    assert_eq!(deadlines[SidebarTab::Vehicle.tab_index()], [0, 1030]);

    let mut retained: [Vec<Cameo>; 4] = std::array::from_fn(|_| Vec::new());
    retained[SidebarTab::Vehicle.tab_index()] = strips.items(SidebarTab::Vehicle).to_vec();
    let mut loaded = CameoStrips::from_retained(retained, [0; 4]);
    loaded.restore_flash(deadlines, redraw_until);
    loaded.set_frame(1001);
    assert!(loaded.empty_slot_flash_darkened(SidebarTab::Vehicle, 1));
}
