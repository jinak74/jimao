use crate::sim::StageClass;
use crate::sim::intern::InternedId;
use crate::util::lookup_hash::{LookupMap, LookupSet};
use std::collections::{BTreeMap, HashMap};

pub(crate) use crate::sim::snapshot::SavedCameoId as CameoId;

use super::SidebarTab;

pub(crate) fn strip_rejects_entry(len: usize, ares: bool) -> bool {
    if ares { false } else { len > 75 }
}

pub(crate) const STRIP_RECORDS: usize = 75;

fn flash_scan_limit(ares: bool) -> usize {
    if ares { usize::MAX } else { STRIP_RECORDS }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CameoRequestState {
    Started,
    Held,
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct CameoRequest {
    state: CameoRequestState,
    progress: StageClass,
}

pub(crate) fn pending_production_affordability(cost: i32, max_ahead: i32) -> i32 {
    cost.wrapping_mul(max_ahead) / 54
}

pub(crate) fn pending_production_prediction_rate(base_duration: i32, max_ahead: i32) -> i32 {
    let headstart = max_ahead.wrapping_add(15);
    let duration = base_duration.max(headstart);
    let mut rate = duration / 54;
    if rate.wrapping_mul(54) < headstart {
        rate = rate.wrapping_add(1);
    }
    rate.clamp(1, 255)
}

pub(crate) fn pending_production_smoothed_stage(actual: i32, predicted: i32) -> i32 {
    if predicted > actual {
        actual.wrapping_add(predicted) / 2
    } else {
        actual
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Cameo {
    pub id: CameoId,
    pub tab: SidebarTab,
    pub available: bool,
    pub key: CameoKey,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum CameoKey {
    SuperWeapon {
        recharge_frames: i32,
        name: String,
    },
    Techno {
        own_side: bool,

        considered_aircraft: bool,
        naval: bool,
        tech_level: i32,
        cost: i32,
        name: String,
    },
}

impl CameoKey {
    pub(crate) fn name(&self) -> &str {
        match self {
            Self::SuperWeapon { name, .. } | Self::Techno { name, .. } => name,
        }
    }

    pub(crate) fn inserts_before(&self, other: &Self) -> bool {
        let (left_name, right_name) = match (self, other) {
            (
                Self::SuperWeapon {
                    recharge_frames: a,
                    name: an,
                },
                Self::SuperWeapon {
                    recharge_frames: b,
                    name: bn,
                },
            ) => {
                if a != b {
                    return a < b;
                }
                (an, bn)
            }
            (Self::SuperWeapon { .. }, Self::Techno { .. }) => return true,
            (Self::Techno { .. }, Self::SuperWeapon { .. }) => return false,
            (
                Self::Techno {
                    own_side: a_side,
                    considered_aircraft: a_air,
                    naval: a_naval,
                    tech_level: a_level,
                    cost: a_cost,
                    name: an,
                },
                Self::Techno {
                    own_side: b_side,
                    considered_aircraft: b_air,
                    naval: b_naval,
                    tech_level: b_level,
                    cost: b_cost,
                    name: bn,
                },
            ) => {
                if a_side != b_side {
                    return *a_side;
                }
                let a_ground = !a_air && !a_naval;
                let b_ground = !b_air && !b_naval;
                if a_ground {
                    if *b_air {
                        return true;
                    }
                } else if *a_air {
                    if b_ground {
                        return false;
                    }
                } else if *a_naval && (b_ground || *b_air) {
                    return false;
                }
                if (a_ground || *a_air) && *b_naval {
                    return true;
                }
                if a_level != b_level {
                    return a_level < b_level;
                }
                if a_cost != b_cost {
                    return a_cost < b_cost;
                }
                (an, bn)
            }
        };

        left_name
            .encode_utf16()
            .take_while(|unit| *unit != 0)
            .cmp(right_name.encode_utf16().take_while(|unit| *unit != 0))
            != std::cmp::Ordering::Greater
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct StripColumns(usize);

impl StripColumns {
    pub(crate) fn new(columns: usize) -> Self {
        Self(columns.max(1))
    }
}

impl Default for StripColumns {
    fn default() -> Self {
        Self(2)
    }
}

#[derive(Debug, Clone, Default, PartialEq)]
pub(crate) struct CameoStrips {
    strips: [Vec<Cameo>; 4],
    scroll_rows: [usize; 4],

    columns: StripColumns,

    pending_scroll: [i32; 4],

    observer_entries: Option<usize>,

    flash_deadlines: HashMap<CameoId, i32>,

    empty_flash_deadlines: [BTreeMap<usize, i32>; 4],
    redraw_until: i32,
    frame: i32,

    requests: HashMap<CameoId, CameoRequest>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CameoTransitions {
    initialized_tab_disabled: Option<[bool; 4]>,
    build_entered: [bool; 4],
    emptied: [bool; 4],
    super_entered: [bool; 4],
    active_tab_destination: Option<SidebarTab>,
}

impl CameoTransitions {

    pub(crate) fn tab_button_disabled(&self, tab: SidebarTab) -> Option<bool> {
        let index = tab.tab_index();
        if self.super_entered[index] {
            Some(false)
        } else if self.emptied[index] {
            Some(true)
        } else if self.build_entered[index] {
            Some(false)
        } else {
            self.initialized_tab_disabled
                .map(|disabled| disabled[index])
        }
    }

    pub(crate) fn active_tab_destination(&self) -> Option<SidebarTab> {
        self.active_tab_destination
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct CameoReconcile {
    build_inserted: bool,
    transitions: CameoTransitions,
}

impl CameoReconcile {
    pub(crate) fn build_inserted(&self) -> bool {
        self.build_inserted
    }

    pub(crate) fn transitions(&self) -> CameoTransitions {
        self.transitions
    }

    pub(crate) fn without_build_insertion(mut self) -> Self {
        self.build_inserted = false;
        self
    }

    pub(crate) fn with_initialized_tabs(mut self, strips: &CameoStrips) -> Self {
        self.transitions.initialized_tab_disabled =
            Some(std::array::from_fn(|index| strips.strips[index].is_empty()));
        self
    }
}

fn cameo_lower_bound(strip: &[Cameo], mut before: impl FnMut(&Cameo) -> bool) -> usize {
    let (mut first, mut count) = (0, strip.len());
    while count > 0 {
        let half = count / 2;
        if before(&strip[first + half]) {
            first += half + 1;
            count -= half + 1;
        } else {
            count = half;
        }
    }
    first
}

impl CameoStrips {
    pub(crate) fn request_state(&self, id: CameoId) -> Option<CameoRequestState> {
        self.requests.get(&id).map(|request| request.state)
    }

    pub(crate) fn request_stage(&self, id: CameoId) -> Option<i32> {
        self.requests
            .get(&id)
            .map(|request| request.progress.value())
    }

    #[cfg(test)]
    pub(crate) fn request_clock(&self, id: CameoId) -> Option<StageClass> {
        self.requests.get(&id).map(|request| request.progress)
    }

    pub(crate) fn requested_ids(&self) -> impl Iterator<Item = CameoId> + '_ {
        self.requests.keys().copied()
    }

    pub(crate) fn start_request(&mut self, id: CameoId, now: i32, clock: Option<(i32, i32)>) {
        if !self.strips.iter().flatten().any(|entry| entry.id == id) {
            return;
        }
        let request = self.requests.entry(id).or_insert(CameoRequest {
            state: CameoRequestState::Started,
            progress: StageClass::constructed(now),
        });
        request.state = CameoRequestState::Started;
        if let Some((stage, rate)) = clock {
            request.progress.restart(stage, now, rate);
        }
    }

    pub(crate) fn hold_request(&mut self, id: CameoId) {
        if let Some(request) = self.requests.get_mut(&id) {
            request.state = CameoRequestState::Held;
        }
    }

    pub(crate) fn clear_request(&mut self, id: CameoId) {
        self.requests.remove(&id);
    }

    pub(crate) fn advance_request(&mut self, id: CameoId, now: i32, factory_stopped: bool) {
        let Some(request) = self.requests.get_mut(&id) else {
            return;
        };
        if request.state != CameoRequestState::Started {
            return;
        }
        if factory_stopped {
            request.progress.restart(0, now, 0);
        } else if request.progress.advance(now) && request.progress.value() >= 53 {
            request.progress.restart(request.progress.value(), now, 0);
        }
    }

    pub(crate) fn saved_requests(&self) -> [Vec<u8>; 4] {
        std::array::from_fn(|index| {
            self.strips[index]
                .iter()
                .map(|entry| match self.request_state(entry.id) {
                    None => 0,
                    Some(CameoRequestState::Started) => 1,
                    Some(CameoRequestState::Held) => 2,
                })
                .collect()
        })
    }

    pub(crate) fn restore_requests(&mut self, states: [Vec<u8>; 4], now: i32) {
        self.requests.clear();
        for (strip, states) in self.strips.iter().zip(states) {
            for (entry, state) in strip.iter().zip(states) {
                let state = match state {
                    0 => continue,
                    1 => CameoRequestState::Started,
                    2 => CameoRequestState::Held,
                    _ => unreachable!("saved request states validated before commit"),
                };
                self.requests.insert(
                    entry.id,
                    CameoRequest {
                        state,
                        progress: StageClass::constructed(now),
                    },
                );
            }
        }
    }

    pub(crate) fn from_retained(strips: [Vec<Cameo>; 4], scroll_rows: [usize; 4]) -> Self {
        Self {
            strips,
            scroll_rows,
            ..Self::default()
        }
    }

    pub(crate) fn set_frame(&mut self, frame: i32) {
        self.frame = frame;
    }

    pub(crate) fn redraw_requested(&self, frame: i32) -> bool {
        self.redraw_until > frame
    }

    pub(crate) fn selectable_tab(&self, index: i32) -> Option<SidebarTab> {
        let tab = *SidebarTab::all().get(usize::try_from(index).ok()?)?;
        (!self.items(tab).is_empty()).then_some(tab)
    }

    pub(crate) fn flash_type_index(
        &mut self,
        tab: SidebarTab,
        type_index: i32,
        duration: i32,
        frame: i32,
        mut index_of: impl FnMut(CameoId) -> Option<i32>,
        ares: bool,
    ) {
        let deadline = frame.wrapping_add(duration);
        let strip = &self.strips[tab.tab_index()];
        if let Some(entry) = strip
            .iter()
            .take(flash_scan_limit(ares))
            .find(|entry| index_of(entry.id) == Some(type_index))
        {
            self.flash_deadlines.insert(entry.id, deadline);
        } else if !ares && type_index == 0 && strip.len() < flash_scan_limit(ares) {
            self.empty_flash_deadlines[tab.tab_index()].insert(strip.len(), deadline);
        }
        self.redraw_until = deadline.wrapping_add(1);
    }

    pub(crate) fn flash_darkened(&self, id: CameoId) -> bool {
        self.deadline_darkens(self.flash_deadlines.get(&id).copied().unwrap_or(0))
    }

    pub(crate) fn empty_slot_flash_darkened(&self, tab: SidebarTab, slot: usize) -> bool {
        self.deadline_darkens(
            self.empty_flash_deadlines[tab.tab_index()]
                .get(&slot)
                .copied()
                .unwrap_or(0),
        )
    }

    fn deadline_darkens(&self, deadline: i32) -> bool {
        deadline > self.frame && self.frame % 16 > 8
    }

    pub(crate) fn saved_flash(&self) -> ([Vec<i32>; 4], i32) {
        (
            std::array::from_fn(|index| {
                let mut deadlines: Vec<i32> = self.strips[index]
                    .iter()
                    .map(|entry| self.flash_deadlines.get(&entry.id).copied().unwrap_or(0))
                    .collect();
                for (&slot, &deadline) in &self.empty_flash_deadlines[index] {
                    deadlines.resize(slot, 0);
                    deadlines.push(deadline);
                }
                deadlines
            }),
            self.redraw_until,
        )
    }

    pub(crate) fn restore_flash(&mut self, deadlines: [Vec<i32>; 4], redraw_until: i32) {
        self.flash_deadlines.clear();
        for ((strip, empty), deadlines) in self
            .strips
            .iter()
            .zip(&mut self.empty_flash_deadlines)
            .zip(deadlines)
        {
            empty.clear();
            for (slot, deadline) in deadlines.into_iter().enumerate() {
                match strip.get(slot) {
                    Some(entry) => {
                        self.flash_deadlines.insert(entry.id, deadline);
                    }
                    None if deadline != 0 => {
                        empty.insert(slot, deadline);
                    }
                    None => {}
                }
            }
        }
        self.redraw_until = redraw_until;
    }

    #[cfg(test)]
    pub(crate) fn scroll_rows(&self) -> [usize; 4] {
        self.scroll_rows
    }

    pub(crate) fn scroll_row(&self, tab: SidebarTab) -> usize {
        self.scroll_rows[tab.tab_index()]
    }

    pub(crate) fn set_scroll_row(&mut self, tab: SidebarTab, row: usize) {
        self.scroll_rows[tab.tab_index()] = row;
    }

    pub(crate) fn queue_scroll(
        &mut self,
        tab: SidebarTab,
        down: bool,
        visible_rows: usize,
        rows: usize,
    ) -> bool {
        let index = tab.tab_index();
        let top = self.scroll_rows[index];
        let (shown, per_row, len) = self.scroll_span(index, visible_rows);
        let rows = if self.observer_entries.is_some() {
            1
        } else {
            rows as i32
        };
        if down && (top + shown) * per_row < len {
            self.pending_scroll[index] += rows;
        } else if !down && top != 0 {
            self.pending_scroll[index] -= rows;
        } else {
            return false;
        }
        true
    }

    pub(crate) fn step_pending_scroll(&mut self, visible_rows: usize) {
        for index in 0..self.strips.len() {
            let (shown, per_row, len) = self.scroll_span(index, visible_rows);
            let (top, pending) = (
                &mut self.scroll_rows[index],
                &mut self.pending_scroll[index],
            );
            if *pending == 0 {
                continue;
            }
            if shown * per_row >= len {
                *pending = 0;
            } else if *pending < 0 {
                if *top == 0 {
                    *pending = 0;
                } else {
                    *pending += 1;
                    *top -= 1;
                }
            } else if (*top + shown) * per_row < len {
                *pending -= 1;
                *top += 1;
            } else {
                *pending = 0;
            }
        }
    }

    fn scroll_span(&self, index: usize, visible_rows: usize) -> (usize, usize, usize) {
        match self.observer_entries {
            Some(houses) => (visible_rows / 2, 1, houses),
            None => (visible_rows, self.columns.0, self.strips[index].len()),
        }
    }

    pub(crate) fn set_observer_entries(&mut self, houses: Option<usize>) {
        self.observer_entries = houses;
    }

    pub(crate) fn set_columns(&mut self, columns: StripColumns) {
        self.columns = columns;
    }

    pub(crate) fn has_pending_scroll(&self) -> bool {
        self.pending_scroll.iter().any(|rows| *rows != 0)
    }

    pub(crate) fn saved_identities(&self) -> [Vec<CameoId>; 4] {
        std::array::from_fn(|index| self.strips[index].iter().map(|entry| entry.id).collect())
    }

    pub(crate) fn items(&self, tab: SidebarTab) -> &[Cameo] {
        &self.strips[tab.tab_index()]
    }

    pub(crate) fn refresh_keys(&mut self, candidates: &[Cameo]) {
        let current: LookupMap<_, _> = candidates.iter().map(|item| (item.id, item)).collect();
        for entry in self.strips.iter_mut().flatten() {
            if let Some(item) = current.get(&entry.id) {
                entry.clone_from(item);
            }
        }
    }

    pub(crate) fn insert(&mut self, candidate: &Cameo, ares: bool) -> bool {
        let strip = &mut self.strips[candidate.tab.tab_index()];
        if strip_rejects_entry(strip.len(), ares)
            || strip.iter().any(|entry| entry.id == candidate.id)
        {
            return false;
        }

        let at = if ares {
            cameo_lower_bound(strip.as_slice(), |entry| {
                entry.key.inserts_before(&candidate.key)
            })
        } else {
            strip
                .iter()
                .position(|entry| candidate.key.inserts_before(&entry.key))
                .unwrap_or(strip.len())
        };
        let old_count = strip.len();
        strip.insert(at, candidate.clone());
        self.empty_flash_deadlines[candidate.tab.tab_index()].remove(&old_count);
        true
    }

    pub(crate) fn retain(
        &mut self,
        visible_rows: usize,
        mut keep: impl FnMut(CameoId) -> bool,
        ares: bool,
    ) {
        let columns = self.columns.0;
        let visible_slots = visible_rows * columns;
        for (strip, row) in self.strips.iter_mut().zip(&mut self.scroll_rows) {
            let old_count = strip.len();
            let top = if ares {
                strip.get(*row * columns).map(|entry| entry.key.clone())
            } else {
                None
            };
            let start = *row * columns;
            let mut old_index = 0;
            let mut new_index = 0;
            let mut first_visible = None;
            strip.retain(|entry| {
                let retained = keep(entry.id);
                if retained {
                    if first_visible.is_none()
                        && old_index >= start
                        && old_index - start < visible_slots
                    {
                        first_visible = Some((old_index - start, new_index));
                    }
                    new_index += 1;
                }
                old_index += 1;
                retained
            });
            if strip.len() != old_count {
                if ares {
                    let last = strip.len().saturating_sub(visible_slots) / columns;
                    *row = match &top {
                        Some(top) => {
                            cameo_lower_bound(strip.as_slice(), |entry| {
                                entry.key.inserts_before(top)
                            }) / columns
                        }
                        None => *row,
                    }
                    .min(last);
                } else {
                    *row = first_visible.map_or(0, |(snapshot_index, retained_index)| {
                        let columns = columns as i64;
                        let shifted =
                            *row as i64 - (snapshot_index as i64 - retained_index as i64) / columns;
                        let last = (strip.len() as i64 - visible_slots as i64) / columns;
                        shifted.min(last).max(0) as usize
                    });
                }
            }
        }
        self.flash_deadlines
            .retain(|id, _| self.strips.iter().flatten().any(|entry| entry.id == *id));
        self.requests
            .retain(|id, _| self.strips.iter().flatten().any(|entry| entry.id == *id));
    }

    pub(crate) fn reconcile(
        &mut self,
        candidates: &[Cameo],
        visible_rows: usize,
        recalculate_builds: bool,
        additions: &[InternedId],
        ares: bool,
    ) -> CameoReconcile {
        self.refresh_keys(candidates);
        let mut build_entered = [false; 4];
        let mut build_inserted = false;
        let empty_before_builds = self.sidebar_empty();
        let mut active_tab_destination = None;
        for candidate in additions.iter().filter_map(|id| {
            recalculate_builds
                .then(|| {
                    candidates
                        .iter()
                        .find(|item| item.id == CameoId::Object(*id))
                })
                .flatten()
        }) {
            let accepted = self.insert(candidate, ares);
            build_entered[candidate.tab.tab_index()] |= accepted;
            build_inserted |= accepted;
            if empty_before_builds && accepted && active_tab_destination.is_none() {

                active_tab_destination = Some(candidate.tab);
            }
        }
        let counted: [usize; 4] = std::array::from_fn(|index| self.strips[index].len());
        let available: LookupSet<_> = candidates
            .iter()
            .filter(|item| item.available)
            .map(|item| item.id)
            .collect();

        self.retain(
            visible_rows,
            |id| {
                (!recalculate_builds && matches!(id, CameoId::Object(_))) || available.contains(&id)
            },
            ares,
        );
        let emptied =
            std::array::from_fn(|index| counted[index] > 0 && self.strips[index].is_empty());
        if emptied.iter().any(|was_emptied| *was_emptied)
            && let Some(first) = self.first_populated_tab()
        {

            active_tab_destination = Some(first);
        }
        let empty_before_supers = self.sidebar_empty();
        let mut super_entered = [false; 4];
        let mut super_inserted = false;
        for candidate in candidates
            .iter()
            .filter(|item| item.available && matches!(item.id, CameoId::SuperWeapon(_)))
        {
            let accepted = self.insert(candidate, ares);
            super_entered[candidate.tab.tab_index()] |= accepted;
            if empty_before_supers && accepted && !super_inserted {

                active_tab_destination = Some(candidate.tab);
            }
            super_inserted |= accepted;
        }
        CameoReconcile {
            build_inserted,
            transitions: CameoTransitions {
                initialized_tab_disabled: None,
                build_entered,
                emptied,
                super_entered,
                active_tab_destination,
            },
        }
    }

    fn sidebar_empty(&self) -> bool {
        self.strips.iter().all(|strip| strip.is_empty())
    }

    pub(crate) fn first_populated_tab(&self) -> Option<SidebarTab> {
        SidebarTab::all()
            .into_iter()
            .find(|tab| !self.items(*tab).is_empty())
    }

    #[cfg(test)]
    pub(crate) fn layout_fixture(
        options: &[crate::sim::production::BuildOption],
        ready: &[crate::sim::production::ReadyBuildingView],
        supers: &[crate::sim::superweapon::SuperWeaponView],
    ) -> Self {
        let mut result = Self::default();
        result.strips[SidebarTab::Defense.tab_index()].extend(supers.iter().map(|item| Cameo {
            id: CameoId::SuperWeapon(item.type_id),
            tab: SidebarTab::Defense,
            available: true,
            key: CameoKey::SuperWeapon {
                recharge_frames: 0,
                name: item.display_name.clone(),
            },
        }));
        for (id, category, name, cost) in options
            .iter()
            .filter(|item| item.visible_in_sidebar())
            .map(|item| (item.type_id, item.queue_category, "", item.cost))
            .chain(ready.iter().map(|item| {
                (
                    item.type_id,
                    item.queue_category,
                    item.display_name.as_str(),
                    0,
                )
            }))
        {
            let strip = &mut result.strips[SidebarTab::for_category(category).tab_index()];
            if !strip.iter().any(|entry| entry.id == CameoId::Object(id)) {
                strip.push(Cameo {
                    id: CameoId::Object(id),
                    tab: SidebarTab::for_category(category),
                    available: true,
                    key: CameoKey::Techno {
                        own_side: true,
                        considered_aircraft: false,
                        naval: false,
                        tech_level: 0,
                        cost,
                        name: name.to_owned(),
                    },
                });
            }
        }
        result
    }
}
