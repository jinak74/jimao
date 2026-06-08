use super::MatchInputState;
use crate::app::input::hotkeys::HotkeyBindings;
use crate::app::input::sidebar_eva::{self, CameoClick, CameoOrder, CameoPress};
use crate::app::sidebar_projection::{SidebarProjectionState, cameo_candidates};
use crate::app::types::TargetingMode;
use crate::rules::ruleset::RuleSet;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::house_state::HouseState;
use crate::sim::intern::InternedId;
use crate::sim::production::{self, BuildQueueState, ProductionCategory};
use crate::sim::world::{
    FrameEffects, LifecycleOutput, SimFrameOutput, SimSoundEvent, Simulation, TickLane,
};
use crate::ui::sidebar::cameo_order::{CameoId, CameoRequestState};
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;
use crate::ui::sidebar::{
    ArmedSidebarEntry, SidebarAction, SidebarChromeLayoutSpec, SidebarTab,
    build_sidebar_view_with_spec, hit_test_item,
};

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

#[path = "ready_building_placement_tests/pending_production_tests.rs"]
mod pending_production_tests;
#[path = "ready_building_placement_tests/produced_build_limit_tests.rs"]
mod produced_build_limit_tests;
#[path = "ready_building_placement_tests/scenario_house_name_tests.rs"]
mod scenario_house_name_tests;

struct Fixture {
    sim: Simulation,
    rules: RuleSet,
    owner: InternedId,
    input: MatchInputState,
    projection: SidebarProjectionState,
}

fn stock_base_fixture(
    owner_name: &str,
    buildings: &[(&str, u16)],
    bind_buildup: bool,
) -> Option<Fixture> {
    let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?;
    stock_base_fixture_from_retail(owner_name, buildings, bind_buildup, retail)
}

fn stock_base_fixture_from_retail(
    owner_name: &str,
    buildings: &[(&str, u16)],
    bind_buildup: bool,
    retail: crate::rules::retail_ini_fixture::RetailBattleRules,
) -> Option<Fixture> {
    let mut rules = retail.rules;
    if bind_buildup {
        let (_, mut assets) = crate::rules::retail_ini_fixture::retail_assets()?;
        crate::map::theater::load_theater(&mut assets, "TEMPERATE");
        rules.bind_building_buildup_assets(&assets, "TEMPERATE");
    }
    let mut sim = Simulation::with_seed(0x4FB8_4000);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    let owner = sim.intern(owner_name);
    let mut house = HouseState::new(owner, 0, Some(owner), true, 50_000, 10);
    house.project_country_mults(&rules, sim.interner());
    sim.houses_mut_for_test().register(house);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);

    *sim.fog_mut_for_test() = crate::sim::vision::FogState::new(32, 32);
    sim.fog_mut_for_test().reveal_all_for_owner(owner);
    for &(name, rx) in buildings {
        sim.spawn_object(name, owner_name, rx, 4, 0, &rules)
            .unwrap_or_else(|| panic!("healthy retail placement prerequisite {name}"));
    }
    Some(Fixture {
        sim,
        rules,
        owner,
        input: MatchInputState::new(HotkeyBindings::default()),
        projection: SidebarProjectionState::default(),
    })
}

fn roundtrip_fixture_save(fixture: &mut Fixture, label: &str) {
    let saved_order = fixture.projection.model.saved_order();
    let bytes = crate::sim::snapshot::GameSnapshot::save_validated_with_presentation(
        &fixture.sim,
        0,
        fixture.rules.simulation_config_hash(),
        label,
        0,
        &[],
        &[],
        saved_order.as_ref(),
        None,
        None,
        None,
    )
    .unwrap();
    let directory = crate::map::source::test_support::TestDirectory::new(label);
    let repository = crate::app::persistence::SaveRepository::at(directory.path());
    let path = repository.write_named("fixture.bin", &bytes).unwrap();
    let terrain = fixture.sim.resolved_terrain().unwrap().clone();
    let mut runtime = crate::sim::runtime::SimRuntime {
        simulation: std::mem::replace(&mut fixture.sim, Simulation::new()),
        resources: crate::sim::runtime::SimResources {
            rules: fixture.rules.clone(),
            terrain_template: Some(terrain),
        }
        .into(),
    };
    let prepared = crate::app::persistence::PreparedLoad::from_repository(
        crate::app::persistence::LoadPreparationView::from_runtime(
            &repository,
            Some(&runtime),
            Some(0),
        ),
        &path,
    )
    .expect("paid production world restores through the app owner");
    let committed = prepared.commit_into(&mut runtime);
    fixture
        .projection
        .model
        .restore_order(committed.sidebar_order);
    fixture.sim = runtime.simulation;
}

fn paid_ready_fixture() -> Option<Fixture> {
    paid_ready_fixture_from(
        crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")?,
    )
}

fn paid_ready_fixture_from(
    retail: crate::rules::retail_ini_fixture::RetailBattleRules,
) -> Option<Fixture> {
    let Fixture {
        mut sim,
        rules,
        owner,
        input,
        mut projection,
    } = stock_base_fixture_from_retail(
        "Americans",
        &[("GACNST", 4), ("GAPOWR", 11), ("GAPILE", 18)],
        false,
        retail,
    )?;

    let options = production::all_build_options_for_owner(&sim, &rules, "Americans");
    let candidates = cameo_candidates(&sim, &rules, None, owner, &options, &[]);
    let additions = production::initial_construction_options(&sim, &rules);
    projection
        .model
        .reconcile_cameos(owner, &candidates, 12, &additions, false);
    let starting_credits = production::credits_for_owner(&sim, "Americans");
    let total_cost: i32 = ["GAPOWR", "GAPILL"]
        .iter()
        .map(|name| sim.cost_of(owner, rules.object(name).unwrap(), &rules))
        .sum();
    assert!(
        production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "GAPOWR",
            &mut FrameEffects::default(),
            false,
        )
        .is_ok()
    );
    assert!(
        production::enqueue_by_type(
            &mut sim,
            &rules,
            "Americans",
            "GAPILL",
            &mut FrameEffects::default(),
            false,
        )
        .is_ok()
    );

    for _ in 0..4096 {
        let output = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary paid production frame");
        for fact in output.lifecycle_outputs {
            projection
                .model
                .apply_lifecycle_output(&fact, Some(owner), rules.ares());
        }
        if production::ready_buildings_for_owner(
            sim.interner(),
            sim.production(),
            &rules,
            "Americans",
        )
        .len()
            == 2
        {
            break;
        }
    }
    let queue = production::queue_view_for_owner(&sim, &rules, "Americans");
    assert_eq!(queue.len(), 2, "one real object in each structure strip");
    assert!(queue.iter().all(|item| item.state == BuildQueueState::Done));
    assert_eq!(
        production::credits_for_owner(&sim, "Americans"),
        starting_credits - total_cost,
        "the completed objects must have been paid through the House economy"
    );
    assert_eq!(sim.houses()[&owner].economy().spent_credits(), total_cost);

    Some(Fixture {
        sim,
        rules,
        owner,
        input,
        projection,
    })
}

fn refresh_fixture_sidebar(
    fixture: &mut Fixture,
    tab: SidebarTab,
) -> crate::ui::sidebar::SidebarView {
    let owner_name = fixture.sim.resolve(fixture.owner).to_owned();
    let queue = production::queue_view_for_owner(&fixture.sim, &fixture.rules, &owner_name);
    let ready = production::ready_buildings_for_owner(
        fixture.sim.interner(),
        fixture.sim.production(),
        &fixture.rules,
        &owner_name,
    );
    let options =
        production::all_build_options_for_owner(&fixture.sim, &fixture.rules, &owner_name);
    let candidates = cameo_candidates(
        &fixture.sim,
        &fixture.rules,
        None,
        fixture.owner,
        &options,
        &[],
    );
    let layout_spec = SidebarChromeLayoutSpec::stock();
    let frame = crate::ui::sidebar::SidebarFrame::native(800, 1200);
    let visible_rows =
        crate::ui::sidebar::compute_layout_with_spec(layout_spec, frame).side2_tile_count;

    let seed_additions = fixture
        .projection
        .model
        .needs_cameo_seed(fixture.owner)
        .then(|| production::initial_construction_options(&fixture.sim, &fixture.rules))
        .unwrap_or_default();
    fixture.projection.model.reconcile_cameos(
        fixture.owner,
        &candidates,
        visible_rows,
        &seed_additions,
        false,
    );
    fixture
        .projection
        .model
        .reconcile_factory_links(&fixture.sim, fixture.owner);
    fixture
        .projection
        .model
        .advance_cameo_requests(&fixture.sim, fixture.owner);
    let armed = fixture
        .input
        .targeting_mode
        .as_ref()
        .and_then(TargetingMode::as_building_placement)
        .map(|name| ArmedSidebarEntry::BuildingPlacement(name.to_owned()));
    let (power_produced, power_drained) =
        production::power_balance_for_owner(&fixture.sim, &fixture.rules, &owner_name);
    let mut view = build_sidebar_view_with_spec(
        layout_spec,
        frame,
        tab,
        production::credits_for_owner(&fixture.sim, &owner_name),
        power_produced,
        power_drained,
        None,
        &queue,
        &options,
        &ready,
        armed.as_ref(),
        Some(fixture.sim.interner()),
        &[],
        &SidebarGadgetState::new(),
        None,
        None,
        None,
        None,
        [None; 2],
        fixture.projection.model.cameo_strips(),
    );
    let armed_building = armed
        .as_ref()
        .and_then(ArmedSidebarEntry::as_building_placement)
        .and_then(|name| fixture.sim.interner().get(name));
    fixture.projection.model.apply_cameo_draw_state(
        &mut view,
        &fixture.sim,
        &frame_for(&fixture.sim, &fixture.rules, fixture.owner),
        &fixture.rules,
        fixture.owner,
        armed_building,
    );
    view
}

