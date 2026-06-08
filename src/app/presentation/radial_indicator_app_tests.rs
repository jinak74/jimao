use super::*;
#[cfg(feature = "phobos")]
use crate::rules::ini_parser::IniFile;
use crate::sim::command::Command;
use crate::sim::world::{FrameEffects, TickLane};

fn bits_from_control(values: &[serde_json::Value]) -> Vec<u32> {
    values
        .iter()
        .map(|value| u32::from_str_radix(value.as_str().unwrap(), 16).unwrap())
        .collect()
}

fn state(rules: &RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(1);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    for name in ["Americans", "British"] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
    }
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let house = sim.interner().get("Americans");
    sim.session_mut_for_test().set_current_house_for_test(house);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim
}

fn query(sim: &Simulation, rules: &RuleSet, ids: &[u64], ms: u64) -> Vec<RadialIndicatorDraw> {
    let before = (
        sim.state_hash(),
        sim.main_rng().native_state_hex(),
        sim.scenario_rng().native_state_hex(),
        sim.mapgen_rng().native_state_hex(),
    );
    let mut pulse = RangePulse::default();
    let result = build(
        Some(sim),
        Some(&crate::app::presentation::frame::PresentationFrame::of_test(sim, rules)),
        Some(rules),
        ids,
        None,
        None,
        None,
        false,
        true,
        &mut RangePulse::default(),
        &mut pulse,
        &HouseColorMap::new(),
        SurfaceLineViewport {
            camera: [0; 2],
            clip: [0, 0, 1024, 768],
            z_origin_y: 0,
            zoom: 1.,
        },
        ms,
        1,
    )
    .draws;
    assert_eq!(
        before,
        (
            sim.state_hash(),
            sim.main_rng().native_state_hex(),
            sim.scenario_rng().native_state_hex(),
            sim.mapgen_rng().native_state_hex()
        )
    );
    result
}

fn target_query(
    sim: &Simulation,
    rules: &RuleSet,
    armed_super_weapon: Option<&str>,
    pulse: &mut RangePulse,
) -> Vec<RadialIndicatorDraw> {
    let colors = HouseColorMap::from([(
        "Americans".to_owned(),
        crate::rules::house_colors::HouseColorIndex(3),
    )]);
    build(
        Some(sim),
        Some(&crate::app::presentation::frame::PresentationFrame::of_test(sim, rules)),
        Some(rules),
        &[],
        armed_super_weapon,
        None,
        Some((16, 16)),
        false,
        true,
        &mut RangePulse::default(),
        pulse,
        &colors,
        SurfaceLineViewport {
            camera: [0; 2],
            clip: [0, 0, 1024, 768],
            z_origin_y: 0,
            zoom: 1.0,
        },
        0,
        1,
    )
    .draws
}

#[test]
#[ignore = "slow; CI runs it"]
fn large_concentric_outer_ring_keeps_a_bounded_expanding_ring() {
    let patch =
        crate::rules::ini_parser::IniFile::from_str("[NAPSIS]\nPsychicDetectionRadius=100\n");
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
        "XMP03T4.MAP",
        &patch,
    ) else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = state(rules);
    let sensor = sim
        .spawn_object("NAPSIS", "Americans", 16, 16, 0, rules)
        .unwrap();
    let draws = query(&sim, rules, &[sensor], 32);
    let expanding = draws
        .iter()
        .find(|draw| draw.pixel_radius)
        .expect("expanding ring");
    assert!(expanding.radius > 32.0 && expanding.radius < 1024.0);
    let clip = [
        expanding.center[0] - 100,
        expanding.center[1] - 100,
        200,
        200,
    ];
    let mut operations = Vec::new();
    for draw in draws {
        draw.draws(clip, |operation| operations.push(operation));
    }
    assert_eq!(
        operations.len(),
        2,
        "only the bounded expanding ring reaches drawing"
    );
}

