use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use std::collections::VecDeque;

#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct FootNeighborState {
    cell: (i16, i16),
}

impl FootNeighborState {

    pub(crate) fn cell(&self) -> (i16, i16) {
        self.cell
    }
}

#[derive(Debug, Default, Clone)]
pub(crate) struct NeighborCountChanges {
    revision: u64,
    entries: VecDeque<(usize, u8)>,
}

impl NeighborCountChanges {
    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }

    pub(crate) fn record(&mut self, index: usize, add: bool) -> bool {
        let continued = self.revision != u64::MAX;
        if !continued {
            self.revision = 0;
            self.entries.clear();
        }
        self.revision += 1;

        if self.entries.len() == 4096 {
            self.entries.pop_front();
        }
        self.entries
            .push_back((index, if add { 1 } else { u8::MAX }));
        continued
    }

    pub(crate) fn since(&self, revision: u64) -> Option<impl Iterator<Item = (usize, u8)> + '_> {
        let count = usize::try_from(self.revision.checked_sub(revision)?).ok()?;
        (count <= self.entries.len()).then(|| {
            self.entries
                .iter()
                .skip(self.entries.len() - count)
                .copied()
        })
    }
}

impl Simulation {
    fn foot_neighbor_position(substrate: &ObjectSubstrate, id: u64) -> Option<(i16, i16)> {
        let entity = substrate.entities.get(id)?;
        (entity.category() != EntityCategory::Structure)
            .then_some((entity.position.rx() as i16, entity.position.ry() as i16))
    }

    fn adjust_foot_neighbors(
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        cell: (i16, i16),
        add: bool,
    ) {
        if let Some(grid) = overlay_grid.as_mut() {
            grid.adjust_foot_neighbor_source(resolved_terrain.as_ref(), cell, add);
        }
    }
}

fn foot_neighbor_high_flight(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        crate::sim::movement::air_movement::is_high_flying(entity, terrain, Some((rules, interner)))
    })
}

pub(crate) fn foot_neighbors_after_unlimbo(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    overlay_grid: &mut Option<OverlayGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    let Some(cell) = Simulation::foot_neighbor_position(&*substrate, id) else {
        return false;
    };
    Simulation::adjust_foot_neighbors(resolved_terrain, &mut *overlay_grid, cell, true);
    let high_flight = foot_neighbor_high_flight(
        &substrate.entities,
        interner,
        resolved_terrain.as_ref(),
        id,
        rules,
    );
    if !high_flight {
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .neighbor_state_mut()
            .cell = cell;
    }
    high_flight
}

impl Simulation {

    pub(crate) fn foot_neighbors_at_per_cell(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        id: u64,
    ) {
        if Self::foot_neighbor_position(substrate, id).is_none() {
            return;
        }
        let old = substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .neighbor_state()
            .cell;
        if old == (0, 0) {
            return;
        }
        Self::adjust_foot_neighbors(resolved_terrain, overlay_grid, old, false);
        let cell = Self::foot_neighbor_position(substrate, id).unwrap();
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .neighbor_state_mut()
            .cell = cell;
        Self::adjust_foot_neighbors(resolved_terrain, overlay_grid, cell, true);
    }

    pub(crate) fn foot_neighbors_before_limbo(
        substrate: &ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        id: u64,
    ) {
        if Self::foot_neighbor_position(substrate, id).is_none() {
            return;
        }
        let entity = substrate.entities.get(id).unwrap();
        if !entity.lifecycle.in_limbo() {
            Self::adjust_foot_neighbors(
                resolved_terrain,
                overlay_grid,
                entity.navigation.neighbor_state().cell,
                false,
            );
        }
    }
}

pub(crate) fn foot_neighbors_after_owner_change(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if let Some(cell) = Simulation::foot_neighbor_position(&*substrate, id)
        && !foot_neighbor_high_flight(&substrate.entities, interner, terrain, id, rules)
    {
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .neighbor_state_mut()
            .cell = cell;
    }
}

impl Simulation {

