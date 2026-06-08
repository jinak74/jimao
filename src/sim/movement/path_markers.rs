#[cfg(any(test, feature = "test-support"))]
use std::collections::BTreeMap;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
#[cfg(any(test, feature = "test-support"))]
use crate::rules::locomotor_type::LocomotorKind;
use crate::sim::cell_rect::{PlayfieldBounds, cell_is_in_playfield_height_aware};
use crate::sim::components::FootPathQueue;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::{OccupancyGrid, RawCellOccupationGrid};
use crate::sim::pathfinding::{PathGrid, SearchMarkerOverlay};
use crate::util::direction::{DIRECTION_DELTAS, TUBE_STEP_DIRECTION};
use crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS;

const PEER_MARKER_REPLAY_LIMIT: usize = 24;

#[derive(Debug, Clone, Copy)]
pub(super) struct BridgeMarkerPeer {
    category: EntityCategory,
    foot_derived: bool,
    type_ref: InternedId,
    speed: i32,
    path_start: (i16, i16),

    path_head: [u8; PEER_MARKER_REPLAY_LIMIT],

    path_head_len: usize,

    at_coord: Option<super::at_coord::AtCoordQuery>,
}

impl BridgeMarkerPeer {

    fn path_directions(&self) -> &[u8] {
        &self.path_head[..self.path_head_len]
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Default)]
pub(super) struct BridgeMarkerPeerSnapshot {
    peers: BTreeMap<u64, BridgeMarkerPeer>,
}

pub(super) trait BridgeMarkerPeerLookup {
    fn peer(&self, entity_id: u64) -> Option<BridgeMarkerPeer>;
}

#[cfg(any(test, feature = "test-support"))]
impl BridgeMarkerPeerLookup for BridgeMarkerPeerSnapshot {
    fn peer(&self, entity_id: u64) -> Option<BridgeMarkerPeer> {
        self.peers.get(&entity_id).copied()
    }
}

#[derive(Clone, Copy)]
pub(super) struct LiveBridgeMarkerPeers<'a> {
    pub mover_id: u64,
    pub mover: Option<&'a BridgeMarkerPeer>,
    pub entities: &'a EntityStore,
    pub rules: &'a crate::rules::ruleset::RuleSet,
    pub interner: &'a StringInterner,
}

impl std::fmt::Debug for LiveBridgeMarkerPeers<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("LiveBridgeMarkerPeers")
            .field("mover_id", &self.mover_id)
            .finish_non_exhaustive()
    }
}

impl BridgeMarkerPeerLookup for LiveBridgeMarkerPeers<'_> {
    fn peer(&self, entity_id: u64) -> Option<BridgeMarkerPeer> {
        if entity_id == self.mover_id {
            self.mover.copied()
        } else {
            self.entities
                .get(entity_id)
                .map(|entity| peer_from_entity(entity, self.rules, self.interner))
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BridgeMarkerMover {
    pub current_cell: (u16, u16),

    pub facing: u16,
    pub on_bridge: bool,
    pub type_ref: InternedId,
    pub speed: i32,

    pub unlisted: Option<u64>,
}

#[derive(Debug, Default)]
pub(super) struct BridgeMarkerSearch {
    pub overlay: SearchMarkerOverlay,

    pub effective_urgency: u8,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct BridgeMarkerContext<'a> {
    pub enabled: bool,
    pub peers: LiveBridgeMarkerPeers<'a>,
    pub raw_occupation: &'a RawCellOccupationGrid,
    pub grid: &'a PathGrid,
    pub terrain: Option<&'a ResolvedTerrainGrid>,
    pub playfield_bounds: Option<PlayfieldBounds>,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct DeferredBridgeMarker<'a> {
    pub mover_id: u64,
    pub mover: Option<&'a BridgeMarkerPeer>,
    pub rules: &'a crate::rules::ruleset::RuleSet,
    pub interner: &'a StringInterner,
    pub grid: &'a PathGrid,
    pub terrain: Option<&'a ResolvedTerrainGrid>,
    pub playfield_bounds: Option<PlayfieldBounds>,
}

impl<'a> DeferredBridgeMarker<'a> {
    pub fn reading(
        self,
        entities: &'a EntityStore,
        raw_occupation: &'a RawCellOccupationGrid,
    ) -> BridgeMarkerContext<'a> {
        BridgeMarkerContext {

            enabled: true,
            peers: LiveBridgeMarkerPeers {
                mover_id: self.mover_id,
                mover: self.mover,
                entities,
                rules: self.rules,
                interner: self.interner,
            },
            raw_occupation,
            grid: self.grid,
            terrain: self.terrain,
            playfield_bounds: self.playfield_bounds,
        }
    }
}

impl BridgeMarkerContext<'_> {
    pub fn build(
        self,
        occupancy: &OccupancyGrid,
        entity_id: u64,
        current_cell: (u16, u16),
        facing: u16,
        on_bridge: bool,
        requested_urgency: u8,
        unlisted: Option<u64>,
    ) -> BridgeMarkerSearch {
        let Some(mover) = self.peers.peer(entity_id) else {
            return BridgeMarkerSearch {
                effective_urgency: requested_urgency,
                ..BridgeMarkerSearch::default()
            };
        };
        build_bridge_passability_search(
            self.enabled,
            &self.peers,
            occupancy,
            self.raw_occupation,
            self.grid,
            self.terrain,
            self.playfield_bounds,
            BridgeMarkerMover {
                current_cell,
                facing,
                on_bridge,
                type_ref: mover.type_ref,
                speed: mover.speed,
                unlisted,
            },
            requested_urgency,
        )
    }
}

