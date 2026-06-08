use std::collections::BTreeMap;
use std::sync::Arc;

use super::VisionConfig;
use crate::map::houses::HouseAllianceMap;
use crate::sim::intern::{InternedId, StringInterner};

#[derive(Clone, Debug, Default)]
pub(crate) struct RevealViewers {

    pass_clients: Option<Arc<[InternedId]>>,

    names: usize,

    clients: Arc<[InternedId]>,
    direct: BTreeMap<(InternedId, bool), Arc<[InternedId]>>,
    allied: BTreeMap<InternedId, Arc<[InternedId]>>,
}

impl RevealViewers {

    pub(crate) fn begin(&mut self, clients: Arc<[InternedId]>) {
        debug_assert!(self.pass_clients.is_none(), "one pass remembers at a time");
        self.forget();
        self.pass_clients = Some(clients);
    }

    pub(crate) fn end(&mut self) {
        self.forget();
        self.pass_clients = None;
    }

    pub(crate) fn pass_clients(&self) -> Option<Arc<[InternedId]>> {
        self.pass_clients.clone()
    }

    pub(crate) fn forget(&mut self) {
        self.direct.clear();
        self.allied.clear();
    }

    pub(crate) fn direct(
        &mut self,
        alliances: &HouseAllianceMap,
        owner: InternedId,
        config: &VisionConfig,
        interner: &StringInterner,
        clients: &[InternedId],
    ) -> Arc<[InternedId]> {
        let fresh =
            || super::direct_reveal_viewers(alliances, owner, config, interner, clients).into();
        if !self.current(interner, clients) {
            return fresh();
        }
        let answer = Arc::clone(
            self.direct
                .entry((owner, config.ally_reveal))
                .or_insert_with(fresh),
        );
        debug_assert_eq!(
            answer,
            fresh(),
            "{owner:?}'s remembered viewers are current"
        );
        answer
    }

    pub(crate) fn allied(
        &mut self,
        alliances: &HouseAllianceMap,
        owner: InternedId,
        interner: &StringInterner,
        clients: &[InternedId],
    ) -> Arc<[InternedId]> {
        let fresh = || super::allied_viewers(alliances, owner, interner, clients).into();
        if !self.current(interner, clients) {
            return fresh();
        }
        let answer = Arc::clone(self.allied.entry(owner).or_insert_with(fresh));
        debug_assert_eq!(answer, fresh(), "{owner:?}'s remembered allies are current");
        answer
    }

    fn current(&mut self, interner: &StringInterner, clients: &[InternedId]) -> bool {
        if self.pass_clients.is_none() {
            return false;
        }
        if interner.len() != self.names || *self.clients != *clients {
            self.forget();
            self.names = interner.len();
            self.clients = clients.into();
        }
        true
    }
}
