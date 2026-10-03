use crate::map::cell_index::NativeCellIdentity;
use crate::map::map_file::MapSmudgeEntry;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::smudge_type::SmudgeTypeRegistry;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::util::synced::{ChunkedVec, Synced};
use std::collections::BTreeMap;
use std::hash::Hash;

#[derive(Debug, Clone, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct SmudgeObject {
    stable_id: u64,
    native_unique_id: i32,
    type_id: u16,
    location: SimCoord,
    object_alive: bool,
    in_limbo: bool,
}

impl SmudgeObject {
    pub(crate) fn stable_id(&self) -> u64 {
        self.stable_id
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn native_unique_id(&self) -> i32 {
        self.native_unique_id
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn type_id(&self) -> u16 {
        self.type_id
    }
    pub(crate) fn location(&self) -> SimCoord {
        self.location
    }
    pub(crate) fn object_alive(&self) -> bool {
        self.object_alive
    }
    pub(crate) fn in_limbo(&self) -> bool {
        self.in_limbo
    }

    pub(crate) fn health(&self) -> i32 {
        255
    }
}

pub(crate) struct SmudgeConstruction<'a> {
    stable_ids: &'a mut crate::sim::world::StableIdCursor,
    entities: &'a crate::sim::entity_store::EntityStore,
    native_ids: &'a mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
    scenario_init_priority: bool,
    constructed_id: Option<u64>,
}

impl<'a> SmudgeConstruction<'a> {
    pub(crate) fn new(
        stable_ids: &'a mut crate::sim::world::StableIdCursor,
        entities: &'a crate::sim::entity_store::EntityStore,
        native_ids: &'a mut Option<crate::sim::native_identity::NativeUniqueIdCursor>,
        scenario_init_priority: bool,
    ) -> Self {
        Self {
            stable_ids,
            entities,
            native_ids,
            scenario_init_priority,
            constructed_id: None,
        }
    }

    pub(crate) fn constructed_id(&self) -> Option<u64> {
        self.constructed_id
    }

    fn construct(&mut self, grid: &mut SmudgeGrid, type_id: u16, location: SimCoord) {
        assert!(
            self.constructed_id.is_none(),
            "one smudge per producer request"
        );
        let stable_id = self.stable_ids.allocate(self.entities);
        let native_unique_id =
            crate::sim::native_identity::NativeUniqueIdCursor::assign_runtime(self.native_ids);
        let previous = grid.objects.insert(
            stable_id,
            SmudgeObject {
                stable_id,
                native_unique_id,
                type_id,
                location,
                object_alive: true,
                in_limbo: false,
            },
        );
        assert!(previous.is_none(), "Smudge {stable_id} already exists");
        self.constructed_id = Some(stable_id);
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SmudgeKind {
    Burn,
    Crater,
}

#[derive(
    Debug, Clone, Copy, PartialEq, Eq, Hash, Default, serde::Serialize, serde::Deserialize,
)]
pub struct SmudgeCell {
    pub type_id: Option<u16>,
    pub frame_offset: u8,
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub struct SmudgeGrid {
    width: u16,
    height: u16,

    cells: ChunkedVec<SmudgeCell>,

    objects: Synced<BTreeMap<u64, SmudgeObject>>,

    #[serde(skip, default)]
    dirty_cells: Vec<(u16, u16)>,
}

impl SmudgeGrid {
    pub fn new(width: u16, height: u16) -> Self {
        let count: usize = width as usize * height as usize;
        Self {
            width,
            height,
            cells: ChunkedVec::filled(SmudgeCell::default(), count),
            objects: Synced::default(),
            dirty_cells: Vec::new(),
        }
    }

    pub fn width(&self) -> u16 {
        self.width
    }
    pub fn height(&self) -> u16 {
        self.height
    }

    pub(crate) fn objects(&self) -> impl Iterator<Item = (u64, &SmudgeObject)> {
        self.objects.iter().map(|(&id, object)| (id, object))
    }

