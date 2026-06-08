#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BeaconRecord {

    Placed {
        house: i8,
        slot: i8,
        coord: [i32; 3],
    },

    Deleted { house: i8, slot: i8 },
}