    pub(crate) fn foot_neighbors_store_retained_cell(
        substrate: &mut ObjectSubstrate,
        id: u64,
        cell: (i16, i16),
    ) {
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.navigation.neighbor_state_mut().cell = cell;
        }
    }

    pub(crate) fn foot_neighbors_after_payload_drop(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        id: u64,
        cell: (i16, i16),
    ) {
        let cell = resolved_terrain.as_ref().map_or(cell, |terrain| {
            terrain.native_cell_coord(terrain.native_cell_identity(cell))
        });
        if let Some(entity) = substrate.entities.get_mut(id) {
            let centre_cell = |n: i16| ((i32::from(n) * 256 + 128) / 256) as i16;
            entity.navigation.neighbor_state_mut().cell =
                (centre_cell(cell.0), centre_cell(cell.1));
        }
    }

    pub(crate) fn foot_neighbors_after_fly_landing(
        substrate: &mut ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        overlay_grid: &mut Option<OverlayGrid>,
        id: u64,
    ) {
        let Some(cell) = Self::foot_neighbor_position(substrate, id) else {
            return;
        };
        let old = substrate
            .entities
            .get(id)
            .unwrap()
            .navigation
            .neighbor_state()
            .cell;
        if old != (0, 0) {
            Self::adjust_foot_neighbors(resolved_terrain, overlay_grid, old, false);
        }
        substrate
            .entities
            .get_mut(id)
            .unwrap()
            .navigation
            .neighbor_state_mut()
            .cell = cell;
        Self::adjust_foot_neighbors(resolved_terrain, overlay_grid, cell, true);
    }
}

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::*;
    use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::overlay_grid::OverlayGrid;
    use crate::sim::snapshot::GameSnapshot;

    fn fixture(width: u16, seed: u8) -> Simulation {
        let mut sim = Simulation::with_seed(31);
        *sim.resolved_terrain = Some(ResolvedTerrainGrid::from_cells(
            width,
            width,
            (0..width)
                .flat_map(|y| (0..width).map(move |x| test_flat_cell(x, y)))
                .collect(),
        ));
        let mut grid = OverlayGrid::new(width, width);
        grid.seed_neighbor_counts_for_tests(seed);
        *sim.overlay_grid = Some(grid);
        for _ in 0..seed {
            sim.resolved_terrain
                .as_ref()
                .unwrap()
                .shared_cell_dummy()
                .adjust_neighbor_count(true);
        }
        sim
    }

    #[test]
    fn reveal_limbo_and_snapshot_retain_counter_history() {
        let mut sim = fixture(8, 0);
        let mut entity = GameEntity::test_default(1, "MTNK", "Americans", 3, 3);
        entity.set_type_ref_for_test(sim.intern("MTNK"));
        entity.set_owner_for_test(sim.intern("Americans"));
        sim.substrate.entities.insert(entity);
        crate::sim::world::set_next_stable_object_id_for_test(
            &mut sim.substrate.next_stable_object_id,
            2,
        );
        sim.reveal(1);
        assert_eq!(
            sim.substrate
                .entities
                .get(1)
                .unwrap()
                .navigation
                .neighbor_state()
                .cell,
            (3, 3)
        );
        let before = sim
            .overlay_grid
            .as_ref()
            .unwrap()
            .retained_neighbor_counts()
            .to_vec();
        assert_eq!(before.iter().map(|v| u32::from(*v)).sum::<u32>(), 8);
        sim.reveal(1);
        assert_eq!(
            sim.overlay_grid
                .as_ref()
                .unwrap()
                .retained_neighbor_counts(),
            before
        );

        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .position
            .set_rx_for_test(5);
        let bytes = GameSnapshot::save(&sim, 0, 0, "neighbor-history", 0);
        let mut restored = GameSnapshot::load(&bytes).unwrap().sim;
        assert_eq!(
            restored
                .substrate
                .entities
                .get(1)
                .unwrap()
                .navigation
                .neighbor_state()
                .cell,
            (3, 3)
        );
        assert_eq!(
            restored
                .overlay_grid
                .as_ref()
                .unwrap()
                .retained_neighbor_counts(),
            before
        );
        assert_eq!(
            restored
                .overlay_grid
                .as_ref()
                .unwrap()
                .foot_neighbor_revision(),
            0,
            "the replay journal is derived, not serialized"
        );

        let hash = restored.state_hash();
        restored
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .navigation
            .neighbor_state_mut()
            .cell = (5, 3);
        assert_ne!(restored.state_hash(), hash);
        restored
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .navigation
            .neighbor_state_mut()
            .cell = (3, 3);
        *restored.resolved_terrain = (*sim.resolved_terrain).clone();
        restored.techno_limbo(1);
        assert!(
            restored
                .overlay_grid
                .as_ref()
                .unwrap()
                .retained_neighbor_counts()
                .iter()
                .all(|v| *v == 0)
        );
        restored.techno_limbo(1);
        assert!(
            restored
                .overlay_grid
                .as_ref()
                .unwrap()
                .retained_neighbor_counts()
                .iter()
                .all(|v| *v == 0)
        );
        assert_eq!(
            restored
                .substrate
                .entities
                .get(1)
                .unwrap()
                .navigation
                .neighbor_state()
                .cell,
            (3, 3)
        );
    }

    #[test]
    fn journal_lag_and_revision_wrap_force_rebuild() {
        let mut journal = NeighborCountChanges::default();
        assert_eq!(journal.since(0).unwrap().count(), 0);
        for n in 0..4097 {
            assert!(journal.record(n, n % 2 == 0));
        }
        assert!(journal.since(0).is_none());
        assert_eq!(journal.since(1).unwrap().count(), 4096);
        assert_eq!(
            journal.since(4096).unwrap().collect::<Vec<_>>(),
            vec![(4096, 1)]
        );
        journal.revision = u64::MAX;
        assert!(!journal.record(3, false));
        assert!(journal.since(u64::MAX).is_none());
        assert_eq!(
            journal.since(0).unwrap().collect::<Vec<_>>(),
            vec![(3, 255)]
        );
    }
}
