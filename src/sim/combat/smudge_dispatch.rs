use crate::sim::combat::inviso_scatter::{RandomDirectionSnap, random_direction_coord};
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SimCoord;

use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::art_data::ArtRegistry;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::overlay_types::TiberiumImageError;
use crate::rules::smudge_type::SmudgeTypeRegistry;
use crate::sim::cell_rect::{
    CellPassabilityArgs, CellPassabilityMap, CellRef, check_cell_passability,
};
use crate::sim::combat::SmudgeSpawnRequest;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::smudge_grid::{SmudgeConstruction, SmudgeGrid, SmudgeKind};
use crate::sim::tiberium::{ReduceTiberiumContext, reduce_tiberium};

const CRATER_ORE_REDUCTION: u16 = 6;

const BUILDING_SMUDGE_DMG: i32 = 100;

const SURVIVOR_OFFSET_MAGNITUDE: i32 = 0x80;

pub struct SmudgeTiberiumContext<'a> {
    pub overlay_grid: &'a mut OverlayGrid,
    pub ore_growth_state: &'a mut OreGrowthState,
    pub overlay_registry: Option<&'a crate::rules::overlay_types::OverlayTypeRegistry>,
    pub tiberium_types: Option<&'a crate::rules::tiberium_type::TiberiumTypeRegistry>,
    pub source_object_cells: Option<&'a std::collections::BTreeSet<(u16, u16)>>,

    pub live_objects: Option<crate::sim::tiberium::NativeCellObjectView<'a>>,
    pub binary_frame: u32,
    pub spread_enabled: bool,
    pub dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
}