fn press_cameo(
    fixture: &mut Fixture,
    name: &str,
    tab: SidebarTab,
    press: CameoPress,
) -> CameoClick {
    let view = refresh_fixture_sidebar(fixture, tab);
    let owner_name = fixture.sim.resolve(fixture.owner);
    let queue = production::queue_view_for_owner(&fixture.sim, &fixture.rules, owner_name);
    let ready = production::ready_buildings_for_owner(
        fixture.sim.interner(),
        fixture.sim.production(),
        &fixture.rules,
        owner_name,
    );
    let slot = view
        .items
        .iter()
        .position(|item| item.type_id == name)
        .unwrap_or_else(|| panic!("retail {name} on retained {tab:?} strip"));
    let item = &view.items[slot];
    if name == "GAPOWR"
        && fixture
            .sim
            .production()
            .factories()
            .view(fixture.owner, ProductionCategory::Building)
            .and_then(|factory| factory.complete_object())
            .is_some_and(|object| fixture.sim.interner().resolve(object.type_id) == "GAPILE")
    {
        assert!(
            item.is_ready,
            "StripDraw6A9822 reads the same rearmed Factory as input"
        );
        assert!(!item.is_on_hold);
        assert_eq!(
            item.queued_count, 0,
            "the separate House/type badge has no old Power product"
        );
    }
    if ready
        .iter()
        .any(|ready| fixture.sim.resolve(ready.type_id) == name)
    {
        assert!(item.is_ready, "the actual completed factory draws Ready");
    }
    let rects: Vec<_> = view
        .items
        .iter()
        .map(|item| {
            let rect = item.rect;
            jimao_gui::Rect::new(
                rect.x.round() as i32,
                rect.y.round() as i32,
                rect.w.round() as i32,
                rect.h.round() as i32,
            )
        })
        .collect();
    let x = (item.rect.x + item.rect.w / 2.0).round() as i32;
    let y = (item.rect.y + item.rect.h / 2.0).round() as i32;
    let (is_right, shift) = match press {
        CameoPress::Left => (false, false),
        CameoPress::Right { shift } => (true, shift),
    };

    let (fired_slot, right_marker) =
        crate::app::input::chrome_input::press_cameo(&rects, x, y, is_right)
            .expect("the cameo fires on the press");
    assert_eq!(fired_slot, slot);
    assert_eq!(right_marker, is_right);
    let action = hit_test_item(&view.items[fired_slot], right_marker, shift);
    let SidebarAction::CameoPress {
        type_id,
        right,
        shift,
        at_build_limit,
    } = action
    else {
        panic!("build gadget must reach the ordinary cameo decision");
    };
    assert_eq!(type_id, name);
    let dispatched_press = if right {
        CameoPress::Right { shift }
    } else {
        CameoPress::Left
    };
    assert_eq!(dispatched_press, press);
    let category = production::category_for_object(fixture.rules.object(&type_id).unwrap());
    let click = sidebar_eva::cameo_click(
        &queue,
        category,
        fixture.sim.interner().get(&type_id),
        fixture
            .projection
            .model
            .cameo_factory(
                &fixture.sim,
                fixture.owner,
                fixture.sim.interner().get(&type_id).unwrap(),
            )
            .map(|factory| factory.cameo_state()),
        fixture
            .projection
            .model
            .cameo_request(fixture.sim.interner().get(&type_id).unwrap()),
        dispatched_press,
        at_build_limit,
    );
    if click.clear_building_placement {
        fixture.input.cancel_building_placement();
    }
    fixture.projection.model.record_cameo_click(
        &fixture.sim,
        &fixture.rules,
        fixture.owner,
        fixture.sim.interner().get(&type_id).unwrap(),
        click,
    );

    click
}

fn press_ready_cameo(fixture: &mut Fixture, name: &str, tab: SidebarTab) -> bool {
    let click = press_cameo(fixture, name, tab, CameoPress::Left);
    assert!(
        click.sound,
        "ready presses retain the ordinary GUI sound request"
    );
    assert_eq!(click.eva, None);
    assert_eq!(click.order, Some(CameoOrder::Place));
    assert!(!click.clear_building_placement);
    let type_id = fixture
        .projection
        .model
        .cameo_factory(
            &fixture.sim,
            fixture.owner,
            fixture.sim.interner().get(name).unwrap(),
        )
        .unwrap()
        .complete_object()
        .unwrap()
        .type_id;
    let product = production::ready_building_entity_for_owner(
        &fixture.sim,
        &fixture.rules,
        fixture.owner,
        type_id,
    )
    .expect("completed product comes from the authoritative House factory");
    fixture
        .sim
        .object_find_factory(&fixture.rules, product, false, false)
        .expect("the actual held object finds its healthy retail builder");
    fixture.input.begin_building_placement(
        fixture.sim.interner().resolve(type_id),
        product,
        fixture.owner,
    )
}

fn arm_gapowr_with_preview(fixture: &mut Fixture) -> production::BuildingPlacementPreview {
    assert!(press_ready_cameo(fixture, "GAPOWR", SidebarTab::Building));
    let preview = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        "GAPOWR",
        8,
        4,
        Some(fixture.rules.overlay_registry()),
    )
    .expect("armed ready factory supplies its real placement preview");
    assert!(preview.valid, "clear adjacent healthy-yard placement site");
    fixture.input.building_placement_preview = Some(preview.clone());
    preview
}

#[test]
fn a_captured_construction_yard_clears_the_local_placement() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    arm_gapowr_with_preview(&mut fixture);
    let owner = fixture.owner;
    let other = fixture.sim.intern("Russians");
    consume_lifecycle_output(
        &mut fixture,
        &LifecycleOutput::ConstructionYardCaptured { owner: other },
        Some(owner),
    );
    assert_eq!(fixture.input.building_placement_issuer(), Some(owner));
    consume_lifecycle_output(
        &mut fixture,
        &LifecycleOutput::ConstructionYardCaptured { owner },
        Some(owner),
    );
    assert_eq!(fixture.input.building_placement_issuer(), None);
    assert!(fixture.input.building_placement_preview.is_none());
    assert_eq!(
        production::ready_buildings_for_owner(
            fixture.sim.interner(),
            fixture.sim.production(),
            &fixture.rules,
            "Americans"
        )
        .len(),
        2
    );
}

fn ready_identities(fixture: &Fixture) -> [(InternedId, u64); 2] {
    ["GAPOWR", "GAPILL"].map(|name| {
        let type_id = fixture.sim.interner().get(name).unwrap();
        let product = production::ready_building_entity_for_owner(
            &fixture.sim,
            &fixture.rules,
            fixture.owner,
            type_id,
        )
        .expect("the paid factory must still hold its completed object");
        (type_id, product)
    })
}

fn ready_product(fixture: &Fixture, name: &str) -> u64 {
    production::ready_building_entity_for_owner(
        &fixture.sim,
        &fixture.rules,
        fixture.owner,
        fixture.sim.interner().get(name).unwrap(),
    )
    .expect("completed product identity remains owned by its House factory")
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_ready_buildings_wait_for_a_powered_construction_yard() {
    let ready = |fixture: &Fixture| {
        let power_plant = fixture.sim.interner().get("GAPOWR").unwrap();
        fixture
            .projection
            .model
            .factory_statuses(&fixture.sim, &fixture.rules, fixture.owner)
            .iter()
            .find(|status| status.type_id == power_plant)
            .is_some_and(|status| status.is_ready)
    };
    let take_yard_offline = |fixture: &mut Fixture| {
        let product = ready_product(fixture, "GAPOWR");
        let yard = fixture
            .sim
            .object_find_factory(&fixture.rules, product, false, false)
            .unwrap();
        fixture
            .sim
            .entity_mut_for_test(yard)
            .unwrap()
            .set_building_online_for_test(false);
        (product, yard)
    };

    let Some(mut stock) = paid_ready_fixture() else {
        return;
    };
    let (product, yard) = take_yard_offline(&mut stock);
    assert!(ready(&stock));
    assert_eq!(
        crate::app::input::dispatch::ready_tab_factory(&stock.sim, &stock.rules, product),
        Some(yard)
    );
    assert_eq!(
        crate::app::input::dispatch::ready_cameo_factory(&stock.sim, &stock.rules, product),
        Some(Some(yard))
    );

    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &crate::rules::ini_parser::IniFile::from_str("[General]\nTogglePowerAllowed=yes\n"),
    ) else {
        return;
    };
    let mut ares = paid_ready_fixture_from(retail).unwrap();
    assert!(ares.rules.ares_form());
    assert!(ready(&ares));
    let (product, yard) = take_yard_offline(&mut ares);
    assert!(!ready(&ares));
    assert_eq!(
        crate::app::input::dispatch::ready_tab_factory(&ares.sim, &ares.rules, product),
        None
    );
    assert_eq!(
        crate::app::input::dispatch::ready_cameo_factory(&ares.sim, &ares.rules, product),
        None
    );
    ares.sim
        .entity_mut_for_test(yard)
        .unwrap()
        .set_building_online_for_test(true);
    assert!(ready(&ares));
    assert_eq!(
        crate::app::input::dispatch::ready_cameo_factory(&ares.sim, &ares.rules, product),
        Some(Some(yard))
    );
}

