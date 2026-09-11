use crate::map::rmg::grid::RmgGrid;
use crate::map::rmg::rng::{RANGE_K_BITS, RmgRng};
use crate::map::rmg::x87::{self, TruncF64};
use crate::util::direction_tables::native_atan_from_table;
use crate::util::native_heap::NativeHeap;
use crate::util::native_x87::X87Chop53;

use super::adjacency::border_cells_of;
use super::blob::BlobCtx;

const COST_RANDOM: f64 = 2.0;
const COST_ANGLE: f64 = 1.5;

const STEP_HALF: f64 = 0.5;

const STEP_LOG_FLOOR: f64 = 1.0;

const HEADING_DRIFT: f64 = std::f64::consts::FRAC_PI_4;

const PI: f64 = std::f64::consts::PI;
const TAU: f64 = std::f64::consts::TAU;
const HALF_PI: f64 = std::f64::consts::FRAC_PI_2;
const THREE_HALF_PI: f64 = 4.712_388_980_384_69;

const CARDINALS: [usize; 4] = [0, 2, 4, 6];

const MIN_POOL: i32 = 100;

#[derive(Debug, Clone, Copy)]
pub(crate) struct MeanderArgs {

    pub tag: i32,

    pub step_density: f32,

    pub rect: [i32; 4],

    pub reference: (i32, i32),

    pub claim_frontier: bool,

    pub pool_dims: (i32, i32),
}

#[derive(Debug, Clone, Copy)]
struct Node {
    coord: (i32, i32),
    cost: f32,
}

fn by_cost(nodes: &[Node]) -> impl Fn(&usize, &usize) -> bool + '_ {
    move |&a, &b| nodes[a].cost < nodes[b].cost
}

fn heading_from_rect(rect: [i32; 4], full: i32) -> f64 {
    let mut heading = 0.0;
    if rect[0] == 0 {
        if rect[2] != full {
            heading = PI;
        }
    } else {
        heading = 0.0;
    }
    if rect[1] == 0 {
        if rect[3] != full {
            heading = HALF_PI;
        }
    } else {
        heading = THREE_HALF_PI;
    }
    heading
}

fn angle_off_heading(cell: (i32, i32), reference: (i32, i32), heading: f64) -> f64 {
    let tf = TruncF64::from_f64;
    let dx = cell.0 - reference.0;
    let angle = if dx == 0 {
        tf(HALF_PI)
    } else {
        let ratio = tf(f64::from(cell.1 - reference.1))
            .div(tf(f64::from(dx)))
            .neg();
        let angle = TruncF64::from(native_atan_from_table(ratio.into()));
        if dx < 0 { angle.add(tf(PI)) } else { angle }
    };
    let mut off = angle.sub(tf(heading)).abs();
    while !off.lt(tf(TAU)) {
        off = off.sub(tf(TAU));
    }
    if tf(PI).lt(off) {
        off = tf(TAU).sub(off);
    }
    off.to_f64()
}

fn frontier_cost(angle: f64, draw: u32) -> f32 {
    let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));
    let random_term = TruncF64::from_f64(f64::from(draw))
        .mul(scale)
        .mul(TruncF64::from_f64(COST_RANDOM));
    let angle_term = TruncF64::from_f64(angle).mul(TruncF64::from_f64(COST_ANGLE));
    x87::store_f32(random_term.add(angle_term))
}