#[test]
fn targeting_a_missing_cell_cannot_change_the_simulation_dummy() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = state(rules);
    let tank = sim
        .spawn_object("HTNK", "Americans", 12, 12, 0, rules)
        .unwrap();

    sim.entity_mut_for_test(tank)
        .unwrap()
        .set_archive_target(Some(crate::sim::combat::TargetKind::Cell(
            u16::MAX,
            u16::MAX,
        )));
    let dummy = sim.effective_shared_cell_dummy();
    dummy.stamp_coord(7, 9);
    dummy.set_level_slope(-2, 3);
    let before_dummy = dummy.snapshot();
    let before_hash = sim.state_hash();
    let save = || {
        crate::sim::snapshot::GameSnapshot::save(
            &sim,
            0,
            rules.source_ini_hash(),
            "range-cursor",
            0,
        )
    };
    let before_save = save();
    for cell in [(40, 40), (u16::MAX, u16::MAX)] {
        assert!(
            sim.resolved_terrain()
                .unwrap()
                .native_fixed_cell_index(cell.0 as i16, cell.1 as i16)
                .is_none()
        );
        let draws = build(
            Some(&sim),
            Some(&crate::app::presentation::frame::PresentationFrame::of_test(&sim, rules)),
            Some(rules),
            &[],
            Some("NukeSpecial"),
            None,
            Some(cell),
            false,
            true,
            &mut RangePulse::default(),
            &mut RangePulse::default(),
            &HouseColorMap::new(),
            SurfaceLineViewport {
                camera: [0; 2],
                clip: [0, 0, 1024, 768],
                z_origin_y: 0,
                zoom: 1.0,
            },
            0,
            1,
        )
        .draws;
        assert!(!draws.is_empty());
        assert_eq!(dummy.snapshot(), before_dummy);
        assert_eq!(sim.state_hash(), before_hash);
        assert_eq!(
            save(),
            before_save,
            "rendering must preserve all serialized state"
        );
    }
}

fn advance(sim: &mut Simulation, rules: &RuleSet) {
    sim.advance_app_frame(
        &[],
        rules,
        33,
        TickLane::Ordinary,
        &mut FrameEffects::default(),
    )
    .unwrap();
}

fn action_query(
    sim: &Simulation,
    rules: &RuleSet,
    armed: Option<&str>,
    super_weapon: Option<&str>,
    cursor: (u16, u16),
    unit_action_lines: bool,
    pulses: &mut [RangePulse; 2],
) -> Vec<RadialIndicatorDraw> {
    let colors = HouseColorMap::from([(
        "Americans".to_owned(),
        crate::rules::house_colors::HouseColorIndex(3),
    )]);
    let [placement, superweapon] = pulses;
    build(
        Some(sim),
        Some(&crate::app::presentation::frame::PresentationFrame::of_test(sim, rules)),
        Some(rules),
        &[],
        super_weapon,
        armed,
        Some(cursor),
        false,
        unit_action_lines,
        placement,
        superweapon,
        &colors,
        SurfaceLineViewport {
            camera: [0; 2],
            clip: [0, 0, 1024, 768],
            z_origin_y: 0,
            zoom: 1.0,
        },
        0,
        1,
    )
    .draws
}

