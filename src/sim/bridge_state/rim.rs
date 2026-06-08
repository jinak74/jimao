use crate::map::bridge_rim_tiles::HighBridgeRimTiles;

#[cfg(all(test, tests_sim_a_b))]
#[path = "rim_tests.rs"]
mod tests;

pub(crate) type RimCoord = (i16, i16);

#[derive(Debug, Clone, Copy)]
pub(crate) struct RimCell {
    pub coord: RimCoord,
    pub flags: u32,
    pub tile: i32,
    pub subtile: u8,

    pub anchor: Option<RimCoord>,
}

pub(crate) trait HighBridgeRimHost {

    type Cell: Copy;
    fn tiles(&self) -> HighBridgeRimTiles;
    fn bounds(&self) -> RimBounds;

    fn cell(&mut self, coord: RimCoord) -> Self::Cell;

    fn read(&self, cell: Self::Cell) -> RimCell;

    fn allocated(&self, coord: RimCoord) -> bool;

    fn clear_group(&mut self, anchor: Self::Cell, direction: u8);

    fn clear_overlay_and_mark_radar(&mut self, cell: Self::Cell);

    fn notify_span(&mut self, first: RimCoord, end: RimCoord);

    fn notify_cell(&mut self, cell: Self::Cell);

    fn mark_span(&mut self, start: RimCoord, end: RimCoord);

    fn reset_span_marks(&mut self);

    fn mark_screen(&mut self);
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum RimBounds {

    Diamond { width: i32, height: i32 },

    Rect(crate::sim::scenario_bootstrap::NativeStartBounds),
}

impl RimBounds {
    fn contains(self, cursor: RimCoord) -> bool {
        match self {
            Self::Diamond { width, height } => {
                crate::map::playfield::size_diamond_contains(width, height, cursor)
            }
            Self::Rect(bounds) => bounds.contains(cursor),
        }
    }
}

pub(crate) fn step(coord: RimCoord, direction: u8) -> RimCoord {
    let delta = crate::util::direction::DIRECTION_DELTAS[usize::from(direction & 7)];
    (
        coord.0.wrapping_add(delta.0 as i16),
        coord.1.wrapping_add(delta.1 as i16),
    )
}

pub(crate) fn notify_span_cells(host: &mut impl HighBridgeRimHost, first: RimCoord, end: RimCoord) {
    visit_span_cells(first, end, |coord| {
        let cell = host.cell(coord);
        host.notify_cell(cell);
        host.read(cell).coord
    });
}

pub(crate) fn visit_span_cells(
    first: RimCoord,
    end: RimCoord,
    mut visit: impl FnMut(RimCoord) -> RimCoord,
) {
    let horizontal = first.1 == end.1;
    let reversed = if horizontal {
        end.0 < first.0
    } else {
        end.1 < first.1
    };
    let (mut cursor, last) = if reversed { (end, first) } else { (first, end) };
    while cursor != last {
        let positive = if horizontal { 4 } else { 2 };
        let negative = (positive + 4) & 7;
        for coord in [cursor, step(cursor, positive)] {
            visit(coord);
        }
        let third = visit(step(cursor, negative));

        visit(step(third, negative));
        cursor = step(cursor, if horizontal { 2 } else { 4 });
    }
}

pub(crate) fn update_adjacent(host: &mut impl HighBridgeRimHost, input: RimCoord) {
    let Some(neighbor) = (0..8).find_map(|direction| {
        let cell = host.cell(step(input, direction));
        (host.read(cell).flags & 0x500 != 0).then_some(cell)
    }) else {
        return;
    };

    let initial = host.read(neighbor);
    let mut cursor;
    if initial.flags & 0x100 == 0 {
        let forward = if initial.flags & 0x800 != 0 { 4 } else { 2 };
        cursor = initial.coord;
        let mut destroyed_count = 0;
        loop {
            cursor = step(cursor, forward);
            let cell = host.cell(cursor);
            if host.read(cell).flags & 0x400 == 0 {
                break;
            }
            destroyed_count += 1;
            if destroyed_count > 3 {
                return;
            }
        }
        let backward = (forward + 4) & 7;
        cursor = step(step(cursor, backward), backward);
    } else if initial.flags & 0x80 == 0 {

        let Some(anchor) = initial.anchor else {
            return;
        };
        cursor = anchor;
    } else {
        cursor = initial.coord;
    }

    let forward = if host.read(neighbor).flags & 0x800 != 0 {
        6
    } else {
        0
    };
    host.reset_span_marks();
    let bounds = host.bounds();
    let tiles = host.tiles();
    loop {
        if !bounds.contains(cursor) {
            return;
        }
        if host.allocated(cursor) {
            let cell = host.cell(cursor);
            let fields = host.read(cell);
            if let Some(direction) = tiles.start_direction(fields.tile, fields.subtile) {
                if update_edge(host, cursor, direction) {
                    host.mark_screen();
                }
                return;
            }
        }
        cursor = step(cursor, forward);
    }
}

pub(crate) fn update_edge(
    host: &mut impl HighBridgeRimHost,
    start: RimCoord,
    direction: u8,
) -> bool {
    let mut changed = false;
    'restart: loop {
        let tiles = host.tiles();
        let mut cell = host.cell(start);
        let first = step(host.read(cell).coord, direction);
        let mut found = None;

        for distance in 1..30 {
            let requested = step(host.read(cell).coord, direction);
            cell = host.cell(requested);
            let fields = host.read(cell);
            if tiles.is_end(fields.tile, fields.subtile, direction) {
                found = Some((requested, distance));
                break;
            }
        }
        let Some((end, distance)) = found else {
            return changed;
        };
        cell = host.cell(start);
        host.mark_span(start, end);
        let mut previous_clear = false;
        let mut last_anchor = (-1, -1);
        let mut notified = false;
        for _ in 0..distance {
            let fields = host.read(cell);
            let anchor = fields.flags & 0x80 != 0;
            if anchor && previous_clear {
                last_anchor = fields.coord;
            }
            if !anchor && !previous_clear && last_anchor != (-1, -1) {
                let back = step(fields.coord, direction.wrapping_sub(4) & 7);

                let target = host.cell(back);
                host.clear_group(target, if direction == 2 { 0 } else { 6 });
                host.clear_overlay_and_mark_radar(target);
                changed = true;
                continue 'restart;
            }
            previous_clear = !anchor;
            if previous_clear && !notified {
                host.notify_span(first, end);
                notified = true;
            }

            cell = host.cell(step(host.read(cell).coord, direction));
        }
        return changed;
    }
}
