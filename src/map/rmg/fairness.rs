use std::collections::VecDeque;

use crate::map::playfield::PlayfieldBounds;

use super::grid::RmgGrid;
use super::phases::tiberium::{DENSITY_LEVELS, GEM_BASE, ORE_BASE};
use super::rng::RmgRng;
use super::scratch::RmgScratch;
use super::tiles::TileIds;

const BASE_CLEARANCE: i32 = 7;

#[derive(Clone, Copy)]
struct Ring {
    inner: i32,
    outer: i32,

    origin: i32,
}

const HOME: Ring = Ring {
    inner: BASE_CLEARANCE,
    outer: 24,
    origin: BASE_CLEARANCE,
};

const EXPANSION_SHARE: i64 = 4;
const EXPANSION: Ring = Ring {
    inner: HOME.outer + 1,
    outer: 44,
    origin: 34,
};

const ROOM_RADIUS: i32 = 9;

const SEA_RADIUS: i32 = 22;

const WANTED_ROOM: i64 = ((2 * ROOM_RADIUS + 1) * (2 * ROOM_RADIUS + 1) * 6 / 10) as i64;

const FAIR_SALT: u16 = 0xFA12;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct FairnessReport {

    pub closest_starts_sq: i64,

    pub even_spacing_sq: i64,

    pub ore_min: i64,
    pub ore_max: i64,

    pub expansion_min: i64,
    pub expansion_max: i64,

    pub room_min: i64,
    pub room_max: i64,

    pub unfilled_starts: i64,

    pub sea_min: i64,
    pub sea_max: i64,

    pub sea_wanted: bool,
    pub room_wanted: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct FairnessReadout {
    pub ore: i64,
    pub expansion: i64,
    pub spacing: i64,
    pub room: i64,

    pub sea: Option<i64>,
}

impl FairnessReport {

    fn shares(&self) -> [i64; 5] {
        let share = |part: i64, whole: i64| {
            if whole <= 0 {
                1000
            } else {
                (part * 1000 / whole).clamp(0, 1000)
            }
        };
        [
            share(self.closest_starts_sq * 100, self.even_spacing_sq * 36),
            share(self.ore_min, self.ore_max),
            share(self.expansion_min, self.expansion_max),
            share(self.room_min, self.room_max),
            share(self.sea_min, self.sea_max),
        ]
    }

    pub fn readout(&self) -> FairnessReadout {
        let [_, ore, expansion, room, sea] = self.shares();

        let spacing = if self.even_spacing_sq <= 0 {
            100
        } else {
            (self.closest_starts_sq * 10_000 / self.even_spacing_sq).isqrt()
        };
        FairnessReadout {
            ore: ore / 10,
            expansion: expansion / 10,
            spacing,
            room: room / 10,
            sea: (self.sea_max > 0).then_some(sea / 10),
        }
    }

    pub fn score(&self) -> i64 {
        let [spacing, ore, expansion, room, sea] = self.shares();
        let mut score = spacing + ore + expansion + room;
        if self.sea_wanted {
            score += sea;
        }
        if self.room_wanted {
            score += room + (self.room_min * 1000 / WANTED_ROOM).min(1000);
        }
        score - self.unfilled_starts * 1_000_000
    }

    pub fn is_fair(&self) -> bool {
        let [spacing, ore, expansion, room, sea] = self.shares();
        self.unfilled_starts == 0
            && spacing >= 1000
            && ore >= 850
            && expansion >= 850
            && room >= 600
            && (!self.sea_wanted || sea >= 500)
            && (!self.room_wanted || (room >= 800 && self.room_min >= WANTED_ROOM))
    }
}

pub struct FairCtx<'a> {
    pub grid: &'a mut RmgGrid,
    pub scratch: &'a RmgScratch,
    pub ids: &'a TileIds,

    pub playfield: PlayfieldBounds,
}

impl FairCtx<'_> {
    pub(super) fn in_play(&self, x: i32, y: i32) -> bool {
        self.grid.get(x, y).is_some_and(|cell| {
            self.playfield
                .contains_height_aware_packed(x, y, cell.level as i8, cell.slope)
        })
    }

    pub(super) fn takes_ore(&self, x: i32, y: i32) -> bool {
        self.in_play(x, y)
            && self.grid.get(x, y).is_some_and(|cell| {
                self.ids.is_clear(cell.tile)
                    && cell.slope == 0
                    && cell.overlay == -1
                    && !cell.occupied
                    && !cell.start_marker
            })
            && !self.scratch.get(x, y).water_lock
    }
}

