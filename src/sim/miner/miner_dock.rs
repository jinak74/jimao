use crate::sim::entity_store::EntityStore;

pub(crate) fn has_contact(entities: &EntityStore, refinery_sid: u64, miner_sid: u64) -> bool {
    entities
        .get(refinery_sid)
        .is_some_and(|refinery| refinery.seldom.radio_contacts.contains(miner_sid))
}

pub(crate) mod test_support {
    use super::*;

    pub(crate) fn has_entered(entities: &EntityStore, refinery_sid: u64, miner_sid: u64) -> bool {
        entities
            .get(miner_sid)
            .is_some_and(|miner| miner.seldom.tether.partner() == Some(refinery_sid))
    }

    pub(crate) fn dock_test_is_occupied(entities: &EntityStore, refinery_sid: u64) -> bool {
        entities
            .get(refinery_sid)
            .is_some_and(|refinery| !refinery.seldom.radio_contacts.is_empty())
    }
}
