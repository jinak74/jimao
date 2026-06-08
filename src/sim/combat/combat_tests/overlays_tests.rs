use super::*;
use crate::sim::world::apply_wall_damage;
use crate::sim::world::initialize_random_number_system;

#[test]
fn gsi_04_11_tiberium_prelude_gates_and_signed_large_quotient() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n[VehicleTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
         [Warheads]\n0=TIBWH\n1=PLAINWH\n\
         [OverlayTypes]\n0=DEFAULTORE\n1=CHAINORE\n2=CHAINPLAIN\n\
         [TIBWH]\nTiberium=yes\n\
         [PLAINWH]\nTiberium=no\n\
         [DEFAULTORE]\nTiberium=yes\n\
         [CHAINORE]\nTiberium=yes\nChainReaction=yes\n\
         [CHAINPLAIN]\nTiberium=no\nChainReaction=yes\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("tiberium prelude gate rules");
    let registry = crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None);
    let mut overlay = OverlayGrid::new(3, 1);
    overlay.place_overlay(0, 0, registry.id_for_name("DEFAULTORE").unwrap(), 0);
    overlay.place_overlay(1, 0, registry.id_for_name("CHAINORE").unwrap(), 0);
    overlay.place_overlay(2, 0, registry.id_for_name("CHAINPLAIN").unwrap(), 0);

    assert!(!combat_aoe::tiberium_reduction_cell_admitted(
        Some(&overlay),
        Some(&registry),
        0,
        0
    ));
    assert!(combat_aoe::tiberium_reduction_cell_admitted(
        Some(&overlay),
        Some(&registry),
        1,
        0
    ));
    assert!(!combat_aoe::tiberium_reduction_cell_admitted(
        Some(&overlay),
        Some(&registry),
        2,
        0
    ));

    let tib = rules.warhead("TIBWH").unwrap();
    let plain = rules.warhead("PLAINWH").unwrap();
    assert_eq!(
        tiberium_reduction_amount(655_360, true, tib),
        Some(65_536),
        "native signed quotient must not wrap through u16"
    );
    assert_eq!(tiberium_reduction_amount(100, true, plain), None);
    assert_eq!(tiberium_reduction_amount(100, false, tib), None);
    assert_eq!(tiberium_reduction_amount(-100, true, tib), None);
}

fn test_rules_with_spread() -> RuleSet {
    let ini_str: &str = "\
[InfantryTypes]\n\n\
[VehicleTypes]\n0=MTNK\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=120mm\n\n\
[120mm]\nDamage=120\nROF=50\nRange=6\nWarhead=HE\n\n\
[HE]\nCellSpread=2\nTiberium=yes\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
    let ini = IniFile::from_str(ini_str);
    RuleSet::from_ini(&ini).expect("test rules should parse")
}

#[test]
fn test_weapon_fire_destroys_ore_in_spread() {
    let rules = test_rules_with_spread();
    let mut store = EntityStore::new();
    store.insert(make_entity(1, "MTNK", 5, 5, 300));
    store.insert(make_entity(2, "MTNK", 8, 5, 300));
    let mut interner = test_interner();
    install_entity_attack_target_for_test(&mut store, 1, 2);

    let ore_ini =
        IniFile::from_str("[OverlayTypes]\n0=ORE\n[ORE]\nTiberium=yes\nChainReaction=yes\n");
    let ore_registry = OverlayTypeRegistry::from_ini(&ore_ini, None);
    let mut overlays = OverlayGrid::new(16, 16);
    overlays.place_overlay(8, 5, 0, 5);
    overlays.place_overlay(9, 5, 0, 2);

    align_attackers_to_targets(&mut store);
    let result = tick_with_map(
        &mut store,
        &rules,
        &mut interner,
        Some(&mut overlays),
        Some(&ore_registry),
        None,
        &[],
        &mut SimRng::new(1),
    );

    let req_amount = |rx: u16, ry: u16| {
        result
            .consequences
            .effects()
            .tiberium_reduction_requests
            .iter()
            .find(|r| r.rx == rx && r.ry == ry)
            .map(|r| r.amount)
    };
    assert_eq!(
        req_amount(8, 5),
        Some(12),
        "target cell should get a 12-level reduction request"
    );
    assert_eq!(
        req_amount(9, 5),
        Some(12),
        "neighbor cell within CellSpread=2 should get a 12-level reduction request"
    );
}

