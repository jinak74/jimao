use super::PreFillScenarioPrefixPlanError;
use super::normalized_launch_slots;
use crate::map::map_file::{MapFile, MapHeader};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::waypoints::Waypoint;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
#[cfg(any(test, feature = "test-support"))]
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::find_nearby_cell::{
    NearbyFootprint, NearbyQuery, PassabilityArgs, find_nearby_passable_cell, map_owned_radius_cap,
};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::skirmish_launch::{LaunchStartPosition, SkirmishLaunchSession};
use crate::util::native_x87::{X87Chop53, sqrt_approx_f32};
use std::collections::HashMap;

#[derive(Debug, Clone, Copy)]
pub struct NativeStartBounds {
    pub min_rx: u16,
    pub min_ry: u16,
    pub width: u16,
    pub height: u16,
}

impl NativeStartBounds {

    pub fn from_map_header(header: &MapHeader) -> Option<Self> {

        if !header.fits_cell_grid() {
            return None;
        }
        let extent = header.width.checked_add(header.height)?;
        let extent = u16::try_from(extent).ok()?;
        (extent > 1).then_some(Self {
            min_rx: 1,
            min_ry: 1,
            width: extent - 1,
            height: extent - 1,
        })
    }

    pub fn from_session(session: &ScenarioSession, terrain: &ResolvedTerrainGrid) -> Self {

        let (extent_x, extent_y) = if session.map_width() != 0 && session.map_height() != 0 {
            (session.map_width(), session.map_height())
        } else {
            (terrain.width(), terrain.height())
        };
        Self {
            min_rx: 1,
            min_ry: 1,
            width: extent_x.saturating_sub(1),
            height: extent_y.saturating_sub(1),
        }
    }

    pub(crate) fn contains(self, at: (i16, i16)) -> bool {
        let (left, top) = (i32::from(self.min_rx), i32::from(self.min_ry));
        (left..=left + i32::from(self.width)).contains(&i32::from(at.0))
            && (top..=top + i32::from(self.height)).contains(&i32::from(at.1))
    }

    pub(super) fn max_rx(self) -> u16 {
        self.min_rx.saturating_add(self.width.saturating_sub(1))
    }

    pub(super) fn max_ry(self) -> u16 {
        self.min_ry.saturating_add(self.height.saturating_sub(1))
    }

