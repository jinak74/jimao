#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Origin {
    Host,
    Layout,
    Player,
    External(u16),
}

pub(crate) fn others_share(limit: usize) -> usize {
    limit - limit.div_ceil(4)
}

impl Origin {

    pub fn share(self, limit: usize) -> usize {
        if self == Origin::Host {
            limit
        } else {
            others_share(limit)
        }
    }
}