fn wall_test_ini() -> &'static str {
    "[InfantryTypes]\n\
     [VehicleTypes]\n\
     [AircraftTypes]\n\
     [BuildingTypes]\n0=GAWALL\n\
     [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n\
     [GAWALL]\nStrength=400\nArmor=concrete\nWall=yes\n\
     [GASAND]\nWall=yes\nStrength=400\n\
     [CYCL]\nWall=yes\nStrength=400\n"
}

fn build_minimal_sim_with_gawall(rx: u16, ry: u16) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    let ini = IniFile::from_str(wall_test_ini());
    let rules = RuleSet::from_ini(&ini).expect("wall rules parse");
    let registry = OverlayTypeRegistry::from_ini(&ini, None);

    let mut sim = Simulation::new();
    let mut grid = OverlayGrid::new(10, 10);

    grid.place_overlay(rx, ry, 2, 0);
    *sim.overlay_grid = Some(grid);
    *sim.resolved_terrain = Some(crate::sim::tiberium::test_support::flat_terrain(10, 10));

    (sim, rules, registry)
}

fn vehicle_on_overlay(rules: &RuleSet, veh_type: &str, overlay_id: u8) -> Simulation {
    let mut sim = Simulation::new();
    let mut grid = OverlayGrid::new(10, 10);
    grid.place_overlay(5, 5, overlay_id, 0);
    *sim.overlay_grid = Some(grid);
    *sim.resolved_terrain = Some(crate::sim::tiberium::test_support::flat_terrain(10, 10));
    let owner_id = sim.interner.intern("Test");
    let obj = rules.object(veh_type).expect("veh object");
    let veh_type_id = sim.interner.intern(veh_type);
    let mut veh = GameEntity::test_default(2, veh_type, "Test", 5, 5);

    veh.lifecycle.set_in_limbo_for_test(false);
    veh.set_owner_for_test(owner_id);
    veh.set_type_ref_for_test(veh_type_id);
    veh.mover_facts.set_regular_crusher_for_test(obj.crusher);
    veh.locomotor = Some(crate::sim::movement::locomotor::LocomotorState::from_object_type(obj, 0));
    sim.substrate.entities.insert(veh);
    sim.substrate.entities.rebuild_class_registries();
    sim
}

#[test]
fn wall_warhead_damages_and_destroys_wall_overlay() {
    let (mut sim, rules, registry) = build_minimal_sim_with_gawall(5, 5);

    let initial_wall_entities = sim
        .substrate
        .entities
        .iter_sorted()
        .filter(|(_, e)| {
            sim.interner
                .object_type(e.type_ref(), &rules)
                .is_some_and(|o| o.wall)
        })
        .count();
    assert_eq!(initial_wall_entities, 0, "wall state is cell-owned");

    apply_wall_damage(
        sim.playfield_bounds(),
        &mut sim.scenario_rng,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &mut sim.resolved_terrain,
        sim.bridge_state.as_ref(),
        &mut sim.overlay_grid,
        &mut sim.dirty_cells,
        WallPointerTarget::Real(5, 5),
        -1,
        &registry,
    );

    let grid = sim
        .overlay_grid
        .as_ref()
        .expect("grid should still be present");
    assert!(
        grid.cell(5, 5).overlay_id.is_none(),
        "overlay should be cleared"
    );
    assert_eq!(
        sim.dirty_cells.radar(),
        vec![
            (5, 5),
            (5, 3),
            (6, 4),
            (4, 4),
            (5, 4),
            (4, 6),
            (3, 5),
            (4, 5),
            (6, 6),
            (5, 7),
            (5, 6),
            (7, 5),
            (6, 5),
        ],
        "direct wall damage uses the terminal DestroyOverlay visit stencil",
    );
    assert_eq!(sim.dirty_cells.radar_generation(), 13);
    assert_eq!(
        sim.dirty_cells.tactical_for_test(),
        vec![
            (5, 5),
            (5, 3),
            (6, 4),
            (5, 5),
            (4, 4),
            (5, 4),
            (4, 4),
            (5, 5),
            (4, 6),
            (3, 5),
            (4, 5),
            (5, 5),
            (6, 6),
            (5, 7),
            (4, 6),
            (5, 6),
            (6, 4),
            (7, 5),
            (6, 6),
            (5, 5),
            (6, 5),
        ]
    );

    let remaining = sim
        .substrate
        .entities
        .iter_sorted()
        .filter(|(_, e)| {
            sim.interner
                .object_type(e.type_ref(), &rules)
                .is_some_and(|o| o.wall)
        })
        .count();
    assert_eq!(remaining, 0);
}