fn submit_ready_building(
    fixture: &mut Fixture,
    name: &str,
    tab: SidebarTab,
    cell: (u16, u16),
) -> CommandEnvelope {
    assert!(press_ready_cameo(fixture, name, tab));
    submit_current_building(fixture, cell)
}

fn submit_current_building(fixture: &mut Fixture, cell: (u16, u16)) -> CommandEnvelope {
    let name = fixture
        .input
        .targeting_mode
        .as_ref()
        .and_then(TargetingMode::as_building_placement)
        .expect("the current actual product type supplies PLACE")
        .to_string();
    let preview = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        &name,
        cell.0,
        cell.1,
        Some(fixture.rules.overlay_registry()),
    )
    .expect("ready object's real preview");
    assert!(
        preview.in_build_area && preview.foundation_visible,
        "native local proximity/visibility gates admit the PLACE event"
    );
    fixture.input.building_placement_preview = Some(preview);
    assert_eq!(
        fixture.input.building_placement_issuer(),
        Some(fixture.owner)
    );
    let command = CommandEnvelope::new(
        fixture.input.building_placement_issuer().unwrap(),
        fixture.sim.session().tick() + 1,
        Command::PlaceReadyBuilding {
            type_id: fixture.sim.interner().get(&name).unwrap(),
            rx: cell.0,
            ry: cell.1,
        },
    );
    fixture
        .input
        .submit_building_placement(&mut fixture.projection.model);
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
    assert!(fixture.input.building_placement_issuer().is_none());
    command
}

fn cancel_envelope(fixture: &Fixture, name: &str) -> CommandEnvelope {
    CommandEnvelope::new(
        fixture.owner,
        fixture.sim.session().tick() + 1,
        Command::CancelProductionByType {
            type_id: fixture.sim.interner().get(name).unwrap(),
            all: false,
        },
    )
}

fn advance_commands(fixture: &mut Fixture, commands: &[CommandEnvelope]) -> SimFrameOutput {
    fixture.sim.queue_commands(commands.iter().cloned());
    let due = fixture.sim.take_due_commands();
    let visits = fixture
        .projection
        .model
        .production_factory_visits(&fixture.sim);
    let projection = std::cell::RefCell::new(&mut fixture.projection);
    let mut clear_request = |type_id| {
        projection
            .borrow_mut()
            .model
            .clear_production_request(type_id)
    };
    fixture
        .sim
        .advance_app_frame(
            &due,
            &fixture.rules,
            67,
            TickLane::Ordinary,
            &mut FrameEffects::default()
                .with_production_strip(&visits)
                .with_production_request_cleared(&mut clear_request),
        )
        .expect("ordinary authoritative command frame")
}

#[test]
fn submitted_building_is_not_reoffered_by_tab_before_place_receipt() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let published = advance_commands(&mut fixture, &[]);
    consume_frame_outputs(&mut fixture, &published, Some(owner));
    let type_id = fixture.sim.interner().get("GAPOWR").unwrap();
    let product = ready_product(&fixture, "GAPOWR");
    assert_eq!(
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Building,),
        Some((type_id, product)),
    );

    let _pending_place =
        submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    assert_eq!(ready_product(&fixture, "GAPOWR"), product);

    assert_eq!(
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Building,),
        None,
        "a submitted product is not offered again while PLACE awaits receipt",
    );

    assert!(press_ready_cameo(
        &mut fixture,
        "GAPOWR",
        SidebarTab::Building,
    ));
}

#[test]
#[ignore = "slow; CI runs it"]
fn loaded_ready_tabs_wait_for_the_saved_factory_changed_edge() {
    for already_published in [false, true] {
        let Some(mut fixture) = paid_ready_fixture() else {
            return;
        };
        let owner = fixture.owner;

        let overlays = crate::sim::overlay_grid::OverlayGrid::new(
            fixture.sim.session().map_width(),
            fixture.sim.session().map_height(),
        );
        *fixture.sim.overlay_grid_mut_for_test() = Some(overlays);
        if already_published {
            let published = advance_commands(&mut fixture, &[]);
            consume_frame_outputs(&mut fixture, &published, Some(owner));
        }
        let product = ready_product(&fixture, "GAPOWR");
        let type_id = fixture.sim.interner().get("GAPOWR").unwrap();
        roundtrip_fixture_save(&mut fixture, "ready-tab-history");

        assert_eq!(
            fixture.projection.model.ready_building_for_tab(
                &fixture.sim,
                owner,
                SidebarTab::Building,
            ),
            None,
        );
        assert_eq!(
            fixture.projection.model.ready_building_tabs(
                &fixture.sim,
                &frame_for(&fixture.sim, RuleSet::empty_for_test(), owner),
                owner
            ),
            [true, true],
        );
        let published = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &published, Some(owner));
        assert_eq!(
            fixture.projection.model.ready_building_for_tab(
                &fixture.sim,
                owner,
                SidebarTab::Building,
            ),
            (!already_published).then_some((type_id, product)),
            "only the unconsumed changed edge registers the loaded reference",
        );
    }
}

#[test]
fn building_and_defense_tab_history_outlives_the_single_saved_retry() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let published = advance_commands(&mut fixture, &[]);
    consume_frame_outputs(&mut fixture, &published, Some(owner));
    let held = ready_identities(&fixture);
    let _building = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    let _defense = submit_ready_building(&mut fixture, "GAPILL", SidebarTab::Defense, (8, 4));
    assert_eq!(ready_identities(&fixture), held);
    assert_eq!(
        fixture
            .input
            .building_placement_view()
            .saved_retry
            .unwrap()
            .product_id,
        Some(held[1].1),
    );
    assert_eq!(
        [SidebarTab::Building, SidebarTab::Defense].map(|tab| {
            fixture
                .projection
                .model
                .ready_building_for_tab(&fixture.sim, owner, tab)
        }),
        [None, None],
        "the overwritten retry does not resurrect the Building tab reference",
    );

    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let published = advance_commands(&mut fixture, &[]);
    consume_frame_outputs(&mut fixture, &published, Some(owner));
    let defense =
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Defense);
    assert!(defense.is_some());
    let cancel = cancel_envelope(&fixture, "GAPOWR");
    for commands in [&[cancel][..], &[][..]] {
        let frame = advance_commands(&mut fixture, commands);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    assert_eq!(
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Building),
        None,
    );
    assert_eq!(
        fixture
            .projection
            .model
            .ready_building_for_tab(&fixture.sim, owner, SidebarTab::Defense),
        defense,
    );
}

fn placement_facts(frame: &SimFrameOutput) -> Vec<LifecycleOutput> {
    frame
        .lifecycle_outputs
        .iter()
        .copied()
        .filter_map(|output| match output {
            LifecycleOutput::BuildingPlacementRetry { .. }
            | LifecycleOutput::BuildingPlacementSucceeded { .. } => Some(output),
            LifecycleOutput::ProductionFactoryAbandoning {
                owner,
                category: ProductionCategory::Building | ProductionCategory::Defense,
                ..
            } => Some(LifecycleOutput::BuildingProductionAbandoned { owner }),
            _ => None,
        })
        .collect()
}

fn consume_frame_outputs(
    fixture: &mut Fixture,
    frame: &SimFrameOutput,
    local_house: Option<InternedId>,
) -> usize {
    frame
        .lifecycle_outputs
        .iter()
        .filter(|output| consume_lifecycle_output(fixture, output, local_house))
        .count()
}

fn consume_lifecycle_output(
    fixture: &mut Fixture,
    output: &LifecycleOutput,
    local_house: Option<InternedId>,
) -> bool {
    let ares = fixture.rules.ares();
    if let Some(cursor_clear) =
        fixture
            .projection
            .model
            .apply_lifecycle_output(output, local_house, ares)
    {
        fixture
            .input
            .apply_lifecycle_output(&cursor_clear, local_house);
    }
    fixture.input.apply_lifecycle_output(output, local_house)
}

