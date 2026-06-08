use super::tests::flat_terrain;
use super::*;
use crate::sim::intern::test_interner;
use crate::sim::world::Simulation;
use serde::Deserialize;

#[derive(Deserialize)]
struct CellState {
    xy: [i16; 2],
    level: u8,
    flags: u32,
}

#[derive(Deserialize)]
struct Input {
    name: String,
    source_xyz: [i32; 3],
    target_xyz: [i32; 3],
    target_marked: u8,
    target_on_bridge: u8,
    range: i32,
    minimum_range: i32,
    dummy: CellState,
    mapped_source: CellState,
}

#[derive(Deserialize)]
struct Row {
    input: Input,
    result: u8,
    adjusted_target_xyz: Option<[i32; 3]>,
    dummy_xy: [i16; 2],
}

#[derive(Deserialize)]
struct Corpus {
    rows: Vec<Row>,
}

fn reset_dummy(terrain: &ResolvedTerrainGrid, state: &CellState) {
    let dummy = terrain.shared_cell_dummy();
    dummy.stamp_coord(i32::from(state.xy[0]), i32::from(state.xy[1]));
    dummy.set_level_slope(state.level as i8, 0);
    dummy.write_raw_flags(state.flags);
}

fn placed(id: u64, xyz: [i32; 3], marked: bool, on_bridge: bool) -> GameEntity {
    let [x, y, z] = xyz;
    let mut entity = GameEntity::test_default(id, "FV", "Test", (x / 256) as u16, (y / 256) as u16);
    entity.set_category_for_test(EntityCategory::Unit);
    entity
        .position
        .set_sub_x_for_test(SimFixed::from_num(x % 256));
    entity
        .position
        .set_sub_y_for_test(SimFixed::from_num(y % 256));
    entity.position.set_exact_z_leptons_for_test(Some(z));
    entity.lifecycle.set_cell_marked_for_test(marked);
    entity.set_on_bridge(on_bridge);
    entity
}

#[test]
fn npatch_arcing_subject_to_cliffs_no_shells_an_elevated_bridge() {
    use crate::rules::ini_parser::IniFile;
    use crate::util::lepton::LEPTONS_PER_LEVEL;
    let mut rules = RuleSet::from_ini(&IniFile::from_str(
        "[ProjectileTypes]\n0=FREE\n1=WALL\n[WeaponTypes]\n0=ARC\n1=ARC2\n[VehicleTypes]\n0=HOWI\n[HOWI]\nStrength=300\nSpeed=6\nSight=10\nPrimary=ARC\nSecondary=ARC2\n\
         [ARC]\nDamage=110\nROF=50\nRange=12\nProjectile=FREE\nWarhead=WH\n\
         [ARC2]\nDamage=110\nROF=50\nRange=12\nProjectile=WALL\nWarhead=WH\n\
         [WH]\nCellSpread=0\nVersus.none=100%\nVersus.steel=100%\n\
         [FREE]\nArcing=yes\nSubjectToCliffs=no\nSubjectToWalls=no\n\
         [WALL]\nArcing=yes\nSubjectToCliffs=yes\nSubjectToWalls=no\n",
    ))
    .unwrap();
    rules.set_npatch_for_test(true);
    let interner = test_interner();
    let mut terrain = flat_terrain(43, 43);
    let deck = terrain.cell_mut_for_test(12, 10).unwrap();
    deck.level = 3;
    deck.bridge_facts.raw_flags = 0x100;
    terrain.test_set_native_allocated_cells(&[(12, 10)]);
    let cells = NativeCellQuery::canonical(&terrain);
    let mut world = Simulation::new();
    let actor = placed(100, [10 * 256, 10 * 256, 0], true, false);
    let mut target = placed(
        200,
        [
            12 * 256 + 128,
            10 * 256 + 128,
            (3 * LEPTONS_PER_LEVEL) as i32,
        ],
        false,
        true,
    );
    target.set_category_for_test(EntityCategory::Unit);
    world.substrate.entities.insert(target);
    let target = TargetKind::Entity(200);
    let deck_z = (3 * LEPTONS_PER_LEVEL) as i32;
    for (arc_name, projectile_name, expected) in [("ARC", "FREE", true), ("ARC2", "WALL", false)] {
        let projectile = rules.projectile(projectile_name).unwrap();
        assert!(projectile.arcing, "{projectile_name} is arcing");
        let weapon = rules.weapon(arc_name).unwrap();
        assert_eq!(
            compute_in_range_in_query(
                &actor,
                (10 * 256i64, 10 * 256i64, 0),
                &target,
                weapon,
                &rules,
                &interner,
                &world.substrate.entities,
                &world.terrain_objects,
                &cells,
                &LineOfFireInputs::terrain_only(),
            ),
            expected,
            "{projectile_name}: SubjectToCliffs={}, deck at z={deck_z}",
            projectile.subject_to_cliffs,
        );
    }
}
