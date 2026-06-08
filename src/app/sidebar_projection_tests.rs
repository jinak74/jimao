use std::collections::{HashMap, HashSet};
use std::fmt::Write;

use serde_json::Value;

use super::sidebar_projection::{SidebarModel, SidebarProjectionState, cameo_candidates};
use crate::assets::csf_file::{CsfFile, test_csf};
use crate::rules::ruleset::RuleSet;
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::{BuildOption, all_build_options_for_owner};
use crate::sim::world::{LifecycleOutput, Simulation};
use crate::ui::sidebar::cameo_order::{Cameo, CameoId, CameoReconcile};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{
    ArmedSidebarEntry, SidebarAction, SidebarChromeLayoutSpec, SidebarTab, SidebarView,
    build_sidebar_view_with_spec, hit_test_item,
};
use crate::util::save_codec;

fn frame_for(
    sim: &Simulation,
    rules: &RuleSet,
    owner: InternedId,
) -> crate::app::presentation::frame::PresentationFrame {
    let mut sim = sim.clone();
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    crate::app::presentation::frame::PresentationFrame::of_test(&sim, rules)
}

impl SidebarModel {

    pub(super) fn reconcile_fixture(
        &mut self,
        owner: InternedId,
        candidates: &[Cameo],
        rows: usize,
        ares: bool,
    ) -> CameoReconcile {
        let additions: Vec<_> = candidates
            .iter()
            .filter_map(|item| match item.id {
                CameoId::Object(id) if item.available => Some(id),
                _ => None,
            })
            .collect();
        for &type_id in &additions {
            self.apply_lifecycle_output(
                &LifecycleOutput::SidebarConstructionOption { owner, type_id },
                Some(owner),
                ares,
            );
        }
        self.reconcile_cameos(owner, candidates, rows, &additions, ares)
    }
}

fn world(rules: &RuleSet, factories: &[&str]) -> (Simulation, InternedId) {
    let mut sim = Simulation::with_seed(0x6A84_2000);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    let owner = sim.intern("Americans");
    let mut house = HouseState::new(owner, 0, None, true, 50_000, 10);
    house.project_country_mults(rules, sim.interner());
    sim.houses_mut_for_test().register(house);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, rules);
    for (index, name) in factories.iter().enumerate() {
        let x = 4 + (index % 4) as u16 * 7;
        let y = 4 + (index / 4) as u16 * 7;
        sim.spawn_object(name, "Americans", x, y, 0, rules)
            .unwrap_or_else(|| panic!("place sidebar fixture factory {name}"));
    }
    (sim, owner)
}

#[test]
fn superweapon_money_cameo_refresh_tracks_wallet_without_membership_rebuild() {
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n[SuperWeaponTypes]\n0=Paid\n[Paid]\nType=PsychicReveal\nMoney.Amount=-50001\n"
        ), &crate::rules::ini_parser::IniFile::empty(),
    ).unwrap();
    let (mut sim, owner) = world(&rules, &[]);
    let id = sim.interner().get("Paid").unwrap();
    let mut instance = crate::sim::superweapon::SuperWeaponInstance::new(id, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(id, instance);
    let supers = crate::sim::superweapon::superweapon_views_for_owner(&sim, &rules, &owner);
    let mut projection = SidebarProjectionState::default();
    let candidates = cameo_candidates(&sim, &rules, None, owner, &[], &supers);
    projection.model.reconcile_fixture(owner, &candidates, 4, true);
    let mut view = build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        crate::ui::sidebar::SidebarFrame::native(800, 600),
        SidebarTab::Defense,
        50_000,
        0,
        0,
        None,
        &[],
        &[],
        &[],
        None,
        Some(sim.interner()),
        &supers,
        &SidebarGadgetState::new(),
        None,
        None,
        None,
        None,
        [None; 2],
        projection.model.cameo_strips(),
    );
    assert_eq!(view.items.len(), 1);
    assert!(!view.items[0].enabled);
    let order = projection.model.cameo_strips().saved_identities();
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(1);
    let before = sim.state_hash();
    projection.model.apply_cameo_draw_state(
        &mut view,
        &sim,
        &frame_for(&sim, &rules, owner),
        &rules,
        owner,
        None,
    );
    assert!(view.items[0].enabled);
    assert!(view.items[0].is_ready);
    assert_eq!(sim.state_hash(), before);
    sim.houses_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .economy_mut_for_test()
        .add_credits(-1);
    projection.model.apply_cameo_draw_state(
        &mut view,
        &sim,
        &frame_for(&sim, &rules, owner),
        &rules,
        owner,
        None,
    );
    assert!(!view.items[0].enabled);
    assert!(view.items[0].is_ready);
    assert_eq!(projection.model.cameo_strips().saved_identities(), order);
}