fn ore_value(overlay: i32, density: u8) -> i64 {
    let amount = i64::from(density) + 1;
    if (GEM_BASE..GEM_BASE + DENSITY_LEVELS).contains(&overlay) {
        amount * 2
    } else if (ORE_BASE..ORE_BASE + DENSITY_LEVELS).contains(&overlay) {
        amount
    } else {
        0
    }
}

fn dist_sq(a: (i32, i32), b: (i32, i32)) -> i64 {
    let (dx, dy) = (i64::from(a.0 - b.0), i64::from(a.1 - b.1));
    dx * dx + dy * dy
}

fn owner(starts: &[(i32, i32)], cell: (i32, i32), ring: Ring) -> Option<usize> {
    let (index, nearest) = starts
        .iter()
        .enumerate()
        .map(|(index, &start)| (index, dist_sq(start, cell)))
        .min_by_key(|&(index, distance)| (distance, index))?;
    (i64::from(ring.inner * ring.inner)..=i64::from(ring.outer * ring.outer))
        .contains(&nearest)
        .then_some(index)
}

fn square(centre: (i32, i32), radius: i32) -> impl Iterator<Item = (i32, i32)> {
    (centre.1 - radius..=centre.1 + radius)
        .flat_map(move |y| (centre.0 - radius..=centre.0 + radius).map(move |x| (x, y)))
}

fn ore_by_start(ctx: &FairCtx<'_>, starts: &[(i32, i32)], ring: Ring) -> Vec<i64> {
    let mut ore = vec![0i64; starts.len()];
    for (index, &start) in starts.iter().enumerate() {
        for cell in square(start, ring.outer) {
            if owner(starts, cell, ring) != Some(index) || !ctx.in_play(cell.0, cell.1) {
                continue;
            }
            if let Some(ground) = ctx.grid.get(cell.0, cell.1) {
                ore[index] += ore_value(ground.overlay, ground.density);
            }
        }
    }
    ore
}

pub fn equalize_ore(ctx: &mut FairCtx<'_>, starts: &[(i32, i32)], seed: u16) {
    let mut rng = RmgRng::new(seed ^ FAIR_SALT);
    let (mut value, mut cells) = (0i64, 0i64);
    for (x, y) in ctx.grid.native_cells() {
        if let Some(ground) = ctx.grid.get(x, y)
            && (ORE_BASE..ORE_BASE + DENSITY_LEVELS).contains(&ground.overlay)
        {
            value += ore_value(ground.overlay, ground.density);
            cells += 1;
        }
    }
    let thickness = if cells == 0 {
        1
    } else {
        (value / cells).clamp(1, 12)
    };
    let home = equalize_ring(ctx, starts, HOME, 0, thickness, &mut rng);
    equalize_ring(
        ctx,
        starts,
        EXPANSION,
        home / EXPANSION_SHARE,
        thickness,
        &mut rng,
    );
}