fn step_budget(border_total: usize, step_density: f32, rng: &mut RmgRng) -> i32 {
    let log = x87::ln(TruncF64::from_f64(border_total as f64)).to_f64();
    let floored = if STEP_LOG_FLOOR > log {
        STEP_LOG_FLOOR
    } else {
        log
    };
    let mut term = TruncF64::from_f64(STEP_LOG_FLOOR).div(TruncF64::from_f64(floored));
    term = term.mul(TruncF64::from_f64(f64::from(step_density)));
    term = TruncF64::from_f64(STEP_LOG_FLOOR).div(term);
    term = term.mul(TruncF64::from_f64(STEP_HALF));
    let base = X87Chop53::ftol_f64_low_masked(term.to_f64());

    let half = base / 2;
    let scale = TruncF64::from_f64(f64::from_bits(RANGE_K_BITS));

    let extra = loop {
        let value = X87Chop53::ftol_f64_low_masked(
            TruncF64::from_f64(f64::from(rng.next_u32()))
                .mul(TruncF64::from_f64(f64::from(half + 1)))
                .mul(scale)
                .to_f64(),
        );
        if value <= half {
            break value;
        }
    };
    base + extra
}

pub(crate) fn grow_meander_arm(ctx: &mut BlobCtx<'_>, args: &MeanderArgs) -> bool {
    let mut heading = heading_from_rect(args.rect, ctx.grid.whole_extent());
    let mut alive = true;

    let pool = (args.pool_dims.0 * args.pool_dims.1 * 2).max(MIN_POOL) as usize;
    let mut nodes: Vec<Node> = Vec::new();
    let mut heap = NativeHeap::new(pool);

    let cells: Vec<(i32, i32)> = ctx.grid.native_cells().collect();
    for &(x, y) in &cells {
        ctx.scratch.get_mut(x, y).stamp = 0;
    }

    let border = border_cells_of(ctx.scratch, args.tag);
    for &(x, y) in &border {
        if !in_rect(args.rect, x, y) {

            continue;
        }
        let angle = angle_off_heading((x, y), args.reference, heading);
        let cost = frontier_cost(angle, ctx.rng.next_u32());
        nodes.push(Node {
            coord: (x, y),
            cost,
        });
        heap.push(nodes.len() - 1, by_cost(&nodes));
    }

    let steps = step_budget(border.len(), args.step_density, ctx.rng);

    let mut current = heap.pop(by_cost(&nodes));
    if steps > 0 {
        let mut executed = 0;
        while let Some(index) = current {
            if !alive {
                break;
            }
            let (cx, cy) = nodes[index].coord;

            if ctx.scratch.get(cx, cy).region == 0 {
                let tile = ctx.grid.cell_native(cx, cy).tile;
                if ctx.ids.is_clear(tile) {
                    let cell = ctx.scratch.get_mut(cx, cy);
                    cell.water_region = true;
                    cell.region = args.tag;
                }
            }

            for &dir in &CARDINALS {
                let (nx, ny) = RmgGrid::step(cx, cy, dir);
                if !ctx.scratch.in_diamond(nx, ny) {
                    continue;
                }
                let neighbour = *ctx.scratch.get(nx, ny);
                let free = neighbour.region == 0
                    && neighbour.stamp != args.tag
                    && in_rect(args.rect, nx, ny);
                if free && ctx.ids.is_clear(ctx.grid.cell_native(nx, ny).tile) {
                    let angle = angle_off_heading((nx, ny), args.reference, heading);
                    let cost = frontier_cost(angle, ctx.rng.next_u32());
                    ctx.scratch.get_mut(nx, ny).stamp = args.tag;
                    nodes.push(Node {
                        coord: (nx, ny),
                        cost,
                    });
                    heap.push(nodes.len() - 1, by_cost(&nodes));
                    continue;
                }

                let owner = ctx.scratch.get(nx, ny).region;
                if owner != 0 && owner != args.tag {
                    alive = false;
                }
            }

            executed += 1;

            heading = TruncF64::from_f64(ctx.gauss.next(ctx.rng))
                .mul(TruncF64::from_f64(HEADING_DRIFT))
                .add(TruncF64::from_f64(heading))
                .to_f64();
            current = heap.pop(by_cost(&nodes));
            if executed >= steps {
                break;
            }
        }
    }

    if args.claim_frontier {

        let mut node = heap.pop(by_cost(&nodes));
        while let Some(index) = node {
            if !alive {
                break;
            }
            let (x, y) = nodes[index].coord;
            let owner = ctx.scratch.get(x, y).region;
            if owner != 0 {
                if owner != args.tag {
                    alive = false;
                }
            } else {
                ctx.scratch.get_mut(x, y).region = args.tag;
            }
            if heap.is_empty() {
                break;
            }
            node = heap.pop(by_cost(&nodes));
        }
    }

    alive
}