#[test]
fn only_a_changed_view_moves_the_view_revision() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini("[Countries]\n0=Americans\n"),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    let (sim, owner) = world(&rules, &[]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &[], 4, false);
    let drawn = view(&sim, &options, &projection, SidebarTab::Building, 600.0);
    projection.replace_view(Some(drawn.clone()));
    let first = projection.view_revision();
    let placement = projection.placement_revision();
    projection.replace_view(Some(drawn.clone()));
    assert_eq!(projection.view_revision(), first);
    let mut richer = drawn;
    richer.credits += 25;
    projection.replace_view(Some(richer.clone()));
    let second = projection.view_revision();
    assert_ne!(second, first);
    assert_eq!(projection.placement_revision(), placement);
    richer.scroll_down_button.disabled = !richer.scroll_down_button.disabled;
    projection.replace_view(Some(richer));
    assert_ne!(projection.placement_revision(), placement);
    let third = projection.view_revision();
    projection.replace_view(None);
    assert_ne!(projection.view_revision(), third);
}

#[test]
fn a_noted_view_revision_finds_its_view_until_it_changes() {
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini("[Countries]\n0=Americans\n"),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    let (sim, owner) = world(&rules, &[]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &[], 4, false);
    let mut drawn = view(&sim, &options, &projection, SidebarTab::Building, 600.0);
    projection.replace_view(Some(drawn.clone()));
    let noted = projection.view_revision();
    assert_eq!(projection.view_at(noted), Some(&drawn));
    drawn.credits += 25;
    projection.replace_view(Some(drawn));
    assert_eq!(projection.view_at(noted), None);
    assert!(projection.view_at(projection.view_revision()).is_some());
}

#[test]
fn a_built_view_holds_only_while_its_inputs_and_strips_hold() {
    use super::sidebar_projection::{SidebarSimInputs, SidebarViewInputs};
    use std::sync::Arc;
    let rules = RuleSet::from_ini_with_fixed_art_for_test(
        &crate::sim::arena_fixture::clear_ground_ini("[Countries]\n0=Americans\n"),
        &crate::rules::ini_parser::IniFile::empty(),
    )
    .unwrap();
    let (sim, owner) = world(&rules, &[]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &[], 4, false);
    let kept = Arc::new(SidebarSimInputs::derive(
        &sim,
        &rules,
        "Americans",
        &Default::default(),
    ));
    let inputs = |sim: &Arc<SidebarSimInputs>, tab| SidebarViewInputs {
        spec: SidebarChromeLayoutSpec::stock(),
        frame: crate::ui::sidebar::SidebarFrame::native(800, 600),
        tab,
        credits: 50_000,
        sim: Arc::clone(sim),
        button_sizes: [None; 7],
        armed: None,
        supers: Vec::new(),
        gadgets: SidebarGadgetState::new(),
        grids: Vec::new(),
    };
    let drawn = view(&sim, &options, &projection, SidebarTab::Building, 600.0);
    projection.replace_built_view(drawn, inputs(&kept, SidebarTab::Building));
    assert!(projection.view_holds_for(&inputs(&kept, SidebarTab::Building)));
    assert!(!projection.view_holds_for(&inputs(&kept, SidebarTab::Defense)));
    let derived = Arc::new(SidebarSimInputs::derive(
        &sim,
        &rules,
        "Americans",
        &Default::default(),
    ));
    assert!(!projection.view_holds_for(&inputs(&derived, SidebarTab::Building)));
    projection.model.set_scroll_row(SidebarTab::Building, 1);
    assert!(!projection.view_holds_for(&inputs(&kept, SidebarTab::Building)));
}

fn view(
    sim: &Simulation,
    options: &[BuildOption],
    projection: &SidebarProjectionState,
    tab: SidebarTab,
    height: f32,
) -> SidebarView {
    view_with_gadgets(
        sim,
        options,
        projection,
        tab,
        height,
        &SidebarGadgetState::new(),
    )
}

fn view_with_gadgets(
    sim: &Simulation,
    options: &[BuildOption],
    projection: &SidebarProjectionState,
    tab: SidebarTab,
    height: f32,
    gadgets: &SidebarGadgetState,
) -> SidebarView {
    build_sidebar_view_with_spec(
        SidebarChromeLayoutSpec::stock(),
        crate::ui::sidebar::SidebarFrame::native(800, height as u32),
        tab,
        50_000,
        1_000,
        0,
        None,
        &[],
        options,
        &[],
        None,
        Some(sim.interner()),
        &[],
        gadgets,
        None,
        None,
        None,
        None,
        [None; 2],
        projection.model.cameo_strips(),
    )
}

