use std::collections::{BTreeMap, BTreeSet};

use super::{FogState, GapGeneratorSource, InternedId, SightAdmission, SightSource};

#[derive(Debug, Clone, Default)]
pub(super) struct MapJournal {

    maps: BTreeMap<InternedId, (bool, Option<BTreeSet<GapGeneratorSource>>)>,

    sight: BTreeMap<(u64, InternedId), SightCaches>,

    deposits: BTreeMap<(u64, InternedId), Option<(bool, i32)>>,

    shared: bool,
}

type SightCaches = (
    Option<SightSource>,
    Option<SightAdmission>,
    Option<SightAdmission>,
);

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct JournalOutcome {

    pub(crate) written: BTreeSet<InternedId>,

    pub(crate) changed: BTreeSet<InternedId>,

    pub(crate) shared: bool,
}

impl FogState {

    pub(crate) fn journal(&mut self) {
        assert!(self.journal.is_none(), "fog journals do not nest");
        self.journal = Some(Box::default());
        self.by_owner.journal();
    }

    pub(crate) fn journaling(&self) -> bool {
        self.journal.is_some()
    }

    pub(crate) fn end_journal(
        &mut self,
        deposit: impl Fn(u64, InternedId) -> Option<(bool, i32)>,
    ) -> JournalOutcome {
        let journal = self.journal.take().expect("journaling");
        let mut outcome = JournalOutcome {
            shared: journal.shared,
            ..JournalOutcome::default()
        };
        for (viewer, changed) in self.by_owner.end_journal() {
            outcome.written.insert(viewer);
            if changed {
                outcome.changed.insert(viewer);
            }
        }
        for (viewer, before) in journal.maps {
            outcome.written.insert(viewer);
            if before != self.map_state(viewer) {
                outcome.changed.insert(viewer);
            }
        }
        for ((id, viewer), before) in journal.sight {
            outcome.written.insert(viewer);
            if before != self.sight_caches(id, viewer) {
                outcome.changed.insert(viewer);
            }
        }
        for ((id, viewer), before) in journal.deposits {
            outcome.written.insert(viewer);
            if before != deposit(id, viewer) {
                outcome.changed.insert(viewer);
            }
        }
        outcome
    }

    pub(super) fn note_map(&mut self, viewer: InternedId) {
        if self
            .journal
            .as_ref()
            .is_some_and(|journal| !journal.maps.contains_key(&viewer))
        {
            let before = self.map_state(viewer);
            if let Some(journal) = &mut self.journal {
                journal.maps.insert(viewer, before);
            }
        }
    }

    pub(super) fn note_sight(&mut self, id: u64, viewer: InternedId) {
        if self
            .journal
            .as_ref()
            .is_some_and(|journal| !journal.sight.contains_key(&(id, viewer)))
        {
            let before = self.sight_caches(id, viewer);
            if let Some(journal) = &mut self.journal {
                journal.sight.insert((id, viewer), before);
            }
        }
    }

    pub(crate) fn note_gap_deposit(
        &mut self,
        id: u64,
        viewer: InternedId,
        before: Option<(bool, i32)>,
    ) {
        if let Some(journal) = &mut self.journal {
            journal.deposits.entry((id, viewer)).or_insert(before);
        }
    }

    pub(crate) fn note_shared_write(&mut self) {
        if let Some(journal) = &mut self.journal {
            journal.shared = true;
        }
    }

    fn map_state(&self, viewer: InternedId) -> (bool, Option<BTreeSet<GapGeneratorSource>>) {
        (
            self.whole_map_revealed_owners.contains(&viewer),
            self.gap_sources.get(&viewer).cloned(),
        )
    }

    fn sight_caches(&self, id: u64, viewer: InternedId) -> SightCaches {
        let key = (id, viewer);
        (
            self.sight_sources.get(&key).copied(),
            self.sight_admissions.get(&key).cloned(),
            self.alternate_sight_admissions.get(&key).cloned(),
        )
    }
}
