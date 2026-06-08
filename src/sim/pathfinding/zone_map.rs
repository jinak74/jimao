use std::collections::BTreeMap;
use std::sync::Arc;

use super::PathGrid;
use super::zone_build;
use super::zone_hierarchy::{ZONE_PRECHECK_LEVELS, ZoneHierarchy, ZoneLevelGraph};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::MovementZone;
use crate::rules::terrain_rules::LandType;
use crate::sim::movement::locomotor::MovementLayer;

#[derive(Debug, Clone, Copy)]
pub(crate) enum ZoneQueryCell {
    Copied((i16, i16)),
    Retained(crate::map::cell_index::NativeCellIdentity),
}

impl ZoneQueryCell {
    pub(crate) fn coord(
        self,
        cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
    ) -> (i16, i16) {
        match self {
            Self::Copied(coord) => coord,
            Self::Retained(cell) => cells.coord(cell),
        }
    }
}

#[path = "bridge_repair_zones.rs"]
mod bridge_repair_zones;

pub type ZoneId = u32;

pub(crate) fn raw_zone_invalid(grid: crate::map::cell_index::CellGrid) -> ZoneId {
    if grid.is_extended() {
        ZoneId::MAX
    } else {
        u32::from(u16::MAX)
    }
}

pub(crate) type BridgeRedirect = Arc<[Option<(u16, u16)>]>;

pub const ZONE_INVALID: ZoneId = 0;

#[derive(Debug, Clone)]
pub struct ZoneMap {

    zone_ids: Vec<ZoneId>,

    bridge_redirect: Option<BridgeRedirect>,
    width: u16,
    height: u16,
}