fn start_mixed_infantry_queue(fixture: &mut Fixture) -> (u64, u64) {
    let commands: Vec<_> = ["E1", "ENGINEER"]
        .map(|name| {
            CommandEnvelope::new(
                fixture.owner,
                fixture.sim.session().tick() + 1,
                Command::QueueProduction {
                    type_id: fixture.sim.interner().get(name).unwrap(),
                },
            )
        })
        .into();
    let frame = advance_commands(fixture, &commands);
    consume_frame_outputs(fixture, &frame, Some(fixture.owner));

    let click = press_cameo(fixture, "E1", SidebarTab::Infantry, CameoPress::Left);
    assert_eq!(click.order, Some(CameoOrder::Produce));
    let factory = fixture
        .sim
        .production()
        .factories()
        .view(fixture.owner, ProductionCategory::Infantry)
        .unwrap();
    assert_eq!(fixture.sim.resolve(factory.object.unwrap().type_id), "E1");
    (
        factory.construction_order(),
        factory.object.unwrap().entity_id.unwrap(),
    )
}

#[test]
#[ignore = "slow; CI runs it"]
fn retail_spy_stolen_soviet_tech_admits_and_delivers_chrono_ivan() {
    use crate::sim::spy_infiltration::InfiltrationEffect;

    let Some(mut fixture) = stock_base_fixture(
        "Americans",
        &[
            ("GACNST", 4),
            ("GAPOWR", 11),
            ("GAPILE", 18),
            ("GATECH", 25),
        ],
        false,
    ) else {
        return;
    };
    let owner = fixture.owner;
    fixture
        .sim
        .session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let enemy = fixture.sim.intern("Russians");

    let mut house = HouseState::new(enemy, 1, Some(enemy), true, 0, 10);
    house.project_country_mults(&fixture.rules, fixture.sim.interner());
    fixture.sim.houses_mut_for_test().register(house);
    let laboratory = fixture
        .sim
        .spawn_object_at_height("NATECH", "Russians", 18, 20, 0, 0, &fixture.rules)
        .expect("healthy enemy stock Battle Lab");
    let spy = fixture
        .sim
        .spawn_object_at_height("SPY", "Americans", 14, 20, 0, 0, &fixture.rules)
        .expect("stock Spy starts outside the Battle Lab");
    let laboratory_health = fixture
        .sim
        .entities()
        .get(laboratory)
        .unwrap()
        .health
        .current();
    let ivan = fixture.sim.interner().get("CIVAN").unwrap();
    assert!(fixture.rules.is_build_tech("NATECH"));
    assert_eq!(
        fixture
            .rules
            .object("NATECH")
            .unwrap()
            .ai_base_planning_side,
        1
    );
    assert!(
        fixture
            .rules
            .object("CIVAN")
            .unwrap()
            .requires_stolen_soviet_tech
    );
    assert!(
        fixture
            .sim
            .infiltrator_building_action(spy, laboratory, &fixture.rules)
    );

    let mut quiet_frames = 0;
    for _ in 0..64 {
        let frame = advance_commands(&mut fixture, &[]);
        let local_recheck = frame.lifecycle_outputs.iter().any(|output| {
            matches!(output, LifecycleOutput::SidebarRecalculated { owner: reached } if *reached == owner)
        });
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        quiet_frames = if local_recheck { 0 } else { quiet_frames + 1 };
        if quiet_frames == 2 {
            break;
        }
    }
    assert_eq!(
        quiet_frames, 2,
        "the supplied base must settle before infiltration"
    );
    assert!(fixture.projection.model.needs_cameo_seed(owner));
    let initial = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    assert!(
        initial
            .items
            .iter()
            .any(|item| item.type_id == "E1" && item.enabled)
    );
    assert!(!initial.items.iter().any(|item| item.type_id == "CIVAN"));
    assert!(!fixture.projection.model.needs_cameo_seed(owner));
    assert!(
        production::all_build_options_for_owner(&fixture.sim, &fixture.rules, "Americans")
            .iter()
            .any(|option| option.type_id == ivan && !option.visible_in_sidebar()),
        "the stock Soviet stolen-tech gate must be closed before entry"
    );

    let capture = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::CaptureBuilding {
            engineer_id: spy,
            target_building_id: laboratory,
        },
    );
    let mut entered = false;
    for step in 0..600 {
        let frame = advance_commands(
            &mut fixture,
            if step == 0 {
                std::slice::from_ref(&capture)
            } else {
                &[]
            },
        );
        let tech_entry = frame.sound_events.iter().any(|event| {
            matches!(event, SimSoundEvent::BuildingInfiltrated {
                owner: target_owner,
                infiltrator,
                effect: InfiltrationEffect::Tech,
                ..
            } if *target_owner == enemy && *infiltrator == owner)
        });
        let recheck = frame.lifecycle_outputs.iter().position(|output| {
            matches!(output, LifecycleOutput::SidebarRecalculated { owner: reached } if *reached == owner)
        });
        if !tech_entry {
            assert!(
                recheck.is_none(),
                "an unrelated local request would mask the Spy writer"
            );
        }
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        let view = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
        if !tech_entry {
            assert!(!view.items.iter().any(|item| item.type_id == "CIVAN"));
            continue;
        }
        assert!(
            fixture
                .sim
                .entities()
                .get(spy)
                .is_none_or(|actor| !actor.lifecycle.object_alive()),
            "the real entry consumes the Spy before the House suffix"
        );
        assert!(
            production::all_build_options_for_owner(&fixture.sim, &fixture.rules, "Americans")
                .iter()
                .any(|option| option.type_id == ivan && option.enabled),
            "the entry must actually grant Soviet tech before testing sidebar admission"
        );
        let addition = frame.lifecycle_outputs.iter().position(|output| {
            matches!(output, LifecycleOutput::SidebarConstructionOption { owner: reached, type_id } if *reached == owner && *type_id == ivan)
        });
        assert!(
            addition.is_some(),
            "stock Spy stole Soviet tech, but its entry frame did not admit CIVAN through House+1FC"
        );
        assert!(recheck.is_some_and(|recheck| addition.unwrap() < recheck));
        assert!(
            view.items
                .iter()
                .any(|item| item.type_id == "CIVAN" && item.enabled)
        );
        assert!(!fixture.projection.model.needs_cameo_seed(owner));
        entered = true;
        break;
    }
    assert!(
        entered,
        "the ordinary CaptureBuilding order must reach the Battle Lab"
    );
    let target = fixture.sim.entities().get(laboratory).unwrap();
    assert_eq!(target.owner(), enemy);
    assert_eq!(target.health.current(), laboratory_health);

    let click = press_cameo(
        &mut fixture,
        "CIVAN",
        SidebarTab::Infantry,
        CameoPress::Left,
    );
    assert_eq!(click.order, Some(CameoOrder::Produce));
    let credits_before = production::credits_for_owner(&fixture.sim, "Americans");
    let spent_before = fixture.sim.houses()[&owner].economy().spent_credits();
    let cost = fixture.sim.cost_of(
        owner,
        fixture.rules.object("CIVAN").unwrap(),
        &fixture.rules,
    );
    let produce = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::QueueProduction { type_id: ivan },
    );
    let mut held = None;
    let mut delivered = false;
    for step in 0..4096 {
        let frame = advance_commands(
            &mut fixture,
            if step == 0 {
                std::slice::from_ref(&produce)
            } else {
                &[]
            },
        );
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
        if let Some(product) = fixture
            .sim
            .production()
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .and_then(|factory| factory.object)
        {
            assert_eq!(product.type_id, ivan);
            let id = product
                .entity_id
                .expect("the Factory holds its actual CIVAN");
            assert!(held.is_none_or(|previous| previous == id));
            held = Some(id);
        }
        if held.is_some_and(|id| {
            fixture.sim.entities().get(id).is_some_and(|product| {
                product.lifecycle.object_alive() && !product.lifecycle.in_limbo()
            })
        }) {
            delivered = true;
            break;
        }
    }
    assert!(
        delivered,
        "the paid held CIVAN must leave the real barracks"
    );
    assert!(production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Americans").is_empty());
    assert_eq!(
        production::credits_for_owner(&fixture.sim, "Americans"),
        credits_before - cost
    );
    assert_eq!(
        fixture.sim.houses()[&owner].economy().spent_credits(),
        spent_before + cost
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn selling_barracks_retains_paid_clock_and_queued_dark_cameo_until_house_recheck() {
    let Some(mut fixture) = stock_base_fixture(
        "Russians",
        &[
            ("NACNST", 4),
            ("NAPOWR", 11),
            ("NAHAND", 18),
            ("NARADR", 25),
        ],
        true,
    ) else {
        return;
    };
    assert!(fixture.rules.has_buildup("NAHAND"));
    let owner = fixture.owner;
    let barracks = fixture
        .sim
        .entities()
        .values()
        .find(|entity| fixture.sim.resolve(entity.type_ref()) == "NAHAND")
        .unwrap()
        .stable_id();
    for _ in 0..8 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    let initial = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    assert!(
        initial
            .items
            .iter()
            .any(|item| item.type_id == "E2" && item.enabled)
    );
    assert!(
        initial
            .items
            .iter()
            .any(|item| item.type_id == "FLAKT" && item.enabled)
    );
    let commands = ["E2", "E2", "FLAKT"].map(|name| {
        CommandEnvelope::new(
            owner,
            fixture.sim.session().tick() + 1,
            Command::QueueProduction {
                type_id: fixture.sim.interner().get(name).unwrap(),
            },
        )
    });
    let frame = advance_commands(&mut fixture, &commands);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    for _ in 0..8 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    let before = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    let head = before
        .items
        .iter()
        .find(|item| item.type_id == "E2")
        .unwrap();
    assert!(head.progress > 0.0 && head.progress < 1.0);
    assert_eq!(head.queued_count, 2);
    assert!(fixture.sim.houses()[&owner].economy().spent_credits() > 0);
    let identities = fixture.projection.model.cameo_strips().saved_identities();
    let sale = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::SellBuilding {
            entity_id: barracks,
        },
    );
    let mut frame = advance_commands(&mut fixture, &[sale]);
    let mut live_sale_frames = 0;
    let mut saw_clock = false;
    let mut saw_ready = false;
    loop {
        let on_map = fixture
            .sim
            .entities()
            .get(barracks)
            .is_some_and(|entity| !entity.in_limbo());
        if !on_map {
            break;
        }
        assert!(frame.lifecycle_outputs.iter().all(|output| {
            !matches!(output, LifecycleOutput::SidebarRecalculated { owner: reached } if *reached == owner)
        }), "settled sale does not itself request a House pass before map exit");
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        let view = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
        assert_eq!(
            fixture.projection.model.cameo_strips().saved_identities(),
            identities
        );
        let head = view.items.iter().find(|item| item.type_id == "E2").unwrap();
        let tail = view
            .items
            .iter()
            .find(|item| item.type_id == "FLAKT")
            .unwrap();
        assert!(head.enabled && !head.is_on_hold);
        if head.is_ready {

            assert!(!head.is_building_this_type);
            assert_eq!(head.progress, 1.0);
            if !saw_ready {
                assert_eq!(
                    press_cameo(&mut fixture, "E2", SidebarTab::Infantry, CameoPress::Left).order,
                    Some(CameoOrder::Place),
                    "a stopped complete mobile reaches Select's producer query/event path"
                );
            }
            saw_ready = true;
        } else {
            assert!(head.is_building_this_type);
            saw_clock = true;
        }
        assert!(head.progress > 0.0);
        assert_eq!(head.queued_count, 2);
        assert!(!tail.enabled && !tail.at_build_limit && !tail.is_building_this_type);
        assert_eq!(tail.queued_count, 1);
        live_sale_frames += 1;
        if live_sale_frames == 1 {
            assert_eq!(
                press_cameo(
                    &mut fixture,
                    "E2",
                    SidebarTab::Infantry,
                    CameoPress::Right { shift: false }
                )
                .order,
                Some(CameoOrder::Suspend)
            );
            assert_eq!(
                press_cameo(
                    &mut fixture,
                    "FLAKT",
                    SidebarTab::Infantry,
                    CameoPress::Right { shift: false }
                )
                .order,
                Some(CameoOrder::Abandon { all: false })
            );
            assert_eq!(
                press_cameo(
                    &mut fixture,
                    "FLAKT",
                    SidebarTab::Infantry,
                    CameoPress::Left
                )
                .order,
                Some(CameoOrder::Produce)
            );
        }
        assert!(
            live_sale_frames < 256,
            "fixture sale must reach ordinary Limbo"
        );
        frame = advance_commands(&mut fixture, &[]);
    }
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    assert!(
        live_sale_frames > 1,
        "physical buildup keeps the paid Factory live during sale"
    );
    assert!(
        saw_clock && saw_ready,
        "fixture exercises both native linked drawing arms"
    );
    for _ in 0..8 {
        let view = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
        if view.items.is_empty() {
            assert!(
                production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Russians")
                    .is_empty()
            );
            return;
        }
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    panic!("terminal sale's House +1FC pass must prune the retained Infantry entries");
}

#[test]
#[ignore = "requires configured retail assets; binds real power-plant sale buildup"]
fn paid_user_hold_stays_stopped_after_a_power_building_sale_refresh() {
    let Some(mut fixture) = stock_base_fixture(
        "Russians",
        &[
            ("NACNST", 4),
            ("NAPOWR", 11),
            ("NAPOWR", 18),
            ("NAHAND", 25),
        ],
        true,
    ) else {
        return;
    };
    assert!(fixture.rules.has_buildup("NAPOWR"));

    *fixture.sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(
        fixture.sim.session().map_width(),
        fixture.sim.session().map_height(),
    ));
    let owner = fixture.owner;
    for _ in 0..8 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    let _ = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    let e2 = fixture.sim.interner().get("E2").unwrap();
    let commands = [0, 1].map(|_| {
        CommandEnvelope::new(
            owner,
            fixture.sim.session().tick() + 1,
            Command::QueueProduction { type_id: e2 },
        )
    });
    let frame = advance_commands(&mut fixture, &commands);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    for _ in 0..8 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    let factory = fixture
        .sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    let held_id = factory.object.unwrap().entity_id.unwrap();
    let order = factory.construction_order();
    assert!(factory.progress > 0 && factory.progress < production::PRODUCTION_STEPS);
    let press = press_cameo(
        &mut fixture,
        "E2",
        SidebarTab::Infantry,
        CameoPress::Right { shift: false },
    );
    assert_eq!(press.order, Some(CameoOrder::Suspend));
    assert_eq!(press.eva, Some(sidebar_eva::EVA_ON_HOLD));
    let suspend = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::SuspendProduction {
            category: ProductionCategory::Infantry,
        },
    );
    let frame = advance_commands(&mut fixture, &[suspend]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    let progress = fixture
        .sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap()
        .progress;
    let spent = fixture.sim.houses()[&owner].economy().spent_credits();
    assert!(spent > 0);
    let power = fixture
        .sim
        .entities()
        .values()
        .find(|entity| fixture.sim.resolve(entity.type_ref()) == "NAPOWR")
        .unwrap()
        .stable_id();
    let sale = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::SellBuilding { entity_id: power },
    );
    let mut frame = advance_commands(&mut fixture, &[sale]);
    for step in 0..1024 {
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        let factory = fixture
            .sim
            .production()
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .unwrap();
        assert_eq!(factory.progress, progress);
        assert_eq!(factory.construction_order(), order);
        assert_eq!(factory.object.unwrap().entity_id, Some(held_id));
        assert_eq!(
            fixture.sim.houses()[&owner].economy().spent_credits(),
            spent
        );
        let view = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
        let head = view.items.iter().find(|item| item.type_id == "E2").unwrap();
        assert!(
            head.is_on_hold && !head.is_building_this_type,
            "user HOLD survives ordinary House rate refresh at sale step {step}"
        );
        assert_eq!(head.queued_count, 2);
        if fixture
            .sim
            .entities()
            .get(power)
            .is_none_or(|entity| entity.in_limbo())
        {
            break;
        }
        assert!(step < 1023, "real power-building sale must finish");
        frame = advance_commands(&mut fixture, &[]);
    }
    fixture
        .sim
        .session_mut_for_test()
        .set_map_name_for_test("HOLD-RESUME.MAP".into());
    fixture.sim.publish_scenario_started();
    let before_factories = fixture.sim.production().factories().clone();
    let before_wallet = fixture.sim.houses()[&owner].economy().clone();
    roundtrip_fixture_save(&mut fixture, "paid-user-hold");
    assert_eq!(
        *fixture.sim.production().factories(),
        before_factories,
        "saved Factory authorities"
    );
    assert_eq!(
        *fixture.sim.houses()[&owner].economy(),
        before_wallet,
        "saved paid wallet"
    );

    assert!(fixture.sim.entities().get(held_id).unwrap().in_limbo());
    let restored_view = refresh_fixture_sidebar(&mut fixture, SidebarTab::Infantry);
    let restored = restored_view
        .items
        .iter()
        .find(|item| item.type_id == "E2")
        .unwrap();
    assert!(restored.is_on_hold && !restored.is_building_this_type);
    assert_eq!(restored.queued_count, 2);
    assert_eq!(
        press_cameo(
            &mut fixture,
            "E2",
            SidebarTab::Infantry,
            CameoPress::Right { shift: false }
        )
        .order,
        Some(CameoOrder::Abandon { all: false })
    );
    let resume = press_cameo(&mut fixture, "E2", SidebarTab::Infantry, CameoPress::Left);
    assert_eq!(resume.order, Some(CameoOrder::Produce));
    assert_eq!(resume.eva, Some(sidebar_eva::EVA_TRAINING));
    let command = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::QueueProduction { type_id: e2 },
    );
    let frame = advance_commands(&mut fixture, &[command]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    let factory = fixture
        .sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    assert_eq!(factory.construction_order(), order);
    assert_eq!(factory.object.unwrap().entity_id, Some(held_id));
    assert!(factory.is_running());
    let mut delivered = false;
    for _ in 0..1024 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        if fixture
            .sim
            .entities()
            .get(held_id)
            .is_some_and(|entity| !entity.in_limbo())
        {
            delivered = true;
            break;
        }
    }
    assert!(delivered, "resumed same paid E2 must reach the real exit");
    let successor = fixture
        .sim
        .production()
        .factories()
        .view(owner, ProductionCategory::Infantry)
        .unwrap();
    assert_eq!(successor.construction_order(), order);
    assert_ne!(successor.object.unwrap().entity_id, Some(held_id));
    let queued = production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Russians");
    assert_eq!(queued.len(), 1, "resume did not append a third E2");
    assert_eq!(
        fixture.sim.houses()[&owner].economy().spent_credits(),
        fixture
            .sim
            .cost_of(owner, fixture.rules.object("E2").unwrap(), &fixture.rules)
    );
}

