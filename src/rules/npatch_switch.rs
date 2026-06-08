use std::collections::BTreeSet;

use crate::rules::ares_switch::KeyReads;
use crate::util::npatch_launch::NpatchSetting;

pub(crate) fn npatch_read<T>(read: impl FnOnce() -> T) -> T {
    let _npatch = crate::rules::ares_switch::npatch_reads();
    read()
}

fn decide_with_global(global: Option<bool>, inputs: &NPatchInputs, projection: &KeyReads) -> bool {
    match global {
        Some(true) => {
            log::info!("NPatch plays in this game: [General] NPatch=yes");
            true
        }
        Some(false) => {
            log::info!("NPatch stays off for this game: [General] NPatch=no");
            false
        }
        None => inputs.decide_keys(projection),
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct NPatchInputs {

    keys: BTreeSet<(String, String)>,

    #[serde(default)]
    setting: NpatchSetting,
}

impl NPatchInputs {
    pub(crate) fn from_passes(reads: &KeyReads, setting: NpatchSetting) -> Self {
        Self {
            keys: reads
                .npatch_only()
                .map(|(section, key)| (section.to_owned(), key.to_owned()))
                .collect(),
            setting,
        }
    }

    pub(crate) fn decide(&self, global: Option<bool>, projection: &KeyReads) -> bool {
        match self.setting {
            NpatchSetting::On => {
                log::info!("NPatch plays in this game: the NPatch setting is On");
                true
            }
            NpatchSetting::Off => {
                if let Some((section, key)) = self.key(projection) {
                    log::info!(
                        "NPatch stays off in this game, as the NPatch setting Off says: \
                         [{section}] {key} is an NPatch key"
                    );
                }
                false
            }
            NpatchSetting::Auto => decide_with_global(global, self, projection),
        }
    }

    pub(crate) fn fixes(&self, global: Option<bool>) -> bool {
        match self.setting {
            NpatchSetting::On => true,
            NpatchSetting::Off => false,
            NpatchSetting::Auto => global == Some(true),
        }
    }

    fn key<'a>(&'a self, projection: &'a KeyReads) -> Option<(&'a str, &'a str)> {
        self.keys
            .iter()
            .map(|(section, key)| (section.as_str(), key.as_str()))
            .chain(projection.npatch_only())
            .min()
    }

    fn decide_keys(&self, projection: &KeyReads) -> bool {
        match self.key(projection) {
            Some((section, key)) => {
                log::info!("NPatch plays in this game: [{section}] {key} is an NPatch key");
                true
            }
            None => false,
        }
    }
}