    pub(crate) fn clamp(self, rx: i32, ry: i32) -> (u16, u16) {
        (
            rx.clamp(i32::from(self.min_rx), i32::from(self.max_rx())) as u16,
            ry.clamp(i32::from(self.min_ry), i32::from(self.max_ry())) as u16,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_gather_start_positions(
    waypoints: &HashMap<u32, Waypoint>,
    participant_count: usize,
    terrain: &ResolvedTerrainGrid,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    bounds: NativeStartBounds,
    playfield_bounds: Option<PlayfieldBounds>,
    map_size_height: Option<i32>,
    binary_frame: u32,
    rng: &mut SimRng,
) -> Vec<Waypoint> {
    gather_start_positions_with_search(
        waypoints,
        participant_count,
        8,
        bounds,
        rng,
        |seed_rx, seed_ry| {
            find_nearby_start_rect(
                terrain,
                occupancy,
                playfield_bounds,
                map_size_height,
                binary_frame,
                seed_rx,
                seed_ry,
            )
        },
    )
    .expect("test fixtures leave room for every gathered start")
}

pub(crate) fn native_gather_pre_fill_start_positions(
    waypoints: &HashMap<u32, Waypoint>,
    required_start_count: usize,
    map: &MapFile,
    rng: &mut SimRng,
) -> Result<Vec<Waypoint>, PreFillScenarioPrefixPlanError> {
    let bounds = NativeStartBounds::from_map_header(&map.header)
        .ok_or(PreFillScenarioPrefixPlanError::InvalidMapCellExtent)?;

    let authored_slot_limit = crate::map::waypoints::multiplayer_start_slot_limit(
        crate::map::waypoints::skirmish_player_capacity(&map.ini),
    );
    gather_start_positions_with_search(
        waypoints,
        required_start_count,
        authored_slot_limit,
        bounds,
        rng,
        |seed_rx, seed_ry| find_nearby_pre_fill_start_rect(&map.header, seed_rx, seed_ry),
    )
}

const MAX_FAILED_START_SEARCHES: u32 = 8192;

fn gather_start_positions_with_search(
    waypoints: &HashMap<u32, Waypoint>,
    participant_count: usize,
    authored_slot_limit: u32,
    bounds: NativeStartBounds,
    rng: &mut SimRng,
    mut find_nearby: impl FnMut(u16, u16) -> Option<(u16, u16)>,
) -> Result<Vec<Waypoint>, PreFillScenarioPrefixPlanError> {
    let authored_prefix = (0..authored_slot_limit)
        .take_while(|index| waypoints.contains_key(index))
        .count();
    let target_count = authored_prefix.max(participant_count);
    let mut starts = Vec::with_capacity(target_count);

    for index in 0..target_count as u32 {
        if let Some(waypoint) = waypoints.get(&index) {
            starts.push(*waypoint);
        }
    }

    let mut failed_searches = 0;
    while starts.len() < target_count {
        if failed_searches == MAX_FAILED_START_SEARCHES {
            return Err(PreFillScenarioPrefixPlanError::NoRoomForStarts {
                found: starts.len(),
                required: target_count,
            });
        }

        let y_span = u32::from(bounds.height.saturating_sub(10));
        let x_high = u32::from(bounds.width.saturating_sub(10));
        let seed_ry = rng
            .next_range_u32_inclusive(0, y_span)
            .wrapping_add(10)
            .wrapping_add(u32::from(bounds.min_ry)) as u16;
        let seed_rx = rng
            .next_range_u32_inclusive(10, x_high)
            .wrapping_add(u32::from(bounds.min_rx)) as u16;

        let Some((rx, ry)) = find_nearby(seed_rx, seed_ry) else {
            failed_searches += 1;
            continue;
        };
        failed_searches = 0;
        starts.push(Waypoint {
            index: starts.len() as u32,
            rx,
            ry,
        });
    }

    Ok(starts)
}

fn find_nearby_pre_fill_start_rect(
    header: &MapHeader,
    seed_rx: u16,
    seed_ry: u16,
) -> Option<(u16, u16)> {
    let playfield_bounds = crate::map::playfield::PlayfieldBounds::from_map_header(header);
    let query = NearbyQuery {
        native_cells: None,
        raw_occupation: None,
        passability: PassabilityArgs {
            speed_type: SpeedType::Track,
            required_zone_id: None,
            movement_zone: MovementZone::Normal,
            bridge_aware_zone: false,
        },
        footprint: NearbyFootprint::new(
            i32::from(DEFICIENT_START_RECT_W),
            i32::from(DEFICIENT_START_RECT_H),
        ),
        allow_bridge_cells: true,
        check_height: false,
        require_burrowable: false,
        burrowing_contents: None,
        check_occupancy: false,
        radius_cap: map_owned_radius_cap(playfield_bounds.base, header.height as i32),
        target_cell: None,
        path_grid: None,
        resolved_terrain: None,
        overlay_grid: None,
        occupancy: None,
        entities: None,
        zone_grid: None,
        playfield_bounds: Some(playfield_bounds),
    };
    find_nearby_passable_cell((i32::from(seed_rx), i32::from(seed_ry)), &query, 0)
}

#[cfg(any(test, feature = "test-support"))]
pub fn find_nearby_start_rect(
    terrain: &ResolvedTerrainGrid,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    playfield_bounds: Option<PlayfieldBounds>,
    map_size_height: Option<i32>,
    binary_frame: u32,
    seed_rx: u16,
    seed_ry: u16,
) -> Option<(u16, u16)> {
    let bounds = playfield_bounds?;
    let size_height = map_size_height?;
    let query = NearbyQuery {
        native_cells: None,
        raw_occupation: None,
        passability: PassabilityArgs {
            speed_type: SpeedType::Track,
            required_zone_id: None,
            movement_zone: MovementZone::Normal,
            bridge_aware_zone: false,
        },
        footprint: NearbyFootprint::new(
            i32::from(DEFICIENT_START_RECT_W),
            i32::from(DEFICIENT_START_RECT_H),
        ),
        allow_bridge_cells: true,
        check_height: false,
        require_burrowable: false,
        burrowing_contents: None,
        check_occupancy: false,
        radius_cap: map_owned_radius_cap(bounds.base, size_height),
        target_cell: None,
        path_grid: None,
        resolved_terrain: Some(terrain),
        overlay_grid: None,

        occupancy: Some(occupancy),
        entities: None,
        zone_grid: None,
        playfield_bounds: Some(bounds),
    };
    find_nearby_passable_cell(
        (i32::from(seed_rx), i32::from(seed_ry)),
        &query,
        binary_frame,
    )
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeStartAssignment {
    pub placements: Vec<(usize, Waypoint)>,
    pub start_table: Vec<Option<usize>>,
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_assign_launch_starts(
    session: &SkirmishLaunchSession,
    starts: &[Waypoint],
    rng: &mut SimRng,
) -> NativeStartAssignment {
    let preassignment = native_preassign_launch_start_table(session, starts.len());
    native_assign_launch_starts_from_preassignment(session, starts, &preassignment, rng)
}

fn launch_start_requests(session: &SkirmishLaunchSession) -> Vec<LaunchStartPosition> {
    normalized_launch_slots(session)
        .iter()
        .map(|slot| slot.start_position)
        .collect()
}

pub(crate) fn native_preassign_launch_start_table(
    session: &SkirmishLaunchSession,
    start_count: usize,
) -> Vec<Option<usize>> {
    let requested = launch_start_requests(session);
    let mut explicit_owner = vec![None; start_count];
    for (slot, request) in requested.iter().enumerate() {
        let LaunchStartPosition::Position(index) = request else {
            continue;
        };
        if let Some(owner) = explicit_owner.get_mut(usize::from(*index)) {
            *owner = Some(slot);
        }
    }
    explicit_owner
}

pub(super) fn native_assign_launch_starts_from_preassignment(
    session: &SkirmishLaunchSession,
    starts: &[Waypoint],
    preassignment: &[Option<usize>],
    rng: &mut SimRng,
) -> NativeStartAssignment {
    if starts.is_empty() {
        return NativeStartAssignment {
            placements: Vec::new(),
            start_table: Vec::new(),
        };
    }

    assert_eq!(starts.len(), preassignment.len());
    let requested = launch_start_requests(session);
    let mut explicit_owner = preassignment.to_vec();

    let mut occupied: Vec<bool> = explicit_owner.iter().map(Option::is_some).collect();
    let mut assigned = vec![None; requested.len()];

    let slots = normalized_launch_slots(session);
    let shares_bases = session.shares_bases();
    let mut observer_reserved_first = false;
    let mut observer_claim_complete = false;

    for (slot, assigned_start) in assigned.iter_mut().enumerate() {
        let explicit = explicit_owner
            .iter()
            .rposition(|owner| *owner == Some(slot));

        let beside = match requested[slot] {
            LaunchStartPosition::Position(start)
                if shares_bases
                    && explicit.is_none()
                    && !slots[slot].observer
                    && usize::from(start) < starts.len() =>
            {
                Some(usize::from(start))
            }
            _ => None,
        };
        let first_occupied = explicit_owner.iter().position(Option::is_some);
        let mut write_owner = true;
        let start_index = if let Some(explicit) = explicit {
            explicit
        } else if let Some(start) = beside {
            write_owner = false;
            start
        } else if let Some(first) = first_occupied {
            if observer_reserved_first && !observer_claim_complete && slots[slot].observer {

                write_owner = false;
                first
            } else if observer_reserved_first && !observer_claim_complete {
                observer_claim_complete = true;
                first
            } else if slots[slot].observer {
                observer_reserved_first = true;
                observer_claim_complete = true;
                write_owner = false;
                first
            } else {
                choose_battle_automatic_start(starts, &occupied, rng)
            }
        } else {
            observer_reserved_first = slots[slot].observer;
            observer_claim_complete = false;
            choose_battle_automatic_start(starts, &occupied, rng)
        };
        if write_owner {
            occupied[start_index] = true;
            explicit_owner[start_index] = Some(slot);
        }
        *assigned_start = Some(starts[start_index]);
    }

    NativeStartAssignment {
        placements: assigned
            .into_iter()
            .enumerate()
            .filter_map(|(slot, start)| start.map(|start| (slot, start)))
            .collect(),
        start_table: explicit_owner,
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn native_assign_cooperative_launch_starts(
    session: &SkirmishLaunchSession,
    starts: &[Waypoint],
    human_start_spots: usize,
    rng: &mut SimRng,
) -> NativeStartAssignment {
    let preassignment = native_preassign_launch_start_table(session, starts.len());
    native_assign_cooperative_starts_from_preassignment(
        session,
        starts,
        &preassignment,
        human_start_spots,
        session
            .humans
            .iter()
            .filter(|human| !human.is_observer())
            .count(),
        rng,
    )
    .expect("test fixtures seat every human in the map's human start spots")
}

pub(super) fn native_assign_cooperative_starts_from_preassignment(
    session: &SkirmishLaunchSession,
    starts: &[Waypoint],
    preassignment: &[Option<usize>],
    human_start_spots: usize,
    human_house_count: usize,
    rng: &mut SimRng,
) -> Result<NativeStartAssignment, PreFillScenarioPrefixPlanError> {
    if starts.is_empty() {
        return Ok(NativeStartAssignment {
            placements: Vec::new(),
            start_table: Vec::new(),
        });
    }

    assert_eq!(starts.len(), preassignment.len());
    let requested = launch_start_requests(session);
    let mut explicit_owner = preassignment.to_vec();

    let mut occupied: Vec<bool> = explicit_owner.iter().map(Option::is_some).collect();
    let map_human_start_spots = human_start_spots;
    let human_start_spots = human_start_spots.min(starts.len());
    let mut assigned = vec![None; requested.len()];

    for (slot, assigned_start) in assigned.iter_mut().enumerate() {
        let explicit = explicit_owner.iter().position(|owner| *owner == Some(slot));
        let start_index = if let Some(explicit) = explicit {
            explicit
        } else {
            let occupied_count = occupied.iter().filter(|used| **used).count();
            if occupied_count < human_house_count && human_start_spots != 0 {

                let draw = rng.next_range_u32_inclusive(0, human_start_spots as u32 - 1) as usize;
                (0..human_start_spots)
                    .map(|step| (draw + step) % human_start_spots)
                    .find(|candidate| !occupied[*candidate])
                    .ok_or(PreFillScenarioPrefixPlanError::CoopHumanStartSpotsFull {
                        human_start_spots: map_human_start_spots,
                        human_count: human_house_count,
                    })?
            } else {

                (human_start_spots..starts.len())
                    .find(|candidate| !occupied[*candidate])
                    .or_else(|| occupied.iter().position(|used| !*used))
                    .ok_or(PreFillScenarioPrefixPlanError::CoopStartsExhausted {
                        start_count: starts.len(),
                        house_count: requested.len(),
                    })?
            }
        };
        occupied[start_index] = true;
        explicit_owner[start_index] = Some(slot);
        *assigned_start = Some(starts[start_index]);
    }

    Ok(NativeStartAssignment {
        placements: assigned
            .into_iter()
            .enumerate()
            .filter_map(|(slot, start)| start.map(|start| (slot, start)))
            .collect(),
        start_table: explicit_owner,
    })
}

pub(super) fn native_assign_quick_coop_starts_from_preassignment(
    session: &SkirmishLaunchSession,
    starts: &[Waypoint],
    preassignment: &[Option<usize>],
    rng: &mut SimRng,
) -> Result<NativeStartAssignment, PreFillScenarioPrefixPlanError> {
    if starts.is_empty() {
        return Ok(NativeStartAssignment {
            placements: Vec::new(),
            start_table: Vec::new(),
        });
    }

    assert_eq!(starts.len(), preassignment.len());
    let slots = normalized_launch_slots(session);
    let mut start_table = preassignment.to_vec();
    let mut used: Vec<bool> = start_table.iter().map(Option::is_some).collect();
    let mut assigned = vec![None; slots.len()];

    for human in [true, false] {
        for (slot, normalized) in slots.iter().enumerate() {
            if normalized.is_human != human {
                continue;
            }
            let preset = if human {
                start_table.iter().rposition(|owner| *owner == Some(slot))
            } else {
                None
            };
            let start_index = match preset {
                Some(preset) => preset,
                None => {
                    let picked = choose_quick_coop_start(starts, &used, human, rng).ok_or(
                        PreFillScenarioPrefixPlanError::QuickCoopStartsExhausted {
                            start_count: starts.len(),
                        },
                    )?;
                    used[picked] = true;
                    start_table[picked] = Some(slot);
                    picked
                }
            };
            assigned[slot] = Some(starts[start_index]);
        }
    }

    Ok(NativeStartAssignment {
        placements: assigned
            .into_iter()
            .enumerate()
            .filter_map(|(slot, start)| start.map(|start| (slot, start)))
            .collect(),
        start_table,
    })
}

pub(super) fn choose_quick_coop_start(
    starts: &[Waypoint],
    used: &[bool],
    human: bool,
    rng: &mut SimRng,
) -> Option<usize> {
    let used_count = used.iter().filter(|used| **used).count();
    if used_count == 0 && human {
        return Some(rng.next_range_u32_inclusive(0, starts.len() as u32 - 1) as usize);
    }

    if let (2, false, Some(high)) = (used_count, human, starts.len().checked_sub(3)) {
        let r = rng.next_range_u32_inclusive(0, high as u32) as usize;
        if let Some(free) = (0..starts.len()).filter(|index| !used[*index]).nth(r) {
            return Some(free);
        }
    }

    let distance_sum = |candidate: usize| -> i32 {
        (0..starts.len())
            .filter(|other| used[*other])
            .map(|other| i32::from(native_start_distance(starts[candidate], starts[other]) as i16))
            .sum()
    };
    let free = (0..starts.len()).filter(|index| !used[*index]);
    let picked = if used_count == 1 {

        free.fold(None::<(usize, i32)>, |best, candidate| {
            let sum = distance_sum(candidate);
            match best {
                Some((_, best_sum)) if sum >= best_sum => best,
                _ => Some((candidate, sum)),
            }
        })
    } else {

        free.fold(None::<(usize, i32)>, |best, candidate| {
            let sum = distance_sum(candidate);
            match best {
                Some((_, best_sum)) if sum <= best_sum => best,
                _ => Some((candidate, sum)),
            }
        })
    };
    picked.map(|(index, _)| index)
}

pub fn choose_battle_automatic_start(
    starts: &[Waypoint],
    occupied: &[bool],
    rng: &mut SimRng,
) -> usize {
    let used_count = occupied.iter().filter(|used| **used).count();
    if used_count == 0 {
        return rng.next_range_u32_inclusive(0, starts.len() as u32 - 1) as usize;
    }

    let free: Vec<usize> = occupied
        .iter()
        .enumerate()
        .filter_map(|(index, used)| (!*used).then_some(index))
        .collect();
    let distance_sum = |candidate: usize| -> i32 {
        occupied
            .iter()
            .enumerate()
            .filter(|(_, used)| **used)
            .map(|(other, _)| native_start_distance(starts[candidate], starts[other]))
            .sum()
    };
    let mut iter = free.into_iter();
    let mut selected = iter
        .next()
        .expect("participant count cannot exceed gathered starts");
    let mut selected_sum = distance_sum(selected);
    for candidate in iter {
        let sum = distance_sum(candidate);
        if sum > selected_sum {
            selected = candidate;
            selected_sum = sum;
        }
    }
    selected
}

pub fn native_start_distance(left: Waypoint, right: Waypoint) -> i32 {
    let dx = i32::from((left.rx as i16).wrapping_sub(right.rx as i16));
    let dy = i32::from((left.ry as i16).wrapping_sub(right.ry as i16));
    let squared_distance = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
    let root = sqrt_approx_f32(X87Chop53::load_i32(squared_distance))
        .expect("signed squared start distance stays in the verified finite x87 domain");
    f32::from_bits(root.bits()) as i32
}

const DEFICIENT_START_RECT_W: u16 = 8;
const DEFICIENT_START_RECT_H: u16 = 8;