pub(super) struct DeferredBridgeMarkerSearch<'a> {
    context: BridgeMarkerContext<'a>,
    occupancy: &'a OccupancyGrid,
    entity_id: u64,
    current_cell: (u16, u16),
    facing: u16,
    on_bridge: bool,
    urgency: u8,
    unlisted: Option<u64>,
    search: std::cell::OnceCell<BridgeMarkerSearch>,
}

impl<'a> BridgeMarkerContext<'a> {
    pub(super) fn defer_search(
        self,
        occupancy: &'a OccupancyGrid,
        entity_id: u64,
        current_cell: (u16, u16),
        facing: u16,
        on_bridge: bool,
        urgency: u8,
        unlisted: Option<u64>,
    ) -> DeferredBridgeMarkerSearch<'a> {
        DeferredBridgeMarkerSearch {
            context: self,
            occupancy,
            entity_id,
            current_cell,
            facing,
            on_bridge,
            urgency,
            unlisted,
            search: std::cell::OnceCell::new(),
        }
    }
}

impl DeferredBridgeMarkerSearch<'_> {
    pub(super) fn prepare(&self) -> (u8, &SearchMarkerOverlay) {
        let search = self.search.get_or_init(|| {
            self.context.build(
                self.occupancy,
                self.entity_id,
                self.current_cell,
                self.facing,
                self.on_bridge,
                self.urgency,
                self.unlisted,
            )
        });
        (search.effective_urgency, &search.overlay)
    }
    pub(super) fn prepared(&self) -> Option<&SearchMarkerOverlay> {
        self.search.get().map(|search| &search.overlay)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fixture_path_replay(path: &[(u16, u16)]) -> FootPathQueue {
    let mut queue = FootPathQueue::default();
    if let Some(&start) = path.first() {
        queue.install(start, path, 1);
    }
    queue
}

pub(super) fn consume_walk_path_replay(queue: &mut FootPathQueue) {
    let invalidated = queue.remaining_directions().is_empty();
    queue.consume(1);
    if invalidated {
        queue.clear_live_head();
    }
}

fn peer_from_entity(
    entity: &crate::sim::game_entity::GameEntity,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
) -> BridgeMarkerPeer {

    let queue = entity.navigation.path_replay();
    let path_start = queue
        .reference_cell()
        .unwrap_or((entity.position.rx() as i16, entity.position.ry() as i16));
    let remaining = queue.remaining_directions();
    let path_head_len = remaining.len().min(PEER_MARKER_REPLAY_LIMIT);
    let mut path_head = [0; PEER_MARKER_REPLAY_LIMIT];
    path_head[..path_head_len].copy_from_slice(&remaining[..path_head_len]);
    let speed = interner
        .object_type(entity.type_ref(), rules)
        .map_or(0, |object| object.speed);
    let foot_derived = matches!(
        entity.category(),
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    );
    BridgeMarkerPeer {
        category: entity.category(),
        foot_derived,
        type_ref: entity.type_ref(),
        speed,
        path_start,
        path_head,
        path_head_len,
        at_coord: super::at_coord::AtCoordQuery::from_entity(entity),
    }
}

pub(super) fn bridge_marker_peer(
    entities: &EntityStore,
    entity_id: u64,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &StringInterner,
) -> Option<BridgeMarkerPeer> {
    entities
        .get(entity_id)
        .map(|entity| peer_from_entity(entity, rules, interner))
}

fn signed_cell_add(cell: (i16, i16), delta: (i32, i32)) -> (i16, i16) {
    (
        cell.0.wrapping_add(delta.0 as i16),
        cell.1.wrapping_add(delta.1 as i16),
    )
}

fn unsigned_cell(cell: (i16, i16)) -> (u16, u16) {
    (cell.0 as u16, cell.1 as u16)
}

fn signed_ground_level(grid: &PathGrid, cell: (i16, i16)) -> i16 {
    let cell = unsigned_cell(cell);
    grid.cell(cell.0, cell.1)
        .map_or(0, |cell| cell.signed_level())
}

fn has_structural_bridge(grid: &PathGrid, cell: (i16, i16)) -> bool {
    let cell = unsigned_cell(cell);
    grid.cell(cell.0, cell.1)
        .is_some_and(|cell| cell.has_structural_bridge())
}

fn list_ids(
    occupancy: &OccupancyGrid,
    cell: (i16, i16),
    layer: MovementLayer,
    unlisted: Option<u64>,
) -> impl Iterator<Item = u64> + '_ {
    let cell = unsigned_cell(cell);
    occupancy
        .get(cell.0, cell.1)
        .into_iter()
        .flat_map(move |occupancy| occupancy.iter_layer(layer))
        .map(|occupant| occupant.entity_id)
        .filter(move |&id| Some(id) != unlisted)
}

