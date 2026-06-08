#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Flh {

    pub forward: i32,

    pub lateral: i32,

    pub height: i32,
}

impl From<[i32; 3]> for Flh {
    fn from([forward, lateral, height]: [i32; 3]) -> Self {
        Self {
            forward,
            lateral,
            height,
        }
    }
}

impl From<Flh> for [i32; 3] {
    fn from(flh: Flh) -> Self {
        [flh.forward, flh.lateral, flh.height]
    }
}