fn assert_old_infantry_cameo_released(fixture: &mut Fixture, order: u64) {
    let old_type = fixture.sim.interner().get("E1").unwrap();
    let successor = fixture.sim.interner().get("ENGINEER").unwrap();
    let factory = fixture
        .projection
        .model
        .cameo_factory(&fixture.sim, fixture.owner, successor)
        .expect("Begin links the promoted ENGINEER to the retained Factory");
    assert_eq!(factory.construction_order(), order);
    assert_eq!(factory.object.unwrap().type_id, successor);
    assert!(factory.is_running());
    assert!(
        fixture
            .projection
            .model
            .cameo_factory(&fixture.sim, fixture.owner, old_type)
            .is_none(),
        "HouseAbandon4FAB74→Strip6ABBDF clears E1 before successor promotion"
    );
    assert!(
        fixture
            .projection
            .model
            .factory_statuses(&fixture.sim, &fixture.rules, fixture.owner)
            .iter()
            .all(|status| status.type_id != old_type),
        "the old cameo must not draw the successor's clock or Hold"
    );
    let preview = arm_gapowr_with_preview(fixture);
    let pending = fixture.input.targeting_mode.clone();
    let click = press_cameo(
        fixture,
        "E1",
        SidebarTab::Infantry,
        CameoPress::Right { shift: false },
    );
    assert_eq!(click.order, None, "no E1 copy remains queued");
    assert!(!click.sound);
    assert!(!click.clear_building_placement);
    assert_eq!(fixture.input.targeting_mode, pending);
    let retained = fixture.input.building_placement_preview.as_ref().unwrap();
    assert_same_preview(retained, &preview);
}