#[test]
fn placing_a_pillbox_rings_the_cursor_and_its_nearest_pillboxes() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = state(rules);
    let west = sim
        .spawn_object("GAPILL", "Americans", 16, 16, 64, rules)
        .unwrap();
    let east = sim
        .spawn_object("GAPILL", "Americans", 24, 16, 64, rules)
        .unwrap();

    sim.spawn_object("GAPILL", "Americans", 20, 23, 64, rules)
        .unwrap();
    sim.spawn_object("GAPILL", "British", 20, 17, 64, rules)
        .unwrap();
    sim.spawn_object("GAGAP", "Americans", 21, 16, 64, rules)
        .unwrap();
    for _ in 0..3 {
        advance(&mut sim, rules);
    }
    let selected = |id| query(&sim, rules, &[id], 0);
    let mut pulses = [RangePulse::default(); 2];
    let draws = action_query(
        &sim,
        rules,
        Some("GAPILL"),
        None,
        (20, 16),
        true,
        &mut pulses,
    );

    assert_eq!(draws.len(), 3);
    let ring = draws[0];
    assert_eq!(ring.radius, 5.0);
    assert!(ring.fade && !ring.rays && ring.truncate_radius && !ring.pixel_radius);
    let house = crate::render::palette_light::house_color_rgb(
        &rules.house_color_ramps,
        crate::rules::house_colors::HouseColorIndex(3),
    );
    assert_eq!(
        ring.rgb,
        crate::render::native_surface_format::interpolate_rgb8(house, [0; 3], 10)
    );
    assert_eq!(
        pulses,
        [
            RangePulse {
                phase: 10,
                direction: 1
            },
            RangePulse::default()
        ]
    );

    let viewport = SurfaceLineViewport {
        camera: [0; 2],
        clip: [0, 0, 1024, 768],
        z_origin_y: 0,
        zoom: 1.0,
    };
    for (draw, id) in draws[1..].iter().zip([west, east]) {
        let position = crate::sim::movement::ground_pose::object_get_coords(
            sim.entities().get(id).unwrap(),
            sim.resolved_terrain(),
        );
        assert_eq!(
            draw.center,
            screen_center(viewport, position.x, position.y, position.z)
        );
        assert!(!draw.rays);
    }

    assert!(selected(west).is_empty());
}

#[test]
fn unit_action_lines_off_hides_placement_and_superweapon_rings() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let sim = state(rules);
    let mut pulses = [RangePulse::default(); 2];
    for (armed, super_weapon) in [(Some("GAPILL"), None), (None, Some("NukeSpecial"))] {
        assert!(
            !action_query(
                &sim,
                rules,
                armed,
                super_weapon,
                (16, 16),
                true,
                &mut pulses
            )
            .is_empty()
        );
        let before = pulses;
        assert!(
            action_query(
                &sim,
                rules,
                armed,
                super_weapon,
                (16, 16),
                false,
                &mut pulses
            )
            .is_empty()
        );
        assert_eq!(pulses, before);
    }
}

#[test]
fn stock_selected_gap_uses_current_house_ledger_order_and_online_not_power() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = state(rules);
    let a = sim
        .spawn_object("GAGAP", "Americans", 16, 16, 64, rules)
        .unwrap();
    let b = sim
        .spawn_object("GAGAP", "Americans", 20, 16, 64, rules)
        .unwrap();
    let rival = sim
        .spawn_object("GAGAP", "British", 28, 28, 64, rules)
        .unwrap();
    let pillbox = sim
        .spawn_object("GAPILL", "Americans", 12, 12, 64, rules)
        .unwrap();
    for _ in 0..3 {
        advance(&mut sim, rules);
    }
    assert_eq!(sim.building_operational_state(a, rules), Some(false));
    assert!(sim.entities().get(a).unwrap().building_online());
    let first = query(&sim, rules, &[a, b], 0);
    let reversed = query(&sim, rules, &[b, a], 0);
    assert_eq!(first.len(), 2);
    assert_eq!(first[0].center, reversed[1].center);
    assert_eq!(first[1].center, reversed[0].center);
    assert_ne!(first[0].center, first[1].center);
    assert!(query(&sim, rules, &[], 0).is_empty());
    assert!(
        query(&sim, rules, &[rival], 0).is_empty(),
        "another human house is not CurrentHouse"
    );
    assert!(
        query(&sim, rules, &[pillbox], 0).is_empty(),
        "weapon range alone does not grant HasRadialIndicator"
    );
    let house = sim.interner().get("British");
    sim.session_mut_for_test().set_current_house_for_test(house);
    assert!(query(&sim, rules, &[a], 0).is_empty());
    assert_eq!(query(&sim, rules, &[rival], 0).len(), 1);
}


