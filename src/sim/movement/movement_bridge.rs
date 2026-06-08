use crate::sim::components::Position;
use crate::sim::movement::locomotor::LocomotorState;
#[cfg(any(test, feature = "test-support"))]
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::pathfinding::PathGrid;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct OnBridge(bool);

impl OnBridge {

    pub(crate) const fn get(self) -> bool {
        self.0
    }

    pub(crate) fn store(&mut self, on_bridge: bool) {
        self.0 = on_bridge;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BridgeTransition {

    Enter,

    Exit,

    NoChange,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BridgeStateUpdate {

    Set,

    Clear,

    Unchanged,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct RuntimeBridgeTransitionState {
    pending_mismatch: bool,
}

impl RuntimeBridgeTransitionState {

    pub(crate) const fn pending_mismatch(self) -> bool {
        self.pending_mismatch
    }

    pub(super) fn latch(&mut self) {
        self.pending_mismatch = true;
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, serde::Serialize, PartialEq, Eq)]
pub struct BridgeRuntimeOracleTick {
    pub tick: u64,
    pub current_cell: (u16, u16),
    pub next_cell: (u16, u16),
    pub loco_layer_before: MovementLayer,
    pub next_path_layer: MovementLayer,
    pub on_bridge_before: bool,
    pub on_bridge_after: bool,
    pub bridge_update: String,
    pub visible_z_after: u8,
}

pub(super) fn projected_on_bridge(current: bool, update: BridgeStateUpdate) -> bool {
    match update {
        BridgeStateUpdate::Set => true,
        BridgeStateUpdate::Clear => false,
        BridgeStateUpdate::Unchanged => current,
    }
}

pub(super) fn compute_bridge_transition(
    src: &crate::sim::pathfinding::PathCell,
    dst: &crate::sim::pathfinding::PathCell,
) -> BridgeTransition {
    let src_h = src.ground_level as i8;
    let dst_h = dst.ground_level as i8;

    let entry = dst_h == src_h.wrapping_sub(4) && dst.has_structural_bridge();
    let exit = !dst.has_structural_bridge() && src.has_structural_bridge();

    if entry {
        return BridgeTransition::Enter;
    }
    if exit {
        return BridgeTransition::Exit;
    }
    BridgeTransition::NoChange
}

pub(super) fn cell_transition_bridge_update(
    src: &crate::sim::pathfinding::PathCell,
    dst: &crate::sim::pathfinding::PathCell,
    corrected_deck: Option<i16>,
) -> BridgeStateUpdate {
    let transition = match corrected_deck {

        Some(deck) if !src.has_structural_bridge() && src.signed_level() == deck => {
            BridgeTransition::Enter
        }
        Some(_) => BridgeTransition::NoChange,
        None => compute_bridge_transition(src, dst),
    };
    match transition {
        BridgeTransition::Enter => BridgeStateUpdate::Set,
        BridgeTransition::Exit => BridgeStateUpdate::Clear,
        BridgeTransition::NoChange => BridgeStateUpdate::Unchanged,
    }
}

pub(super) fn resolve_cell_transition_bridge_state(
    position: &mut Position,
    path_grid: Option<&PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    src: (u16, u16),
    dst: (u16, u16),
    on_bridge_before: bool,
) -> BridgeStateUpdate {
    let Some(grid) = path_grid else {
        return BridgeStateUpdate::Unchanged;
    };
    let (Some(src_cell), Some(dst_cell)) = (grid.cell(src.0, src.1), grid.cell(dst.0, dst.1))
    else {
        return BridgeStateUpdate::Unchanged;
    };

    let corrected_deck = terrain.and_then(|terrain| terrain.corrected_high_bridge_deck_level(dst));
    let update = cell_transition_bridge_update(src_cell, dst_cell, corrected_deck);
    let on_bridge_after = projected_on_bridge(on_bridge_before, update);

    position.store_cell_level_on_deck(dst_cell.ground_level, on_bridge_after, corrected_deck);

    update
}

pub(crate) fn stored_level(level: u8, on_bridge: bool) -> u8 {
    level.wrapping_add(if on_bridge {
        crate::util::lepton::BRIDGE_DECK_HEIGHT_LEVELS as u8
    } else {
        0
    })
}

#[cfg(any(test, feature = "test-support"))]
pub(super) fn resolve_cell_transition_bridge_state_oracle(
    position: &mut Position,
    path_grid: Option<&PathGrid>,
    src: (u16, u16),
    dst: (u16, u16),
    current_layer: MovementLayer,
    next_layer: MovementLayer,
    on_bridge_before: bool,
    tick: u64,
) -> (BridgeStateUpdate, BridgeRuntimeOracleTick) {
    let update =
        resolve_cell_transition_bridge_state(position, path_grid, None, src, dst, on_bridge_before);
    let on_bridge_after = projected_on_bridge(on_bridge_before, update);
    let row = BridgeRuntimeOracleTick {
        tick,
        current_cell: src,
        next_cell: dst,
        loco_layer_before: current_layer,
        next_path_layer: next_layer,
        on_bridge_before,
        on_bridge_after,
        bridge_update: format!("{:?}", update),
        visible_z_after: position.z(),
    };
    (update, row)
}

pub(super) fn apply_bridge_layer_state(
    locomotor: &mut Option<LocomotorState>,
    on_bridge: &mut OnBridge,
    bridge_update: BridgeStateUpdate,
) {
    match bridge_update {
        BridgeStateUpdate::Set => on_bridge.store(true),
        BridgeStateUpdate::Clear => on_bridge.store(false),
        BridgeStateUpdate::Unchanged => {}
    }
    if let Some(loco) = locomotor {
        loco.store_ground_layer(on_bridge.get());
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    use crate::util::fixed_math::SimFixed;

    use crate::sim::components::Position;
    use crate::sim::pathfinding::PathGrid;

    fn make_grid_with_cells(cells: &[(u16, u16, u8, bool, bool)]) -> PathGrid {
        let mut g = PathGrid::new(16, 16);
        for &(x, y, ground_level, bridge_walkable, transition) in cells {
            g.set_cell_for_test(x, y, ground_level, bridge_walkable, transition);
        }
        g
    }

    fn pos_at(rx: u16, ry: u16, z: u8) -> Position {
        Position::new(rx, ry, z, None, SimFixed::ZERO, SimFixed::ZERO)
    }

    #[test]
    fn resolver_oracle_reports_runtime_bridge_split_fields() {
        let g = make_grid_with_cells(&[(5, 5, 4, true, true), (6, 5, 0, true, false)]);
        let mut p = pos_at(6, 5, 0);
        let (update, row) = resolve_cell_transition_bridge_state_oracle(
            &mut p,
            Some(&g),
            (5, 5),
            (6, 5),
            MovementLayer::Ground,
            MovementLayer::Bridge,
            false,
            123,
        );

        assert_eq!(update, BridgeStateUpdate::Set);
        assert_eq!(row.tick, 123);
        assert_eq!(row.next_path_layer, MovementLayer::Bridge);
        assert!(row.on_bridge_after);
        assert_eq!(row.visible_z_after, 4);
    }

}