#[test]
fn mixed_infantry_cancel_clears_old_cameo_before_same_factory_promotion() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let (order, product) = start_mixed_infantry_queue(&mut fixture);
    let owner = fixture.owner;
    let queued_cancel = cancel_envelope(&fixture, "ENGINEER");
    let frame = advance_commands(&mut fixture, &[queued_cancel]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    assert_eq!(
        fixture
            .projection
            .model
            .cameo_factory(
                &fixture.sim,
                owner,
                fixture.sim.interner().get("E1").unwrap()
            )
            .unwrap()
            .construction_order(),
        order,
        "queued-only removal keeps the active Factory link"
    );
    let enqueue = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::QueueProduction {
            type_id: fixture.sim.interner().get("ENGINEER").unwrap(),
        },
    );
    let suspend = CommandEnvelope::new(
        owner,
        fixture.sim.session().tick() + 1,
        Command::SuspendProduction {
            category: ProductionCategory::Infantry,
        },
    );
    let frame = advance_commands(&mut fixture, &[enqueue, suspend]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    assert_eq!(
        press_cameo(
            &mut fixture,
            "E1",
            SidebarTab::Infantry,
            CameoPress::Right { shift: false }
        )
        .order,
        Some(CameoOrder::Abandon { all: false })
    );
    let cancel = cancel_envelope(&fixture, "E1");
    let frame = advance_commands(&mut fixture, &[cancel]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    assert!(!fixture.sim.entities().contains(product));
    assert_old_infantry_cameo_released(&mut fixture, order);
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn mixed_infantry_delivery_clears_old_cameo_before_same_factory_promotion() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let (order, product) = start_mixed_infantry_queue(&mut fixture);
    let owner = fixture.owner;
    let successor = fixture.sim.interner().get("ENGINEER").unwrap();
    for _ in 0..4096 {
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
        if fixture
            .sim
            .production()
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .is_some_and(|factory| {
                factory
                    .object
                    .is_some_and(|object| object.type_id == successor)
            })
        {
            break;
        }
    }
    let delivered = fixture
        .sim
        .entities()
        .get(product)
        .expect("successful delivery retains the E1");
    assert!(!delivered.lifecycle.in_limbo());
    assert!(delivered.lifecycle.cell_marked());
    assert_old_infantry_cameo_released(&mut fixture, order);
}

#[test]
fn mixed_infantry_terminal_delivery_clears_old_cameo_before_same_factory_promotion() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let (order, product) = start_mixed_infantry_queue(&mut fixture);
    let owner = fixture.owner;
    for _ in 0..4096 {
        if fixture
            .sim
            .production()
            .factories()
            .view(owner, ProductionCategory::Infantry)
            .is_some_and(|factory| factory.complete_object().is_some())
        {
            break;
        }
        let frame = advance_commands(&mut fixture, &[]);
        consume_frame_outputs(&mut fixture, &frame, Some(owner));
    }
    let producer = fixture
        .sim
        .object_find_factory(&fixture.rules, product, false, true)
        .expect("the actual paid E1 finds its barracks");
    assert!(
        fixture
            .sim
            .production()
            .factories()
            .building_factory(producer)
            .is_none()
    );
    let contact = fixture
        .sim
        .spawn_object("E1", "Americans", 25, 25, 0, &fixture.rules)
        .unwrap();
    assert_eq!(
        crate::sim::radio::transmit(
            &mut fixture.sim,
            contact,
            producer,
            crate::sim::radio::RadioMessage::Hello,
            crate::sim::radio::RadioPayload::default(),
            &fixture.rules,
            &mut FrameEffects::default(),
        )
        .code(),
        1
    );
    assert!(
        fixture
            .sim
            .entities()
            .get(producer)
            .unwrap()
            .seldom
            .radio_contacts
            .first_free()
            .is_none()
    );
    let credits = production::credits_for_owner(&fixture.sim, "Americans");
    let frame = advance_commands(&mut fixture, &[]);
    consume_frame_outputs(&mut fixture, &frame, Some(owner));
    assert!(
        !fixture.sim.entities().contains(product),
        "the busy terminal refusal destroys the held E1"
    );
    assert!(
        production::credits_for_owner(&fixture.sim, "Americans")
            >= credits
                + fixture
                    .sim
                    .cost_of(owner, fixture.rules.object("E1").unwrap(), &fixture.rules)
    );
    assert_old_infantry_cameo_released(&mut fixture, order);
}

fn install_late_stationary_blocker(fixture: &mut Fixture, cell: (u16, u16)) -> u64 {

    fixture
        .sim
        .spawn_object("GAPILL", "Americans", cell.0, cell.1, 0, &fixture.rules)
        .expect("independent stationary GAPILL blocks the admitted site")
}

fn assert_current_matches_native(fixture: &Fixture, expected: &serde_json::Value) {
    assert_eq!(
        fixture
            .input
            .targeting_mode
            .as_ref()
            .and_then(TargetingMode::as_building_placement),
        expected["current_type"].as_str(),
    );
    let product_present = match fixture.input.targeting_mode.as_ref() {
        Some(TargetingMode::BuildingPlacement(target)) => target.product_id.is_some(),
        _ => false,
    };
    assert_eq!(product_present, !expected["current_product"].is_null());
    assert_eq!(
        fixture
            .input
            .targeting_mode
            .as_ref()
            .and_then(TargetingMode::as_building_placement)
            .is_some(),
        expected["active_foundation"].as_str() != Some("0x0"),
    );
}

fn assert_saved_matches_native(fixture: &Fixture, expected: &serde_json::Value) {
    assert_eq!(
        fixture
            .input
            .saved_building_placement
            .as_ref()
            .map(|saved| saved.target.type_id()),
        expected["saved_type"].as_str(),
    );
    assert_eq!(
        fixture
            .input
            .saved_building_placement
            .as_ref()
            .is_some_and(|saved| saved.target.product_id.is_some()),
        !expected["saved_product"].is_null(),
    );
    assert_eq!(
        fixture.input.saved_building_placement.is_some(),
        expected["saved_foundation"].as_str() != Some("0x0"),
    );
}

fn assert_same_preview(
    after: &production::BuildingPlacementPreview,
    before: &production::BuildingPlacementPreview,
) {
    assert_eq!(
        (
            after.rx,
            after.ry,
            after.width,
            after.height,
            after.valid,
            after.in_build_area,
            after.foundation_visible,
            &after.reason,
            &after.cells,
            &after.wall_autofill_cells,
        ),
        (
            before.rx,
            before.ry,
            before.width,
            before.height,
            before.valid,
            before.in_build_area,
            before.foundation_visible,
            &before.reason,
            &before.cells,
            &before.wall_autofill_cells,
        ),
        "every placement preview field is retained"
    );
}

