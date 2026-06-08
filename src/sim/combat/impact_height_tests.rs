use super::*;
use crate::map::resolved_terrain::{ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::rules::ini_parser::IniFile;
use crate::sim::intern::test_interner;
use crate::sim::world::Simulation;
use std::collections::BTreeMap;

const TEST_GRID: u16 = 16;

const RAISED_LEVEL: u8 = 2;

#[test]
fn gsi_04_11_refinery_survivor_cells_follow_native_sentinel_offsets() {
    let SmudgeSpawnRequest::BuildingCenter {
        foundation_w,
        foundation_h,
        ..
    } = building_center_smudge_request(10, 20, 3, &"3x3Refinery".into())
    else {
        panic!("the destruction-center mark");
    };
    assert_eq!((foundation_w, foundation_h), (3, 3));
    let survivor_cells: Vec<_> =
        crate::sim::crew_survival::foundation_cells(10, 20, &"3x3Refinery".into()).collect();
    assert_eq!(
        survivor_cells,
        vec![
            (10, 20),
            (11, 20),
            (12, 20),
            (10, 21),
            (11, 21),
            (10, 22),
            (11, 22),
            (12, 22),
        ]
    );
    assert!(!survivor_cells.contains(&(12, 21)));
}

fn terrain_cell(rx: u16, ry: u16, level: u8) -> ResolvedTerrainCell {
    ResolvedTerrainCell {
        level,
        filled_clear: true,
        accepts_smudge: true,
        ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
    }
}

pub(super) fn terrain_at_level(level: u8) -> ResolvedTerrainGrid {
    crate::map::resolved_terrain::test_grid(TEST_GRID, TEST_GRID, |rx, ry| {
        terrain_cell(rx, ry, level)
    })
}

fn impact_rules() -> RuleSet {
    let ini = IniFile::from_str(
        "\
[VehicleTypes]\n0=MTNK\n\n\
[InfantryTypes]\n\n\
[AircraftTypes]\n\n\
[BuildingTypes]\n\n\
[Warheads]\n0=AP\n\n\
[Animations]\n0=TWLT070\n\n\
[MTNK]\nStrength=300\nArmor=heavy\nSpeed=6\nPrimary=105mm\n\n\
[105mm]\nDamage=65\nROF=50\nRange=6\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\nAnimList=TWLT070\n",
    );
    RuleSet::from_ini(&ini).expect("impact rules should parse")
}

#[test]
fn ordinary_cell_launch_uses_terrain_ground_leptons() {
    let world = Simulation::new();
    let flat = terrain_at_level(0);
    let raised = terrain_at_level(RAISED_LEVEL);

    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Cell(7, 9),
            &world.substrate.entities,
            &world.terrain_objects,
            Some(&raised)
        ),
        208,
        "a non-bridge Cell+58 aim is its ground surface in leptons"
    );
    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Cell(7, 9),
            &world.substrate.entities,
            &world.terrain_objects,
            Some(&flat)
        ),
        0,
        "level-0 ground is still zero — that is the value, not the fallback"
    );
    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Cell(7, 9),
            &world.substrate.entities,
            &world.terrain_objects,
            None
        ),
        0,
        "no loaded map means no cell to read"
    );
    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Cell(TEST_GRID + 5, TEST_GRID + 5),
            &world.substrate.entities,
            &world.terrain_objects,
            Some(&raised)
        ),
        0,
        "mapless test boundary; production fallback targets retain the shared CellClass"
    );
}

#[test]
fn impact_z_byte_saturates_in_the_signed_domain_the_projection_decodes() {
    for level in [0_i32, 1, 2, 14, 127] {
        assert_eq!(
            i32::from(impact_z_byte(level) as i8),
            level,
            "every reachable map height must survive the round trip"
        );
    }
    assert_eq!(
        impact_z_byte(200) as i8,
        i8::MAX,
        "an over-range height saturates at the top of the signed domain, it \
         does not wrap to a large negative one"
    );
    assert_eq!(impact_z_byte(-40) as i8, -40, "below-ground z stays signed");
    assert_eq!(impact_z_byte(-9000) as i8, i8::MIN);
}

#[test]
fn entity_launch_uses_the_object_coordinate() {
    let mut world = Simulation::new();
    let mut on_deck = GameEntity::test_default(1, "MTNK", "Americans", 7, 9);
    on_deck.position.set_z_for_test(6);
    on_deck.set_on_bridge(true);
    world.substrate.entities.insert(on_deck);
    let terrain = terrain_at_level(RAISED_LEVEL);

    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Entity(1),
            &world.substrate.entities,
            &world.terrain_objects,
            Some(&terrain)
        ),
        624,
        "the object-owned bridge layer raises its ground coordinate"
    );
    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Entity(1),
            &world.substrate.entities,
            &world.terrain_objects,
            None
        ),
        624,
        "the mapless fallback already includes the object layer"
    );
    assert_eq!(
        attack_world_z_leptons(
            TargetKind::Entity(404),
            &world.substrate.entities,
            &world.terrain_objects,
            Some(&terrain)
        ),
        0,
        "a vanished target contributes nothing"
    );
}

#[test]
fn force_fire_on_raised_ground_places_the_explosion_at_the_terrain_height() {
    let mut rules = impact_rules();
    rules.install_art_data(crate::rules::art_data::ArtRegistry::from_ini(
        &IniFile::from_str(""),
    ));
    let mut terrain = terrain_at_level(RAISED_LEVEL);
    let mut store = EntityStore::new();

    let mut firer = GameEntity::test_default(1, "MTNK", "Americans", 5, 5);

    firer.lifecycle.set_in_limbo_for_test(false);

    firer.body_facing.snap(0x8000, 0);
    store.insert(firer);
    let mut interner = test_interner();
    assert!(
        install_cell_attack_target_for_test(&mut store, 1, 5, 6, Some(&rules), &interner),
        "armed tank should accept a force-fire order on an adjacent cell"
    );

    let mut scenario_rng = SimRng::new(1);
    let result = tick_combat_with_fog(
        &mut store,
        &mut OccupancyGrid::new(),
        &rules,
        &mut interner,
        None,
        &BTreeMap::<InternedId, PowerState>::new(),
        None,
        None,
        None,
        Some(&mut terrain),
        0,
        100,
        0,
        &[1],
        None,
        &mut scenario_rng,
    );

    let effect = result
        .fixture_anims
        .first()
        .expect("force-fire should construct the warhead's impact animation");
    let (rx, ry, _, _, _) = effect.world_coord.to_cell_sub_z();
    assert_eq!((rx, ry), (5, 6));
    assert_eq!(
        effect.world_coord.z,
        i32::from(RAISED_LEVEL) * 104,
        "the impact animation is placed at the impact height; a constant 0 \
         draws it 15 screen pixels per level below the ground it hit"
    );
}