#[test]
fn retail_ready_buildings_flash_retained_tabs_and_stop_after_cancel() {
    use crate::sim::production::{self, ProductionCategory};
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(retail) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        else {
            return;
        };
        let rules = &retail.rules;
        let (mut sim, owner) = world(rules, &["GACNST", "GAPOWR", "GAPILE"]);
        let options = all_build_options_for_owner(&sim, rules, "Americans");
        let candidates = cameo_candidates(&sim, rules, None, owner, &options, &[]);
        let mut projection = SidebarProjectionState::default();
        projection.model.reconcile_fixture(owner, &candidates, 1, false);
        for kind in ["GAPOWR", "GAPILL"] {
            assert!(
                production::enqueue_by_type(
                    &mut sim,
                    rules,
                    "Americans",
                    kind,
                    &mut crate::sim::world::FrameEffects::default(),
                    false
                )
                .is_ok()
            );
        }
        for output in sim.take_lifecycle_outputs_for_test() {
            projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
        }
        projection.model.reconcile_factory_links(&sim, owner);
        assert_eq!(
            projection.model.ready_building_tabs(
                &sim,
                &frame_for(&sim, RuleSet::empty_for_test(), owner),
                owner
            ),
            [false; 2]
        );
        for category in [ProductionCategory::Building, ProductionCategory::Defense] {
            assert!(
                sim.production_mut_for_test()
                    .factories_mut_for_test()
                    .test_arm_ready(owner, category)
            );
        }
        let ready = projection.model.ready_building_tabs(
            &sim,
            &frame_for(&sim, RuleSet::empty_for_test(), owner),
            owner,
        );
        assert_eq!(ready, [true; 2]);
        assert_eq!(
            SidebarModel::default().ready_building_tabs(
                &sim,
                &frame_for(&sim, RuleSet::empty_for_test(), owner),
                owner
            ),
            [false; 2]
        );
        let foreign_owner = sim.intern("Russians");
        assert_eq!(
            projection.model.ready_building_tabs(
                &sim,
                &frame_for(&sim, RuleSet::empty_for_test(), foreign_owner),
                foreign_owner
            ),
            [false; 2]
        );

        let mut gadgets = SidebarGadgetState::default();
        gadgets.update_tab_flashes(10, 10, [ready[0], ready[1], false, false]);

        let other_tab = view_with_gadgets(
            &sim,
            &options,
            &projection,
            SidebarTab::Vehicle,
            480.0,
            &gadgets,
        );
        assert_eq!(other_tab.tabs[0].frame_index, 3);
        assert_eq!(other_tab.tabs[1].frame_index, 3);
        let building_tab = view_with_gadgets(
            &sim,
            &options,
            &projection,
            SidebarTab::Building,
            480.0,
            &gadgets,
        );
        assert_eq!(building_tab.tabs[0].frame_index, 4);
        gadgets.update_tab_flashes(19, 29, [true, true, false, false]);
        let normal = view_with_gadgets(
            &sim,
            &options,
            &projection,
            SidebarTab::Building,
            480.0,
            &gadgets,
        );
        assert_eq!(normal.tabs[0].frame_index, 1);
        assert_eq!(normal.tabs[1].frame_index, 0);

        for (kind, expected) in [("GAPOWR", [false, true]), ("GAPILL", [false, false])] {
            assert!(production::cancel_production_for_owner(
                &mut sim,
                rules,
                "Americans",
                production::ProductionCancellation::Type {
                    type_id: kind.into(),
                    naval: false
                },
                false,
                &mut crate::sim::world::FrameEffects::default()
            ));
            assert_eq!(
                projection.model.ready_building_tabs(
                    &sim,
                    &frame_for(&sim, RuleSet::empty_for_test(), owner),
                    owner
                ),
                expected
            );
        }
        gadgets.update_tab_flashes(1, 30, [false; 4]);
        assert!(!gadgets.tab_flashes[0].is_active());
        assert!(!gadgets.tab_flashes[1].is_active());
    }
}