fn in_rect(rect: [i32; 4], x: i32, y: i32) -> bool {
    rect[0] <= x && x < rect[0] + rect[2] && rect[1] <= y && y < rect[1] + rect[3]
}

pub(crate) fn dilate_chained(
    ctx: &mut BlobCtx<'_>,
    region: i32,
    rings: i32,
    level: Option<u8>,
    rect: [i32; 4],
) -> bool {
    let mut frontier = border_cells_of(ctx.scratch, region);
    for _ in 0..rings {
        let mut claimed = Vec::with_capacity(frontier.len());
        for &(x, y) in &frontier {
            for dir in 0..8usize {
                let (nx, ny) = RmgGrid::step(x, y, dir);
                if !ctx.scratch.in_diamond(nx, ny) || !in_rect(rect, nx, ny) {
                    continue;
                }
                let owner = ctx.scratch.get(nx, ny).region;
                let previous = level.is_some() && owner == region - 1;
                let tile = ctx.grid.cell_native(nx, ny).tile;
                let clear = ctx.ids.is_clear(tile);

                let absorbable = previous && ctx.ids.is_water_shore_or_waterfall(tile);
                if (owner == 0 || previous) && (clear || absorbable) {
                    claimed.push((nx, ny));
                    ctx.scratch.get_mut(nx, ny).region = region;
                    if let Some(level) = level {

                        if clear {
                            ctx.grid.cell_native_mut(nx, ny).level = level;
                        }
                    }
                } else if owner != region {
                    return false;
                }
            }
        }
        frontier = claimed;
    }
    true
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    #[test]
    fn frontier_cost_store_truncates() {
        assert_eq!(
            frontier_cost(0.0, u32::MAX),
            f32::from_bits(2.0f32.to_bits() - 1)
        );
    }
    #[test]
    fn a_whole_map_rect_points_east() {

        assert_eq!(heading_from_rect([0, 0, 0x200, 0x200], 0x200), 0.0);
    }

    #[test]
    fn the_y_test_overwrites_the_x_test() {

        assert_eq!(heading_from_rect([0, 0, 100, 100], 0x200), HALF_PI);
        assert_eq!(heading_from_rect([5, 3, 100, 100], 0x200), THREE_HALF_PI);

        assert_eq!(heading_from_rect([0, 0, 100, 0x200], 0x200), PI);
    }

    #[test]
    fn the_angle_folds_into_half_a_turn() {

        for dx in -4..=4 {
            for dy in -4..=4 {
                let angle = angle_off_heading((10 + dx, 10 + dy), (10, 10), 0.3);
                assert!((0.0..=PI).contains(&angle), "dx={dx} dy={dy} -> {angle}");
            }
        }
    }

    #[test]
    fn a_column_of_cells_reads_as_a_quarter_turn() {

        assert_eq!(angle_off_heading((10, 3), (10, 10), 0.0), HALF_PI);
        assert_eq!(angle_off_heading((10, 17), (10, 10), 0.0), HALF_PI);
    }

    #[test]
    fn the_step_budget_inverts_twice() {

        let mut rng = RmgRng::new(1);
        let budget = step_budget(100, 0.01, &mut rng);
        assert!(
            (230..=345).contains(&budget),
            "base 230 plus at most half again, got {budget}"
        );
    }

    #[test]
    fn the_budget_floors_the_logarithm_at_one() {

        let mut rng = RmgRng::new(1);
        let tiny = step_budget(2, 0.01, &mut rng);
        let mut rng = RmgRng::new(1);
        let unit = step_budget(1, 0.01, &mut rng);

        assert_eq!(tiny, unit);
    }
}