fn assert_pending_repeat(name: &str, tab: SidebarTab) {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let queue_before: Vec<_> =
        production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Americans")
            .into_iter()
            .map(|item| (item.type_id, item.queue_category, item.state, item.progress))
            .collect();
    let held_before: Vec<_> = [ProductionCategory::Building, ProductionCategory::Defense]
        .map(|category| {
            let factory = fixture
                .sim
                .production()
                .factories()
                .view(fixture.owner, category)
                .unwrap();
            let object = factory.complete_object().unwrap();
            (object.type_id, object.entity_id.unwrap())
        })
        .into_iter()
        .collect();
    let credits_before = production::credits_for_owner(&fixture.sim, "Americans");
    let spent_before = fixture.sim.houses()[&fixture.owner]
        .economy()
        .spent_credits();
    let hash_before = fixture.sim.state_hash();
    let rng_before = (
        fixture.sim.main_rng().logical_state(),
        fixture.sim.scenario_rng().logical_state(),
        fixture.sim.mapgen_rng().logical_state(),
    );
    let preview = arm_gapowr_with_preview(&mut fixture);
    let pending_before = fixture.input.targeting_mode.clone();
    let entered = press_ready_cameo(&mut fixture, name, tab);

    let queue_after: Vec<_> =
        production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Americans")
            .into_iter()
            .map(|item| (item.type_id, item.queue_category, item.state, item.progress))
            .collect();
    assert_eq!(
        queue_after, queue_before,
        "ready clicks cannot edit either factory queue"
    );
    for (type_id, stable_id) in held_before {
        let category = production::category_for_object(
            fixture.rules.object(fixture.sim.resolve(type_id)).unwrap(),
        );
        let object = fixture
            .sim
            .production()
            .factories()
            .view(fixture.owner, category)
            .unwrap()
            .complete_object()
            .unwrap();
        assert_eq!(object.type_id, type_id);
        assert_eq!(object.entity_id, Some(stable_id));
        assert!(
            fixture
                .sim
                .entities()
                .get(stable_id)
                .unwrap()
                .lifecycle
                .in_limbo()
        );
    }
    assert_eq!(
        production::credits_for_owner(&fixture.sim, "Americans"),
        credits_before
    );
    assert_eq!(
        fixture.sim.houses()[&fixture.owner]
            .economy()
            .spent_credits(),
        spent_before
    );
    assert_eq!(fixture.sim.state_hash(), hash_before);
    assert_eq!(
        (
            fixture.sim.main_rng().logical_state(),
            fixture.sim.scenario_rng().logical_state(),
            fixture.sim.mapgen_rng().logical_state(),
        ),
        rng_before,
        "input admission has no simulated RNG side effects"
    );
    assert!(
        !entered,
        "Manual_Place refuses every entry while another placement is pending"
    );
    assert_eq!(
        fixture
            .input
            .targeting_mode
            .as_ref()
            .and_then(TargetingMode::as_building_placement),
        Some("GAPOWR"),
        "the first completed building remains pending"
    );
    assert_eq!(
        fixture.input.targeting_mode, pending_before,
        "a refused entry also retains the actual product and House issuer"
    );
    let after = fixture
        .input
        .building_placement_preview
        .as_ref()
        .expect("pending preview is retained");
    assert_same_preview(after, &preview);
}

#[test]
fn same_ready_cameo_retains_pending_building_and_preview() {
    assert_pending_repeat("GAPOWR", SidebarTab::Building);
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn own_ready_cameo_right_clears_other_category_pending_before_abandon() {
    for shift in [false, true] {
        let Some(mut fixture) = paid_ready_fixture() else {
            return;
        };
        arm_gapowr_with_preview(&mut fixture);
        let identities_before = ready_identities(&fixture);
        let credits_before = production::credits_for_owner(&fixture.sim, "Americans");
        let spent_before = fixture.sim.houses()[&fixture.owner]
            .economy()
            .spent_credits();
        let hash_before = fixture.sim.state_hash();
        let click = press_cameo(
            &mut fixture,
            "GAPILL",
            SidebarTab::Defense,
            CameoPress::Right { shift },
        );

        assert!(click.clear_building_placement);
        assert!(click.sound);
        assert_eq!(click.eva, Some(sidebar_eva::EVA_CANCELED));
        assert_eq!(click.order, Some(CameoOrder::Abandon { all: shift }));
        assert!(fixture.input.targeting_mode.is_none());
        assert!(fixture.input.building_placement_preview.is_none());
        assert_eq!(ready_identities(&fixture), identities_before);
        assert_eq!(
            production::credits_for_owner(&fixture.sim, "Americans"),
            credits_before
        );
        assert_eq!(
            fixture.sim.houses()[&fixture.owner]
                .economy()
                .spent_credits(),
            spent_before
        );
        assert_eq!(
            fixture.sim.state_hash(),
            hash_before,
            "the local prefix clears input before the later Abandon receiver"
        );
        let queue = production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Americans");
        assert_eq!(queue.len(), 2);
        assert!(queue.iter().all(|item| item.state == BuildQueueState::Done));
    }
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn queued_only_cameo_right_retains_pending_and_preview_before_abandon() {
    for shift in [false, true] {
        let Some(mut fixture) = paid_ready_fixture() else {
            return;
        };

        let options =
            production::all_build_options_for_owner(&fixture.sim, &fixture.rules, "Americans");
        for name in ["E1", "ENGINEER"] {
            let type_id = fixture.sim.interner().get(name).unwrap();
            assert!(
                options
                    .iter()
                    .any(|option| option.type_id == type_id && option.visible_in_sidebar()),
                "the retail barracks fixture must expose {name}"
            );
            assert!(
                production::enqueue_by_type(
                    &mut fixture.sim,
                    &fixture.rules,
                    "Americans",
                    name,
                    &mut FrameEffects::default(),
                    false,
                )
                .is_ok()
            );
        }
        let engineer = fixture.sim.interner().get("ENGINEER").unwrap();
        let queue = production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Americans");
        assert!(queue.iter().any(|item| {
            item.type_id == engineer
                && item.queue_category == ProductionCategory::Infantry
                && item.state == BuildQueueState::Queued
        }));
        let preview = arm_gapowr_with_preview(&mut fixture);
        let pending_before = fixture.input.targeting_mode.clone();
        let identities_before = ready_identities(&fixture);
        let hash_before = fixture.sim.state_hash();
        let credits_before = production::credits_for_owner(&fixture.sim, "Americans");
        let click = press_cameo(
            &mut fixture,
            "ENGINEER",
            SidebarTab::Infantry,
            CameoPress::Right { shift },
        );

        assert!(!click.clear_building_placement);
        assert!(click.sound);
        assert_eq!(click.eva, None);
        assert_eq!(click.order, Some(CameoOrder::Abandon { all: shift }));
        assert_eq!(
            fixture
                .input
                .targeting_mode
                .as_ref()
                .and_then(TargetingMode::as_building_placement),
            Some("GAPOWR")
        );
        assert_eq!(fixture.input.targeting_mode, pending_before);
        assert_same_preview(
            fixture.input.building_placement_preview.as_ref().unwrap(),
            &preview,
        );
        assert_eq!(ready_identities(&fixture), identities_before);
        assert_eq!(
            production::credits_for_owner(&fixture.sim, "Americans"),
            credits_before
        );
        assert_eq!(fixture.sim.state_hash(), hash_before);
        let after = production::queue_view_for_owner(&fixture.sim, &fixture.rules, "Americans");
        assert_eq!(
            after
                .iter()
                .map(|item| (item.type_id, item.queue_category, item.state, item.progress))
                .collect::<Vec<_>>(),
            queue
                .iter()
                .map(|item| (item.type_id, item.queue_category, item.state, item.progress))
                .collect::<Vec<_>>(),
            "the gadget prefix does not execute the requested queued-copy Abandon"
        );
    }
}

#[test]
fn a_still_foundation_keeps_its_visibility_until_it_moves() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    fn preview_at(
        fixture: &Fixture,
    ) -> impl FnOnce((u16, u16)) -> Option<production::BuildingPlacementPreview> + '_ {
        move |(rx, ry)| {
            production::placement_preview_for_owner_with_overlays(
                &fixture.sim,
                &fixture.rules,
                "Americans",
                "GAPOWR",
                rx,
                ry,
                Some(fixture.rules.overlay_registry()),
            )
        }
    }
    let owner = fixture.owner;
    let (near, far) = ((8, 4), (25, 25));
    let mut latch = super::FoundationLatch::default();
    let fog = |fixture: &mut Fixture, bits| {
        fixture
            .sim
            .fog_mut_for_test()
            .set_ground_bits_for_test(owner, near.0, near.1, bits);
    };
    fog(&mut fixture, 0);
    let hidden = latch.place(Some(near), preview_at(&fixture)).unwrap();
    assert!(!hidden.foundation_visible);
    fog(&mut fixture, 0x18);
    for still in [Some(near), None] {
        let kept = latch.place(still, preview_at(&fixture)).unwrap();
        assert_eq!((kept.rx, kept.ry), near);
        assert!(!kept.foundation_visible, "{still:?}");
    }
    assert!(
        latch
            .place(Some(far), preview_at(&fixture))
            .unwrap()
            .foundation_visible
    );
    assert!(
        latch
            .place(Some(near), preview_at(&fixture))
            .unwrap()
            .foundation_visible
    );
}