fn native_context_world(context: &Value) -> (Simulation, RuleSet, InternedId, CsfFile) {
    let types: Vec<_> = context["types"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|item| !matches!(item["kind"].as_i64().unwrap(), 31 | 32 | 57))
        .collect();
    let factories = [
        ("TESTBUILD", "BuildingType"),
        ("TESTINF", "InfantryType"),
        ("TESTUNIT", "UnitType"),
        ("TESTAIR", "AircraftType"),
    ];
    let mut ini =
        String::from("[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n[Americans]\nSide=GDI\n");
    for (kind, section) in [
        (7, "BuildingTypes"),
        (16, "InfantryTypes"),
        (40, "VehicleTypes"),
        (3, "AircraftTypes"),
    ] {
        writeln!(ini, "[{section}]").unwrap();
        for (index, item) in types.iter().filter(|item| item["kind"] == kind).enumerate() {
            writeln!(ini, "{index}={}", item["id"].as_str().unwrap()).unwrap();
        }
        if kind == 7 {
            for (index, (name, _)) in factories.iter().enumerate() {
                writeln!(ini, "{}={name}", index + 100).unwrap();
            }
        }
    }
    let mut labels = Vec::new();
    for item in &types {
        let id = item["id"].as_str().unwrap();
        let label = format!("CAMEO:{id}");
        labels.push((label.clone(), item["ui_name"].as_str().unwrap().to_string()));
        writeln!(
            ini,
            "[{id}]\nName=Internal {id}\nUIName={label}\nOwner=Americans\n\
             Strength=100\nCost={}\nTechLevel={}\nAIBasePlanningSide={}\n\
             ConsideredAircraft={}\nNaval={}\n",
            item["cost"],
            item["tech_level"],
            item["side"],
            item["considered_aircraft"],
            item["naval"],
        )
        .unwrap();
        if item["build_cat"] == 5 {
            writeln!(ini, "BuildCat=Combat").unwrap();
        }
    }
    for (name, kind) in factories {
        writeln!(
            ini,
            "[{name}]\nOwner=Americans\nFactory={kind}\nStrength=1000\nTechLevel=-1"
        )
        .unwrap();
    }
    let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(&ini)).unwrap();
    let (sim, owner) = world(&rules, &factories.map(|(name, _)| name));
    let csf = test_csf(
        &labels
            .iter()
            .map(|(label, value)| (label.as_str(), value.as_str()))
            .collect::<Vec<_>>(),
    );
    (sim, rules, owner, csf)
}

#[test]
fn trigger_duplicate_type_keeps_selected_cameo_kind_through_sidebar_projection() {
    use crate::rules::native_processing::RulesLayerStack;
    use crate::sim::production::ProductionCategory;
    use crate::sim::trigger_runtime::TriggerEffect;

    let processed = RulesLayerStack::new(crate::sim::arena_fixture::clear_ground_ini(
        "[Countries]\n0=Americans\n[Sides]\nGDI=Americans\n[Americans]\nSide=GDI\n\
         [BuildingTypes]\n0=SHARED\n1=TESTBUILD\n2=TESTAIR\n\
         [VehicleTypes]\n0=SHARED\n[AircraftTypes]\n0=ORCA\n\
         [SHARED]\nOwner=Americans\nStrength=100\nCost=200\nTechLevel=1\n\
         [ORCA]\nOwner=Americans\nStrength=100\nCost=100\nTechLevel=1\nConsideredAircraft=yes\n\
         [TESTBUILD]\nOwner=Americans\nFactory=BuildingType\nStrength=1000\nTechLevel=-1\n\
         [TESTAIR]\nOwner=Americans\nFactory=AircraftType\nStrength=1000\nTechLevel=-1\n",
    ))
    .process()
    .unwrap();
    let rules = RuleSet::from_processed_rules(&processed).unwrap();
    let (mut sim, owner) = world(&rules, &["TESTBUILD", "TESTAIR"]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 3, false);
    let map = crate::map::map_file::MapFile::from_bytes(
        b"[Map]\nTheater=TEMPERATE\nSize=0,0,16,16\nLocalSize=0,0,16,16\n\
          [IsoMapPack5]\n1=DwALABwBAAIA/////wAAABEAAA==\n\
          [Triggers]\nFLASH=Americans,<none>,Flash,0,1,1,1,0\n\
          [Events]\nFLASH=1,13,0,0\n[Actions]\nFLASH=1,115,9,SHARED,0,0,0,0,100\n\
          [Tags]\nFLASHTAG=0,Flash,FLASH\n",
    )
    .unwrap();
    sim.session_mut_for_test().set_binary_frame_for_test(123);
    sim.initialize_trigger_definitions(&map, &Default::default(), None, None, None);
    sim.classify_map_triggers(&rules);
    let effects = sim.advance_triggers(
        &rules,
        None,
        &mut crate::sim::world::FrameEffects::default(),
    );
    let [
        TriggerEffect::FlashSidebarCameo {
            category,
            type_index,
            duration,
            frame,
        },
    ] = effects.as_slice()
    else {
        panic!("ordinary Event13 should emit one cameo pulse: {effects:?}");
    };
    projection.model.flash_cameo(
        *category,
        *type_index,
        *duration,
        *frame,
        sim.interner(),
        &rules,
    );
    projection.model.set_cameo_frame(*frame);
    let vehicle = view(&sim, &options, &projection, SidebarTab::Vehicle, 600.);
    assert_eq!(
        vehicle
            .items
            .iter()
            .filter(|item| item.flash_darkened)
            .map(|item| item.type_id.as_str())
            .collect::<Vec<_>>(),
        ["ORCA"],
        "selected Vehicle SHARED index0 must retain the native Aircraft collision"
    );
    let building = view(&sim, &options, &projection, SidebarTab::Building, 600.);
    assert!(building.items.iter().any(|item| item.type_id == "SHARED"));
    assert!(building.items.iter().all(|item| !item.flash_darkened));
    assert_eq!(
        (*category, *type_index, *duration, *frame),
        (ProductionCategory::Vehicle, 0, 100, 123)
    );
}