impl ZoneMap {
    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    pub(crate) fn new(
        zone_ids: Vec<ZoneId>,
        bridge_redirect: Option<BridgeRedirect>,
        width: u16,
        height: u16,
    ) -> Self {
        Self {
            zone_ids,
            bridge_redirect,
            width,
            height,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn zone_count(&self) -> ZoneId {
        self.zone_ids.iter().copied().max().unwrap_or(ZONE_INVALID)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn zone_ids_slice(&self) -> &[ZoneId] {
        &self.zone_ids
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn zone_ids_mut(&mut self) -> &mut Vec<ZoneId> {
        &mut self.zone_ids
    }

    pub fn zone_at(&self, x: u16, y: u16, layer: MovementLayer) -> ZoneId {
        if x >= self.width || y >= self.height {
            return ZONE_INVALID;
        }
        let idx = y as usize * self.width as usize + x as usize;
        match layer {
            MovementLayer::Bridge => {
                let Some(redirect) = &self.bridge_redirect else {
                    return ZONE_INVALID;
                };
                let Some(Some((ex, ey))) = redirect.get(idx) else {
                    return ZONE_INVALID;
                };
                let e_idx = *ey as usize * self.width as usize + *ex as usize;
                self.zone_ids.get(e_idx).copied().unwrap_or(ZONE_INVALID)
            }
            _ => self.zone_ids[idx],
        }
    }

    pub(crate) fn set_ground_zone_at_index(&mut self, index: usize, zone: ZoneId) {
        if let Some(slot) = self.zone_ids.get_mut(index) {
            *slot = zone;
        }
    }

    pub(crate) fn set_bridge_redirect(&mut self, redirect: Option<BridgeRedirect>) {
        self.bridge_redirect = redirect;
    }
}

#[derive(Debug, Clone)]
pub struct ZoneGrid {
    maps: BTreeMap<MovementZone, ZoneMap>,

    hierarchy: ZoneHierarchy,

    navigation_history_hash: crate::util::sync::OnceLock<u64>,

    pending_native_load: bool,

    base_topology: zone_build::BaseZoneTopology,

    bridge_records: Vec<crate::sim::bridge_state::BridgeEndpointRecord>,
    native_bridge_source_size: Option<(i32, i32)>,

    rebuilt_unchanged: Option<bool>,
    width: u16,
    height: u16,
}

#[derive(serde::Deserialize)]
struct RetainedZoneGrid {
    width: u16,
    height: u16,
    base_topology: zone_build::BaseZoneTopology,
}

impl serde::Serialize for ZoneGrid {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        #[derive(serde::Serialize)]
        struct RetainedZoneGridRef<'a> {
            width: u16,
            height: u16,
            base_topology: &'a zone_build::BaseZoneTopology,
        }
        RetainedZoneGridRef {
            width: self.width,
            height: self.height,
            base_topology: &self.base_topology,
        }
        .serialize(serializer)
    }
}

impl<'de> serde::Deserialize<'de> for ZoneGrid {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let retained = RetainedZoneGrid::deserialize(deserializer)?;
        let base = retained.base_topology;

        let maps = if crate::util::save_codec::layout::describing() {
            BTreeMap::new()
        } else {
            let count = usize::from(retained.width) * usize::from(retained.height);
            if base.movement_classes.len() != count
                || base.levels.len() != count
                || base.zone_ids.len() != count
            {
                return Err(serde::de::Error::custom(
                    "saved navigation plane dimensions differ",
                ));
            }
            let labels = base.raw_zone_ids_by_row[0].len();
            if labels == 0
                || base
                    .raw_zone_ids_by_row
                    .iter()
                    .any(|row| row.len() != labels)
                || base.zone_ids.iter().any(|id| *id as usize >= labels)
            {
                return Err(serde::de::Error::custom(
                    "saved navigation raw rows do not cover base IDs",
                ));
            }
            MovementZone::all_ground()
                .iter()
                .map(|&movement| {
                    (
                        movement,
                        zone_build::build_zone_map_from_base_topology(
                            &base,
                            movement,
                            retained.width,
                            retained.height,
                        ),
                    )
                })
                .collect()
        };
        let native_bridge_source_size = base.native_bridge_source_size;
        let empty = || super::zone_hierarchy::ZoneLevelGraph::new(0);
        Ok(Self {
            maps,
            hierarchy: ZoneHierarchy::new(empty(), empty(), empty()),
            navigation_history_hash: crate::util::sync::OnceLock::new(),
            pending_native_load: true,
            base_topology: base,
            bridge_records: Vec::new(),
            native_bridge_source_size,
            rebuilt_unchanged: None,
            width: retained.width,
            height: retained.height,
        })
    }
}

impl ZoneGrid {
    pub const fn width(&self) -> u16 {
        self.width
    }

    pub const fn height(&self) -> u16 {
        self.height
    }

    pub(crate) fn is_native_load_pending(&self) -> bool {
        self.pending_native_load
    }

    pub(crate) fn saved_hierarchy(&self) -> &[ZoneLevelGraph; ZONE_PRECHECK_LEVELS] {
        self.hierarchy.saved_levels()
    }

    pub(crate) fn restore_saved_hierarchy(
        &mut self,
        levels: [ZoneLevelGraph; ZONE_PRECHECK_LEVELS],
    ) -> Result<(), &'static str> {
        let hierarchy = ZoneHierarchy::from_saved_levels(
            levels,
            (self.width, self.height),
            self.native_bridge_source_size,
        )?;
        self.replace_hierarchy(hierarchy);
        Ok(())
    }

    pub(crate) fn finish_native_load(
        &mut self,
        path: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Result<(), String> {
        if terrain.width() != self.width || terrain.height() != self.height {
            return Err("saved navigation dimensions differ from the bound map".into());
        }
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        self.maps = Self::project_movement_rows(
            &self.base_topology,
            path,
            terrain,
            records,
            self.width,
            self.height,
        );
        self.hierarchy = zone_build::hierarchy::build_zone_hierarchy_with_query(
            &self.base_topology,
            Some(terrain),
            records,
            self.width,
            self.height,
            &mut |x, y| {
                crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (x, y),
                    bounds,
                    Some(terrain),
                )
            },
        );
        self.bridge_records = records.to_vec();
        self.pending_native_load = false;
        Ok(())
    }

