use crate::rules::ares_switch::KeyReads;

pub(crate) fn phobos_read<T>(read: impl FnOnce() -> T) -> T {
    let _phobos = crate::rules::ares_switch::phobos_reads();
    read()
}

pub(super) fn decide(projection: &KeyReads) -> bool {
    let key = projection.phobos_only().min();
    if let Some((section, key)) = key {
        log::info!("Phobos plays in this game: [{section}] {key} is a Phobos key");
    }
    crate::rules::PHOBOS_ENABLED || key.is_some()
}