fn refresh_through_frame(
    host: &mut crate::app::match_runtime::sim_host::SimHost,
    projection: &mut SidebarProjectionState,
    csf: &CsfFile,
    owner: InternedId,
    seed: &[InternedId],
) -> Vec<InternedId> {
    let asked = projection.model.asked_types(seed);
    host.ask_sidebar_types(&asked);
    let frame = host.frame().unwrap();
    assert!(frame.scene.ui.sidebar_types().covers(&asked));
    let inputs = std::sync::Arc::clone(frame.scene.ui.sidebar().unwrap());
    let runtime = host.presentation().unwrap();
    let candidates = projection.cameo_candidates(
        &runtime.simulation,
        &runtime.resources.rules,
        Some(csf),
        owner,
        &inputs,
        &[],
        false,
    );
    projection.model.reconcile_cameos(owner, &candidates, 3, seed, false);
    let mut answered: Vec<_> = inputs.build_options.iter().map(|o| o.type_id).collect();
    answered.sort_unstable();
    answered
}

#[test]
fn a_house_recheck_stays_pending_until_the_projection_runs_it() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);

        let mut projection = SidebarProjectionState::default();
        let owner = InternedId::default();
        assert!(!projection.model.cameo_recheck_pending());
        projection.model.apply_lifecycle_output(
            &LifecycleOutput::SidebarRecalculated { owner },
            Some(owner),
            ares_way,
        );
        assert!(projection.model.cameo_recheck_pending());
        projection.model.reconcile_cameos(owner, &[], 3, &[], false);
        assert!(!projection.model.cameo_recheck_pending());
    }
}