    pub(crate) fn fold_navigation_history(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;

        self.width.hash(hasher);
        self.height.hash(hasher);
        self.navigation_history_hash
            .get_or_init(|| self.compute_navigation_history_hash())
            .hash(hasher);
    }

    fn invalidate_navigation_history(&mut self) {
        self.navigation_history_hash.take();
    }

    fn compute_navigation_history_hash(&self) -> u64 {
        use std::hash::{Hash, Hasher};
        fn fold_slice<T: Hash>(values: &[T], hasher: &mut impl Hasher) {
            (values.len() as u64).hash(hasher);
            for value in values {
                value.hash(hasher);
            }
        }

        let mut hasher = crate::util::state_hasher::StateHasher::new();
        self.base_topology
            .native_bridge_source_size
            .hash(&mut hasher);
        self.native_bridge_source_size.hash(&mut hasher);
        fold_slice(&self.bridge_records, &mut hasher);
        fold_slice(&self.base_topology.movement_classes, &mut hasher);
        fold_slice(&self.base_topology.levels, &mut hasher);
        fold_slice(&self.base_topology.zone_ids, &mut hasher);
        for row in &self.base_topology.raw_zone_ids_by_row {
            fold_slice(row, &mut hasher);
        }
        (self.maps.len() as u64).hash(&mut hasher);
        for (movement_zone, map) in &self.maps {
            (movement_zone.matrix_row().expect("concrete movement row") as u32).hash(&mut hasher);
            map.width.hash(&mut hasher);
            map.height.hash(&mut hasher);
            fold_slice(&map.zone_ids, &mut hasher);
            map.bridge_redirect.is_some().hash(&mut hasher);
            if let Some(redirect) = &map.bridge_redirect {
                fold_slice(redirect, &mut hasher);
            }
        }
        self.hierarchy.fold_history_hash(&mut hasher);
        hasher.finish()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn build_with_terrain(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        width: u16,
        height: u16,
    ) -> Self {
        Self::build_with_native_bridge_geometry(
            path_grid,
            terrain,
            bridge_records,
            width,
            height,
            None,
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn build_with_native_bridge_geometry(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        width: u16,
        height: u16,
        native_bridge_source_size: Option<(i32, i32)>,
    ) -> Self {
        Self::build_with_hierarchy_query(
            path_grid,
            terrain,
            bridge_records,
            (width, height),
            native_bridge_source_size,
            None,
        )
    }

    #[cfg(test)]
    pub(crate) fn following_path_grid(grid: &PathGrid) -> Self {
        let (width, height) = (grid.width(), grid.height());
        let mut classes = Vec::with_capacity(usize::from(width) * usize::from(height));
        let mut levels = Vec::with_capacity(classes.capacity());
        for y in 0..height {
            for x in 0..width {
                classes.push(if grid.is_walkable(x, y) {
                    crate::map::resolved_terrain::zone_class::GROUND
                } else {
                    crate::map::resolved_terrain::zone_class::IMPASSABLE
                });
                levels.push(grid.cell(x, y).map_or(0, |cell| cell.ground_level));
            }
        }
        let terrain =
            super::zone_map_tests::terrain_from_zone_classes(width, height, &classes, &levels);
        Self::build_with_terrain(grid, &terrain, &[], width, height)
    }

    pub(crate) fn build_with_native_map_context(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        native_bridge_source_size: Option<(i32, i32)>,
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Self {
        Self::build_with_hierarchy_query(
            path_grid,
            terrain,
            bridge_records,
            (terrain.width(), terrain.height()),
            native_bridge_source_size,
            Some(&mut |x, y| {
                crate::sim::cell_rect::cell_is_in_playfield_height_aware(
                    (x, y),
                    bounds,
                    Some(terrain),
                )
            }),
        )
    }

    fn build_with_hierarchy_query(
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        (width, height): (u16, u16),
        native_bridge_source_size: Option<(i32, i32)>,
        query: Option<&mut dyn FnMut(i32, i32) -> bool>,
    ) -> Self {
        let base_topology = zone_build::build_base_zone_topology(
            path_grid,
            terrain,
            bridge_records,
            width,
            height,
            native_bridge_source_size,
        );
        let hierarchy = if let Some(query) = query {
            zone_build::hierarchy::build_zone_hierarchy_with_query(
                &base_topology,
                Some(terrain),
                bridge_records,
                width,
                height,
                &mut |x, y| query(x, y),
            )
        } else {
            zone_build::hierarchy::build_zone_hierarchy(
                &base_topology,
                Some(terrain),
                bridge_records,
                width,
                height,
            )
        };
        let maps = Self::project_movement_rows(
            &base_topology,
            path_grid,
            terrain,
            bridge_records,
            width,
            height,
        );
        ZoneGrid {
            maps,
            hierarchy,
            navigation_history_hash: crate::util::sync::OnceLock::new(),
            pending_native_load: false,
            base_topology,
            bridge_records: bridge_records.to_vec(),
            native_bridge_source_size,
            rebuilt_unchanged: None,
            width,
            height,
        }
    }

    fn project_movement_rows(
        base: &zone_build::BaseZoneTopology,
        path_grid: &PathGrid,
        terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        width: u16,
        height: u16,
    ) -> BTreeMap<MovementZone, ZoneMap> {

        let redirect = zone_build::build_bridge_redirect(
            path_grid,
            Some(terrain),
            bridge_records,
            width,
            height,
        );
        let rows = MovementZone::all_ground();
        let maps = crate::sim::parallel::map(rows, |&mz| {
            let mut zone_map =
                zone_build::build_zone_map_from_base_topology(base, mz, width, height);
            if mz.can_use_bridges() {
                zone_map.set_bridge_redirect(redirect.clone());
            }
            zone_map
        });
        rows.iter().copied().zip(maps).collect()
    }

    pub(crate) fn bridge_inputs_match(
        &self,
        records: &[crate::sim::bridge_state::BridgeEndpointRecord],
        source_size: Option<(i32, i32)>,
    ) -> bool {
        self.bridge_records == records && self.native_bridge_source_size == source_size
    }

    pub fn map_for(&self, mz: MovementZone) -> Option<&ZoneMap> {
        self.maps.get(&mz)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn map_mut(&mut self, mz: MovementZone) -> Option<&mut ZoneMap> {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        self.maps.get_mut(&mz)
    }

    pub(crate) fn get_zone_id_nonbridge_native(
        &self,
        coord: (i32, i32),
        movement_zone: MovementZone,
    ) -> Option<ZoneId> {
        let base = &self.base_topology;
        let cell_count = usize::from(self.width) * usize::from(self.height);
        if base.zone_ids.len() != cell_count || base.movement_classes.len() != cell_count {
            return None;
        }
        let row = movement_zone.matrix_row()?;
        let raw_row = base.raw_zone_ids_by_row.get(row)?;

        let source_size = base
            .native_bridge_source_size
            .or_else(|| (self.width == self.height).then_some((i32::from(self.width), 0)))?;
        let cluster = zone_build::bridge_endpoint_base_zone(
            &base.zone_ids,
            self.width,
            Some(source_size),
            (coord.0 as u16, coord.1 as u16),
        )?;
        raw_row.get(cluster as usize).copied()
    }

    pub fn get_zone_id_native(
        &self,
        terrain: &ResolvedTerrainGrid,
        coord: (u16, u16),
        movement_zone: MovementZone,
        check_bridge: bool,
    ) -> Option<u32> {
        self.get_zone_id_native_in_query(terrain, coord, movement_zone, check_bridge, None)
    }

    pub(crate) fn get_zone_id_native_in_query(
        &self,
        terrain: &ResolvedTerrainGrid,
        coord: (u16, u16),
        movement_zone: MovementZone,
        check_bridge: bool,
        query: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
    ) -> Option<u32> {
        use crate::sim::cell_rect::{CellRef, get_cellclass_in_query};
        let mut selected = coord;
        if check_bridge {
            let cell = get_cellclass_in_query(
                Some(terrain),
                i32::from(coord.0 as i16),
                i32::from(coord.1 as i16),
                query,
            );
            let structural = match cell {
                CellRef::Real(cell) => cell.bridge_facts.has_structural_bridge(),
                CellRef::Dummy { cell } => cell.snapshot().bridge_flags_0x1180 & 0x100 != 0,
            };
            if structural {
                let Some(record) =
                    zone_build::find_high_bridge_record(&self.bridge_records, 0, coord, 1)
                else {
                    return Some(u32::MAX);
                };
                selected = record.endpoint_a;
                if !record.active {

                    let mut current = get_cellclass_in_query(
                        Some(terrain),
                        i32::from(coord.0 as i16),
                        i32::from(coord.1 as i16),
                        query,
                    );
                    let vertical = record.endpoint_a.0 == record.endpoint_b.0;
                    let mut visited = std::collections::BTreeSet::new();
                    while current.bridge_flags_0x1180() & 0x100 != 0 {
                        let (position, is_dummy) = match &current {
                            CellRef::Real(cell) => ((cell.rx as i16, cell.ry as i16), false),
                            CellRef::Dummy { cell } => {
                                let c = cell.snapshot().coord;
                                ((c.0 as i16, c.1 as i16), true)
                            }
                        };
                        if !visited.insert((position, is_dummy)) {

                            log::warn!("unresolved cyclic native inactive bridge zone query");
                            return None;
                        }
                        let next = if vertical {
                            (position.0, position.1.wrapping_add(1))
                        } else {
                            (position.0.wrapping_add(1), position.1)
                        };
                        current = get_cellclass_in_query(
                            Some(terrain),
                            i32::from(next.0),
                            i32::from(next.1),
                            query,
                        );
                    }

                    if let CellRef::Real(exit) = current
                        && terrain.high_bridge_tile_offset(exit).is_some()
                        && exit.land_type != LandType::Rock.as_index()
                    {
                        selected = record.endpoint_b;
                    }
                }
            }
        }
        self.get_zone_id_nonbridge_native(
            (i32::from(selected.0), i32::from(selected.1)),
            movement_zone,
        )
        .map(u32::from)
    }

    pub(crate) fn can_reach_native(
        &self,
        cells: &crate::map::resolved_terrain::NativeCellQuery<'_>,
        source: ZoneQueryCell,
        destination: ZoneQueryCell,
        movement_zone: MovementZone,
        source_bridge: bool,
        destination_bridge: bool,
        allow_destination_fringe: bool,
        bounds: crate::sim::cell_rect::PlayfieldBounds,
        size: (i32, i32),
    ) -> Option<bool> {
        use crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query;
        if movement_zone == MovementZone::Invalid {
            return Some(true);
        }
        let in_playfield = |cell: ZoneQueryCell| {
            let p = cell.coord(cells);
            cell_is_in_playfield_height_aware_in_query(
                (i32::from(p.0), i32::from(p.1)),
                Some(bounds),
                Some(cells.terrain()),
                Some(cells),
            )
        };
        let in_size = |cell: ZoneQueryCell| {
            let p = cell.coord(cells);
            cell_is_in_native_map_diamond((i32::from(p.0), i32::from(p.1)), size.0, size.1)
        };
        let source_in_playfield = in_playfield(source);

        if in_size(source) && !source_in_playfield {
            return Some(true);
        }

        let destination_in_playfield = in_playfield(destination);
        let destination_in_size = in_size(destination);
        if allow_destination_fringe
            && source_in_playfield
            && !destination_in_playfield
            && destination_in_size
        {
            return Some(true);
        }
        let target = destination.coord(cells);
        let target_zone = self.get_zone_id_native_in_query(
            cells.terrain(),
            (target.0 as u16, target.1 as u16),
            movement_zone,
            destination_bridge,
            Some(cells),
        )?;
        let source = source.coord(cells);
        let source_zone = self.get_zone_id_native_in_query(
            cells.terrain(),
            (source.0 as u16, source.1 as u16),
            movement_zone,
            source_bridge,
            Some(cells),
        )?;
        Some(source_zone == target_zone)
    }

    pub(crate) fn hierarchy_zone_at_native(
        &self,
        level: usize,
        coord: (u16, u16),
    ) -> Option<ZoneId> {
        let graph = self.hierarchy.level(level)?;
        if self.native_bridge_source_size.is_some() {
            graph.native_zone_at(coord, self.native_bridge_source_size)
        } else {
            Some(graph.zone_at(coord.0, coord.1))
        }
    }

    pub fn hierarchy_for(&self, mz: MovementZone) -> Option<&ZoneHierarchy> {
        self.maps.contains_key(&mz).then_some(&self.hierarchy)
    }

    pub(crate) fn bridge_records(&self) -> &[crate::sim::bridge_state::BridgeEndpointRecord] {
        &self.bridge_records
    }

    pub(crate) fn bridge_cell_for_hierarchy_zone(
        &self,
        terrain: &ResolvedTerrainGrid,
        original: (u16, u16),
        level: usize,
        zone: ZoneId,
        bounds: Option<crate::map::playfield::PlayfieldBounds>,
    ) -> Result<(u16, u16), String> {
        use crate::sim::cell_rect::{
            CellRef, cell_is_in_playfield_height_aware, get_cellclass_fallback,
        };
        use crate::util::direction::DIRECTION_DELTAS;

        let lookup = |coord: (u16, u16)| {
            get_cellclass_fallback(
                Some(terrain),
                i32::from(coord.0 as i16),
                i32::from(coord.1 as i16),
            )
        };
        let coord = |cell: &CellRef<'_>| match cell {
            CellRef::Real(cell) => (cell.rx, cell.ry),
            CellRef::Dummy { cell } => {
                let xy = cell.snapshot().coord;
                (xy.0 as u16, xy.1 as u16)
            }
        };
        let flags = |cell: &CellRef<'_>| match cell {
            CellRef::Real(cell) => cell.bridge_facts.raw_flags,
            CellRef::Dummy { cell } => cell.retained_bridge_flags(),
        };
        let is_exit = |cell: &CellRef<'_>| {
            matches!(cell, CellRef::Real(cell)
                if terrain.high_bridge_tile_offset(cell).is_some()
                && cell.land_type != LandType::Rock.as_index())
        };
        let step = |xy: (u16, u16), direction: usize| {
            let delta = DIRECTION_DELTAS[direction];
            (
                xy.0.wrapping_add(delta.0 as u16),
                xy.1.wrapping_add(delta.1 as u16),
            )
        };
        let mut positive = lookup(original);
        if flags(&positive) & 0x100 == 0 {
            return Ok(coord(&positive));
        }
        let direction = if flags(&positive) & 0x800 != 0 { 2 } else { 4 };
        let mut negative = positive.clone();
        let mut positive_exit = (0, 0);
        let mut negative_exit = (0, 0);
        let mut visited = std::collections::BTreeSet::new();
        loop {
            let state = (
                coord(&positive),
                matches!(positive, CellRef::Dummy { .. }),
                coord(&negative),
                matches!(negative, CellRef::Dummy { .. }),
            );
            if !visited.insert(state) {
                return Err("cyclic583820 bridge exit walk".into());
            }
            if flags(&positive) & 0x100 != 0 {
                positive = lookup(step(coord(&positive), direction));
                if flags(&positive) & 0x100 == 0 && is_exit(&positive) {
                    positive_exit = coord(&positive);
                }
            }
            if flags(&negative) & 0x100 != 0 {
                negative = lookup(step(coord(&negative), (direction + 4) & 7));
                if flags(&negative) & 0x100 == 0 && is_exit(&negative) {
                    negative_exit = coord(&negative);
                }
            }
            if flags(&positive) & 0x100 == 0 && flags(&negative) & 0x100 == 0 {
                break;
            }
        }

        for candidate in [
            positive_exit,
            step(positive_exit, (direction + 2) & 7),
            step(positive_exit, (direction + 6) & 7),
            negative_exit,
            step(negative_exit, (direction + 2) & 7),
            step(negative_exit, (direction + 6) & 7),
        ] {
            if bounds.is_some_and(|bounds| {
                !cell_is_in_playfield_height_aware(
                    (i32::from(candidate.0 as i16), i32::from(candidate.1 as i16)),
                    Some(bounds),
                    Some(terrain),
                )
            }) {
                continue;
            }
            let found = self
                .hierarchy_zone_at_native(level, candidate)
                .ok_or("583820 requires the native hierarchy node")?;

            if if crate::map::cell_index::CellGrid::for_extent(self.width, self.height)
                .is_extended()
            {
                found == zone
            } else {
                i64::from(found as i16) == i64::from(zone)
            } {
                return Ok(candidate);
            }
        }
        Ok((0, 0))
    }

    pub(crate) fn movement_classes_match(&self, terrain: &ResolvedTerrainGrid) -> bool {
        let base = &self.base_topology;
        base.movement_classes.len() == self.width as usize * self.height as usize
            && (0..self.height).all(|y| {
                (0..self.width).all(|x| {
                    let index = y as usize * self.width as usize + x as usize;
                    base.movement_classes[index]
                        == zone_build::movement_class_for_cell(terrain, x, y)
                })
            })
    }

    pub(crate) fn base_cell_attributes_current(
        &self,
        terrain: &ResolvedTerrainGrid,
        x: u16,
        y: u16,
    ) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        let index = y as usize * self.width as usize + x as usize;
        self.base_topology.movement_classes.get(index)
            == Some(&zone_build::movement_class_for_cell(terrain, x, y))
            && self.base_topology.levels.get(index)
                == Some(&terrain.cell(x, y).map_or(0, |cell| cell.level))
    }

    pub(crate) fn refresh_base_cell_attributes_at(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        x: u16,
        y: u16,
    ) -> bool {
        if x >= self.width || y >= self.height {
            return false;
        }
        if self.base_cell_attributes_current(terrain, x, y) {
            return true;
        }
        let index = y as usize * self.width as usize + x as usize;
        let class = zone_build::movement_class_for_cell(terrain, x, y);
        let level = terrain.cell(x, y).map_or(0, |cell| cell.level);
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        let base = &mut self.base_topology;
        let Some(slot) = base.movement_classes.get_mut(index) else {
            return false;
        };
        *slot = class;
        base.levels[index] = level;
        true
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn base_movement_class_at(&self, x: u16, y: u16) -> Option<u8> {
        if x >= self.width || y >= self.height {
            return None;
        }
        self.base_topology
            .movement_classes
            .get(y as usize * self.width as usize + x as usize)
            .copied()
    }

    pub(super) fn base_topology_mut(&mut self) -> &mut zone_build::BaseZoneTopology {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        &mut self.base_topology
    }

    pub(super) fn base_topology(&self) -> &zone_build::BaseZoneTopology {
        &self.base_topology
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn base_topology_mut_for_test(&mut self) -> &mut zone_build::BaseZoneTopology {
        self.base_topology_mut()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn test_supply_uniform_raw_zone_rows(&mut self, zone: ZoneId) {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        for row in &mut self.base_topology.raw_zone_ids_by_row {
            row.fill(zone);
        }
        for index in 0..self.base_topology.zone_ids.len() {
            self.project_adopted_base_cell(index);
        }
    }

    pub(crate) fn base_and_hierarchy_mut(
        &mut self,
    ) -> (&zone_build::BaseZoneTopology, &mut ZoneHierarchy) {
        self.invalidate_navigation_history();
        (&self.base_topology, &mut self.hierarchy)
    }

    pub(crate) fn project_adopted_base_cell(&mut self, cell_index: usize) {
        self.invalidate_navigation_history();
        self.rebuilt_unchanged = None;
        let Some(&cluster) = self.base_topology.zone_ids.get(cell_index) else {
            return;
        };
        for &movement_zone in MovementZone::all_ground() {
            let row = movement_zone.matrix_row().expect("concrete movement row");
            let raw = self.base_topology.raw_zone_ids_by_row[row]
                .get(cluster as usize)
                .copied()
                .unwrap_or(raw_zone_invalid(
                    crate::map::cell_index::CellGrid::for_extent(self.width, self.height),
                ));
            let projected = if raw > 1
                && raw
                    != raw_zone_invalid(crate::map::cell_index::CellGrid::for_extent(
                        self.width,
                        self.height,
                    )) {
                raw
            } else {
                ZONE_INVALID
            };
            if let Some(map) = self.maps.get_mut(&movement_zone) {
                map.set_ground_zone_at_index(cell_index, projected);
            }
        }
    }

    pub(crate) fn replace_hierarchy(&mut self, hierarchy: ZoneHierarchy) {
        self.invalidate_navigation_history();
        self.hierarchy = hierarchy;
    }

    pub(crate) fn rebuild_base_connectivity_preserving_hierarchy(
        &mut self,
        path_grid: &PathGrid,
        resolved_terrain: &ResolvedTerrainGrid,
        bridge_records: &[crate::sim::bridge_state::BridgeEndpointRecord],
    ) {
        self.invalidate_navigation_history();
        let signed_levels = resolved_terrain.terrain_deformation();
        if self.rebuilt_unchanged == Some(signed_levels)
            && self.bridge_records.as_slice() == bridge_records
        {

            let redirect = zone_build::build_bridge_redirect(
                path_grid,
                Some(resolved_terrain),
                bridge_records,
                self.width,
                self.height,
            );
            for (movement_zone, zone_map) in &mut self.maps {
                if movement_zone.can_use_bridges() {
                    zone_map.set_bridge_redirect(redirect.clone());
                }
            }
            return;
        }
        let base_topology = zone_build::rebuild_base_zone_topology(
            self.base_topology.movement_classes.clone(),
            self.base_topology.levels.clone(),
            signed_levels,
            bridge_records,
            self.width,
            self.height,
            self.native_bridge_source_size,
        );
        self.maps = Self::project_movement_rows(
            &base_topology,
            path_grid,
            resolved_terrain,
            bridge_records,
            self.width,
            self.height,
        );
        self.base_topology = base_topology;
        self.bridge_records = bridge_records.to_vec();
        self.rebuilt_unchanged = Some(signed_levels);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_hierarchy(&mut self, hierarchy: ZoneHierarchy) {
        self.invalidate_navigation_history();
        self.hierarchy = hierarchy;
    }

    pub fn can_reach(
        &self,
        mz: MovementZone,
        from: (u16, u16),
        from_layer: MovementLayer,
        to: (u16, u16),
        to_layer: MovementLayer,
    ) -> bool {
        let Some(zone_map) = self.maps.get(&mz) else {
            return true;
        };
        let za = zone_map.zone_at(from.0, from.1, from_layer);
        za != ZONE_INVALID && za == zone_map.zone_at(to.0, to.1, to_layer)
    }
}

pub(crate) fn cell_is_in_native_map_diamond(
    coord: (i32, i32),
    map_size_width: i32,
    map_size_height: i32,
) -> bool {
    crate::map::playfield::size_diamond_contains(
        map_size_width,
        map_size_height,
        (coord.0 as i16, coord.1 as i16),
    )
}

#[cfg(all(test, any(tests_sim_pathfinding, tests_sim_movement)))]
#[path = "zone_history_hash_tests.rs"]
mod history_hash_tests;
