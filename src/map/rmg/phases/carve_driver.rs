use crate::map::rmg::grid::CellRef;
use crate::map::rmg::rng::RmgRng;
use crate::map::rmg::x87::TruncF64;
use crate::util::native_x87::X87Chop53;

use super::adjacency;
use super::bridge_deck;
use super::carve::{CarveCtx, CarveRegions, try_carve_connector_at_cell};
use super::connector::leniency;
use super::regions::Regions;
use crate::map::rmg::RmgConstructionTrace;

const ACCESS_ROLL_SCALE_BITS: u64 = 0x3E59_4000_0019_4000;

const EXTRA_ROLL_SCALE_BITS: u64 = 0x3E00_0000_0010_0000;

const ACCESS_ROLL_MAX: i32 = 100;

const EXTRA_ROLL_MAX: i32 = 2;

const MAX_ATTEMPTS: i32 = 100;

#[derive(Debug, Clone)]
pub struct ConnectorRegion {
    pub id: i32,
    pub level: u8,

    pub waterish: bool,
    pub cell_count: i32,

    pub neighbours: Vec<i32>,
}

fn connection_count(rng: &mut RmgRng, accessibility: i32) -> i32 {
    let access_scale = TruncF64::from_f64(f64::from_bits(ACCESS_ROLL_SCALE_BITS));
    let roll = loop {
        let v = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(access_scale)
                .to_f64(),
        );
        if v <= ACCESS_ROLL_MAX {
            break v;
        }
    };

    if roll >= accessibility {
        return 1;
    }

    let extra_scale = TruncF64::from_f64(f64::from_bits(EXTRA_ROLL_SCALE_BITS));
    let one = TruncF64::from_f64(1.0);
    let extra = loop {
        let v = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(extra_scale)
                .add(one)
                .to_f64(),
        );
        if v <= EXTRA_ROLL_MAX {
            break v;
        }
    };
    extra + 1
}

fn pick_border_cell(rng: &mut RmgRng, count: i32) -> usize {
    rng.uniform(0, count - 1) as usize
}

pub(crate) fn connector_slots(regions: &[ConnectorRegion]) -> Vec<usize> {
    let mut span = 0usize;
    for region in regions {
        if let Ok(id) = usize::try_from(region.id) {
            span = span.max(id.saturating_add(1));
        }
    }
    let mut slots = vec![usize::MAX; span];
    for (index, region) in regions.iter().enumerate() {
        if let Ok(id) = usize::try_from(region.id)
            && slots[id] == usize::MAX
        {
            slots[id] = index;
        }
    }
    slots
}

fn connector_by_id<'a>(
    regions: &'a [ConnectorRegion],
    slots: &[usize],
    id: i32,
) -> Option<&'a ConnectorRegion> {
    let id = usize::try_from(id).ok()?;
    let index = *slots.get(id)?;
    (index != usize::MAX)
        .then(|| regions.get(index))
        .flatten()
}

pub(crate) fn carve_connectors_for_region(
    ctx: &mut CarveCtx<'_>,
    regions: &[ConnectorRegion],
    slots: &[usize],
    region: &ConnectorRegion,
    accessibility: i32,
    structures: &mut Vec<(String, i16, i16)>,
    trace: &mut RmgConstructionTrace,
) -> bool {
    if region.waterish {
        let mut placed_any = false;
        for (first_id, second_id) in qualified_deck_pairs(regions, slots, region) {
            placed_any |= bridge_deck::place_low_bridge_deck(
                ctx, region.id, first_id, second_id, structures, trace,
            );
        }
        return placed_any;
    }

    let mut carved_any = false;
    for &neighbour_id in &region.neighbours {
        let Some(neighbour) = connector_by_id(regions, slots, neighbour_id) else {
            continue;
        };

        if region.id >= neighbour.id || region.level == neighbour.level {
            continue;
        }

        let connections = connection_count(ctx.rng, accessibility);

        let (uphill, downhill) = if region.level < neighbour.level {
            (neighbour, region)
        } else {
            (region, neighbour)
        };
        let border = adjacency::border_cells_of(ctx.scratch, uphill.id);
        if border.is_empty() {
            continue;
        }

        let carve_regions = CarveRegions {
            region: uphill.id,
            level: uphill.level,
            lower_region: downhill.id,
            lower_level: downhill.level,
        };

        let mut successes = 0;
        let mut attempt = 0;
        while attempt < MAX_ATTEMPTS && successes < connections {
            let cell = border[pick_border_cell(ctx.rng, border.len() as i32)];

            let leniency = leniency(attempt);
            if in_playfield_at_level(ctx, cell)
                && try_carve_connector_at_cell(ctx, carve_regions, cell, leniency)
            {
                successes += 1;
            }
            attempt += 1;
        }
        carved_any |= successes > 0;
    }
    carved_any
}

pub(super) fn in_playfield_at_level(ctx: &CarveCtx<'_>, (x, y): (i32, i32)) -> bool {
    let cell = ctx
        .grid
        .get(x, y)
        .unwrap_or_else(|| ctx.grid.ref_cell(CellRef::Border));
    ctx.playfield
        .contains_height_aware_packed(x, y, cell.level as i8, cell.slope)
}