#[test]
#[ignore = "slow; CI runs it"]
fn building_production_darkens_other_cameos_until_cancelled() {
    for ares_way in [false, true] {
        let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
        let Some(rules) =
            crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
                .map(|retail| retail.rules)
        else {
            return;
        };
        let (mut sim, owner) = world(&rules, &["GACNST", "GAPOWR", "GAPILE"]);
        let options = all_build_options_for_owner(&sim, &rules, "Americans");
        let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
        let mut projection = SidebarProjectionState::default();
        projection.model.reconcile_fixture(owner, &candidates, 12, false);
        let drawn = view(&sim, &options, &projection, SidebarTab::Building, 1200.0);
        projection.replace_view(Some(drawn));
        assert!(
            crate::sim::production::enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                "GAPOWR",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
        for output in sim.take_lifecycle_outputs_for_test() {
            projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
        }
        projection.model.reconcile_factory_links(&sim, owner);
        projection.refresh_cameo_draw_state(
            &sim,
            &frame_for(&sim, &rules, owner),
            &rules,
            owner,
            None,
        );
        let items = &projection.view().unwrap().items;
        assert!(
            items
                .iter()
                .find(|item| item.type_id == "GAPOWR")
                .unwrap()
                .enabled
        );
        assert!(
            !items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled,
            "StripDraw6A95C8..6A95E9 sees an active request anywhere in the strip"
        );
        assert!(sim.suspend_production_for_test(
            "Americans",
            crate::sim::production::ProductionCategory::Building,
        ));
        projection.refresh_cameo_draw_state(
            &sim,
            &frame_for(&sim, &rules, owner),
            &rules,
            owner,
            None,
        );
        assert!(
            projection
                .view()
                .unwrap()
                .items
                .iter()
                .find(|item| item.type_id == "GAPOWR")
                .unwrap()
                .is_on_hold
        );
        assert!(
            !projection
                .view()
                .unwrap()
                .items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled
        );
        assert!(
            crate::sim::production::enqueue_by_type(
                &mut sim,
                &rules,
                "Americans",
                "GAPOWR",
                &mut crate::sim::world::FrameEffects::default(),
                false,
            )
            .is_ok()
        );
        for _ in 0..4096 {
            let frame = sim
                .advance_app_frame(
                    &[],
                    &rules,
                    67,
                    crate::sim::world::TickLane::Ordinary,
                    &mut crate::sim::world::FrameEffects::default(),
                )
                .unwrap();
            for output in &frame.lifecycle_outputs {
                projection.model.apply_lifecycle_output(output, Some(owner), ares_way);
            }
            projection.refresh_cameo_draw_state(
                &sim,
                &frame_for(&sim, &rules, owner),
                &rules,
                owner,
                None,
            );
            if projection
                .view()
                .unwrap()
                .items
                .iter()
                .any(|item| item.type_id == "GAPOWR" && item.is_ready)
            {
                break;
            }
        }
        let items = &projection.view().unwrap().items;
        let power = items.iter().find(|item| item.type_id == "GAPOWR").unwrap();
        assert!(power.enabled && power.is_ready && power.progress == 1.0);
        assert!(
            !items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled,
            "ready-to-place still owns the strip"
        );
        assert!(crate::sim::production::cancel_production_for_owner(
            &mut sim,
            &rules,
            "Americans",
            crate::sim::production::ProductionCancellation::Type {
                type_id: "GAPOWR".into(),
                naval: false
            },
            false,
            &mut crate::sim::world::FrameEffects::default(),
        ));
        for output in sim.take_lifecycle_outputs_for_test() {
            projection.model.apply_lifecycle_output(&output, Some(owner), ares_way);
        }
        projection.model.reconcile_factory_links(&sim, owner);
        projection.refresh_cameo_draw_state(
            &sim,
            &frame_for(&sim, &rules, owner),
            &rules,
            owner,
            None,
        );
        assert!(
            projection
                .view()
                .unwrap()
                .items
                .iter()
                .find(|item| item.type_id == "GAPILE")
                .unwrap()
                .enabled,
            "cancellation releases the strip without another input"
        );
        let power = projection
            .view()
            .unwrap()
            .items
            .iter()
            .find(|item| item.type_id == "GAPOWR")
            .unwrap();
        assert!(!power.is_ready && !power.is_on_hold && power.progress == 0.0);
    }
}

#[test]
fn a_retained_cameo_darkens_on_the_frame_its_restriction_appears() {

    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let (mut sim, owner) = world(
        &rules,
        &[
            "GACNST", "GAPOWR", "GAPILE", "GAREFN", "GAWEAP", "GAAIRC", "GATECH",
        ],
    );
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 12, false);

    let drawn_state = |projection: &SidebarProjectionState, type_id: &str| {
        let item = projection
            .view()
            .expect("reviewed projection")
            .items
            .iter()
            .find(|item| item.type_id == type_id)
            .unwrap_or_else(|| panic!("the base admits the {type_id} cameo"));
        (item.enabled, item.at_build_limit)
    };
    let drawn = view(&sim, &options, &projection, SidebarTab::Defense, 2400.0);
    projection.replace_view(Some(drawn));
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(drawn_state(&projection, "GACSPH"), (true, false));

    sim.spawn_object("GACSPH", "Americans", 30, 4, 0, &rules)
        .expect("place the Chronosphere");
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(
        drawn_state(&projection, "GACSPH"),
        (false, true),
        "the retained cameo draws the unavailable overlay and gates the press"
    );

    let drawn = view(&sim, &options, &projection, SidebarTab::Infantry, 2400.0);
    projection.replace_view(Some(drawn));
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(drawn_state(&projection, "TANY"), (true, false));
    sim.spawn_object("TANY", "Americans", 4, 20, 0, &rules)
        .expect("place Tanya");
    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    assert_eq!(
        drawn_state(&projection, "TANY"),
        (false, true),
        "the same Draw queries cover a house factory's retained infantry cameo"
    );
}

