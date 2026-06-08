use std::collections::BTreeMap;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceDecision {

    pub owner: u64,

    pub sound_id: String,
}

#[derive(Debug, Default)]
pub struct VoiceQueue {

    pending: BTreeMap<u64, String>,

    playing: BTreeMap<u64, String>,
}

impl VoiceQueue {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn queue(&mut self, owner: u64, sound_id: &str) {
        if sound_id.is_empty() {
            return;
        }
        self.pending.insert(owner, sound_id.to_string());
    }

    pub fn pending_owners(&self) -> impl Iterator<Item = u64> + '_ {
        self.pending.keys().copied()
    }

    pub fn visit(&mut self, owner: u64, handle_live: bool) -> Option<VoiceDecision> {
        let pending = self.pending.get(&owner)?;
        if handle_live {
            if self.playing.get(&owner) == Some(pending) {
                self.pending.remove(&owner);
            }
            return None;
        }
        let sound_id = self.pending.remove(&owner).expect("pending owner remains");

        self.playing.insert(owner, sound_id.clone());
        Some(VoiceDecision { owner, sound_id })
    }

    pub fn forget(&mut self, owner: u64) {
        self.pending.remove(&owner);
        self.playing.remove(&owner);
    }

    pub fn move_owner(&mut self, from: u64, to: u64) {
        for slots in [&mut self.pending, &mut self.playing] {
            match slots.remove(&from) {
                Some(sound_id) => slots.insert(to, sound_id),
                None => slots.remove(&to),
            };
        }
    }

    pub fn pending_for(&self, owner: u64) -> Option<&str> {
        self.pending.get(&owner).map(String::as_str)
    }

    pub fn playing_for(&self, owner: u64) -> Option<&str> {
        self.playing.get(&owner).map(String::as_str)
    }
}

#[cfg(all(test, tests_audio))]
mod tests {
    use super::*;

    #[test]
    fn a_free_handle_plays_and_clears_the_pending_slot() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "GIMove");
        assert_eq!(queue.pending_for(7), Some("GIMove"));

        let decision = queue.visit(7, false);
        assert_eq!(
            decision,
            Some(VoiceDecision {
                owner: 7,
                sound_id: "GIMove".to_string()
            })
        );
        assert_eq!(queue.pending_for(7), None, "0x006F9F07 clears the latch");
    }

    #[test]
    fn a_moved_voice_overwrites_the_new_owner_and_empties_the_old() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "MCVSelect");
        assert!(queue.visit(7, false).is_some());
        queue.queue(7, "MCVMove");
        queue.queue(9, "Stale");

        queue.move_owner(7, 9);
        assert_eq!(queue.playing_for(9), Some("MCVSelect"));
        assert_eq!(queue.pending_for(9), Some("MCVMove"));
        assert_eq!((queue.pending_for(7), queue.playing_for(7)), (None, None));

        queue.move_owner(7, 9);
        assert_eq!((queue.pending_for(9), queue.playing_for(9)), (None, None));
    }

    #[test]
    fn the_same_line_while_it_is_still_playing_is_dropped_not_restarted() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "GIMove");
        assert!(queue.visit(7, false).is_some());

        queue.queue(7, "GIMove");
        let decision = queue.visit(7, true);
        assert!(
            decision.is_none(),
            "0x006F9F03 same-index path must not start the line again"
        );
        assert_eq!(queue.pending_for(7), None, "and it clears the latch");
        assert_eq!(queue.playing_for(7), Some("GIMove"));
    }

    #[test]
    fn a_different_line_waits_for_the_live_one_instead_of_cutting_it() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "GISelect");
        assert!(queue.visit(7, false).is_some());

        queue.queue(7, "GIMove");

        assert!(queue.visit(7, true).is_none());
        assert_eq!(
            queue.pending_for(7),
            Some("GIMove"),
            "0x006F9F05 leaves the latch set so the next pass retries"
        );

        let decision = queue.visit(7, false);
        assert_eq!(
            decision,
            Some(VoiceDecision {
                owner: 7,
                sound_id: "GIMove".to_string()
            })
        );
        assert_eq!(queue.playing_for(7), Some("GIMove"));
    }

    #[test]
    fn a_second_latch_before_the_drain_replaces_the_first() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "GISelect");
        queue.queue(7, "GIMove");
        assert_eq!(queue.pending_for(7), Some("GIMove"));
        let decision = queue.visit(7, false).expect("reached pending owner");
        assert_eq!(decision.sound_id, "GIMove");
    }

    #[test]
    fn an_empty_id_is_the_native_minus_one_slot_and_latches_nothing() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "");
        assert_eq!(queue.pending_for(7), None);
        assert!(queue.visit(7, false).is_none());
    }

    #[test]
    fn no_visit_keeps_pending_and_other_visits_do_not_drain_it() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "GIMove");
        queue.queue(9, "GISelect");

        assert_eq!(queue.pending_owners().collect::<Vec<_>>(), vec![7, 9]);
        assert!(queue.visit(42, false).is_none());
        assert!(queue.visit(9, false).is_some());
        assert_eq!(queue.pending_owners().collect::<Vec<_>>(), vec![7]);
        assert_eq!(queue.pending_for(7), Some("GIMove"));
        assert_eq!(queue.playing_for(7), None);
    }

    #[test]
    fn forget_drops_both_halves() {
        let mut queue = VoiceQueue::new();
        queue.queue(7, "GIMove");
        queue.visit(7, false);
        queue.queue(7, "GISelect");
        queue.forget(7);
        assert_eq!(queue.pending_for(7), None);
        assert_eq!(queue.playing_for(7), None);
    }
}