#[test]
fn ordinary_temporal_warp_suppresses_gap_query_and_release_restores_it() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let rules = &retail.rules;
    let mut sim = state(rules);
    let gap = sim
        .spawn_object("GAGAP", "Americans", 16, 16, 64, rules)
        .unwrap();
    let legionnaire = sim
        .spawn_object("CLEG", "Americans", 16, 19, 64, rules)
        .unwrap();
    assert!(sim.apply_command(
        "Americans",
        &Command::Attack {
            attacker_id: legionnaire,
            target_id: gap
        },
        Some(rules)
    ));
    for _ in 0..120 {
        advance(&mut sim, rules);
        if !sim.entities().get(gap).unwrap().building_online() {
            break;
        }
    }
    assert!(
        !sim.entities().get(gap).unwrap().building_online(),
        "ordinary Temporal detonation reached the retained latch"
    );

    assert!(query(&sim, rules, &[gap], 0).is_empty());
    assert!(sim.apply_command(
        "Americans",
        &Command::Stop {
            entity_id: legionnaire
        },
        Some(rules)
    ));
    for _ in 0..30 {
        advance(&mut sim, rules);
    }
    assert!(sim.entities().get(gap).unwrap().building_online());
    assert_eq!(query(&sim, rules, &[gap], 0).len(), 1);
}

#[cfg(feature = "phobos")]
fn enhancer_rules(range: &str, amount: &str, global: bool) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[BuildingTypes]\n0=ENH\n1=GAPOWR\n2=RADAR\n\
         [ENH]\nStrength=100\nPowerPlantEnhancer.PowerPlants=GAPOWR\n\
         PowerPlantEnhancer.Range={range}\nPowerPlantEnhancer.Amount={amount}\n\
         [GAPOWR]\nStrength=100\n[RADAR]\nStrength=100\n\
         [AudioVisual]\nShowPowerPlantEnhancerRange={}\n",
        if global { "yes" } else { "no" }
    )))
    .expect("power plant enhancer rules")
}

#[cfg(feature = "phobos")]
fn insert_enhancer(
    sim: &mut Simulation,
    type_id: &str,
    owner: &str,
    cell: (u16, u16),
    online: bool,
) -> u64 {
    let mut entity = crate::sim::game_entity::GameEntity::test_default_of_category(
        1,
        type_id,
        owner,
        cell.0,
        cell.1,
        crate::map::entities::EntityCategory::Structure,
    );
    entity.set_type_ref_for_test(sim.intern(type_id));
    entity.set_owner_for_test(sim.intern(owner));
    entity.lifecycle.set_in_limbo_for_test(false);
    entity.lifecycle.set_object_alive_for_test(true);
    entity.set_building_online_for_test(online);
    sim.entities_mut_for_test().insert(entity);
    1
}

#[cfg(feature = "phobos")]
fn placement_query(
    sim: &Simulation,
    rules: &RuleSet,
    armed: &str,
    cursor: (u16, u16),
    show: bool,
) -> Vec<RadialIndicatorDraw> {
    let mut pulse = RangePulse::default();
    build(
        Some(sim),
        Some(&crate::app::presentation::frame::PresentationFrame::of_test(sim, rules)),
        Some(rules),
        &[],
        None,
        Some(armed),
        Some(cursor),
        show,
        true,
        &mut RangePulse::default(),
        &mut pulse,
        &HouseColorMap::new(),
        SurfaceLineViewport {
            camera: [0; 2],
            clip: [0, 0, 1024, 768],
            z_origin_y: 0,
            zoom: 1.0,
        },
        0,
        1,
    )
    .draws
}

