use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::cell_grid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct SpatialThreat(Option<i32>);

impl SpatialThreat {

    pub(crate) const fn get(self) -> Option<i32> {
        self.0
    }

    pub(crate) fn publish(&mut self, value: i32) {
        self.0 = Some(value);
    }

    pub(crate) fn withdraw(&mut self) {
        self.0 = Some(0);
    }
}

pub(crate) const THREAT_GRID_SIDE: i32 = 130;
const SIDE: i32 = THREAT_GRID_SIDE;
const LENGTH: usize = (SIDE * SIDE) as usize;
const SHIFTS: [u32; 9] = [2, 1, 2, 1, 0, 1, 2, 1, 2];

#[derive(Debug, Clone, serde::Serialize)]
#[serde(transparent)]
pub(crate) struct HouseSpatialThreat(Box<[i32]>);

impl Default for HouseSpatialThreat {
    fn default() -> Self {
        Self(vec![0; LENGTH].into_boxed_slice())
    }
}

impl<'de> serde::Deserialize<'de> for HouseSpatialThreat {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let values = <Vec<i32> as serde::Deserialize>::deserialize(deserializer)?;
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        if values.len() != LENGTH && values.len() != 258 * 258 {
            return Err(serde::de::Error::custom(format!(
                "House threat grid must contain {LENGTH} or 66564 dwords"
            )));
        }
        Ok(Self(values.into_boxed_slice()))
    }
}

impl HouseSpatialThreat {
    fn grid(&self) -> crate::map::cell_index::CellGrid {
        if self.0.len() == LENGTH {
            crate::map::cell_index::CellGrid::Retail
        } else {
            crate::map::cell_index::CellGrid::Extended
        }
    }

    pub(crate) fn none() -> Self {
        Self(Box::new([]))
    }

    pub(crate) fn configure(&mut self, grid: crate::map::cell_index::CellGrid) {
        let old_side = usize::from(self.grid().side()) / 4 + 2;
        let side = usize::from(grid.side()) / 4 + 2;
        if old_side == side {
            return;
        }
        let mut resized = vec![0; side * side];
        for y in 0..old_side.min(side) {
            for x in 0..old_side.min(side) {
                resized[y * side + x] = self.0[y * old_side + x];
            }
        }
        self.0 = resized.into_boxed_slice();
    }

    pub(crate) fn index_for_grid(grid: crate::map::cell_index::CellGrid, cell: (i16, i16)) -> i32 {
        let side = i32::from(grid.side()) / 4 + 2;
        side + 1 + i32::from(cell.0) / 4 + side * (i32::from(cell.1) / 4)
    }

    fn caller_index(grid: crate::map::cell_index::CellGrid, cell: (i16, i16), ares: bool) -> i32 {
        if ares {
            let side = i32::from(grid.side());
            let stride = side / 4 + 2;
            let (x, y) = (i32::from(cell.0), i32::from(cell.1));
            if !(0..side).contains(&x) || !(0..side).contains(&y) {
                return -1;
            }
            stride * y / 4 + x / 4 + stride + 1
        } else {
            Self::index_for_grid(grid, cell)
        }
    }

    pub(super) fn values(&self) -> &[i32] {
        &self.0
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn index(cell: (i16, i16)) -> i32 {

        Self::index_for_grid(crate::map::cell_index::CellGrid::Retail, cell)
    }

    pub(super) fn at(&self, cell: (i16, i16)) -> Result<i32, String> {
        let index = Self::index_for_grid(self.grid(), cell);
        self.at_padded_index(index)
    }

    pub(super) fn at_padded_index(&self, index: i32) -> Result<i32, String> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.0.get(index))
            .copied()
            .ok_or_else(|| {
                format!("native House threat lookup outside retained grid at padded index {index}")
            })
    }

    pub(super) fn clear(&mut self) {
        self.0.fill(0);
    }

    pub(super) fn adjust(
        &mut self,
        cell: (i16, i16),
        delta: i32,
        ares: bool,
    ) -> Result<(), String> {
        let base = Self::caller_index(self.grid(), cell, ares);

        let first = base - (i32::from(self.grid().side()) / 4 + 3);
        let last = base + (i32::from(self.grid().side()) / 4 + 3);
        if first < 0 || last >= self.0.len() as i32 {

            if ares {
                return Ok(());
            }
            return Err(format!(
                "native House threat kernel outside retained grid at {cell:?}"
            ));
        }

        let magnitude = delta.wrapping_abs();
        let side = i32::from(self.grid().side()) / 4 + 2;
        let offsets = [
            -side - 1,
            -side,
            -side + 1,
            -1,
            0,
            1,
            side - 1,
            side,
            side + 1,
        ];
        for (offset, shift) in offsets.into_iter().zip(SHIFTS) {
            let value = &mut self.0[(base + offset) as usize];
            let part = magnitude >> shift;
            *value = if delta < 0 {
                value.wrapping_sub(part)
            } else {
                value.wrapping_add(part)
            }
            .max(0);
        }
        Ok(())
    }
}

