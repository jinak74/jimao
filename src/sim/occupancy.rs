use std::collections::BTreeSet;

use crate::map::entities::EntityCategory;
use crate::sim::cell_map::{CellMap, CellWrites};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::movement::locomotor::MovementLayer;
use crate::util::fixed_math::SimFixed;

pub(crate) const VEHICLE_OCCUPATION_BIT: u8 = 0x20;

pub(crate) const OBJECT_OCCUPATION_BIT: u8 = 0x40;
pub(crate) const BUILDING_OCCUPATION_BIT: u8 = 0x80;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellObjectMember {
    Entity(u64),
    Terrain(u64),
}

pub(crate) const AIR_SPATIAL_BUCKET_SIDE: u16 = 20;

pub(crate) fn air_spatial_bucket_index(rx: u16, ry: u16, map_width: u16, map_height: u16) -> u16 {
    let bucket_width = (map_width / AIR_SPATIAL_BUCKET_SIDE).max(1);
    let bucket_height = (map_height / AIR_SPATIAL_BUCKET_SIDE).max(1);
    let bx = (rx / bucket_width).min(AIR_SPATIAL_BUCKET_SIDE - 1);
    let by = (ry / bucket_height).min(AIR_SPATIAL_BUCKET_SIDE - 1);
    bx + by * AIR_SPATIAL_BUCKET_SIDE
}

pub(crate) fn air_spatial_query_bucket_order(
    center_rx: u16,
    center_ry: u16,
    radius_cells: i32,
    map_width: u16,
    map_height: u16,
) -> impl Iterator<Item = u16> {

    struct BucketOrder {
        buckets: [u16; 1 + 8 * AIR_SPATIAL_BUCKET_SIDE as usize],
        len: usize,
    }

    impl BucketOrder {
        fn push(&mut self, bucket: u16) {
            self.buckets[self.len] = bucket;
            self.len += 1;
        }
    }

    fn step_bucket(bucket: u16, dx: i16, dy: i16) -> u16 {
        let side = i32::from(AIR_SPATIAL_BUCKET_SIDE);
        let bx = (i32::from(bucket % AIR_SPATIAL_BUCKET_SIDE) + i32::from(dx)).clamp(0, side - 1);
        let by = (i32::from(bucket / AIR_SPATIAL_BUCKET_SIDE) + i32::from(dy)).clamp(0, side - 1);
        (bx + by * side) as u16
    }

    fn push_cardinal(
        order: &mut BucketOrder,
        mut bucket: u16,
        center: u16,
        step_dx: i16,
        step_dy: i16,
    ) -> usize {
        let mut count = 0;
        while bucket != center {
            order.push(bucket);
            count += 1;
            bucket = step_bucket(bucket, step_dx, step_dy);
        }
        count
    }

    fn push_corner(
        order: &mut BucketOrder,
        center: u16,
        x_count: usize,
        y_count: usize,
        dx: i16,
        dy: i16,
    ) {
        if x_count == 0 || y_count == 0 {
            return;
        }
        let mut bucket = center;
        for _ in 0..x_count.min(y_count) {
            bucket = step_bucket(bucket, dx, dy);
            order.push(bucket);
        }
        if x_count > 1 && y_count > 1 {
            order.push(step_bucket(center, dx * 2, dy));
            order.push(step_bucket(center, dx, dy * 2));
        }
    }

    let radius = if radius_cells < 2 { 1 } else { radius_cells };
    let center = air_spatial_bucket_index(center_rx, center_ry, map_width, map_height);
    let mut order = BucketOrder {
        buckets: [0; 1 + 8 * AIR_SPATIAL_BUCKET_SIDE as usize],
        len: 0,
    };
    order.push(center);
    let endpoint = |dx: i32, dy: i32| {
        let rx = (i32::from(center_rx) + dx).clamp(0, i32::from(u16::MAX)) as u16;
        let ry = (i32::from(center_ry) + dy).clamp(0, i32::from(u16::MAX)) as u16;
        air_spatial_bucket_index(rx, ry, map_width, map_height)
    };

    let east = push_cardinal(&mut order, endpoint(radius, 0), center, -1, 0);
    let north = push_cardinal(&mut order, endpoint(0, -radius), center, 0, 1);
    let south = push_cardinal(&mut order, endpoint(0, radius), center, 0, -1);
    let west = push_cardinal(&mut order, endpoint(-radius, 0), center, 1, 0);

    push_corner(&mut order, center, west, north, -1, -1);
    push_corner(&mut order, center, west, south, -1, 1);
    push_corner(&mut order, center, east, north, 1, -1);
    push_corner(&mut order, center, east, south, 1, 1);
    order.buckets.into_iter().take(order.len)
}