#[test]
fn mixed_slope_preview_uses_proximity_and_preserves_paid_product_lifecycle() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let owner = fixture.owner;
    let product = ready_product(&fixture, "GAPOWR");
    let other_product = ready_product(&fixture, "GAPILL");
    let credits = production::credits_for_owner(&fixture.sim, "Americans");
    let near = (8, 4);
    let far = (25, 25);
    let near_clear = arm_gapowr_with_preview(&mut fixture);
    assert_eq!((near_clear.rx, near_clear.ry), near);
    assert!(near_clear.cells.iter().all(|cell| cell.valid));
    let far_clear = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        "GAPOWR",
        far.0,
        far.1,
        Some(fixture.rules.overlay_registry()),
    )
    .expect("the same paid product has a far preview inside the supplied map");
    assert_eq!(
        far_clear.reason,
        Some(production::BuildingPlacementError::OutOfBuildArea)
    );
    assert!(far_clear.cells.iter().all(|cell| !cell.valid));

    for cell in [near, far] {
        fixture
            .sim
            .resolved_terrain_mut_for_test()
            .as_mut()
            .unwrap()
            .cell_mut_for_test(cell.0, cell.1)
            .unwrap()
            .slope_type = 1;
    }
    let near_mixed = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        "GAPOWR",
        near.0,
        near.1,
        Some(fixture.rules.overlay_registry()),
    )
    .unwrap();
    assert!(!near_mixed.valid);
    assert!(
        near_mixed.in_build_area && near_mixed.foundation_visible,
        "red terrain still passes native local event gates"
    );
    assert_eq!(
        near_mixed.reason,
        Some(production::BuildingPlacementError::BlockedTerrain)
    );
    assert!(near_mixed.cells.iter().any(|cell| cell.valid));
    assert!(near_mixed.cells.iter().any(|cell| !cell.valid));
    let far_mixed = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        "GAPOWR",
        far.0,
        far.1,
        Some(fixture.rules.overlay_registry()),
    )
    .unwrap();
    assert!(!far_mixed.valid);
    assert!(!far_mixed.in_build_area && far_mixed.foundation_visible);
    assert_eq!(
        far_mixed.reason,
        Some(production::BuildingPlacementError::BlockedTerrain),
        "the final terrain refusal must not stand in for the proximity result"
    );
    assert!(
        far_mixed.cells.iter().all(|cell| !cell.valid),
        "proximity denies every far cell, including the otherwise clear cells"
    );
    assert_eq!(ready_product(&fixture, "GAPOWR"), product);

    fixture
        .sim
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(near.0, near.1)
        .unwrap()
        .slope_type = 0;
    fixture
        .sim
        .fog_mut_for_test()
        .set_ground_bits_for_test(owner, near.0, near.1, 0);
    let hidden = production::placement_preview_for_owner_with_overlays(
        &fixture.sim,
        &fixture.rules,
        "Americans",
        "GAPOWR",
        near.0,
        near.1,
        Some(fixture.rules.overlay_registry()),
    )
    .unwrap();
    assert!(
        !hidden.valid,
        "the independent local visibility gate refuses the click"
    );
    assert!(hidden.in_build_area && !hidden.foundation_visible);
    assert!(!hidden.cells[0].valid);
    assert!(hidden.cells[1..].iter().all(|cell| cell.valid));
    assert_eq!(ready_product(&fixture, "GAPOWR"), product);
    fixture
        .sim
        .fog_mut_for_test()
        .set_ground_bits_for_test(owner, near.0, near.1, 0x18);
    fixture
        .sim
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(near.0, near.1)
        .unwrap()
        .slope_type = 1;
    let command = submit_current_building(&mut fixture, near);
    let refused = advance_commands(&mut fixture, &[command]);
    assert_eq!(
        placement_facts(&refused),
        vec![LifecycleOutput::BuildingPlacementRetry { owner }]
    );
    assert_eq!(
        consume_frame_outputs(&mut fixture, &refused, Some(owner)),
        1
    );
    assert_eq!(ready_product(&fixture, "GAPOWR"), product);
    assert_eq!(
        fixture
            .input
            .building_placement_view()
            .current
            .unwrap()
            .product_id(),
        Some(product)
    );
    assert!(fixture.input.saved_building_placement.is_none());
    assert!(fixture.input.cancel_building_placement());
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
    assert_eq!(ready_product(&fixture, "GAPOWR"), product);

    fixture
        .sim
        .resolved_terrain_mut_for_test()
        .as_mut()
        .unwrap()
        .cell_mut_for_test(near.0, near.1)
        .unwrap()
        .slope_type = 0;
    let command = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, near);
    let accepted = advance_commands(&mut fixture, &[command]);
    assert!(
        placement_facts(&accepted).contains(&LifecycleOutput::BuildingPlacementSucceeded { owner })
    );
    consume_frame_outputs(&mut fixture, &accepted, Some(owner));
    let placed = fixture.sim.entities().get(product).unwrap();
    assert!(!placed.lifecycle.in_limbo());
    assert!(placed.lifecycle.cell_marked());
    assert_eq!((placed.position.rx(), placed.position.ry()), near);
    assert!(
        production::ready_building_entity_for_owner(
            &fixture.sim,
            &fixture.rules,
            owner,
            fixture.sim.interner().get("GAPOWR").unwrap(),
        )
        .is_none()
    );
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
    assert!(fixture.input.saved_building_placement.is_none());
    assert_eq!(ready_product(&fixture, "GAPILL"), other_product);
    assert_eq!(
        production::credits_for_owner(&fixture.sim, "Americans"),
        credits,
        "refusal, cursor cancel and placement do not purchase another product"
    );
}

#[test]
#[ignore = "slow; run when changing what it covers"]
fn abandon_then_place_rejects_early_without_retry_or_cannot_deploy() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let product = ready_product(&fixture, "GAPOWR");
    let place = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    let abandon = cancel_envelope(&fixture, "GAPOWR");
    let frame = advance_commands(&mut fixture, &[abandon, place]);

    assert_eq!(frame.tick.executed_commands, 2);
    assert!(!frame.tick.spawned_entities);
    assert_eq!(
        placement_facts(&frame),
        vec![LifecycleOutput::BuildingProductionAbandoned {
            owner: fixture.owner
        }]
    );
    assert!(!frame.sound_events.iter().any(|event| {
        matches!(
            event,
            SimSoundEvent::CannotDeployHere { .. } | SimSoundEvent::BuildingPlaced { .. }
        )
    }));
    let owner = fixture.owner;
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(owner)), 0);
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.saved_building_placement.is_none());
    assert!(fixture.sim.entities().get(product).is_none());
    assert_eq!(
        production::ready_buildings_for_owner(
            fixture.sim.interner(),
            fixture.sim.production(),
            &fixture.rules,
            "Americans"
        )
        .len(),
        1
    );
}

#[test]
fn remote_success_and_retry_facts_do_not_consume_the_local_backup() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let first = submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    let second_product = ready_product(&fixture, "GAPILL");
    let second = submit_ready_building(&mut fixture, "GAPILL", SidebarTab::Defense, (8, 4));
    let frame = advance_commands(&mut fixture, &[first, second]);

    let remote = fixture.sim.intern("Russians");
    for local_house in [None, Some(remote)] {
        assert_eq!(consume_frame_outputs(&mut fixture, &frame, local_house), 0);
        assert!(fixture.input.targeting_mode.is_none());
        let saved = fixture.input.saved_building_placement.as_ref().unwrap();
        assert_eq!(saved.target.type_id(), "GAPILL");
        assert_eq!(saved.target.product_id, Some(second_product));
        assert_eq!(saved.target.owner, fixture.owner);
    }
    let owner = fixture.owner;
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(owner)), 0);
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.saved_building_placement.is_none());
}

#[test]
fn remote_other_category_abandon_does_not_clear_the_current_building() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let preview = arm_gapowr_with_preview(&mut fixture);
    let pending = fixture.input.targeting_mode.clone();
    let abandon = cancel_envelope(&fixture, "GAPILL");
    let frame = advance_commands(&mut fixture, &[abandon]);
    let remote = fixture.sim.intern("Russians");
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(remote)), 0);
    assert_eq!(fixture.input.targeting_mode, pending);
    assert_same_preview(
        fixture.input.building_placement_preview.as_ref().unwrap(),
        &preview,
    );
    let owner = fixture.owner;
    assert_eq!(consume_frame_outputs(&mut fixture, &frame, Some(owner)), 0);
    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
}

#[test]
fn fresh_targeting_reset_drops_current_and_saved_without_consuming_factories() {
    let Some(mut fixture) = paid_ready_fixture() else {
        return;
    };
    let identities = ready_identities(&fixture);
    submit_ready_building(&mut fixture, "GAPOWR", SidebarTab::Building, (8, 4));
    assert!(press_ready_cameo(
        &mut fixture,
        "GAPILL",
        SidebarTab::Defense
    ));
    assert!(fixture.input.saved_building_placement.is_some());
    let hash = fixture.sim.state_hash();
    fixture.input.reset_targeting_for_new_world();

    assert!(fixture.input.targeting_mode.is_none());
    assert!(fixture.input.building_placement_preview.is_none());
    assert!(fixture.input.saved_building_placement.is_none());
    assert!(fixture.input.building_placement_issuer().is_none());
    assert_eq!(ready_identities(&fixture), identities);
    assert_eq!(fixture.sim.state_hash(), hash);
    assert!(press_ready_cameo(
        &mut fixture,
        "GAPOWR",
        SidebarTab::Building
    ));
    assert_eq!(
        fixture.input.building_placement_issuer(),
        Some(fixture.owner)
    );

}