pub(crate) fn house_threat_at_cell(
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    coord: (i16, i16),
) -> Result<i32, String> {
    let terrain = resolved_terrain.ok_or("House threat lookup requires map cells")?;
    let coord = terrain.native_cell_coord(terrain.native_cell_identity(coord));
    houses
        .get(&owner)
        .ok_or("House threat lookup requires a live House")?
        .spatial_threat_at(coord)
}

fn spatial_threat_current_cell(
    entities: &EntityStore,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> Option<(i16, i16)> {
    let actor = entities.get(id)?;
    let terrain = terrain.or(resolved_terrain_grid)?;
    let coord = (actor.position.rx() as i16, actor.position.ry() as i16);
    Some(terrain.native_cell_coord(terrain.native_cell_identity(coord)))
}

fn live_spatial_threat(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> Option<i32> {
    let actor = entities.get(id)?;
    let object =
        interner.object_type_in_category(actor.type_ref(), actor.category().into(), rules)?;
    Some(crate::sim::combat::live_threat_posed(
        actor,
        Some(object),
        entities,
        rules,
        interner,
    ))
}

impl Simulation {

    fn cell_update_spatial_threat(
        interner: &StringInterner,
        house_alliances: &HouseAlliances,
        houses: &mut Houses,
        source: InternedId,
        cell: (i16, i16),
        delta: i32,
        ares: bool,
    ) {

        let friendly = house_alliances.allied_to(interner, source);
        for (&owner, house) in &mut *houses {
            if friendly(owner) {
                continue;
            }
            house
                .adjust_spatial_threat(cell, delta, ares)
                .expect("native Cell UpdateThreat requires an addressable House kernel");
        }
    }
}

fn add_spatial_threat_at(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    id: u64,
    cell: (i16, i16),
    rules: &RuleSet,
) {
    let Some(value) = live_spatial_threat(&*entities, interner, id, rules) else {
        return;
    };
    let actor = entities.get_mut(id).unwrap();
    let owner = actor.owner();
    actor.cached_spatial_threat.publish(value);
    Simulation::cell_update_spatial_threat(
        interner,
        alliances,
        &mut *houses,
        owner,
        cell,
        value,
        rules.ares_form(),
    );
}

impl Simulation {
    fn remove_spatial_threat_at(
        interner: &StringInterner,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
        cell: (i16, i16),
        ares: bool,
    ) {
        let actor = substrate.entities.get(id).unwrap();
        let owner = actor.owner();
        let value = actor
            .cached_spatial_threat()
            .expect("required native Techno+508 read before an admitted threat publication");
        Self::cell_update_spatial_threat(
            interner,
            house_alliances,
            houses,
            owner,
            cell,
            value.wrapping_neg(),
            ares,
        );
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .cached_spatial_threat
            .withdraw();
    }
}

pub(crate) fn spatial_threat_after_unlimbo(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    if let Some(cell) = spatial_threat_current_cell(&*entities, resolved_terrain_grid, id, terrain)
    {
        add_spatial_threat_at(entities, interner, alliances, houses, id, cell, rules);
    }
}

pub(crate) fn spatial_threat_before_limbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    if actor.lifecycle.in_limbo()
        || live_spatial_threat(&substrate.entities, interner, id, rules)
            .is_none_or(|value| value <= 0)
    {
        return;
    }
    let cell = if actor.category() == EntityCategory::Structure {
        spatial_threat_current_cell(&substrate.entities, resolved_terrain_grid, id, terrain)
    } else {
        terrain.or(resolved_terrain_grid).map(|terrain| {
            terrain.native_cell_coord(
                terrain.native_cell_identity(actor.navigation.neighbor_state().cell()),
            )
        })
    };
    if let Some(cell) = cell {
        Simulation::remove_spatial_threat_at(
            interner,
            alliances,
            &mut *substrate,
            &mut *houses,
            id,
            cell,
            rules.ares_form(),
        );
    }
}

pub(crate) fn spatial_threat_before_owner_change(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) -> Option<(i16, i16)> {
    let actor = substrate.entities.get(id)?;
    if actor.lifecycle.in_limbo() {
        return None;
    }
    let cell = if actor.category() == EntityCategory::Structure {
        spatial_threat_current_cell(&substrate.entities, resolved_terrain, id, None)
    } else {
        resolved_terrain.map(|terrain| {
            terrain.native_cell_coord(
                terrain.native_cell_identity(actor.navigation.neighbor_state().cell()),
            )
        })
    }?;
    Simulation::remove_spatial_threat_at(
        interner,
        alliances,
        &mut *substrate,
        &mut *houses,
        id,
        cell,
        rules.ares_form(),
    );
    Some(cell)
}

pub(crate) fn spatial_threat_after_owner_change(
    entities: &mut EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    id: u64,
    cell: Option<(i16, i16)>,
    rules: &RuleSet,
) {
    if let Some(cell) = cell {
        add_spatial_threat_at(entities, interner, alliances, houses, id, cell, rules);
    }
}

pub(crate) fn spatial_threat_at_per_cell(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let Some(actor) = substrate.entities.get(id) else {
        return;
    };
    if actor.category() == EntityCategory::Structure {
        return;
    }
    let old = actor.navigation.neighbor_state().cell();
    if old == (0, 0) {
        return;
    }
    let current = (actor.position.rx() as i16, actor.position.ry() as i16);
    let ares = rules.ares_form();
    if HouseSpatialThreat::caller_index(
        cell_grid(playfield_bounds, playfield_size_height, resolved_terrain),
        old,
        ares,
    ) == HouseSpatialThreat::caller_index(
        cell_grid(playfield_bounds, playfield_size_height, resolved_terrain),
        current,
        ares,
    ) {
        return;
    }
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let old = terrain.native_cell_coord(terrain.native_cell_identity(old));
    Simulation::remove_spatial_threat_at(
        interner,
        alliances,
        &mut *substrate,
        &mut *houses,
        id,
        old,
        ares,
    );
    if let Some(current) =
        spatial_threat_current_cell(&substrate.entities, resolved_terrain, id, None)
    {
        add_spatial_threat_at(
            &mut substrate.entities,
            interner,
            alliances,
            houses,
            id,
            current,
            rules,
        );
    }
}

pub(crate) fn refresh_spatial_threat(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    resolved_terrain_grid: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) {
    if let Some(cell) =
        spatial_threat_current_cell(&substrate.entities, resolved_terrain_grid, id, terrain)
    {
        Simulation::remove_spatial_threat_at(
            interner,
            alliances,
            &mut *substrate,
            &mut *houses,
            id,
            cell,
            rules.ares_form(),
        );
        add_spatial_threat_at(
            &mut substrate.entities,
            interner,
            alliances,
            houses,
            id,
            cell,
            rules,
        );
    }
}

pub(crate) fn rebuild_house_spatial_threat(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    rules: &RuleSet,
) {
    let controlled = match houses.get(&owner) {
        Some(house) => house.is_controlled_by_human(session.rule_policy()),
        None => return,
    };
    thread_local! {
        static CONTRIBUTIONS: std::cell::RefCell<Vec<((i16, i16), i32)>> =
            std::cell::RefCell::new(Vec::new());
    }
    CONTRIBUTIONS.with(|slot| {
        let mut contributions = slot.borrow_mut();
        contributions.clear();
        collect_spatial_threat_contributions(
            &mut contributions,
            entities,
            interner,
            alliances,
            terrain,
            owner,
            controlled,
            rules,
        );
        let house = houses.get_mut(&owner).unwrap();
        house.clear_spatial_threat();
        for &(cell, value) in contributions.iter() {
            house
                .adjust_spatial_threat(cell, value, rules.ares_form())
                .expect("native diplomacy rebuild requires an addressable House kernel");
        }
    });
}

fn collect_spatial_threat_contributions(
    out: &mut Vec<((i16, i16), i32)>,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    owner: InternedId,
    controlled: bool,
    rules: &RuleSet,
) {
    let contribution = |id: u64, actor: &crate::sim::game_entity::GameEntity| {
        if actor.lifecycle.in_limbo() || !actor.lifecycle.object_alive() {
            return None;
        }
        let value =
            live_spatial_threat(entities, interner, id, rules).filter(|value| *value > 0)?;
        let cell = if actor.category() == EntityCategory::Structure {

            spatial_threat_current_cell(entities, resolved_terrain, id, None)?
        } else {
            let cell = actor.navigation.neighbor_state().cell();
            if cell == (0, 0)
                || actor.owner() == owner
                || (controlled && alliances.is_allied(interner, owner, actor.owner()))
            {
                return None;
            }
            cell
        };
        Some((cell, value))
    };
    let fill_one_by_one = |out: &mut Vec<((i16, i16), i32)>| {
        out.extend(
            entities
                .iter_sorted()
                .rev()
                .filter_map(|(id, actor)| contribution(id, actor)),
        );
    };
    let Some(terrain) = resolved_terrain else {
        fill_one_by_one(out);
        return;
    };
    let dummy = terrain.shared_cell_dummy();
    let read = entities.par_filter_map(|id, actor| {
        let (found, stamped) = dummy.detached_stamps(|| contribution(id, actor));
        (found.is_some() || stamped).then_some((found, stamped))
    });
    if read.iter().any(|&(_, stamped)| stamped) {
        fill_one_by_one(out);
        return;
    }
    out.extend(
        read.into_iter()
            .rev()
            .filter_map(|(found, _)| found),
    );
    debug_assert!(
        {
            let mut serial = Vec::new();
            fill_one_by_one(&mut serial);
            !crate::sim::touch_log::live_read_check_enabled() || *out == serial
        },
        "the side-by-side threat census differs from the walk one by one"
    );
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_threat_tests.rs"]
mod tests;
