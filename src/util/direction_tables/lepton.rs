use crate::util::direction::DIRECTION_DELTAS;

const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

pub const LEPTON_DELTAS: [(i32, i32); 8] = {
    let mut out = [(0i32, 0i32); 8];
    let mut i = 0;
    while i < 8 {
        out[i] = (
            DIRECTION_DELTAS[i].0 * LEPTONS_PER_CELL,
            DIRECTION_DELTAS[i].1 * LEPTONS_PER_CELL,
        );
        i += 1;
    }
    out
};

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

}