#[test]
fn crusher_driveover_destroys_wall_but_noncrusher_does_not() {

    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=BFRT\n1=MTNK\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAWALL\n\
         [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n\
         [GAWALL]\nStrength=400\nArmor=concrete\nWall=yes\nDamageLevels=4\n\
         [BFRT]\nCrusher=yes\nMovementZone=CrusherAll\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [MTNK]\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("rules parse");
    let registry = OverlayTypeRegistry::from_ini(&ini, None);

    let build = |veh_type: &str| -> Simulation {
        let mut sim = vehicle_on_overlay(&rules, veh_type, 2);
        let obj = rules.object(veh_type).expect("veh object");
        let veh = sim.substrate.entities.get_mut(2).unwrap();
        veh.mover_facts.set_omni_crusher_for_test(obj.omni_crusher);
        veh.health = Health::new(300);
        sim
    };

    let wall_present = |sim: &Simulation| -> bool {
        sim.overlay_grid
            .as_ref()
            .unwrap()
            .cell(5, 5)
            .overlay_id
            .is_some()
    };

    let mut sim = build("BFRT");
    sim.per_cell_process(
        2,
        crate::sim::movement::PerCellReason::TurnComplete,
        &rules,
        Some(&registry),
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.flush_pending_delete();
    assert!(
        !wall_present(&sim),
        "crusher drive-over must remove the wall overlay"
    );
    assert_eq!(
        sim.dirty_cells.radar().len(),
        13,
        "crusher uses the terminal DestroyOverlay radar-dirty stencil",
    );
    assert_eq!(sim.dirty_cells.radar()[0], (5, 5));
    assert_eq!(sim.dirty_cells.radar_generation(), 13);
    assert_eq!(sim.dirty_cells.tactical_for_test().len(), 21);
    assert!(
        sim.substrate
            .entities
            .get(2)
            .is_some_and(|e| e.health.current() == 300),
        "crusher takes no damage from crushing the wall"
    );
    let walls_left = sim
        .substrate
        .entities
        .iter_sorted()
        .filter(|(_, e)| {
            sim.interner
                .object_type(e.type_ref(), &rules)
                .is_some_and(|o| o.wall)
        })
        .count();
    assert_eq!(walls_left, 0, "walls never create persistent entities");

    let mut sim = build("MTNK");
    sim.per_cell_process(
        2,
        crate::sim::movement::PerCellReason::TurnComplete,
        &rules,
        Some(&registry),
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    sim.flush_pending_delete();
    assert!(
        wall_present(&sim),
        "a non-crusher drive vehicle must not remove the wall"
    );
}

fn build_minimal_sim_with_gawall_seeded(
    rx: u16,
    ry: u16,
    seed: u64,
) -> (Simulation, RuleSet, OverlayTypeRegistry) {
    let (mut sim, rules, registry) = build_minimal_sim_with_gawall(rx, ry);
    initialize_random_number_system(
        &mut sim.session,
        &mut sim.scenario_rng,
        &mut sim.main_rng,
        seed as u32,
    );
    (sim, rules, registry)
}

#[test]
fn wall_damage_deterministic_across_replays() {
    let seed: u64 = 0x1234_5678;
    let snapshot_a: (Option<u8>, u8) = {
        let (mut sim, _rules, registry) = build_minimal_sim_with_gawall_seeded(5, 5, seed);
        for _ in 0..5 {
            apply_wall_damage(
                sim.playfield_bounds(),
                &mut sim.scenario_rng,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &mut sim.resolved_terrain,
                sim.bridge_state.as_ref(),
                &mut sim.overlay_grid,
                &mut sim.dirty_cells,
                WallPointerTarget::Real(5, 5),
                100,
                &registry,
            );
        }
        let cell = sim.overlay_grid.as_ref().unwrap().cell(5, 5);
        (cell.overlay_id, cell.overlay_data)
    };
    let snapshot_b: (Option<u8>, u8) = {
        let (mut sim, _rules, registry) = build_minimal_sim_with_gawall_seeded(5, 5, seed);
        for _ in 0..5 {
            apply_wall_damage(
                sim.playfield_bounds(),
                &mut sim.scenario_rng,
                &mut sim.zone_grid,
                &mut sim.path_grid,
                &mut sim.resolved_terrain,
                sim.bridge_state.as_ref(),
                &mut sim.overlay_grid,
                &mut sim.dirty_cells,
                WallPointerTarget::Real(5, 5),
                100,
                &registry,
            );
        }
        let cell = sim.overlay_grid.as_ref().unwrap().cell(5, 5);
        (cell.overlay_id, cell.overlay_data)
    };

    assert_eq!(
        snapshot_a, snapshot_b,
        "wall damage must be RNG-deterministic"
    );
}

#[test]
fn a_drive_crusher_without_crusherall_leaves_a_plain_wall_standing() {
    let ini = IniFile::from_str(
        "[InfantryTypes]\n\
         [VehicleTypes]\n0=HTNK\n1=BFRT\n\
         [AircraftTypes]\n\
         [BuildingTypes]\n0=GAWALL\n\
         [OverlayTypes]\n0=GASAND\n1=CYCL\n2=GAWALL\n\
         [GAWALL]\nStrength=400\nArmor=concrete\nWall=yes\nDamageLevels=4\n\
         [HTNK]\nCrusher=yes\nMovementZone=Destroyer\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n\
         [BFRT]\nCrusher=yes\nMovementZone=CrusherAll\nLocomotor={4A582741-9839-11D1-B709-00A024DDAFD1}\n",
    );
    let rules = RuleSet::from_ini(&ini).expect("wall crush rules");
    let registry = OverlayTypeRegistry::from_ini(&ini, None);

    let build = |veh_type: &str| vehicle_on_overlay(&rules, veh_type, 2);

    let wall_present = |sim: &Simulation| -> bool {
        sim.overlay_grid
            .as_ref()
            .map(|g| g.cell(5, 5).overlay_id == Some(2))
            .unwrap_or(false)
    };

    let mut tank = build("HTNK");
    tank.per_cell_process(
        2,
        crate::sim::movement::PerCellReason::TurnComplete,
        &rules,
        Some(&registry),
        &mut crate::sim::world::FrameEffects::default(),
    )
    .unwrap();
    tank.flush_pending_delete();
    assert!(
        wall_present(&tank),
        "a Rhino is Crusher=yes and Drive, but MovementZone=Destroyer: the wall stands"
    );

    let mut fortress = build("BFRT");
    fortress
        .per_cell_process(
            2,
            crate::sim::movement::PerCellReason::TurnComplete,
            &rules,
            Some(&registry),
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
    fortress.flush_pending_delete();
    assert!(
        !wall_present(&fortress),
        "the Battle Fortress is CrusherAll, so the same wall falls to it"
    );
}