impl SmudgeTiberiumContext<'_> {
    fn overlay_grid(&self) -> &OverlayGrid {
        self.overlay_grid
    }

    fn reduce(
        &mut self,
        cell: (u16, u16),
        amount: u16,
        terrain: &mut ResolvedTerrainGrid,
        rng: &mut SimRng,
    ) -> Result<(), TiberiumImageError> {
        let mut ctx = ReduceTiberiumContext {
            overlay_grid: Some(&mut *self.overlay_grid),
            ore_growth_state: &mut *self.ore_growth_state,
            overlay_registry: self.overlay_registry,
            tiberium_types: self.tiberium_types,
            resolved_terrain: Some(terrain),
            source_object_cells: self.source_object_cells,
            live_objects: self.live_objects,
            rng: Some(rng),
            binary_frame: self.binary_frame,
            spread_enabled: self.spread_enabled,
            dirty_cells: Some(&mut *self.dirty_cells),
        };
        reduce_tiberium(&mut ctx, cell, i32::from(amount)).map(|_| ())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AnimMiddleMarks {
    pub scorch: bool,
    pub crater: bool,
    pub force_big_craters: bool,
    pub width: i32,
    pub height: i32,
}

pub(crate) trait MiddleMarkSink {

    fn reduce_tiberium(&mut self, amount: u16, rng: &mut SimRng) -> Result<(), TiberiumImageError>;

    fn place(&mut self, kind: SmudgeKind, width: i32, height: i32, force: bool, rng: &mut SimRng);
}

pub(crate) fn anim_middle_marks(
    marks: &AnimMiddleMarks,
    sink: &mut impl MiddleMarkSink,
    rng: &mut SimRng,
) -> Result<(), TiberiumImageError> {
    if marks.scorch && (!marks.crater || rng_below_half_normalized(rng)) {
        sink.place(SmudgeKind::Burn, marks.width, marks.height, false, rng);
        return Ok(());
    }
    if marks.crater {
        sink.reduce_tiberium(CRATER_ORE_REDUCTION, rng)?;
        if marks.force_big_craters {
            sink.place(SmudgeKind::Crater, 300, 300, true, rng);
        } else {
            sink.place(SmudgeKind::Crater, marks.width, marks.height, false, rng);
        }
    }
    Ok(())
}

struct GridMarks<'g, 't, 'c, 's> {
    coord: SimCoord,
    smudge_grid: &'g mut SmudgeGrid,
    smudge_types: &'g SmudgeTypeRegistry,
    occupancy: &'g OccupancyGrid,
    terrain: &'g mut ResolvedTerrainGrid,
    tiberium: &'t mut SmudgeTiberiumContext<'c>,
    construction: Option<&'g mut SmudgeConstruction<'s>>,
}

impl MiddleMarkSink for GridMarks<'_, '_, '_, '_> {
    fn reduce_tiberium(&mut self, amount: u16, rng: &mut SimRng) -> Result<(), TiberiumImageError> {

        let (rx, ry) = (self.coord.x / 256, self.coord.y / 256);
        if (0..i32::from(self.smudge_grid.width())).contains(&rx)
            && (0..i32::from(self.smudge_grid.height())).contains(&ry)
        {
            self.tiberium
                .reduce((rx as u16, ry as u16), amount, self.terrain, rng)?;
        }
        Ok(())
    }

    fn place(&mut self, kind: SmudgeKind, width: i32, height: i32, force: bool, rng: &mut SimRng) {
        self.smudge_grid.try_place(
            kind,
            self.coord,
            width,
            height,
            force,
            self.smudge_types,
            self.terrain,
            self.tiberium.overlay_grid(),
            self.occupancy,
            rng,
            self.construction.as_deref_mut(),
        );
    }
}

pub(crate) fn dispatch_anim_middle_marks(
    marks: &AnimMiddleMarks,
    coord: SimCoord,
    smudge_grid: &mut SmudgeGrid,
    smudge_types: &SmudgeTypeRegistry,
    occupancy: &OccupancyGrid,
    terrain: &mut ResolvedTerrainGrid,
    tiberium: &mut SmudgeTiberiumContext<'_>,
    rng: &mut SimRng,
    construction: Option<&mut SmudgeConstruction<'_>>,
) -> Result<(), TiberiumImageError> {
    let mut sink = GridMarks {
        coord,
        smudge_grid,
        smudge_types,
        occupancy,
        terrain,
        tiberium,
        construction,
    };
    anim_middle_marks(marks, &mut sink, rng)
}

const SMUDGE_5050_RANGED_HIGH: u32 = 0x7FFF_FFFE;
const SMUDGE_SCORCH_ACCEPT_BELOW: u32 = crate::util::native_random::unit_draw_threshold(0.5);
fn rng_below_half_normalized(rng: &mut SimRng) -> bool {
    rng.next_range_u32_inclusive(0, SMUDGE_5050_RANGED_HIGH) < SMUDGE_SCORCH_ACCEPT_BELOW
}

pub(crate) fn try_dispatch_building_destruction_smudges(
    rx: u16,
    ry: u16,
    building_z: i32,
    foundation_w: u16,
    foundation_h: u16,
    art: &ArtRegistry,
    smudge_types: &SmudgeTypeRegistry,
    smudge_grid: &mut SmudgeGrid,
    occupancy: &OccupancyGrid,
    terrain: &mut ResolvedTerrainGrid,
    tiberium: &mut SmudgeTiberiumContext<'_>,
    rng: &mut SimRng,
    construction: Option<&mut SmudgeConstruction<'_>>,
) {
    let _ = art;
    if foundation_w < 2 || foundation_h < 2 {
        return;
    }
    if foundation_w > 2 {
        let _ = rng.next_range_u32(u32::from(foundation_w) - 1);
    }
    if foundation_h > 2 {
        let _ = rng.next_range_u32(u32::from(foundation_h) - 1);
    }
    let roll: u32 = rng.next_range_u32(100);
    let center = SimCoord {
        x: (rx as i32) * 256 + 128,
        y: (ry as i32) * 256 + 128,
        z: building_z,
    };
    let kind = if roll < 50 {
        SmudgeKind::Burn
    } else {
        SmudgeKind::Crater
    };
    smudge_grid.try_place(
        kind,
        center,
        BUILDING_SMUDGE_DMG,
        BUILDING_SMUDGE_DMG,
        true,
        smudge_types,
        terrain,
        tiberium.overlay_grid(),
        occupancy,
        rng,
        construction,
    );
}

fn survivor_smudge_cell_passable(
    rx: u16,
    ry: u16,
    raw_occupation: &RawCellOccupationGrid,
    terrain: &ResolvedTerrainGrid,
    overlay: &OverlayGrid,
) -> bool {
    terrain.cell(rx, ry).is_some_and(|cell| {
        check_cell_passability(
            &CellRef::Real(cell),
            CellPassabilityArgs {
                speed_type: SpeedType::Track,
                ignore_infantry: true,
                ignore_vehicles: true,
                zone: None,
                movement_zone: MovementZone::Normal,
                level: None,
                is_bridge: true,
            },
            &CellPassabilityMap {
                terrain: Some(terrain),
                overlays: Some(overlay),
                zones: None,
                native_cells: None,
                raw_occupation: Some(raw_occupation),
                listed_occupancy: None,
            },
        )
        .admits()
    })
}

fn try_dispatch_building_survivor_smudge(
    cell_rx: u16,
    cell_ry: u16,
    art: &ArtRegistry,
    smudge_types: &SmudgeTypeRegistry,
    smudge_grid: &mut SmudgeGrid,
    occupancy: &OccupancyGrid,
    terrain: &mut ResolvedTerrainGrid,
    raw_occupation: &RawCellOccupationGrid,
    tiberium: &mut SmudgeTiberiumContext<'_>,
    rng: &mut SimRng,
    construction: Option<&mut SmudgeConstruction<'_>>,
) {
    let _ = art;
    if !survivor_smudge_cell_passable(
        cell_rx,
        cell_ry,
        raw_occupation,
        terrain,
        tiberium.overlay_grid(),
    ) {
        return;
    }
    let roll: u32 = rng.next_range_u32(100);
    let base_x = (cell_rx as i32) * 256 + 128;
    let base_y = (cell_ry as i32) * 256 + 128;
    let (off_x, off_y) = random_direction_coord(
        terrain.cell_grid(),
        rng,
        base_x,
        base_y,
        SURVIVOR_OFFSET_MAGNITUDE,
        RandomDirectionSnap::Preserve,
    );
    let snap_rx = crate::util::lepton::lepton_to_cell(off_x) as u16;
    let snap_ry = crate::util::lepton::lepton_to_cell(off_y) as u16;
    let coord = SimCoord {
        x: (snap_rx as i32) * 256 + 128,
        y: (snap_ry as i32) * 256 + 128,
        z: 0,
    };
    let kind = if roll < 50 {
        SmudgeKind::Burn
    } else {

        SmudgeKind::Crater
    };
    smudge_grid.try_place(
        kind,
        coord,
        BUILDING_SMUDGE_DMG,
        BUILDING_SMUDGE_DMG,
        false,
        smudge_types,
        terrain,
        tiberium.overlay_grid(),
        occupancy,
        rng,
        construction,
    );
}

pub(crate) fn dispatch_smudge_request(
    req: &SmudgeSpawnRequest,
    art: &ArtRegistry,
    smudge_types: &SmudgeTypeRegistry,
    smudge_grid: &mut SmudgeGrid,
    occupancy: &OccupancyGrid,
    terrain: &mut ResolvedTerrainGrid,
    raw_occupation: &RawCellOccupationGrid,
    tiberium: &mut SmudgeTiberiumContext<'_>,
    rng: &mut SimRng,
    construction: Option<&mut SmudgeConstruction<'_>>,
) -> Result<(), TiberiumImageError> {
    match req {
        SmudgeSpawnRequest::AnimMiddle { coord, marks } => {
            dispatch_anim_middle_marks(
                marks,
                *coord,
                smudge_grid,
                smudge_types,
                occupancy,
                terrain,
                tiberium,
                rng,
                construction,
            )?;
        }
        SmudgeSpawnRequest::BuildingCenter {
            rx,
            ry,
            building_z,
            foundation_w,
            foundation_h,
        } => {
            try_dispatch_building_destruction_smudges(
                *rx,
                *ry,
                *building_z,
                *foundation_w,
                *foundation_h,
                art,
                smudge_types,
                smudge_grid,
                occupancy,
                terrain,
                tiberium,
                rng,
                construction,
            );
        }
        SmudgeSpawnRequest::BuildingSurvivor { cell_rx, cell_ry } => {
            try_dispatch_building_survivor_smudge(
                *cell_rx,
                *cell_ry,
                art,
                smudge_types,
                smudge_grid,
                occupancy,
                terrain,
                raw_occupation,
                tiberium,
                rng,
                construction,
            );
        }
    }
    Ok(())
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;

    #[test]
    fn smudge_5050_uses_ranged_draw_with_2pow30_threshold() {

        let mut rng = SimRng::new(1);
        assert!(
            !rng_below_half_normalized(&mut rng),
            "draw1 in [2^30, 2^31) selects crater, not scorch"
        );

        let mut reference = SimRng::new(1);
        reference.next_u32();
        assert_eq!(rng.state(), reference.state());

        assert!(
            rng_below_half_normalized(&mut rng),
            "draw2 below 2^30 selects scorch"
        );
    }

}

#[cfg(all(test, tests_sim_combat_d_z))]
mod oracle_tests {
    use super::*;

    struct OracleMarks<'a> {
        table: &'a [(bool, bool, i32, i32)],
        admit_mask: u64,
        cell_zero: bool,
        events: Vec<String>,
    }

    impl MiddleMarkSink for OracleMarks<'_> {
        fn reduce_tiberium(
            &mut self,
            amount: u16,
            _rng: &mut SimRng,
        ) -> Result<(), TiberiumImageError> {
            self.events.push(format!("reduce {amount}"));
            Ok(())
        }

        fn place(
            &mut self,
            kind: SmudgeKind,
            width: i32,
            height: i32,
            force: bool,
            rng: &mut SimRng,
        ) {
            if self.cell_zero {
                return;
            }
            let mut placeable = Vec::new();
            for (index, &(burn, crater, w, h)) in self.table.iter().enumerate() {
                if !matches!(kind, SmudgeKind::Burn if burn)
                    && !matches!(kind, SmudgeKind::Crater if crater)
                {
                    continue;
                }
                self.events
                    .push(format!("can_place {index} {}", u8::from(force)));
                if self.admit_mask >> index & 1 != 0 {
                    placeable.push((index as u16, w, h));
                }
            }
            if let Some(chosen) = crate::sim::smudge_grid::pick_smudge_candidate(
                &placeable, width, height, force, rng,
            ) {
                self.events.push(format!("smudge {chosen}"));
            }
        }
    }

}