fn equalize_ring(
    ctx: &mut FairCtx<'_>,
    starts: &[(i32, i32)],
    ring: Ring,
    floor: i64,
    thickness: i64,
    rng: &mut RmgRng,
) -> i64 {
    let ore = ore_by_start(ctx, starts, ring);
    let mut sorted = ore.clone();
    sorted.sort_unstable();
    let Some(&median) = sorted.get(sorted.len() / 2) else {
        return 0;
    };
    let target = median.max(floor);
    for (index, &start) in starts.iter().enumerate() {
        let mut missing = target - ore[index];
        if missing == 0 {
            continue;
        }
        let mine = |cell: (i32, i32)| owner(starts, cell, ring) == Some(index);

        let mut fields: Vec<(i32, i32)> = square(start, ring.outer)
            .filter(|&cell| {
                mine(cell)
                    && ctx.in_play(cell.0, cell.1)
                    && ctx
                        .grid
                        .get(cell.0, cell.1)
                        .is_some_and(|ground| ore_value(ground.overlay, ground.density) > 0)
            })
            .collect();
        fields.sort_by_key(|&cell| (dist_sq(start, cell), cell.1, cell.0));
        if missing < 0 {

            for &cell in fields.iter().rev() {
                let Some(ground) = ctx.grid.get_mut(cell.0, cell.1) else {
                    continue;
                };
                let value = ore_value(ground.overlay, ground.density);
                if missing + value > 0 {
                    continue;
                }
                ground.overlay = -1;
                ground.density = 0;
                missing += value;
                if missing == 0 {
                    break;
                }
            }
            continue;
        }

        let mut ground: Vec<(i32, i32)> = square(start, ring.outer)
            .filter(|&cell| mine(cell) && ctx.takes_ore(cell.0, cell.1))
            .collect();
        let origin_sq = i64::from(ring.origin * ring.origin);
        ground.sort_by_key(|&cell| ((dist_sq(start, cell) - origin_sq).abs(), cell.1, cell.0));
        let mut ground = ground.into_iter();

        let mut queue: VecDeque<(i32, i32)> = fields.iter().copied().collect();
        while missing > 0 {
            let Some(cell) = queue.pop_front() else {

                let Some(first) = ground.find(|&cell| ctx.takes_ore(cell.0, cell.1)) else {
                    break;
                };
                missing -= plant(ctx, first, missing.min(thickness), rng);
                fields.push(first);
                queue.push_back(first);
                continue;
            };
            for dir in 0..8 {
                let next = RmgGrid::step(cell.0, cell.1, dir);
                if missing > 0 && mine(next) && ctx.takes_ore(next.0, next.1) {
                    missing -= plant(ctx, next, missing.min(thickness), rng);
                    fields.push(next);
                    queue.push_back(next);
                }
            }
        }

        while missing > 0 {
            let mut thickened = false;
            for &cell in &fields {
                if missing <= 0 {
                    break;
                }
                if let Some(ground) = ctx.grid.get_mut(cell.0, cell.1)
                    && ground.density < 11
                {
                    missing -= ore_value(ground.overlay, 0);
                    ground.density += 1;
                    thickened = true;
                }
            }
            if !thickened {
                break;
            }
        }
    }
    target
}

fn plant(ctx: &mut FairCtx<'_>, cell: (i32, i32), amount: i64, rng: &mut RmgRng) -> i64 {
    let look = rng.uniform(0, DENSITY_LEVELS - 1);
    let amount = amount.clamp(1, 12);
    if let Some(ground) = ctx.grid.get_mut(cell.0, cell.1) {
        ground.overlay = ORE_BASE + look;
        ground.density = (amount - 1) as u8;
    }
    amount
}

pub fn measure(
    ctx: &FairCtx<'_>,
    starts: &[(i32, i32)],
    players: i32,
    unfilled: usize,
    (sea_wanted, room_wanted): (bool, bool),
) -> FairnessReport {
    let closest_starts_sq = starts
        .iter()
        .enumerate()
        .flat_map(|(index, &a)| starts[index + 1..].iter().map(move |&b| dist_sq(a, b)))
        .min()
        .unwrap_or(0);
    let cells = ctx
        .grid
        .native_cells()
        .filter(|&(x, y)| ctx.in_play(x, y))
        .count() as i64;
    let ore = ore_by_start(ctx, starts, HOME);
    let expansion = ore_by_start(ctx, starts, EXPANSION);
    let room: Vec<i64> = starts
        .iter()
        .map(|&start| {
            square(start, ROOM_RADIUS)
                .filter(|&(x, y)| {
                    ctx.in_play(x, y)
                        && ctx.grid.get(x, y).is_some_and(|cell| {
                            cell.slope == 0
                                && cell.overlay == -1
                                && (ctx.ids.is_clear(cell.tile) || cell.tile == ctx.ids.pave)
                        })
                })
                .count() as i64
        })
        .collect();

    let sea: Vec<i64> = starts
        .iter()
        .map(|&start| {
            square(start, SEA_RADIUS)
                .filter(|&(x, y)| {
                    ctx.in_play(x, y)
                        && ctx.grid.get(x, y).is_some_and(|cell| {
                            !ctx.ids.is_clear(cell.tile)
                                && ctx.ids.is_water_shore_or_waterfall(cell.tile)
                        })
                })
                .count() as i64
        })
        .collect();
    FairnessReport {
        closest_starts_sq,
        even_spacing_sq: cells / i64::from(players.max(1)),
        ore_min: ore.iter().copied().min().unwrap_or(0),
        ore_max: ore.iter().copied().max().unwrap_or(0),
        expansion_min: expansion.iter().copied().min().unwrap_or(0),
        expansion_max: expansion.iter().copied().max().unwrap_or(0),
        room_min: room.iter().copied().min().unwrap_or(0),
        room_max: room.iter().copied().max().unwrap_or(0),
        unfilled_starts: unfilled as i64,
        sea_min: sea.iter().copied().min().unwrap_or(0),
        sea_max: sea.iter().copied().max().unwrap_or(0),
        sea_wanted,
        room_wanted,
    }
}
