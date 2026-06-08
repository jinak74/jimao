pub(crate) type Coord = (i16, i16);

pub(crate) trait IsoTileFloodHost {
    type Cell: Copy;
    type Error;

    fn lookup(&mut self, requested: Coord) -> Self::Cell;
    fn tile(&self, cell: Self::Cell) -> i32;
    fn write_tile(&mut self, cell: Self::Cell, tile: i32) -> Result<(), Self::Error>;
    fn recalc(&mut self, cell: Self::Cell, level_override: i32) -> Result<(), Self::Error>;
    fn radar(&mut self, cell: Self::Cell);

    fn initial_screen(&mut self, requested: Coord, cell: Self::Cell);
}

enum Frame {
    Enter {
        requested: Coord,
        recursive_old: Option<i32>,
    },
    Neighbor {
        requested: Coord,
        old: i32,
        direction: u8,
    },
}

pub(crate) fn replace_connected<H: IsoTileFloodHost>(
    host: &mut H,
    requested: Coord,
    replacement: i32,
    level_override: i32,
) -> Result<(), H::Error> {
    let mut frames = vec![Frame::Enter {
        requested,
        recursive_old: None,
    }];
    while let Some(frame) = frames.pop() {
        match frame {
            Frame::Enter {
                requested,
                recursive_old,
            } => {
                let cell = host.lookup(requested);
                let old = recursive_old.unwrap_or_else(|| {
                    host.initial_screen(requested, cell);
                    host.tile(cell)
                });
                if host.tile(cell) == replacement {
                    continue;
                }
                host.write_tile(cell, replacement)?;
                host.recalc(cell, level_override)?;
                host.radar(cell);
                frames.push(Frame::Neighbor {
                    requested,
                    old,
                    direction: 0,
                });
            }
            Frame::Neighbor {
                requested,
                old,
                direction,
            } => {
                if direction < 7 {
                    frames.push(Frame::Neighbor {
                        requested,
                        old,
                        direction: direction + 1,
                    });
                }
                let delta = crate::util::direction::DIRECTION_DELTAS[usize::from(direction)];

                let neighbor = (
                    requested.0.wrapping_add(delta.0 as i16),
                    requested.1.wrapping_add(delta.1 as i16),
                );
                let cell = host.lookup(neighbor);
                if host.tile(cell) == old {

                    frames.push(Frame::Enter {
                        requested: neighbor,
                        recursive_old: Some(old),
                    });
                }
            }
        }
    }
    Ok(())
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;
    use serde_json::{Value, json};

    struct ControlHost {
        cells: Vec<(Coord, i32)>,
        dummy: (Coord, i32),
        callback: Option<(Coord, i32)>,
        trace: Vec<Value>,
    }

    impl ControlHost {
        fn cell(&self, index: usize) -> &(Coord, i32) {
            self.cells.get(index).unwrap_or(&self.dummy)
        }

        fn cell_mut(&mut self, index: usize) -> &mut (Coord, i32) {
            self.cells.get_mut(index).unwrap_or(&mut self.dummy)
        }
    }

    impl IsoTileFloodHost for ControlHost {
        type Cell = usize;
        type Error = std::convert::Infallible;

        fn lookup(&mut self, requested: Coord) -> usize {
            let native_slot = i32::from(requested.1) * 512 + i32::from(requested.0);
            if (0..0x40000).contains(&native_slot)
                && let Some(index) = self.cells.iter().position(|(coord, _)| {
                    i32::from(coord.1) * 512 + i32::from(coord.0) == native_slot
                })
            {
                index
            } else {
                self.dummy.0 = requested;
                self.cells.len()
            }
        }

        fn tile(&self, cell: usize) -> i32 {
            self.cell(cell).1
        }

        fn write_tile(&mut self, cell: usize, tile: i32) -> Result<(), Self::Error> {
            self.trace
                .push(json!({"kind":"tile", "coord":self.cell(cell).0, "tile":tile}));
            self.cell_mut(cell).1 = tile;
            Ok(())
        }

        fn recalc(&mut self, cell: usize, level_override: i32) -> Result<(), Self::Error> {
            self.trace
                .push(json!({"kind":"recalc", "coord":self.cell(cell).0, "level":level_override}));
            if let Some((coord, tile)) = self.callback.take() {
                self.cells.iter_mut().find(|row| row.0 == coord).unwrap().1 = tile;
                self.trace
                    .push(json!({"kind":"callback_write", "coord":coord, "tile":tile}));
            }
            Ok(())
        }

        fn radar(&mut self, cell: usize) {
            self.trace
                .push(json!({"kind":"radar", "coord":self.cell(cell).0}));
        }

        fn initial_screen(&mut self, _: Coord, _: usize) {
            self.trace.push(json!({"kind":"screen"}));
        }
    }

}