#[derive(Debug, Clone, Copy)]
struct ListSuffix {
    cell: (i16, i16),
    layer: MovementLayer,
    start: usize,
}

impl ListSuffix {
    fn ids(
        self,
        occupancy: &OccupancyGrid,
        unlisted: Option<u64>,
    ) -> impl Iterator<Item = u64> + '_ {
        list_ids(occupancy, self.cell, self.layer, unlisted).skip(self.start)
    }
}

fn find_nearby_bridge_peer_suffix(
    peers: &impl BridgeMarkerPeerLookup,
    occupancy: &OccupancyGrid,
    grid: &PathGrid,
    probe: (i16, i16),
    requested_height: i16,
    unlisted: Option<u64>,
) -> Option<ListSuffix> {

    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(probe.0),
            y: i32::from(probe.1),
        },
        i32::from(requested_height).wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS),
    );
    let probe_coord = crate::sim::components::DriveCoord {
        x: center.x,
        y: center.y,
        z: center.z,
    };

    for dy in -2..=2 {
        for dx in -2..=2 {
            let candidate = signed_cell_add(probe, (dx, dy));
            let candidate_level = signed_ground_level(grid, candidate);
            let layer = if has_structural_bridge(grid, candidate)
                && (candidate_level - requested_height).abs() > 2
            {
                MovementLayer::Bridge
            } else {
                MovementLayer::Ground
            };
            for (index, entity_id) in list_ids(occupancy, candidate, layer, unlisted).enumerate() {
                let Some(peer) = peers.peer(entity_id) else {
                    continue;
                };

                if !peer.foot_derived
                    || !peer
                        .at_coord
                        .is_some_and(|query| query.matches(probe_coord))
                {
                    continue;
                }

                return Some(ListSuffix {
                    cell: candidate,
                    layer,
                    start: index,
                });
            }
        }
    }
    None
}