#[cfg(feature = "phobos")]
#[test]
fn placement_draws_an_active_enhancers_range_at_the_enhancer_cell() {
    let rules = enhancer_rules("4", "10", true);
    let mut sim = state(&rules);
    insert_enhancer(&mut sim, "ENH", "Americans", (16, 16), true);
    let draws = placement_query(&sim, &rules, "GAPOWR", (18, 16), true);
    assert_eq!(draws.len(), 1);
    let draw = draws[0];
    assert_eq!(draw.radius, 4.0);
    assert!(draw.truncate_radius && !draw.pixel_radius);
    assert!(draw.fade && !draw.rays);
    assert_eq!(draw.frame, sim.session().binary_frame() as i32);
    assert_eq!(
        draw.rgb,
        crate::render::palette_light::house_color_rgb(
            &rules.house_color_ramps,
            crate::rules::house_colors::NO_REMAP
        )
    );

    assert!(placement_query(&sim, &rules, "GAPOWR", (18, 16), false).is_empty());

    assert!(placement_query(&sim, &rules, "RADAR", (18, 16), true).is_empty());

    assert!(placement_query(&sim, &rules, "GAPOWR", (30, 16), true).is_empty());
}

#[cfg(feature = "phobos")]
#[test]
fn placement_enhancer_rings_need_membership_range_and_the_current_player() {

    let inert = enhancer_rules("4", "0", true);
    let mut sim = state(&inert);
    insert_enhancer(&mut sim, "ENH", "Americans", (16, 16), true);
    assert!(placement_query(&sim, &inert, "GAPOWR", (18, 16), true).is_empty());

    let zero_range = enhancer_rules("0", "10", true);
    let mut sim = state(&zero_range);
    insert_enhancer(&mut sim, "ENH", "Americans", (16, 16), true);
    assert!(placement_query(&sim, &zero_range, "GAPOWR", (18, 16), true).is_empty());

    let rules = enhancer_rules("4", "10", true);
    let mut sim = state(&rules);
    insert_enhancer(&mut sim, "ENH", "British", (16, 16), true);
    assert!(placement_query(&sim, &rules, "GAPOWR", (18, 16), true).is_empty());

    let mut sim = state(&rules);
    insert_enhancer(&mut sim, "ENH", "Americans", (16, 16), false);
    assert!(placement_query(&sim, &rules, "GAPOWR", (18, 16), true).is_empty());
    sim.entity_mut_for_test(1)
        .unwrap()
        .set_building_online_for_test(true);
    assert_eq!(
        placement_query(&sim, &rules, "GAPOWR", (18, 16), true).len(),
        1
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn ares_rings_a_selected_unit_with_a_radial_indicator() {
    let patch = crate::rules::ini_parser::IniFile::from_str(
        "[HTNK]\nHasRadialIndicator=yes\n[MTNK]\nHasRadialIndicator=yes\nRadialIndicatorRadius=9\n",
    );
    let rings = |ares: bool| {
        let _ares = crate::rules::ares_switch::read_ares_way(ares);
        let retail = crate::rules::retail_ini_fixture::retail_battle_rules_for_map_with_patch(
            "XMP03T4.MAP",
            &patch,
        )?;
        let rules = &retail.rules;
        let mut sim = state(rules);
        let mut spawn = |kind: &str, owner: &str, x: u16| {
            sim.spawn_object(kind, owner, x, 12, 0, rules).unwrap()
        };
        let ids = [
            spawn("HTNK", "Americans", 12),
            spawn("MTNK", "Americans", 16),
            spawn("HTNK", "British", 20),
        ];

        let cells = rules.weapon("120mm").unwrap().range_leptons >> 8;
        let radii: Vec<f32> = query(&sim, rules, &ids, 0)
            .iter()
            .map(|draw| draw.radius)
            .collect();
        Some((radii, cells as f32))
    };
    let Some((radii, cells)) = rings(true) else {
        return;
    };
    assert_eq!(radii, [cells, 9.0]);
    assert_eq!(rings(false).unwrap().0, [] as [f32; 0]);
}
