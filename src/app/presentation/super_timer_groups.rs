use std::collections::{BTreeMap, HashMap};

use crate::sim::intern::InternedId;
use crate::sim::superweapon::SuperTimerView;

const FRAMES_PER_SECOND: i32 = 15;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub(crate) enum TeamKey {
    Named(u8),
    Unteamed,
}

impl TeamKey {

    pub(crate) fn label(self, players: usize) -> String {
        match self {
            Self::Named(index) if index < 26 => ((b'A' + index) as char).to_string(),
            Self::Named(index) => format!("T{index}"),
            Self::Unteamed => format!("({players})"),
        }
    }

    fn from_launch_team(team: Option<u8>) -> Self {
        team.map_or(Self::Unteamed, Self::Named)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TeamSuperRow {
    pub(crate) team: TeamKey,

    pub(crate) representative: InternedId,
    pub(crate) sw_type: InternedId,

    pub(crate) ready: usize,

    pub(crate) total: usize,

    pub(crate) nearest_seconds: i32,

    pub(crate) players: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct RowKey {
    team: TeamKey,
    sw_type: InternedId,
}

pub(crate) fn grouped_super_rows(
    houses: &[InternedId],
    team_of: impl Fn(InternedId) -> Option<u8>,
    views: &[SuperTimerView],
    local: Option<InternedId>,
    players_of: impl Fn(Option<u8>) -> usize,
) -> Vec<TeamSuperRow> {
    let mut index_of: HashMap<InternedId, usize> = HashMap::with_capacity(houses.len());
    for (index, &house) in houses.iter().enumerate() {
        index_of.insert(house, index);
    }

    let mut rows: BTreeMap<RowKey, (usize, usize, i32, usize)> = BTreeMap::new();
    for view in views {
        let owner = view.owner();

        if local == Some(owner) {
            continue;
        }
        let Some(&index) = index_of.get(&owner) else {
            continue;
        };
        let team = TeamKey::from_launch_team(team_of(owner));
        let entry = rows
            .entry(RowKey {
                team,
                sw_type: view.sw_type(),
            })
            .or_insert((0, 0, i32::MAX, index));
        entry.3 = entry.3.min(index);
        entry.1 += 1;
        if view.is_ready() {
            entry.0 += 1;
        } else {
            let seconds = (view.frames_left() / FRAMES_PER_SECOND).max(0);
            entry.2 = entry.2.min(seconds);
        }
    }

    rows.into_iter()
        .map(|(key, (ready, total, nearest, holder))| TeamSuperRow {

            players: players_of(match key.team {
                TeamKey::Named(team) => Some(team),
                TeamKey::Unteamed => None,
            }),
            team: key.team,
            representative: houses[holder],
            sw_type: key.sw_type,
            ready,
            total,
            nearest_seconds: if nearest == i32::MAX { 0 } else { nearest },
        })
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
#[path = "super_timer_groups_tests.rs"]
mod tests;