fn replay_peer_path(
    overlay: &mut SearchMarkerOverlay,
    peer: &BridgeMarkerPeer,
    terrain: Option<&ResolvedTerrainGrid>,
) {
    let mut replay = peer.path_start;
    for &direction in peer.path_directions() {
        replay = match direction {
            0..=7 => signed_cell_add(replay, DIRECTION_DELTAS[direction as usize]),
            TUBE_STEP_DIRECTION => {
                let current = unsigned_cell(replay);
                terrain
                    .and_then(|terrain| terrain.tube_at_cell(current.0, current.1))
                    .map_or((0, 0), |tube| (tube.exit.0 as i16, tube.exit.1 as i16))
            }
            _ => continue,
        };
        overlay.toggle(unsigned_cell(replay));
    }
}

pub(super) fn build_bridge_passability_search(
    enabled: bool,
    peers: &impl BridgeMarkerPeerLookup,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    grid: &PathGrid,
    terrain: Option<&ResolvedTerrainGrid>,
    playfield_bounds: Option<PlayfieldBounds>,
    mover: BridgeMarkerMover,
    requested_urgency: u8,
) -> BridgeMarkerSearch {
    if !enabled || requested_urgency == 0 {
        return BridgeMarkerSearch {
            effective_urgency: requested_urgency,
            ..BridgeMarkerSearch::default()
        };
    }

    let direction = crate::util::direction_tables::quantize::dir_from_facing16(mover.facing);
    let current = (mover.current_cell.0 as i16, mover.current_cell.1 as i16);
    let probe = signed_cell_add(current, DIRECTION_DELTAS[direction as usize]);
    let current_level = signed_ground_level(grid, current);
    let probe_level = signed_ground_level(grid, probe);
    let direct_deck = has_structural_bridge(grid, probe)
        && ((current_level - probe_level).abs() > 3 || mover.on_bridge);
    let direct_layer = if direct_deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let requested_height = probe_level + if direct_deck { 4 } else { 0 };
    let selected_list = if list_ids(occupancy, probe, direct_layer, mover.unlisted)
        .next()
        .is_some()
    {
        Some(ListSuffix {
            cell: probe,
            layer: direct_layer,
            start: 0,
        })
    } else {
        find_nearby_bridge_peer_suffix(
            peers,
            occupancy,
            grid,
            probe,
            requested_height,
            mover.unlisted,
        )
    };

    let mut overlay = SearchMarkerOverlay::new();
    let mut processed_peer_path = false;
    let selected_ids = selected_list
        .into_iter()
        .flat_map(|list| list.ids(occupancy, mover.unlisted));
    for entity_id in selected_ids {
        let Some(peer) = peers.peer(entity_id) else {
            continue;
        };
        if !peer.foot_derived
            || !matches!(
                peer.category,
                EntityCategory::Unit | EntityCategory::Infantry
            )
        {
            continue;
        }
        if requested_urgency != 2 {
            if peer.type_ref == mover.type_ref || mover.speed <= peer.speed {
                continue;
            }
            if !cell_is_in_playfield_height_aware(
                (i32::from(peer.path_start.0), i32::from(peer.path_start.1)),
                playfield_bounds,
                terrain,
            ) {
                continue;
            }
        }
        let minimum_directions = if peer.category == EntityCategory::Infantry {
            3
        } else {
            2
        };
        if peer.path_directions().len() < minimum_directions {
            continue;
        }
        processed_peer_path = true;
        replay_peer_path(&mut overlay, &peer, terrain);
    }

    if requested_urgency == 1 && !processed_peer_path {
        return BridgeMarkerSearch {
            overlay: SearchMarkerOverlay::new(),
            effective_urgency: 0,
        };
    }

    for dx in -2..=2 {
        for dy in -2..=2 {
            let candidate = signed_cell_add(probe, (dx, dy));
            let cell = unsigned_cell(candidate);
            if candidate != current && raw_occupation.ground_bits(cell.0, cell.1) != 0 {
                overlay.toggle(cell);
            }
        }
    }

    overlay.toggle(unsigned_cell(probe));

    BridgeMarkerSearch {
        overlay,
        effective_urgency: requested_urgency,
    }
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;
    use crate::sim::occupancy::CellListInsertion;

}