pub(crate) fn cell_list_layer_for_entity(
    entity: &GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<MovementLayer> {
    (crate::sim::world::entity_layer(entity, terrain, None)
        == crate::sim::world::display_layers::DisplayLayer::GROUND)
        .then_some(if entity.on_bridge() {
            MovementLayer::Bridge
        } else {
            MovementLayer::Ground
        })
}

pub(crate) fn infantry_raw_occupation_mask(sub_x: SimFixed, sub_y: SimFixed) -> u8 {
    let sub_cell =
        crate::sim::cell_kernel::infantry_preferred_spot(crate::sim::cell_kernel::CellQueryPoint {
            x: sub_x.to_num::<i32>(),
            y: sub_y.to_num::<i32>(),
        });
    1 << sub_cell
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct RawCellOccupation {
    ground: u8,
    deck: u8,
    #[serde(default)]
    ground_infantry_owner: Option<InternedId>,
    #[serde(default)]
    deck_infantry_owner: Option<InternedId>,
}

impl RawCellOccupation {

    fn write(&mut self, layer: MovementLayer, mask: u8, owner: Option<InternedId>, put: bool) {
        let (bits, retained_owner) = match layer {
            MovementLayer::Ground => (&mut self.ground, &mut self.ground_infantry_owner),
            MovementLayer::Bridge => (&mut self.deck, &mut self.deck_infantry_owner),
            MovementLayer::Air | MovementLayer::Underground => return,
        };
        if put {
            *bits |= mask;
            *retained_owner = owner;
        } else {
            *bits &= !mask;
            if *bits & 0x1C == 0 {
                *retained_owner = None;
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RawCellKey {
    Real(u16, u16),
    Dummy,
}

impl RawCellKey {
    pub(crate) fn from_native(
        terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
        cell: crate::map::cell_index::NativeCellIdentity,
    ) -> Self {
        match cell {
            crate::map::cell_index::NativeCellIdentity::Real(_) => {
                let (x, y) = terrain.native_cell_coord(cell);
                Self::Real(x as u16, y as u16)
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => Self::Dummy,
        }
    }
}

#[derive(Clone, Default, serde::Serialize, serde::Deserialize)]
pub(crate) struct RawCellOccupationGrid {
    cells: CellMap<RawCellOccupation>,

    #[serde(skip)]
    dummy: RawCellOccupation,

    #[serde(skip)]
    base_dummy: Option<RawCellOccupation>,
}

impl std::fmt::Debug for RawCellOccupationGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RawCellOccupationGrid")
            .field("cells", &self.cells)
            .field("dummy", &self.dummy)
            .finish()
    }
}

impl PartialEq for RawCellOccupationGrid {
    fn eq(&self, other: &Self) -> bool {
        self.cells == other.cells && self.dummy == other.dummy
    }
}

impl Eq for RawCellOccupationGrid {}

impl RawCellOccupationGrid {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    fn dummy_mut(&mut self) -> &mut RawCellOccupation {
        self.cells.note_unmergeable_write();
        &mut self.dummy
    }

    pub(crate) fn bits_at(&self, key: RawCellKey, layer: MovementLayer) -> u8 {
        self.occupant_at(key, layer).0
    }

    pub(crate) fn occupant_at(
        &self,
        key: RawCellKey,
        layer: MovementLayer,
    ) -> (u8, Option<InternedId>) {
        let cell = match key {
            RawCellKey::Real(x, y) => self.cells.get(&(x, y)),
            RawCellKey::Dummy => Some(&self.dummy),
        };
        cell.map_or((0, None), |cell| match layer {
            MovementLayer::Ground => (cell.ground, cell.ground_infantry_owner),
            MovementLayer::Bridge => (cell.deck, cell.deck_infantry_owner),
            MovementLayer::Air | MovementLayer::Underground => (0, None),
        })
    }

    pub(crate) fn write_occupant(
        &mut self,
        key: RawCellKey,
        layer: MovementLayer,
        mask: u8,
        owner: Option<InternedId>,
        put: bool,
    ) {
        match key {
            RawCellKey::Real(x, y) if put => {
                if mask != 0 && matches!(layer, MovementLayer::Ground | MovementLayer::Bridge) {
                    self.cells
                        .get_or_insert_with((x, y), Default::default)
                        .write(layer, mask, owner, true);
                }
            }
            RawCellKey::Real(x, y) => {
                self.update_and_prune(x, y, |cell| cell.write(layer, mask, None, false));
            }
            RawCellKey::Dummy => self.dummy_mut().write(layer, mask, owner, put),
        }
    }

    pub(crate) fn retain_process_dummy_from(&mut self, live: &Self) {
        *self.dummy_mut() = live.dummy;
    }

    pub(crate) fn saved_fallback_cell(&self) -> RawCellOccupation {
        self.dummy
    }

    pub(crate) fn restore_saved_fallback_cell(
        &mut self,
        cell: RawCellOccupation,
        houses: &crate::sim::houses::Houses,
    ) -> Result<(), &'static str> {
        if [cell.ground_infantry_owner, cell.deck_infantry_owner]
            .into_iter()
            .flatten()
            .any(|house| !houses.contains_key(&house))
        {
            return Err("fallback occupation names an unknown House");
        }
        *self.dummy_mut() = cell;
        Ok(())
    }

    pub(crate) fn reconstruct_dummy_for_map_resize(&mut self) {
        *self.dummy_mut() = RawCellOccupation::default();
    }

    pub(crate) fn dummy_for_hash(
        &self,
    ) -> Option<(u8, u8, Option<InternedId>, Option<InternedId>)> {
        (self.dummy != RawCellOccupation::default()).then_some((
            self.dummy.ground,
            self.dummy.deck,
            self.dummy.ground_infantry_owner,
            self.dummy.deck_infantry_owner,
        ))
    }

    pub(crate) fn mark_ground(&mut self, rx: u16, ry: u16, mask: u8) {
        self.mark_ground_at(RawCellKey::Real(rx, ry), mask);
    }

    pub(crate) fn mark_ground_at(&mut self, key: RawCellKey, mask: u8) {
        if mask == 0 {
            return;
        }
        match key {
            RawCellKey::Real(rx, ry) => {
                self.cells
                    .get_or_insert_with((rx, ry), Default::default)
                    .ground |= mask;
            }
            RawCellKey::Dummy => self.dummy_mut().ground |= mask,
        }
    }

    pub(crate) fn clear_ground(&mut self, rx: u16, ry: u16, mask: u8) {
        self.clear_ground_at(RawCellKey::Real(rx, ry), mask);
    }

    pub(crate) fn clear_ground_at(&mut self, key: RawCellKey, mask: u8) {
        match key {
            RawCellKey::Real(rx, ry) => {
                self.update_and_prune(rx, ry, |cell| cell.ground &= !mask);
            }
            RawCellKey::Dummy => self.dummy_mut().ground &= !mask,
        }
    }

    pub(crate) fn ground_bits(&self, rx: u16, ry: u16) -> u8 {
        self.cells.get(&(rx, ry)).map_or(0, |cell| cell.ground)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn ground_infantry_owner(&self, rx: u16, ry: u16) -> Option<InternedId> {
        self.cells
            .get(&(rx, ry))
            .and_then(|cell| cell.ground_infantry_owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mark_ground_infantry(&mut self, rx: u16, ry: u16, mask: u8, owner: InternedId) {
        let key = RawCellKey::Real(rx, ry);
        self.write_occupant(key, MovementLayer::Ground, mask, Some(owner), true);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_ground_infantry(&mut self, rx: u16, ry: u16, mask: u8) {
        let key = RawCellKey::Real(rx, ry);
        self.write_occupant(key, MovementLayer::Ground, mask, None, false);
    }

    pub(crate) fn mark_deck(&mut self, rx: u16, ry: u16, mask: u8) {
        if mask != 0 {
            self.cells
                .get_or_insert_with((rx, ry), Default::default)
                .deck |= mask;
        }
    }

    pub(crate) fn clear_deck(&mut self, rx: u16, ry: u16, mask: u8) {
        self.update_and_prune(rx, ry, |cell| cell.deck &= !mask);
    }

    #[cfg(test)]
    pub(crate) fn deck_bits(&self, rx: u16, ry: u16) -> u8 {
        self.cells.get(&(rx, ry)).map_or(0, |cell| cell.deck)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn deck_infantry_owner(&self, rx: u16, ry: u16) -> Option<InternedId> {
        self.cells
            .get(&(rx, ry))
            .and_then(|cell| cell.deck_infantry_owner)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn mark_deck_infantry(&mut self, rx: u16, ry: u16, mask: u8, owner: InternedId) {
        let key = RawCellKey::Real(rx, ry);
        self.write_occupant(key, MovementLayer::Bridge, mask, Some(owner), true);
    }

    fn update_and_prune(&mut self, rx: u16, ry: u16, update: impl FnOnce(&mut RawCellOccupation)) {
        let key = (rx, ry);
        let should_remove = self.cells.get_mut(&key).is_some_and(|cell| {
            update(cell);
            cell.ground == 0
                && cell.deck == 0
                && cell.ground_infantry_owner.is_none()
                && cell.deck_infantry_owner.is_none()
        });
        if should_remove {
            self.cells.remove(&key);
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn entries(
        &self,
    ) -> impl Iterator<Item = (u16, u16, u8, u8, Option<InternedId>, Option<InternedId>)> + '_ {
        self.cells.iter().map(|((rx, ry), cell)| {
            (
                rx,
                ry,
                cell.ground,
                cell.deck,
                cell.ground_infantry_owner,
                cell.deck_infantry_owner,
            )
        })
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct HiddenOccupationGrid {
    cells: CellMap<u32>,
}

impl HiddenOccupationGrid {
    pub(crate) fn new() -> Self {
        Self::default()
    }

    pub(crate) fn count(&self, rx: u16, ry: u16) -> u32 {
        self.cells.get(&(rx, ry)).copied().unwrap_or(0)
    }

    pub(crate) fn enter_building(
        &mut self,
        origin: (u16, u16),
        foundation: &crate::rules::foundation::Foundation,
        profile: crate::rules::object_type::BuildingHiddenOccupancyProfile,
        map_size: Option<(u16, u16)>,
        ares: bool,
    ) -> bool {
        if !profile.can_hide_things {
            return false;
        }

        for cell in hidden_diagonal_cells(origin, foundation, profile.occupy_height, map_size) {
            self.increment(cell);
        }
        for slot in 0..crate::rules::object_type::HIDDEN_OCCUPY_SLOT_COUNT {
            if let Some(offset) = profile.add_occupy[slot]
                && let Some(cell) = hidden_offset_cell(origin, offset, map_size)
            {
                self.increment(cell);
            }
            if let Some(offset) = profile.remove_occupy[slot]
                && let Some(cell) = hidden_offset_cell(origin, offset, map_size)
            {
                self.decrement_guarded(cell, ares);
            }
        }
        true
    }

    pub(crate) fn exit_building(
        &mut self,
        origin: (u16, u16),
        foundation: &crate::rules::foundation::Foundation,
        profile: crate::rules::object_type::BuildingHiddenOccupancyProfile,
        map_size: Option<(u16, u16)>,
        ares: bool,
    ) -> bool {
        if !profile.can_hide_things {
            return false;
        }

        for cell in hidden_diagonal_cells(origin, foundation, profile.occupy_height, map_size) {
            self.decrement_guarded(cell, ares);
        }
        for offset in profile.add_occupy.into_iter().flatten() {
            if let Some(cell) = hidden_offset_cell(origin, offset, map_size) {
                self.decrement_guarded(cell, ares);
            }
        }
        true
    }

    fn increment(&mut self, cell: (u16, u16)) {
        let next = self.count(cell.0, cell.1).wrapping_add(1);
        if next == 0 {
            self.cells.remove(&cell);
        } else {
            self.cells.insert(cell, next);
        }
    }

    fn decrement_guarded(&mut self, cell: (u16, u16), ares: bool) {
        let Some(current) = self.cells.get_mut(&cell) else {
            return;
        };

        if ares && (*current as i32) <= 0 {
            return;
        }
        if *current == 1 {
            self.cells.remove(&cell);
        } else {
            *current -= 1;
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (u16, u16, u32)> + '_ {
        self.cells.iter().map(|((rx, ry), &count)| (rx, ry, count))
    }
}

#[derive(Debug, Default, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AirSlotGrid {
    cells: CellMap<u64>,
}

impl AirSlotGrid {

    pub fn holder(&self, rx: u16, ry: u16) -> Option<u64> {
        self.cells.get(&(rx, ry)).copied()
    }

    pub(crate) fn set_holder(&mut self, cell: (i16, i16), owner: Option<u64>) {
        let cell = (cell.0 as u16, cell.1 as u16);
        if let Some(owner) = owner {
            self.cells.insert(cell, owner);
        } else {
            self.cells.remove(&cell);
        }
    }

    pub(crate) fn entry_count(&self) -> usize {
        self.cells.len()
    }

    pub(crate) fn entries(&self) -> impl Iterator<Item = (u16, u16, u64)> + '_ {
        self.cells.iter().map(|((rx, ry), &owner)| (rx, ry, owner))
    }
}

fn hidden_diagonal_cells(
    origin: (u16, u16),
    foundation: &crate::rules::foundation::Foundation,
    occupy_height: i32,
    map_size: Option<(u16, u16)>,
) -> Vec<(u16, u16)> {
    let depth = occupy_height.saturating_sub(1).max(1);
    let mut cells = Vec::new();
    for (dx, dy) in foundation.cell_offsets() {
        for k in 0..depth {
            let rx = i32::from(origin.0) + i32::from(dx) - k;
            let ry = i32::from(origin.1) + i32::from(dy) - k;
            if let Some(cell) = hidden_map_cell(rx, ry, map_size) {
                cells.push(cell);
            }
        }
    }
    cells.sort_unstable();
    cells.dedup();
    cells
}

fn hidden_offset_cell(
    origin: (u16, u16),
    offset: (i16, i16),
    map_size: Option<(u16, u16)>,
) -> Option<(u16, u16)> {
    hidden_map_cell(
        i32::from(origin.0) + i32::from(offset.0),
        i32::from(origin.1) + i32::from(offset.1),
        map_size,
    )
}

fn hidden_map_cell(rx: i32, ry: i32, map_size: Option<(u16, u16)>) -> Option<(u16, u16)> {
    let rx = u16::try_from(rx).ok()?;
    let ry = u16::try_from(ry).ok()?;
    if let Some((width, height)) = map_size.filter(|&(width, height)| width != 0 && height != 0)
        && (rx >= width || ry >= height)
    {
        return None;
    }
    Some((rx, ry))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct CellOccupant {
    pub entity_id: u64,
    pub layer: MovementLayer,

    #[serde(skip)]
    pub sub_cell: Option<u8>,

    #[serde(skip)]
    pub is_building: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellListInsertion {
    PrependNonBuilding,
    AppendBuilding,
}

impl CellListInsertion {
    pub fn from_category(category: EntityCategory) -> Self {
        if category == EntityCategory::Structure {
            Self::AppendBuilding
        } else {
            Self::PrependNonBuilding
        }
    }
}

#[derive(Debug, Clone, Default, serde::Serialize, serde::Deserialize)]
pub struct CellOccupancy {

    pub occupants: Vec<CellOccupant>,
}

impl crate::sim::cell_map::CellValue for CellOccupancy {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {

        self.occupants.clone_from(&source.occupants);
    }
}

impl crate::sim::cell_map::CellValue for RawCellOccupation {
    #[inline]
    fn copy_cell_from(&mut self, source: &Self) {
        *self = *source;
    }
}

impl CellOccupancy {

    pub fn iter_layer(&self, layer: MovementLayer) -> impl Iterator<Item = &CellOccupant> + '_ {
        self.occupants.iter().filter(move |o| o.layer == layer)
    }

    pub(crate) fn first_on_layer(&self, layer: MovementLayer) -> Option<u64> {
        self.iter_layer(layer).next().map(|object| object.entity_id)
    }

    pub(crate) fn next_on_layer(&self, layer: MovementLayer, current: u64) -> Option<u64> {
        let mut objects = self.iter_layer(layer);
        objects.find(|object| object.entity_id == current)?;
        objects.next().map(|object| object.entity_id)
    }

    #[cfg(test)]
    pub fn infantry(&self, layer: MovementLayer) -> impl Iterator<Item = (u64, u8)> + '_ {
        self.occupants
            .iter()
            .filter(move |o| o.layer == layer && o.sub_cell.is_some())
            .map(|o| (o.entity_id, o.sub_cell.unwrap()))
    }

    pub fn is_empty_on(&self, layer: MovementLayer) -> bool {
        !self.occupants.iter().any(|o| o.layer == layer)
    }

    pub fn has_building_on(&self, layer: MovementLayer) -> bool {
        self.occupants
            .iter()
            .any(|o| o.layer == layer && o.is_building)
    }

    pub fn count_on(&self, layer: MovementLayer) -> usize {
        self.occupants.iter().filter(|o| o.layer == layer).count()
    }

    pub fn snapshot_layer(&self, layer: MovementLayer) -> LayerIds {
        let mut ids = LayerIds::new();
        for occupant in self.iter_layer(layer) {
            ids.push(occupant.entity_id);
        }
        ids
    }
}

const LAYER_IDS_INLINE: usize = 16;

/// Occupant ids copied off one cell layer. Up to 16 stay in the inline array;
/// a fuller cell spills into `extra` and keeps every id.
#[derive(Clone)]
pub struct LayerIds {
    inline: [u64; LAYER_IDS_INLINE],
    len: u8,
    spilled: bool,
    extra: Vec<u64>,
}

impl LayerIds {
    pub(crate) fn new() -> Self {
        Self {
            inline: [0; LAYER_IDS_INLINE],
            len: 0,
            spilled: false,
            extra: Vec::new(),
        }
    }

    pub(crate) fn from_ids(ids: impl IntoIterator<Item = u64>) -> Self {
        let mut listed = Self::new();
        for id in ids {
            listed.push(id);
        }
        listed
    }

    pub(crate) fn push(&mut self, id: u64) {
        if !self.spilled && (self.len as usize) < LAYER_IDS_INLINE {
            self.inline[self.len as usize] = id;
            self.len += 1;
            return;
        }
        if !self.spilled {
            self.extra
                .extend_from_slice(&self.inline[..self.len as usize]);
            self.spilled = true;
        }
        self.extra.push(id);
    }

    pub(crate) fn as_slice(&self) -> &[u64] {
        if self.spilled {
            &self.extra
        } else {
            &self.inline[..self.len as usize]
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }

    pub(crate) fn iter(&self) -> std::slice::Iter<'_, u64> {
        self.as_slice().iter()
    }

    pub(crate) fn retain(&mut self, mut keep: impl FnMut(&u64) -> bool) {
        if !self.spilled {
            let mut write = 0usize;
            for read in 0..self.len as usize {
                if keep(&self.inline[read]) {
                    self.inline[write] = self.inline[read];
                    write += 1;
                }
            }
            self.len = write as u8;
            return;
        }
        self.extra.retain(|id| keep(id));
    }
}

impl std::fmt::Debug for LayerIds {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_list().entries(self.as_slice()).finish()
    }
}

impl PartialEq for LayerIds {
    fn eq(&self, other: &Self) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl Eq for LayerIds {}

impl PartialEq<Vec<u64>> for LayerIds {
    fn eq(&self, other: &Vec<u64>) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl PartialEq<LayerIds> for Vec<u64> {
    fn eq(&self, other: &LayerIds) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl<const N: usize> PartialEq<[u64; N]> for LayerIds {
    fn eq(&self, other: &[u64; N]) -> bool {
        self.as_slice() == other.as_slice()
    }
}

impl IntoIterator for LayerIds {
    type Item = u64;
    type IntoIter = LayerIdsIter;

    fn into_iter(self) -> Self::IntoIter {
        LayerIdsIter {
            inline: self.inline,
            len: self.len,
            index: 0,
            extra: self.extra.into_iter(),
            spilled: self.spilled,
        }
    }
}

pub struct LayerIdsIter {
    inline: [u64; LAYER_IDS_INLINE],
    len: u8,
    index: u8,
    extra: std::vec::IntoIter<u64>,
    spilled: bool,
}

impl Iterator for LayerIdsIter {
    type Item = u64;

    fn next(&mut self) -> Option<Self::Item> {
        if self.spilled {
            return self.extra.next();
        }
        if self.index >= self.len {
            return None;
        }
        let id = self.inline[self.index as usize];
        self.index += 1;
        Some(id)
    }
}

#[derive(Clone, serde::Serialize, serde::Deserialize)]
pub struct OccupancyGrid {
    cells: CellMap<CellOccupancy>,

    #[serde(skip)]
    spare_list: Vec<CellOccupant>,

    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    generation: u64,

    #[cfg(any(test, feature = "test-support"))]
    #[serde(skip)]
    fork_generation: u64,
}

impl std::fmt::Debug for OccupancyGrid {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let mut grid = f.debug_struct("OccupancyGrid");
        grid.field("cells", &self.cells)
            .field("spare_list", &self.spare_list);
        #[cfg(any(test, feature = "test-support"))]
        grid.field("generation", &self.generation);
        grid.finish()
    }
}

impl Default for OccupancyGrid {
    fn default() -> Self {
        Self::new()
    }
}

impl OccupancyGrid {

    pub(crate) fn validate_memberships(
        &self,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Result<(), String> {
        for (cell, occupants) in self.cells.iter() {
            let mut seen = BTreeSet::new();
            for occupant in &occupants.occupants {
                if !matches!(
                    occupant.layer,
                    MovementLayer::Ground | MovementLayer::Bridge
                ) {
                    return Err(format!(
                        "cell {cell:?} has unsupported list {:?}",
                        occupant.layer
                    ));
                }
                if !seen.insert((occupant.layer as u8, occupant.entity_id)) {
                    return Err(format!(
                        "cell {cell:?} repeats object {} on {:?}",
                        occupant.entity_id, occupant.layer
                    ));
                }
                let Some(_entity) = entities.get(occupant.entity_id) else {
                    return Err(format!(
                        "cell {cell:?} references missing object {}",
                        occupant.entity_id
                    ));
                };
            }
        }
        Ok(())
    }

    pub(crate) fn restore_memberships(
        &mut self,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Result<(), String> {
        self.validate_memberships(entities)?;
        for occupants in self.cells.values_mut() {
            for occupant in &mut occupants.occupants {
                let entity = entities
                    .get(occupant.entity_id)
                    .expect("validated reference");
                occupant.is_building = entity.category() == EntityCategory::Structure;
                occupant.sub_cell = if entity.category() == EntityCategory::Infantry {
                    entity.sub_cell()
                } else {
                    None
                };
            }
        }
        Ok(())
    }

    pub(crate) fn hash_memberships(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        b"cell-membership-v1".hash(hasher);
        let list_count: usize = self
            .cells
            .values()
            .map(|occupants| {
                [MovementLayer::Ground, MovementLayer::Bridge]
                    .into_iter()
                    .filter(|&layer| !occupants.is_empty_on(layer))
                    .count()
            })
            .sum();
        list_count.hash(hasher);
        for (cell, occupants) in self.cells.iter() {
            for layer in [MovementLayer::Ground, MovementLayer::Bridge] {
                let count = occupants.iter_layer(layer).count();
                if count == 0 {
                    continue;
                }
                cell.hash(hasher);
                layer.hash(hasher);
                count.hash(hasher);
                for occupant in occupants.iter_layer(layer) {
                    occupant.entity_id.hash(hasher);
                }
            }
        }
    }

    #[cfg(test)]
    pub fn rebuild(entities: &crate::sim::entity_store::EntityStore) -> Self {
        let mut grid = Self::new();
        let mut ordered: Vec<&GameEntity> = entities.values().collect();
        ordered.sort_by_key(|entity| entity.stable_id());
        for entity in ordered {

            if !entity.lifecycle.cell_marked() {
                continue;
            }

            if entity.passenger_role().is_inside_transport() {
                continue;
            }
            let Some(layer) = cell_list_layer_for_entity(entity, None) else {
                continue;
            };
            let sid = entity.stable_id();
            let sub = if entity.category() == EntityCategory::Infantry {
                entity.sub_cell()
            } else {
                None
            };
            let insertion = CellListInsertion::from_category(entity.category());
            for (rx, ry) in entity_occupancy_cells(entity) {
                grid.add(rx, ry, sid, layer, sub, insertion);
            }
        }
        grid
    }
}

impl GameEntity {

    pub fn footprint_contains_cell(&self, cell: (u16, u16)) -> bool {
        if self.category() != EntityCategory::Structure {
            return self.position.rx() == cell.0 && self.position.ry() == cell.1;
        }
        let dx = i32::from(cell.0) - i32::from(self.position.rx());
        let dy = i32::from(cell.1) - i32::from(self.position.ry());
        let (Ok(dx), Ok(dy)) = (i16::try_from(dx), i16::try_from(dy)) else {
            return false;
        };
        self.seldom
            .type_facts
            .foundation()
            .contains_cell_offset((dx, dy))
    }
}

const FOOTPRINT_INLINE: usize = 24;

/// Cells a techno occupies. Stock foundations are at most 6×4, so they and
/// every non-structure stay in `inline`. A larger custom foundation spills.
#[derive(Clone)]
pub(crate) struct OccupancyCells {
    inline: [(u16, u16); FOOTPRINT_INLINE],
    len: u8,
    spilled: bool,
    extra: Vec<(u16, u16)>,
}

impl Default for OccupancyCells {
    fn default() -> Self {
        Self::empty()
    }
}

impl OccupancyCells {
    pub(crate) fn empty() -> Self {
        Self {
            inline: [(0, 0); FOOTPRINT_INLINE],
            len: 0,
            spilled: false,
            extra: Vec::new(),
        }
    }

    pub(crate) fn one(cell: (u16, u16)) -> Self {
        let mut cells = Self::empty();
        cells.push(cell);
        cells
    }

    fn push(&mut self, cell: (u16, u16)) {
        if !self.spilled && (self.len as usize) < FOOTPRINT_INLINE {
            self.inline[self.len as usize] = cell;
            self.len += 1;
            return;
        }
        if !self.spilled {
            self.extra
                .extend_from_slice(&self.inline[..self.len as usize]);
            self.spilled = true;
        }
        self.extra.push(cell);
    }

    pub(crate) fn as_slice(&self) -> &[(u16, u16)] {
        if self.spilled {
            &self.extra
        } else {
            &self.inline[..self.len as usize]
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.as_slice().is_empty()
    }

    pub(crate) fn iter(&self) -> std::slice::Iter<'_, (u16, u16)> {
        self.as_slice().iter()
    }

    pub(crate) fn into_vec(self) -> Vec<(u16, u16)> {
        if self.spilled {
            self.extra
        } else {
            self.inline[..self.len as usize].to_vec()
        }
    }
}

impl<'a> IntoIterator for &'a OccupancyCells {
    type Item = &'a (u16, u16);
    type IntoIter = std::slice::Iter<'a, (u16, u16)>;

    fn into_iter(self) -> Self::IntoIter {
        self.as_slice().iter()
    }
}

impl IntoIterator for OccupancyCells {
    type Item = (u16, u16);
    type IntoIter = OccupancyCellsIter;

    fn into_iter(self) -> Self::IntoIter {
        OccupancyCellsIter {
            inline: self.inline,
            len: self.len,
            index: 0,
            extra: self.extra.into_iter(),
            spilled: self.spilled,
        }
    }
}

pub(crate) struct OccupancyCellsIter {
    inline: [(u16, u16); FOOTPRINT_INLINE],
    len: u8,
    index: u8,
    extra: std::vec::IntoIter<(u16, u16)>,
    spilled: bool,
}

impl Iterator for OccupancyCellsIter {
    type Item = (u16, u16);

    fn next(&mut self) -> Option<Self::Item> {
        if self.spilled {
            return self.extra.next();
        }
        if self.index >= self.len {
            return None;
        }
        let cell = self.inline[self.index as usize];
        self.index += 1;
        Some(cell)
    }
}

pub(crate) fn entity_occupancy_cells(entity: &GameEntity) -> OccupancyCells {
    if entity.category() != EntityCategory::Structure {
        return OccupancyCells::one((entity.position.rx(), entity.position.ry()));
    }
    let mut cells = OccupancyCells::empty();
    let rx = entity.position.rx();
    let ry = entity.position.ry();
    for (dx, dy) in entity.seldom.type_facts.foundation().cell_offsets() {
        if let (Some(x), Some(y)) = (rx.checked_add_signed(dx), ry.checked_add_signed(dy)) {
            cells.push((x, y));
        }
    }
    cells
}

impl OccupancyGrid {

    pub fn new() -> Self {
        Self {
            cells: CellMap::new(),
            spare_list: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            generation: 0,
            #[cfg(any(test, feature = "test-support"))]
            fork_generation: 0,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn generation(&self) -> u64 {
        self.generation
    }

    #[inline]
    fn bump_generation(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.generation = self.generation.wrapping_add(1);
        }
    }

    pub fn add(
        &mut self,
        rx: u16,
        ry: u16,
        entity_id: u64,
        layer: MovementLayer,
        sub_cell: Option<u8>,
        insertion: CellListInsertion,
    ) {
        self.bump_generation();
        let new_occupant = CellOccupant {
            entity_id,
            layer,
            sub_cell,
            is_building: insertion == CellListInsertion::AppendBuilding,
        };
        let spare = &mut self.spare_list;
        let occ = self.cells.get_or_insert_with((rx, ry), || CellOccupancy {
            occupants: std::mem::take(spare),
        });
        match insertion {
            CellListInsertion::PrependNonBuilding => {
                let index = occ
                    .occupants
                    .iter()
                    .position(|o| o.layer == layer)
                    .unwrap_or(0);
                occ.occupants.insert(index, new_occupant);
            }
            CellListInsertion::AppendBuilding => {
                let index = occ
                    .occupants
                    .iter()
                    .rposition(|o| o.layer == layer)
                    .map_or(occ.occupants.len(), |i| i + 1);
                occ.occupants.insert(index, new_occupant);
            }
        }
    }

    #[cfg(test)]
    pub fn remove(&mut self, rx: u16, ry: u16, entity_id: u64) {
        self.bump_generation();
        if let Some(occ) = self.cells.get_mut(&(rx, ry)) {
            occ.occupants.retain(|o| o.entity_id != entity_id);
            if occ.occupants.is_empty() {
                self.cells.remove(&(rx, ry));
            }
        }
    }

    pub fn remove_on_layer(&mut self, rx: u16, ry: u16, entity_id: u64, layer: MovementLayer) {
        self.bump_generation();
        if let Some(occ) = self.cells.get_mut(&(rx, ry)) {
            occ.occupants
                .retain(|o| !(o.entity_id == entity_id && o.layer == layer));
            if occ.occupants.is_empty()
                && let Some(emptied) = self.cells.remove(&(rx, ry))
                && self.spare_list.capacity() == 0
            {
                self.spare_list = emptied.occupants;
            }
        }
    }

    #[cfg(test)]
    pub fn move_entity(
        &mut self,
        old_rx: u16,
        old_ry: u16,
        new_rx: u16,
        new_ry: u16,
        entity_id: u64,
        layer: MovementLayer,
        sub_cell: Option<u8>,
        insertion: CellListInsertion,
    ) {
        self.remove(old_rx, old_ry, entity_id);
        self.add(new_rx, new_ry, entity_id, layer, sub_cell, insertion);
    }

    pub fn get(&self, rx: u16, ry: u16) -> Option<&CellOccupancy> {
        self.cells.get(&(rx, ry))
    }

    pub(crate) fn cell_objects<'a, I>(
        &'a self,
        rx: u16,
        ry: u16,
        layer: MovementLayer,
        terrain_ids: I,
    ) -> impl Iterator<Item = CellObjectMember> + 'a
    where
        I: IntoIterator<Item = u64> + 'a,
        I::IntoIter: 'a,
    {
        let mut terrain = terrain_ids
            .into_iter()
            .filter(move |_| layer == MovementLayer::Ground)
            .peekable();
        let mut entities = self
            .get(rx, ry)
            .into_iter()
            .flat_map(move |cell| cell.iter_layer(layer))
            .peekable();
        std::iter::from_fn(move || {
            if terrain.peek().is_some() && entities.peek().is_none_or(|member| member.is_building) {
                return terrain.next().map(CellObjectMember::Terrain);
            }
            entities
                .next()
                .map(|member| CellObjectMember::Entity(member.entity_id))
        })
    }

    pub fn first_building_on_layer(&self, rx: u16, ry: u16, layer: MovementLayer) -> Option<u64> {
        self.get(rx, ry)?
            .iter_layer(layer)
            .find(|occupant| occupant.is_building)
            .map(|occupant| occupant.entity_id)
    }

    pub fn first_category_on_layer(
        &self,
        rx: u16,
        ry: u16,
        layer: MovementLayer,
        category: EntityCategory,
        entities: &crate::sim::entity_store::EntityStore,
    ) -> Option<u64> {
        self.get(rx, ry)?.iter_layer(layer).find_map(|occupant| {
            entities
                .get(occupant.entity_id)
                .is_some_and(|entity| entity.category() == category)
                .then_some(occupant.entity_id)
        })
    }

    pub fn is_empty_on_layer(&self, rx: u16, ry: u16, layer: MovementLayer) -> bool {
        self.cells
            .get(&(rx, ry))
            .is_none_or(|occ| occ.is_empty_on(layer))
    }

    pub fn count_on_layer(&self, rx: u16, ry: u16, layer: MovementLayer) -> usize {
        self.cells
            .get(&(rx, ry))
            .map_or(0, |occ| occ.count_on(layer))
    }

    pub(crate) fn occupied_cells_on_layer(
        &self,
        layer: MovementLayer,
    ) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.cells
            .iter()
            .filter_map(move |(cell, occupants)| (!occupants.is_empty_on(layer)).then_some(cell))
    }

    pub fn contains_entity(&self, rx: u16, ry: u16, entity_id: u64) -> bool {
        self.cells
            .get(&(rx, ry))
            .is_some_and(|occ| occ.occupants.iter().any(|o| o.entity_id == entity_id))
    }

    pub(crate) fn listed_layer(&self, rx: u16, ry: u16, entity_id: u64) -> Option<MovementLayer> {
        self.cells
            .get(&(rx, ry))?
            .occupants
            .iter()
            .find(|o| o.entity_id == entity_id)
            .map(|o| o.layer)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn occupied_cell_count(&self) -> usize {
        self.cells.len()
    }
}

impl OccupancyGrid {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            cells,
            spare_list: _,
            #[cfg(any(test, feature = "test-support"))]
            generation,
            #[cfg(any(test, feature = "test-support"))]
                fork_generation: _,
        } = self;
        cells.sync_into(&mut mirror.cells);
        #[cfg(any(test, feature = "test-support"))]
        {
            mirror.generation = *generation;
        }
    }
}

impl RawCellOccupationGrid {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self {
            cells,
            dummy,
            base_dummy: _,
        } = self;
        cells.sync_into(&mut mirror.cells);
        mirror.dummy = dummy.clone();
    }
}

#[derive(Debug)]
pub(crate) struct OccupancyWrites {
    cells: CellWrites<CellOccupancy>,

    #[cfg(any(test, feature = "test-support"))]
    bumps: u64,
}

#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "no pass runs object turns on forks yet")
)]
impl OccupancyWrites {

    pub(crate) fn structural(&self) -> bool {
        self.cells.structural()
    }

    pub(crate) fn cells(&self) -> impl Iterator<Item = (u16, u16)> + '_ {
        self.cells.cells()
    }
}

#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "no pass runs object turns on forks yet")
)]
impl OccupancyGrid {

    pub(crate) fn share(&mut self) {
        self.cells.share();
    }

    pub(crate) fn unshare(&mut self) {
        self.cells.unshare();
    }

    pub(crate) fn fork(&self) -> Self {
        Self {
            cells: self.cells.fork(),
            spare_list: Vec::new(),
            #[cfg(any(test, feature = "test-support"))]
            generation: self.generation,
            #[cfg(any(test, feature = "test-support"))]
            fork_generation: self.generation,
        }
    }

    pub(crate) fn take_fork_writes(&mut self) -> OccupancyWrites {
        let writes = OccupancyWrites {
            cells: self.cells.take_fork_writes(),
            #[cfg(any(test, feature = "test-support"))]
            bumps: self.generation.wrapping_sub(self.fork_generation),
        };
        self.reset_generation();
        writes
    }

    pub(crate) fn reset_fork(&mut self) {
        self.cells.reset_fork();
        self.reset_generation();
    }

    fn reset_generation(&mut self) {
        #[cfg(any(test, feature = "test-support"))]
        {
            self.generation = self.fork_generation;
        }
    }

    pub(crate) fn commit_writes(&mut self, writes: OccupancyWrites) {
        let OccupancyWrites {
            cells,
            #[cfg(any(test, feature = "test-support"))]
            bumps,
        } = writes;
        #[cfg(any(test, feature = "test-support"))]
        {
            if !cells.structural() {
                self.generation = self.generation.wrapping_add(bumps);
            }
        }
        let spare = &mut self.spare_list;
        self.cells.commit_writes(cells, |emptied| {
            if spare.capacity() == 0 {
                *spare = emptied.occupants;
                spare.clear();
            }
        });
    }

    pub(crate) fn begin_pass(&mut self) {
        self.cells.begin_pass();
    }

    pub(crate) fn written_this_pass(&self, cell: (u16, u16)) -> bool {
        self.cells.written_this_pass(cell)
    }
}

#[cfg_attr(
    not(any(test, feature = "test-support")),
    expect(dead_code, reason = "no pass runs object turns on forks yet")
)]
impl RawCellOccupationGrid {

    pub(crate) fn share(&mut self) {
        self.cells.share();
    }

    pub(crate) fn unshare(&mut self) {
        self.cells.unshare();
    }

    pub(crate) fn fork(&self) -> Self {
        Self {
            cells: self.cells.fork(),
            dummy: self.dummy,
            base_dummy: Some(self.dummy),
        }
    }

    pub(crate) fn take_fork_writes(&mut self) -> CellWrites<RawCellOccupation> {
        let writes = self.cells.take_fork_writes();
        self.reset_dummy();
        writes
    }

    pub(crate) fn reset_fork(&mut self) {
        self.cells.reset_fork();
        self.reset_dummy();
    }

    fn reset_dummy(&mut self) {
        self.dummy = self
            .base_dummy
            .expect("a fork keeps its base's fallback cell");
    }

    pub(crate) fn commit_writes(&mut self, writes: CellWrites<RawCellOccupation>) {
        self.cells.commit_writes(writes, drop);
    }

    pub(crate) fn begin_pass(&mut self) {
        self.cells.begin_pass();
    }

    pub(crate) fn written_this_pass(&self, cell: (u16, u16)) -> bool {
        self.cells.written_this_pass(cell)
    }
}

impl HiddenOccupationGrid {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self { cells } = self;
        cells.sync_into(&mut mirror.cells);
    }
}

impl AirSlotGrid {

    pub(crate) fn sync_into(&mut self, mirror: &mut Self) {
        let Self { cells } = self;
        cells.sync_into(&mut mirror.cells);
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn infantry_owner_indices_follow_selected_plane_and_functional_bits() {
        let mut grid = RawCellOccupationGrid::new();
        grid.mark_ground_infantry(7, 9, 1 << 2, InternedId::from_index(41));
        grid.mark_ground_infantry(7, 9, 1 << 3, InternedId::from_index(42));
        grid.mark_deck_infantry(7, 9, 1 << 4, InternedId::from_index(99));

        assert_eq!(grid.ground_bits(7, 9) & 0x1C, 0x0C);
        assert_eq!(
            grid.ground_infantry_owner(7, 9),
            Some(InternedId::from_index(42))
        );
        assert_eq!(
            grid.deck_infantry_owner(7, 9),
            Some(InternedId::from_index(99))
        );

        grid.clear_ground_infantry(7, 9, 1 << 3);
        assert_eq!(
            grid.ground_infantry_owner(7, 9),
            Some(InternedId::from_index(42))
        );
        grid.clear_ground_infantry(7, 9, 1 << 2);
        assert_eq!(grid.ground_infantry_owner(7, 9), None);
        assert_eq!(
            grid.deck_infantry_owner(7, 9),
            Some(InternedId::from_index(99))
        );
    }

    #[test]
    fn gsi_04_12_raw_occupation_clear_is_destructive_not_reference_counted() {
        let mut grid = RawCellOccupationGrid::new();
        grid.mark_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        grid.mark_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        assert_eq!(grid.ground_bits(3, 4), VEHICLE_OCCUPATION_BIT);

        grid.clear_ground(3, 4, VEHICLE_OCCUPATION_BIT);

        assert_eq!(grid.ground_bits(3, 4), 0);
        assert_eq!(grid.entry_count(), 0);
    }

    #[test]
    fn gsi_04_12_raw_occupation_ground_and_deck_planes_are_independent() {
        let mut grid = RawCellOccupationGrid::new();
        grid.mark_ground(11, 12, 0x21);
        grid.mark_deck(11, 12, 0xC0);
        assert_eq!(grid.ground_bits(11, 12), 0x21);
        assert_eq!(grid.deck_bits(11, 12), 0xC0);

        grid.clear_ground(11, 12, VEHICLE_OCCUPATION_BIT);
        assert_eq!(grid.ground_bits(11, 12), 0x01);
        assert_eq!(grid.deck_bits(11, 12), 0xC0);

        grid.clear_deck(11, 12, 0x40);
        assert_eq!(grid.ground_bits(11, 12), 0x01);
        assert_eq!(grid.deck_bits(11, 12), 0x80);
    }

    #[test]
    fn generation_bumps_on_every_mutation() {
        let mut grid = OccupancyGrid::new();
        let g0 = grid.generation();
        grid.add(
            1,
            1,
            10,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        let g1 = grid.generation();
        assert!(g1 > g0, "add must bump generation");
        grid.move_entity(
            1,
            1,
            2,
            2,
            10,
            MovementLayer::Ground,
            None,
            CellListInsertion::PrependNonBuilding,
        );
        let g2 = grid.generation();
        assert!(g2 > g1, "move_entity (remove+add) must bump generation");
        grid.remove(2, 2, 10);
        assert!(grid.generation() > g2, "remove must bump generation");
    }

    #[test]
    fn an_emptied_cells_list_serves_the_next_vacant_cell() {
        let enter = |grid: &mut OccupancyGrid, cell: (u16, u16), id| {
            grid.add(
                cell.0,
                cell.1,
                id,
                MovementLayer::Ground,
                None,
                CellListInsertion::PrependNonBuilding,
            );
        };
        let mut grid = OccupancyGrid::new();
        enter(&mut grid, (3, 4), 7);
        grid.remove_on_layer(3, 4, 7, MovementLayer::Ground);
        assert!(grid.get(3, 4).is_none());
        assert!(grid.spare_list.is_empty() && grid.spare_list.capacity() > 0);
        assert_eq!(
            serde_json::to_string(&grid).unwrap(),
            serde_json::to_string(&OccupancyGrid::new()).unwrap()
        );

        enter(&mut grid, (5, 6), 9);
        assert_eq!(grid.spare_list.capacity(), 0);
        assert_eq!(
            grid.get(5, 6)
                .unwrap()
                .snapshot_layer(MovementLayer::Ground),
            [9]
        );
        assert_eq!(grid.occupied_cell_count(), 1);
    }

    #[test]
    fn gsi_04_05_hidden_garefn_exact_counter_contribution() {
        let mut grid = HiddenOccupationGrid::new();
        let mut profile = crate::rules::object_type::BuildingHiddenOccupancyProfile {
            occupy_height: 2,
            ..Default::default()
        };
        profile.add_occupy[0] = Some((-1, 0));
        profile.add_occupy[1] = Some((-1, -1));
        profile.remove_occupy[0] = Some((3, 1));

        assert!(grid.enter_building((10, 10), &"4x3".into(), profile, Some((32, 32)), false));
        assert_eq!(grid.entry_count(), 13);
        assert_eq!(grid.count(10, 10), 1);
        assert_eq!(grid.count(13, 11), 0);
        assert_eq!(grid.count(9, 10), 1);
        assert_eq!(grid.count(9, 9), 1);

        assert!(grid.exit_building((10, 10), &"4x3".into(), profile, Some((32, 32)), false));
        assert_eq!(grid.entry_count(), 0);
    }

    fn put(grid: &mut OccupancyGrid, cell: (u16, u16), id: u64) {
        let insertion = CellListInsertion::PrependNonBuilding;
        grid.add(cell.0, cell.1, id, MovementLayer::Ground, None, insertion);
    }

    fn lift(grid: &mut OccupancyGrid, cell: (u16, u16), id: u64) {
        grid.remove_on_layer(cell.0, cell.1, id, MovementLayer::Ground);
    }

    fn save<T: serde::Serialize>(value: &T) -> Vec<u8> {
        crate::util::save_codec::serialize(value).unwrap()
    }

    fn grids() -> (OccupancyGrid, RawCellOccupationGrid) {
        let mut grid = OccupancyGrid::new();
        for (cell, id) in [((3, 4), 2), ((3, 4), 1), ((5, 6), 3), ((7, 8), 4)] {
            put(&mut grid, cell, id);
        }
        let mut raw = RawCellOccupationGrid::new();
        raw.mark_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        raw.mark_ground(5, 6, VEHICLE_OCCUPATION_BIT);
        raw.mark_ground_infantry(7, 8, 1 << 2, InternedId::from_index(41));
        (grid, raw)
    }

    fn turn(grid: &mut OccupancyGrid, raw: &mut RawCellOccupationGrid) {
        lift(grid, (3, 4), 2);
        put(grid, (3, 4), 2);
        raw.clear_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        raw.mark_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        lift(grid, (5, 6), 3);
        put(grid, (9, 9), 3);
        raw.clear_ground(5, 6, VEHICLE_OCCUPATION_BIT);
        raw.mark_ground(9, 9, VEHICLE_OCCUPATION_BIT);
        lift(grid, (7, 8), 4);
        put(grid, (7, 8), 4);
        raw.clear_ground_infantry(7, 8, 1 << 2);
        put(grid, (600, 2), 5);
        put(grid, (2000, 3), 6);
        raw.mark_deck(600, 2, OBJECT_OCCUPATION_BIT);
    }

    const TURN_CELLS: [(u16, u16); 6] = [(3, 4), (5, 6), (9, 9), (7, 8), (600, 2), (2000, 3)];

    #[test]
    fn a_forks_writes_reach_neither_its_base_nor_a_sibling() {
        let (mut grid, mut raw) = grids();
        let mut copy = (grid.clone(), raw.clone());
        let before = (format!("{grid:?}"), format!("{raw:?}"));
        grid.share();
        raw.share();
        let mut fork = (grid.fork(), raw.fork());
        let sibling = (grid.fork(), raw.fork());
        turn(&mut fork.0, &mut fork.1);
        turn(&mut copy.0, &mut copy.1);
        for (x, y) in TURN_CELLS {
            let list = |grid: &OccupancyGrid| {
                grid.get(x, y)
                    .map(|list| list.snapshot_layer(MovementLayer::Ground))
            };
            assert_eq!(list(&fork.0), list(&copy.0), "list at {:?}", (x, y));
            let bytes = |raw: &RawCellOccupationGrid| {
                [MovementLayer::Ground, MovementLayer::Bridge]
                    .map(|layer| raw.occupant_at(RawCellKey::Real(x, y), layer))
            };
            assert_eq!(bytes(&fork.1), bytes(&copy.1), "bytes at {:?}", (x, y));
        }
        assert_eq!(format!("{:?}", fork.0), format!("{:?}", copy.0));
        assert_eq!(format!("{:?}", fork.1), format!("{:?}", copy.1));
        assert_eq!(fork.0.occupied_cell_count(), copy.0.occupied_cell_count());
        for (grid, raw) in [(&grid, &raw), (&sibling.0, &sibling.1)] {
            assert_eq!((format!("{grid:?}"), format!("{raw:?}")), before);
        }
    }

    #[test]
    fn committed_writes_leave_the_grids_as_the_same_writes_made_directly() {
        let (mut grid, mut raw) = grids();
        let mut copy = (grid.clone(), raw.clone());
        turn(&mut copy.0, &mut copy.1);
        grid.share();
        raw.share();
        let mut fork = (grid.fork(), raw.fork());
        turn(&mut fork.0, &mut fork.1);
        let writes = (fork.0.take_fork_writes(), fork.1.take_fork_writes());
        assert!(!writes.0.structural() && !writes.1.structural());
        assert_eq!(writes.0.cells().collect::<Vec<_>>(), TURN_CELLS);
        drop(fork);
        grid.unshare();
        raw.unshare();
        grid.commit_writes(writes.0);
        raw.commit_writes(writes.1);
        assert_eq!(format!("{grid:?}"), format!("{:?}", copy.0));
        assert_eq!(grid.occupied_cell_count(), copy.0.occupied_cell_count());
        assert_eq!(save(&grid), save(&copy.0));
        assert_eq!(raw, copy.1);
        assert_eq!(raw.entry_count(), copy.1.entry_count());
        assert_eq!(save(&raw), save(&copy.1));
    }

    #[test]
    fn written_this_pass_follows_direct_writes_and_commits() {
        let (mut grid, mut raw) = grids();
        lift(&mut grid, (3, 4), 1);
        assert!(!grid.written_this_pass((3, 4)), "before the first pass");
        grid.begin_pass();
        raw.begin_pass();
        assert!(!grid.written_this_pass((3, 4)), "written before the pass");
        let _ = (
            grid.get(5, 6),
            raw.bits_at(RawCellKey::Real(3, 4), MovementLayer::Ground),
        );
        put(&mut grid, (3, 4), 1);
        raw.mark_ground(5, 6, VEHICLE_OCCUPATION_BIT);
        put(&mut grid, (600, 2), 5);
        assert_eq!(
            [(3, 4), (5, 6), (600, 2)].map(|cell| grid.written_this_pass(cell)),
            [true, false, true]
        );
        assert_eq!(
            [(3, 4), (5, 6)].map(|cell| raw.written_this_pass(cell)),
            [false, true]
        );
        grid.share();
        raw.share();
        let mut fork = (grid.fork(), raw.fork());
        lift(&mut fork.0, (7, 8), 4);
        put(&mut fork.0, (7, 8), 4);
        put(&mut fork.0, (11, 11), 6);
        lift(&mut fork.0, (11, 11), 6);
        fork.1.clear_ground(3, 4, VEHICLE_OCCUPATION_BIT);
        assert!(!fork.0.written_this_pass((7, 8)), "a fork says false");
        let writes = (fork.0.take_fork_writes(), fork.1.take_fork_writes());
        drop(fork);
        grid.unshare();
        raw.unshare();
        assert!(!grid.written_this_pass((7, 8)));
        grid.commit_writes(writes.0);
        raw.commit_writes(writes.1);
        assert_eq!(
            [(7, 8), (11, 11)].map(|cell| grid.written_this_pass(cell)),
            [true, true],
            "a commit stamps what it writes, a cell made and emptied too"
        );
        assert!(raw.written_this_pass((3, 4)));
        let loaded: OccupancyGrid = crate::util::save_codec::deserialize(&save(&grid)).unwrap();
        for copy in [grid.clone(), loaded] {
            assert!(!copy.written_this_pass((3, 4)), "a copy starts unstamped");
        }
        grid.begin_pass();
        assert!(!grid.written_this_pass((3, 4)));
    }

    #[test]
    fn a_fallback_cell_write_makes_a_forks_writes_structural() {
        let (_, mut raw) = grids();
        raw.share();
        let mut fork = raw.fork();
        fork.clear_ground(5, 6, VEHICLE_OCCUPATION_BIT);
        fork.mark_ground_at(RawCellKey::Dummy, VEHICLE_OCCUPATION_BIT);
        let dummy =
            |raw: &RawCellOccupationGrid| raw.bits_at(RawCellKey::Dummy, MovementLayer::Ground);
        assert_eq!((dummy(&fork), dummy(&raw)), (VEHICLE_OCCUPATION_BIT, 0));
        let writes = fork.take_fork_writes();
        assert!(writes.structural() && writes.cells().next().is_none());
        assert_eq!(dummy(&fork), 0);
        assert_eq!(fork.ground_bits(5, 6), VEHICLE_OCCUPATION_BIT);
    }

    #[test]
    fn a_reset_returns_a_fork_to_its_base() {
        let (mut grid, mut raw) = grids();
        let before = (format!("{grid:?}"), format!("{raw:?}"));
        grid.share();
        raw.share();
        let mut fork = (grid.fork(), raw.fork());
        turn(&mut fork.0, &mut fork.1);
        fork.1
            .mark_ground_at(RawCellKey::Dummy, VEHICLE_OCCUPATION_BIT);
        fork.0.reset_fork();
        fork.1.reset_fork();
        assert_eq!((format!("{:?}", fork.0), format!("{:?}", fork.1)), before);
        assert!(fork.0.take_fork_writes().cells().next().is_none());
        assert!(!fork.1.take_fork_writes().structural());
        lift(&mut fork.0, (5, 6), 3);
        assert_eq!(
            fork.0.take_fork_writes().cells().collect::<Vec<_>>(),
            [(5, 6)]
        );
    }

    #[test]
    #[should_panic(expected = "save of a shared or forked cell map")]
    fn a_fork_is_never_saved() {
        let (mut grid, _) = grids();
        grid.share();
        save(&grid.fork());
    }
}