pub(crate) fn connect_regions(
    ctx: &mut CarveCtx<'_>,
    regions: &Regions,
    accessibility: i32,
    structures: &mut Vec<(String, i16, i16)>,
    trace: &mut RmgConstructionTrace,
) {
    let census = adjacency::RegionCensus::build(ctx.scratch, regions.id_counter);
    let connector_regions: Vec<ConnectorRegion> = regions
        .list
        .iter()
        .map(|r| ConnectorRegion {
            id: r.id,
            level: r.level,
            waterish: r.active,
            cell_count: census.as_ref().map_or_else(
                || adjacency::region_cell_count(ctx.scratch, r.id),
                |census| census.count(r.id),
            ),
            neighbours: census.as_ref().map_or_else(
                || adjacency::neighbour_ids(ctx.scratch, r.id, regions.id_counter),
                |census| census.neighbours(r.id).to_vec(),
            ),
        })
        .collect();
    let slots = connector_slots(&connector_regions);
    for region in &connector_regions {
        carve_connectors_for_region(
            ctx,
            &connector_regions,
            &slots,
            region,
            accessibility,
            structures,
            trace,
        );
    }
}

fn qualified_deck_pairs(
    regions: &[ConnectorRegion],
    slots: &[usize],
    flood: &ConnectorRegion,
) -> Vec<(i32, i32)> {
    if !flood.waterish {
        return Vec::new();
    }
    let mut pairs = Vec::new();
    for first_index in 0..flood.neighbours.len().saturating_sub(1) {
        let Some(first) = connector_by_id(regions, slots, flood.neighbours[first_index]) else {
            continue;
        };

        if first.neighbours.len() <= 1 && first.cell_count <= 50 {
            continue;
        }
        for &second_id in &flood.neighbours[first_index + 1..] {
            let Some(second) = connector_by_id(regions, slots, second_id) else {
                continue;
            };
            if second.waterish
                || (second.neighbours.len() <= 1 && second.cell_count <= 50)
                || first.level != second.level
                || first.level != flood.level
            {
                continue;
            }
            pairs.push((first.id, second.id));
        }
    }
    pairs
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn region(
        id: i32,
        level: u8,
        waterish: bool,
        cell_count: i32,
        neighbours: &[i32],
    ) -> ConnectorRegion {
        ConnectorRegion {
            id,
            level,
            waterish,
            cell_count,
            neighbours: neighbours.to_vec(),
        }
    }

    #[test]
    fn a_failed_accessibility_roll_still_gives_one_connection() {

        let mut rng = RmgRng::new(1);
        for _ in 0..16 {
            assert_eq!(connection_count(&mut rng, 0), 1);
        }
    }

    #[test]
    fn a_failed_roll_costs_one_draw_and_a_passed_roll_costs_two() {

        let mut rng = RmgRng::new(1);
        let _ = connection_count(&mut rng, 0);
        let mut probe = RmgRng::new(1);
        probe.next_u32();
        assert_eq!(rng.next_u32(), probe.next_u32(), "failure takes one draw");

        let mut rng = RmgRng::new(1);
        let _ = connection_count(&mut rng, 101);
        let mut probe = RmgRng::new(1);
        probe.next_u32();
        probe.next_u32();
        assert_eq!(rng.next_u32(), probe.next_u32(), "success takes two draws");
    }

    #[test]
    fn a_passed_roll_never_gives_one_and_never_gives_four() {

        let mut rng = RmgRng::new(7);
        let mut seen = [false; 4];
        for _ in 0..64 {
            let n = connection_count(&mut rng, 101);
            assert!((2..=3).contains(&n), "got {n}");
            seen[n as usize] = true;
        }
        assert!(seen[2] && seen[3], "both outcomes occur");
    }

    #[test]
    fn flood_branch_visits_exact_qualified_ordered_slot_pairs_in_order() {
        let flood = region(0, 4, true, 90, &[1, 2, 3, 4, 5, 6]);
        let regions = vec![
            flood.clone(),

            region(1, 4, false, 50, &[0]),

            region(2, 4, false, 1, &[0, 9]),

            region(3, 4, false, 51, &[0]),

            region(4, 4, true, 90, &[0, 9]),

            region(5, 5, false, 90, &[0, 9]),
            region(6, 4, false, 90, &[0, 9]),
        ];
        assert_eq!(
            qualified_deck_pairs(&regions, &flood),
            vec![(2, 3), (2, 6), (3, 6), (4, 6)]
        );
        assert!(qualified_deck_pairs(&regions, &regions[2]).is_empty());
    }

    #[test]
    fn flood_pair_class_gate_is_second_neighbor_only() {
        let flood = region(0, 4, true, 90, &[1, 2]);
        let water = region(1, 4, true, 90, &[0, 9]);
        let land = region(2, 4, false, 90, &[0, 9]);
        let other_land = region(3, 4, false, 90, &[0, 9]);
        let regions = vec![flood.clone(), water, land, other_land];

        assert_eq!(qualified_deck_pairs(&regions, &flood), vec![(1, 2)]);

        let reverse = region(0, 4, true, 90, &[2, 1]);
        assert!(qualified_deck_pairs(&regions, &reverse).is_empty());

        let both_land = region(0, 4, true, 90, &[2, 3]);
        assert_eq!(qualified_deck_pairs(&regions, &both_land), vec![(2, 3)]);
    }
}