    pub(crate) fn object(&self, id: u64) -> Option<&SmudgeObject> {
        self.objects.get(&id)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn object_count(&self) -> usize {
        self.objects.len()
    }

    pub(crate) fn finish_uninit(&mut self, id: u64) {
        let object = self.objects.get_mut(&id).expect("Smudge UnInit identity");
        object.in_limbo = true;
        object.object_alive = false;
    }

    pub(crate) fn finalize_remove(&mut self, id: u64) -> Option<SmudgeObject> {
        self.objects.remove(&id)
    }

    pub(crate) fn fold_objects(&self, hasher: &mut impl std::hash::Hasher) {
        if !self.objects.is_empty() {
            b"runtime-smudge-objects-v1".hash(hasher);
            self.objects.hash(hasher);
        }
    }

    pub fn cell(&self, rx: u16, ry: u16) -> &SmudgeCell {
        match self.index_of(rx, ry) {
            Some(i) => &self.cells[i],
            None => &DEFAULT_CELL,
        }
    }

    fn index_of(&self, rx: u16, ry: u16) -> Option<usize> {
        if rx >= self.width || ry >= self.height {
            None
        } else {
            Some(ry as usize * self.width as usize + rx as usize)
        }
    }

    pub(crate) fn has_dirty(&self) -> bool {
        !self.dirty_cells.is_empty()
    }

    pub fn drain_dirty(&mut self) -> Vec<(u16, u16)> {
        std::mem::take(&mut self.dirty_cells)
    }

    pub(crate) fn clear_cell_slot(&mut self, rx: u16, ry: u16) -> bool {
        let Some(index) = self.index_of(rx, ry) else {
            return false;
        };
        if self.cells[index] == SmudgeCell::default() {
            return false;
        }
        self.cells[index] = SmudgeCell::default();
        self.dirty_cells.push((rx, ry));
        true
    }

    pub(crate) fn clear_footprint_identity_at(
        &mut self,
        source: (i16, i16),
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        mut visit: impl FnMut(NativeCellIdentity, (i16, i16), bool),
    ) -> Option<usize> {
        let query = NativeCellQuery::canonical(terrain);
        let source = query.lookup(source);
        let source_coord = query.coord(source);
        let (type_id, data) = match source {
            NativeCellIdentity::Real(_) => {
                let value = self.cell(source_coord.0 as u16, source_coord.1 as u16);
                (value.type_id, value.frame_offset)
            }
            NativeCellIdentity::Dummy => {
                let (id, data) = query.dummy().smudge_identity_data();
                (
                    if id == -1 {
                        None
                    } else {
                        Some(u16::try_from(id).ok()?)
                    },
                    data,
                )
            }
        };
        let Some(type_id) = type_id else {
            return Some(0);
        };
        let definition = registry.get(type_id)?;

        let (dx, dy) = definition.encoded_cell_offset(data)?;
        if definition.width <= 0 || definition.height <= 0 {
            return Some(0);
        }
        let origin = (
            source_coord.0.wrapping_sub(dx as i16),
            source_coord.1.wrapping_sub(dy as i16),
        );
        let mut changed = 0;
        for dy in 0..definition.height {
            for dx in 0..definition.width {

                let selected = query.lookup((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));
                let at = query.coord(selected);
                let did_change = match selected {
                    NativeCellIdentity::Real(_) => {
                        let value = self
                            .index_of(at.0 as u16, at.1 as u16)
                            .is_some_and(|index| self.cells[index].type_id.take().is_some());
                        changed += usize::from(value);
                        value
                    }
                    NativeCellIdentity::Dummy => {
                        let dummy = query.dummy();
                        let (id, data) = dummy.smudge_identity_data();
                        dummy.write_smudge_identity_data(-1, data);
                        id != -1
                    }
                };

                visit(selected, at, did_change);
            }
        }
        Some(changed)
    }

    pub fn iter_occupied(&self) -> impl Iterator<Item = (u16, u16, &SmudgeCell)> {
        self.cells.iter().enumerate().filter_map(move |(idx, c)| {
            if c.type_id.is_some() {
                let rx = (idx % self.width as usize) as u16;
                let ry = (idx / self.width as usize) as u16;
                Some((rx, ry, c))
            } else {
                None
            }
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn test_force_set(&mut self, rx: u16, ry: u16, cell: SmudgeCell) {
        if let Some(idx) = self.index_of(rx, ry) {
            self.cells[idx] = cell;
            self.dirty_cells.push((rx, ry));
        }
    }
}

const DEFAULT_CELL: SmudgeCell = SmudgeCell {
    type_id: None,
    frame_offset: 0,
};

impl SmudgeGrid {
    pub fn from_map_entries(
        entries: &[MapSmudgeEntry],
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        width: u16,
        height: u16,
    ) -> Self {
        let mut grid = Self::new(width, height);
        for entry in entries {
            let Some(type_id) = registry.find_by_name(&entry.type_name) else {
                log::warn!(
                    "[Smudge] entry references unknown SmudgeType '{}', skipping",
                    entry.type_name
                );
                continue;
            };
            let Some(def) = registry.get(type_id) else {
                continue;
            };
            let origin = (entry.rx as i16, entry.ry as i16);

            if !grid.passes_placement_gates(
                origin, def.width, def.height, terrain, overlay, None, false,
            ) {
                continue;
            }
            grid.write_footprint(origin, type_id, def.width, def.height, terrain);
        }

        grid
    }
}

impl SmudgeGrid {

    fn passes_placement_gates(
        &self,
        origin: (i16, i16),
        w: i32,
        h: i32,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        occupancy: Option<&OccupancyGrid>,
        allow_building: bool,
    ) -> bool {

        if w <= 0 || h <= 0 {
            return true;
        }
        let in_bounds = origin_in_bounds(terrain, origin);
        for dy in 0..h {
            for dx in 0..w {
                let cell = terrain.native_cell_identity((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));
                if !in_bounds || terrain.native_cell_ground_fields(cell).1 != 0 {
                    return false;
                }
                let clear = match cell {
                    NativeCellIdentity::Real(_) => {
                        let (x, y) = terrain.native_cell_coord(cell);
                        let (x, y) = (x as u16, y as u16);
                        self.cell(x, y).type_id.is_none()
                            && overlay.cell(x, y).overlay_id.is_none()
                            && (allow_building
                                || occupancy.is_none_or(|occ| {

                                    occ.first_building_on_layer(
                                        x,
                                        y,
                                        crate::sim::movement::locomotor::MovementLayer::Ground,
                                    )
                                    .is_none()
                                }))
                    }
                    NativeCellIdentity::Dummy => {
                        let dummy = terrain.shared_cell_dummy();
                        dummy.smudge_identity_data().0 == -1
                            && dummy.overlay_identity_state().0 == -1
                    }
                };
                if !clear || !terrain.native_cell_accepts_smudge(cell) {
                    return false;
                }
            }
        }
        true
    }

    fn write_footprint(
        &mut self,
        origin: (i16, i16),
        type_id: u16,
        w: i32,
        h: i32,
        terrain: &ResolvedTerrainGrid,
    ) {

        if w <= 0 || h <= 0 {
            return;
        }
        for dy in 0..h {
            for dx in 0..w {
                let data = (dy as u8).wrapping_mul(w as u8).wrapping_add(dx as u8);
                let cell = terrain.native_cell_identity((
                    origin.0.wrapping_add(dx as i16),
                    origin.1.wrapping_add(dy as i16),
                ));
                if cell == NativeCellIdentity::Dummy {
                    terrain
                        .shared_cell_dummy()
                        .write_smudge_identity_data(i32::from(type_id), data);
                    continue;
                }
                let (x, y) = terrain.native_cell_coord(cell);
                let (x, y) = (x as u16, y as u16);
                let Some(index) = self.index_of(x, y) else {
                    continue;
                };
                self.cells[index] = SmudgeCell {
                    type_id: Some(type_id),
                    frame_offset: data,
                };
                self.dirty_cells.push((x, y));
            }
        }
    }
}

fn origin_in_bounds(terrain: &ResolvedTerrainGrid, origin: (i16, i16)) -> bool {
    (0..terrain.cell_grid().side() as i16).contains(&origin.0)
        && terrain
            .native_fixed_cell_index(origin.0, origin.1)
            .is_some()
}

impl SmudgeGrid {

    pub(crate) fn try_place(
        &mut self,
        kind: SmudgeKind,
        coord: SimCoord,
        dmg: i32,
        dmg2: i32,
        force_big: bool,
        registry: &SmudgeTypeRegistry,
        terrain: &ResolvedTerrainGrid,
        overlay: &OverlayGrid,
        occupancy: &OccupancyGrid,
        rng: &mut SimRng,
        construction: Option<&mut SmudgeConstruction<'_>>,
    ) -> bool {

        let origin = ((coord.x / 256) as i16, (coord.y / 256) as i16);
        if origin == (0, 0) {
            return false;
        }

        let mut placeable: Vec<(u16, i32, i32)> = Vec::new();
        for (id, def) in registry.iter_with_id() {
            let flagged = match kind {
                SmudgeKind::Burn => def.burn,
                SmudgeKind::Crater => def.crater,
            };
            if !flagged {
                continue;
            }
            if self.passes_placement_gates(
                origin,
                def.width,
                def.height,
                terrain,
                overlay,
                Some(occupancy),
                force_big,
            ) {
                placeable.push((id, def.width, def.height));
            }
        }
        let Some(chosen_id) = pick_smudge_candidate(&placeable, dmg, dmg2, force_big, rng) else {
            return false;
        };
        let chosen = registry.get(chosen_id).unwrap();
        if let Some(construction) = construction {

            construction.construct(self, chosen_id, coord);
            if !construction.scenario_init_priority
                && !self.passes_placement_gates(
                    origin,
                    chosen.width,
                    chosen.height,
                    terrain,
                    overlay,
                    Some(occupancy),
                    true,
                )
            {
                return false;
            }
        } else {

            #[cfg(not(any(test, feature = "test-support")))]
            panic!("runtime Smudge requires the shared ID owners");
        }
        self.write_footprint(origin, chosen_id, chosen.width, chosen.height, terrain);
        true
    }
}

fn smudge_size_preferred(force_big: bool, width: i32, height: i32, w: i32, h: i32) -> bool {
    if force_big {
        w >= 2 && h >= 2
    } else {
        (w == 1 && h == 1) || crate::rules::art_data::smudge_frame_is_large(width, height)
    }
}

pub(crate) fn pick_smudge_candidate(
    placeable: &[(u16, i32, i32)],
    width: i32,
    height: i32,
    force_big: bool,
    rng: &mut SimRng,
) -> Option<u16> {
    if placeable.is_empty() {
        return None;
    }
    let preferred = placeable
        .iter()
        .filter(|&&(_, w, h)| smudge_size_preferred(force_big, width, height, w, h))
        .count();
    let use_preferred = preferred > 0;
    let pool = if use_preferred { preferred } else { placeable.len() };
    let pick = rng.next_range_u32(pool as u32) as usize;
    let mut seen = 0usize;
    for &(id, w, h) in placeable {
        if use_preferred && !smudge_size_preferred(force_big, width, height, w, h) {
            continue;
        }
        if seen == pick {
            return Some(id);
        }
        seen += 1;
    }
    None
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SimCoord {
    pub x: i32,
    pub y: i32,
    pub z: i32,
}

#[cfg(all(test, any(tests_sim_p_s, tests_sim_combat_d_z)))]
pub(crate) mod oracle_fixture {
    use super::*;
    use crate::map::playfield::size_diamond_contains;
    use crate::map::resolved_terrain::{current_tile_permissions, test_flat_cell};
    use crate::sim::movement::locomotor::MovementLayer;
    use crate::sim::occupancy::CellListInsertion;
    use serde_json::Value;
    use std::sync::OnceLock;

    pub(crate) const SIDE: u16 = 10;

    pub(crate) fn int(value: &Value) -> i64 {
        value.as_i64().unwrap()
    }

    pub(crate) struct OracleMap {
        pub(crate) terrain: ResolvedTerrainGrid,
        pub(crate) overlay: OverlayGrid,
        pub(crate) smudges: SmudgeGrid,
        pub(crate) occupancy: OccupancyGrid,
    }

    pub(crate) fn dummy_coord(terrain: &ResolvedTerrainGrid) -> Value {
        let (x, y) = terrain.shared_cell_dummy().snapshot().coord;
        serde_json::json!([x, y])
    }

}

impl SmudgeGrid {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            width,
            height,
            cells,
            objects,
            dirty_cells,
        } = self;
        mirror.width = *width;
        mirror.height = *height;
        cells.sync_into(&mut mirror.cells);
        objects.sync_into(&mut mirror.objects);
        mirror.dirty_cells.clone_from(dirty_cells);
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::ResolvedTerrainCell;

    fn make_terrain(w: u16, h: u16, accepts: bool) -> ResolvedTerrainGrid {
        crate::map::resolved_terrain::test_grid(w, h, |rx, ry| ResolvedTerrainCell {
            filled_clear: true,
            accepts_smudge: accepts,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        })
    }

    fn registry_1x1_and_2x2_craters() -> SmudgeTypeRegistry {
        let ini = crate::rules::ini_parser::IniFile::from_bytes(
            b"[SmudgeTypes]\n1=CR1\n2=CR2\n\
              [CR1]\nCrater=yes\nWidth=1\nHeight=1\n\
              [CR2]\nCrater=yes\nWidth=2\nHeight=2\n",
        )
        .unwrap();
        SmudgeTypeRegistry::from_rules_ini(&ini)
    }

    #[test]
    fn gsi_04_11_runtime_zero_zero_sentinel_is_not_an_axis_wide_gate() {
        let registry = registry_1x1_and_2x2_craters();
        let terrain = make_terrain(8, 8, true);
        let overlay = OverlayGrid::new(8, 8);
        let occupancy = OccupancyGrid::new();

        let mut origin_grid = SmudgeGrid::new(8, 8);
        let mut origin_rng = SimRng::new(9);
        let origin_state = origin_rng.logical_state();
        assert!(!origin_grid.try_place(
            SmudgeKind::Crater,
            SimCoord {
                x: 128,
                y: 128,
                z: 0,
            },
            100,
            100,
            false,
            &registry,
            &terrain,
            &overlay,
            &occupancy,
            &mut origin_rng,
            None,
        ));
        assert_eq!(origin_rng.logical_state(), origin_state);

        for (rx, ry) in [(0_u16, 1_u16), (1, 0)] {
            let mut grid = SmudgeGrid::new(8, 8);
            let mut rng = SimRng::new(9);
            assert!(grid.try_place(
                SmudgeKind::Crater,
                SimCoord {
                    x: i32::from(rx) * 256 + 128,
                    y: i32::from(ry) * 256 + 128,
                    z: 0,
                },
                100,
                100,
                false,
                &registry,
                &terrain,
                &overlay,
                &occupancy,
                &mut rng,
                None,
            ));
            assert_ne!(rng.logical_state(), SimRng::new(9).logical_state());
        }

        let mut loaded = SmudgeGrid::from_map_entries(
            &[MapSmudgeEntry {
                type_name: "CR1".to_string(),
                rx: 0,
                ry: 0,
            }],
            &registry,
            &terrain,
            &overlay,
            8,
            8,
        );
        assert!(loaded.cell(0, 0).type_id.is_some());
        let _ = loaded.drain_dirty();
    }


}