#[cfg(all(test, tests_sim_combat_d_z))]
mod dispatch_tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainCell;
    use crate::sim::ore_growth::OreGrowthState;

    fn tiberium_ctx<'a>(
        overlay_grid: &'a mut OverlayGrid,
        ore_growth_state: &'a mut OreGrowthState,
        dirty_cells: &'a mut crate::sim::dirty_cells::DirtyCells,
    ) -> SmudgeTiberiumContext<'a> {
        SmudgeTiberiumContext {
            overlay_grid,
            ore_growth_state,
            overlay_registry: None,
            tiberium_types: None,
            source_object_cells: None,
            live_objects: None,
            binary_frame: 0,
            spread_enabled: false,
            dirty_cells,
        }
    }

    fn native_tiberium_registries() -> (
        crate::rules::overlay_types::OverlayTypeRegistry,
        crate::rules::tiberium_type::TiberiumTypeRegistry,
    ) {

        let mut text = String::from(
            "[Tiberiums]\n0=Riparius\n[Riparius]\nImage=1\nValue=25\n\
             [OverlayTypes]\n0=ORE\n",
        );
        for slot in 1..=102 {
            text.push_str(&format!("{slot}=PAD{slot}\n"));
        }
        text.push_str("[ORE]\nTiberium=yes\n");
        let ini = crate::rules::ini_parser::IniFile::from_str(&text);
        (
            crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&ini, None),
            crate::rules::tiberium_type::TiberiumTypeRegistry::from_ini(&ini),
        )
    }

    fn marks(scorch: bool, crater: bool, force_big_craters: bool) -> AnimMiddleMarks {
        AnimMiddleMarks {
            scorch,
            crater,
            force_big_craters,
            width: 30,
            height: 30,
        }
    }

    fn make_smudge_registry() -> SmudgeTypeRegistry {
        let ini = crate::rules::ini_parser::IniFile::from_bytes(
            b"[SmudgeTypes]\n1=CR1\n2=BURN1\n\
              [CR1]\nCrater=yes\nWidth=1\nHeight=1\n\
              [BURN1]\nBurn=yes\nWidth=1\nHeight=1\n",
        )
        .unwrap();
        SmudgeTypeRegistry::from_rules_ini(&ini)
    }

    fn flat_terrain(w: u16, h: u16) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(w, h, test_default_cell)
    }

    fn test_default_cell(rx: u16, ry: u16) -> ResolvedTerrainCell {
        ResolvedTerrainCell {
            speed_costs: crate::rules::terrain_rules::SpeedCostProfile {
                track: Some(crate::util::native_x87::NativeF32Bits::ONE),
                winged: Some(crate::util::native_x87::NativeF32Bits::ONE),
                ..Default::default()
            },
            ..crate::map::resolved_terrain::test_filled_smudge_cell(rx, ry)
        }
    }

    #[test]
    fn gsi_04_11_anim_crater_reduces_ore_before_zero_zero_sentinel_rejection() {
        let crater_marks = marks(false, true, false);
        let smudge_reg = make_smudge_registry();
        let mut grid = SmudgeGrid::new(8, 8);
        let mut terrain = flat_terrain(8, 8);
        let mut overlay = OverlayGrid::new(8, 8);
        let (overlay_registry, tiberium_types) = native_tiberium_registries();
        let ore_id = overlay_registry.id_for_name("ORE").unwrap();
        overlay.place_overlay(0, 0, ore_id, 9);
        let occupancy = OccupancyGrid::new();
        let mut rng = SimRng::new(1);
        let mut growth = OreGrowthState::new(8, 8);
        let mut dirty = crate::sim::dirty_cells::DirtyCells::default();
        {
            let mut tiberium = tiberium_ctx(&mut overlay, &mut growth, &mut dirty);
            tiberium.overlay_registry = Some(&overlay_registry);
            tiberium.tiberium_types = Some(&tiberium_types);
            dispatch_anim_middle_marks(
                &crater_marks,
                SimCoord {
                    x: 128,
                    y: 128,
                    z: 0,
                },
                &mut grid,
                &smudge_reg,
                &occupancy,
                &mut terrain,
                &mut tiberium,
                &mut rng,
                None,
            )
            .unwrap();
        }
        assert_eq!(grid.iter_occupied().count(), 0);
        assert_eq!(overlay.cell(0, 0).overlay_id, Some(ore_id));
        assert_eq!(overlay.cell(0, 0).overlay_data, 3);
    }

    mod building_dispatch_tests {
        use super::*;


        #[test]
        fn gsi_04_11_survivor_gate_uses_native_mask_wall_track_and_bridge_order() {
            let mut terrain = flat_terrain(8, 8);
            let mut overlay = OverlayGrid::new(8, 8);
            let registry_ini = crate::rules::ini_parser::IniFile::from_str(
                "[OverlayTypes]\n0=TESTWALL\n[TESTWALL]\nWall=yes\n",
            );
            let overlay_registry =
                crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&registry_ini, None);
            terrain.set_overlay_types_for_test(&overlay_registry);
            let mut raw = RawCellOccupationGrid::new();

            raw.mark_ground(1, 1, 0x80);
            assert!(survivor_smudge_cell_passable(
                1, 1, &raw, &terrain, &overlay,
            ));

            raw.mark_ground(1, 2, 0x40);
            assert!(!survivor_smudge_cell_passable(
                1, 2, &raw, &terrain, &overlay,
            ));

            terrain.cell_mut_for_test(1, 3).unwrap().speed_costs.track = None;
            assert!(!survivor_smudge_cell_passable(
                1, 3, &raw, &terrain, &overlay,
            ));
            terrain.cell_mut_for_test(1, 4).unwrap().speed_costs.track =
                Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            assert!(!survivor_smudge_cell_passable(
                1, 4, &raw, &terrain, &overlay,
            ));

            let bridge = terrain.cell_mut_for_test(1, 5).unwrap();
            bridge.speed_costs.track = Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            bridge.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            raw.mark_ground(1, 5, 0x40);
            assert!(
                survivor_smudge_cell_passable(1, 5, &raw, &terrain, &overlay),
                "a structural bridge selects the empty deck byte and bypasses Track=0"
            );
            raw.mark_deck(1, 5, 0x40);
            assert!(!survivor_smudge_cell_passable(
                1, 5, &raw, &terrain, &overlay,
            ));

            let wall_bridge = terrain.cell_mut_for_test(1, 6).unwrap();
            wall_bridge.speed_costs.track =
                Some(crate::util::native_x87::NativeF32Bits::POSITIVE_ZERO);
            wall_bridge.bridge_facts.raw_flags = crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL;
            overlay.place_overlay(1, 6, 0, 0);
            assert!(!survivor_smudge_cell_passable(
                1, 6, &raw, &terrain, &overlay,
            ));

            let smudge_reg = make_smudge_registry();
            let art = ArtRegistry::empty();
            let occupancy = OccupancyGrid::new();
            let mut grid = SmudgeGrid::new(8, 8);
            let mut growth = OreGrowthState::new(8, 8);
            let mut dirty = crate::sim::dirty_cells::DirtyCells::default();
            let mut rng = SimRng::new(17);
            let before = rng.logical_state();
            let mut tiberium = SmudgeTiberiumContext {
                overlay_grid: &mut overlay,
                ore_growth_state: &mut growth,
                overlay_registry: Some(&overlay_registry),
                tiberium_types: None,
                source_object_cells: None,
                live_objects: None,
                binary_frame: 0,
                spread_enabled: false,
                dirty_cells: &mut dirty,
            };
            try_dispatch_building_survivor_smudge(
                1,
                6,
                &art,
                &smudge_reg,
                &mut grid,
                &occupancy,
                &mut terrain,
                &raw,
                &mut tiberium,
                &mut rng,
                None,
            );
            assert_eq!(
                rng.logical_state(),
                before,
                "a rejected cell consumes no RNG"
            );
        }

        #[test]
        fn gsi_05_15_survivor_crater_leaves_ore_untouched() {
            let crater_seed = (1_u64..100)
                .find(|seed| {
                    let mut probe = SimRng::new(*seed);
                    probe.next_range_u32(100) >= 50
                })
                .expect("fixture has a crater-selecting seed");
            let smudge_reg = make_smudge_registry();
            let art = ArtRegistry::empty();
            let occupancy = OccupancyGrid::new();
            let mut survivor_grid = SmudgeGrid::new(8, 8);
            let mut survivor_terrain = flat_terrain(8, 8);
            let mut survivor_overlay = OverlayGrid::new(8, 8);
            let (overlay_registry, tiberium_types) = native_tiberium_registries();
            let ore_id = overlay_registry.id_for_name("ORE").unwrap();

            for ry in 0..8 {
                for rx in 0..8 {
                    survivor_overlay.place_overlay(rx, ry, ore_id, 9);
                }
            }
            survivor_overlay.take_dirty_cells();
            let raw = RawCellOccupationGrid::new();
            let mut survivor_growth = OreGrowthState::new(8, 8);
            let mut survivor_dirty = crate::sim::dirty_cells::DirtyCells::default();
            let mut survivor_rng = SimRng::new(crater_seed);
            let mut expected_rng = SimRng::new(crater_seed);
            assert!(expected_rng.next_range_u32(100) >= 50);
            let _ = random_direction_coord(
                crate::map::cell_index::CellGrid::Retail,
                &mut expected_rng,
                4 * 256 + 128,
                4 * 256 + 128,
                SURVIVOR_OFFSET_MAGNITUDE,
                RandomDirectionSnap::Preserve,
            );
            {
                let mut tiberium = tiberium_ctx(
                    &mut survivor_overlay,
                    &mut survivor_growth,
                    &mut survivor_dirty,
                );
                tiberium.overlay_registry = Some(&overlay_registry);
                tiberium.tiberium_types = Some(&tiberium_types);
                try_dispatch_building_survivor_smudge(
                    4,
                    4,
                    &art,
                    &smudge_reg,
                    &mut survivor_grid,
                    &occupancy,
                    &mut survivor_terrain,
                    &raw,
                    &mut tiberium,
                    &mut survivor_rng,
                    None,
                );
            }
            for ry in 0..8 {
                for rx in 0..8 {
                    let cell = survivor_overlay.cell(rx, ry);
                    assert_eq!(cell.overlay_id, Some(ore_id), "cell ({rx},{ry})");
                    assert_eq!(cell.overlay_data, 9, "cell ({rx},{ry})");
                }
            }
            assert_eq!(survivor_grid.iter_occupied().count(), 0);
            assert!(survivor_overlay.take_dirty_cells().is_empty());
            assert!(
                survivor_growth
                    .native_tiberium_state()
                    .classes
                    .iter()
                    .all(|class| class.growth.is_empty() && class.spread.is_empty())
            );
            assert!(survivor_dirty.radar().is_empty());
            assert_eq!(survivor_dirty.radar_generation(), 0);
            assert!(survivor_dirty.tactical_for_test().is_empty());
            assert_eq!(survivor_rng.logical_state(), expected_rng.logical_state());
        }
    }
}