#[test]
fn retail_rules_admission_and_csf_names_keep_the_same_identity_in_every_view() {

    let Some(rules) = crate::rules::retail_ini_fixture::retail_unlayered_rules_with_art() else {
        return;
    };
    let (sim, owner) = world(
        &rules,
        &[
            "GACNST", "GAPOWR", "GAPILE", "GAREFN", "GAWEAP", "GAAIRC", "GATECH",
        ],
    );
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let csf = crate::rules::retail_ini_fixture::retail_assets().map(|(_, assets)| {
        let selected = assets
            .load_file_from_mix("ra2md.csf")
            .expect("retail active-YR string table");
        CsfFile::from_bytes(&selected.bytes).unwrap()
    });
    let candidates = cameo_candidates(&sim, &rules, csf.as_ref(), owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    assert!(
        !projection
            .model.reconcile_fixture(owner, &candidates, 3, false)
            .build_inserted()
    );
    let visible: HashSet<_> = options
        .iter()
        .filter(|item| item.visible_in_sidebar())
        .map(|item| item.type_id)
        .collect();
    assert!(
        visible.contains(&sim.interner().get("E1").unwrap()),
        "placed Allied barracks exposes the GI"
    );
    assert!(
        !visible.contains(&sim.interner().get("E2").unwrap()),
        "foreign infantry is not admitted by the Allied factory"
    );
    let mut observed = HashSet::new();
    for tab in SidebarTab::all() {
        let view = view(&sim, &options, &projection, tab, 2400.0);
        for item in &view.items {
            let id = sim.interner().get(&item.type_id).unwrap();
            assert!(
                observed.insert(id),
                "no duplicate projected identity: {}",
                item.type_id
            );
            assert!(visible.contains(&id));
            let kind = rules.object(&item.type_id).unwrap();
            let label = kind.ui_name.as_deref().unwrap();
            let expected_name = csf
                .as_ref()
                .map_or_else(|| label.to_string(), |csf| csf.text(label).into_owned());
            assert_eq!(item.display_name, expected_name);
            assert_eq!(item.cost, Some(sim.cost_of(owner, kind, &rules)));
            assert!(
                matches!(hit_test_item(item, false, false), SidebarAction::CameoPress { type_id, .. } if type_id == item.type_id)
            );
        }
    }
    assert_eq!(observed, visible);
}

#[test]
fn superweapon_retained_cameo_keeps_identity_through_hold_and_recovery() {
    use crate::app::input::state::MatchInputState;
    use crate::app::input::superweapon_cameo::{self, SuperWeaponClick};
    use crate::app::types::TargetingMode;
    use crate::sim::superweapon::{SuperWeaponInstance, superweapon_views_for_owner};

    fn sw_cameo(
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        projection: &mut SidebarProjectionState,
        armed: Option<&ArmedSidebarEntry>,
    ) -> (crate::ui::sidebar::SidebarItem, CameoReconcile) {
        let sw_views = superweapon_views_for_owner(sim, rules, &owner);
        let candidates = cameo_candidates(sim, rules, None, owner, &[], &sw_views);
        let change = projection.model.reconcile_cameos(owner, &candidates, 3, &[], false);
        let ids: Vec<_> = projection
            .model.cameo_strips()
            .items(SidebarTab::Defense)
            .iter()
            .map(|entry| entry.id)
            .collect();
        assert_eq!(ids, vec![CameoId::SuperWeapon(sw_views[0].type_id)]);
        let mut sidebar = build_sidebar_view_with_spec(
            SidebarChromeLayoutSpec::stock(),
            crate::ui::sidebar::SidebarFrame::native(800, 430),
            SidebarTab::Defense,
            50_000,
            1_000,
            0,
            None,
            &[],
            &[],
            &[],
            armed,
            Some(sim.interner()),
            &sw_views,
            &SidebarGadgetState::new(),
            None,
            None,
            None,
            None,
            [None; 2],
            projection.model.cameo_strips(),
        );
        assert_eq!(
            sidebar.items.len(),
            1,
            "one retained Super, without duplicates"
        );

        sidebar.items[0].super_weapon_display = None;
        projection.model.apply_cameo_draw_state(
            &mut sidebar,
            sim,
            &frame_for(sim, rules, owner),
            rules,
            owner,
            None,
        );
        assert_eq!(
            sidebar.items[0].super_weapon_display,
            Some(sw_views[0].display)
        );
        (sidebar.items[0].clone(), change)
    }

    fn click(
        sim: &Simulation,
        rules: &RuleSet,
        owner: InternedId,
        item: &crate::ui::sidebar::SidebarItem,
        right: bool,
        input: &mut MatchInputState,
        gadgets: &mut SidebarGadgetState,
    ) -> SuperWeaponClick {
        let SidebarAction::SuperWeaponPress {
            section,
            right: routed_right,
        } = hit_test_item(item, right, false)
        else {
            panic!("held and charging cameos must still forward their press");
        };
        assert_eq!(section, "NukeSpecial");
        assert_eq!(routed_right, right);
        let views = superweapon_views_for_owner(sim, rules, &owner);
        superweapon_cameo::press(
            input,
            gadgets,
            views.iter().find(|view| view.display_name == section),
            rules.super_weapon(&section).unwrap().action.as_deref(),
            right,
        )
    }

    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [SuperWeaponTypes]\n0=NukeSpecial\n\
         [NukeSpecial]\nType=MultiMissile\nAction=Nuke\nRechargeTime=10\nIsPowered=yes\n",
    ))
    .unwrap();
    let mut sim = Simulation::with_seed(0);
    let owner = sim.intern("Americans");
    sim.houses_mut_for_test()
        .register(HouseState::new(owner, 0, None, true, 0, 10));
    let sw_type = sim.intern("NukeSpecial");
    let mut instance = SuperWeaponInstance::new(sw_type, owner, 0);
    instance.set_is_active_for_test(true);
    instance.set_is_ready_for_test(true);
    sim.super_weapons_mut_for_test()
        .entry(owner)
        .or_default()
        .insert(sw_type, instance);
    let mut projection = SidebarProjectionState::default();
    let (online, initial) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert!(online.enabled && online.is_ready);
    assert_eq!(
        initial
            .transitions()
            .tab_button_disabled(SidebarTab::Defense),
        Some(false)
    );

    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw_type)
        .unwrap()
        .set_is_suspended_for_test(true);
    let (held, change) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert_eq!(
        change,
        CameoReconcile::default(),
        "hold keeps the retained entry"
    );

    assert!(held.enabled && held.is_ready);
    let mut input = MatchInputState::new(Default::default());
    let mut gadgets = SidebarGadgetState::new();
    input.begin_building_placement("BUILDING", 0, owner);
    gadgets.repair_mode_on = true;

    assert_eq!(
        click(
            &sim,
            &rules,
            owner,
            &online,
            false,
            &mut input,
            &mut gadgets
        ),
        SuperWeaponClick::Refused
    );
    assert!(
        input
            .targeting_mode
            .as_ref()
            .unwrap()
            .as_building_placement()
            .is_some()
    );
    assert!(gadgets.repair_mode_on);

    input.targeting_mode = Some(TargetingMode::SuperWeapon("NukeSpecial".into()));
    let (armed_held, change) = sw_cameo(
        &sim,
        &rules,
        owner,
        &mut projection,
        Some(&ArmedSidebarEntry::SuperWeapon("NukeSpecial".into())),
    );
    assert_eq!(change, CameoReconcile::default());
    assert!(armed_held.is_armed);
    assert_eq!(
        click(
            &sim,
            &rules,
            owner,
            &armed_held,
            false,
            &mut input,
            &mut gadgets
        ),
        SuperWeaponClick::Refused
    );
    assert_eq!(
        input.targeting_mode.as_ref().unwrap().as_super_weapon(),
        Some("NukeSpecial")
    );
    assert_eq!(
        click(&sim, &rules, owner, &held, true, &mut input, &mut gadgets),
        SuperWeaponClick::None
    );
    assert!(
        input.targeting_mode.is_none(),
        "held right-click cancels targeting"
    );

    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw_type)
        .unwrap()
        .set_is_suspended_for_test(false);
    let (recovered, change) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert_eq!(
        change,
        CameoReconcile::default(),
        "recovery does not reinsert the cameo"
    );
    assert!(recovered.enabled && recovered.is_ready);

    assert_eq!(
        click(&sim, &rules, owner, &held, false, &mut input, &mut gadgets),
        SuperWeaponClick::Target
    );
    assert!(!gadgets.repair_mode_on);
    assert_eq!(
        input.targeting_mode.as_ref().unwrap().as_super_weapon(),
        Some("NukeSpecial")
    );

    sim.super_weapons_mut_for_test()
        .get_mut(&owner)
        .unwrap()
        .get_mut(&sw_type)
        .unwrap()
        .set_is_ready_for_test(false);
    let (charging, change) = sw_cameo(&sim, &rules, owner, &mut projection, None);
    assert_eq!(
        change,
        CameoReconcile::default(),
        "charging keeps membership too"
    );
    assert!(!charging.is_ready);
    assert_eq!(
        click(
            &sim,
            &rules,
            owner,
            &charging,
            false,
            &mut input,
            &mut gadgets
        ),
        SuperWeaponClick::Refused
    );
}

#[test]
fn the_count_badge_asks_the_primary_factory_not_the_cameo_link() {
    let Some(rules) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
        .map(|retail| retail.rules)
    else {
        return;
    };
    let (mut sim, owner) = world(&rules, &["GACNST", "GAPILE"]);
    let options = all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let mut projection = SidebarProjectionState::default();
    projection.model.reconcile_fixture(owner, &candidates, 12, false);
    let drawn = view(&sim, &options, &projection, SidebarTab::Infantry, 1200.0);
    projection.replace_view(Some(drawn));
    assert!(
        crate::sim::production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "E1",
            &mut crate::sim::world::FrameEffects::default(),
            false,
        )
        .is_ok()
    );

    projection.refresh_cameo_draw_state(&sim, &frame_for(&sim, &rules, owner), &rules, owner, None);
    let items = &projection.view().unwrap().items;
    assert!(
        items
            .iter()
            .find(|item| item.type_id == "E1")
            .unwrap()
            .is_held_this_type
    );
}
