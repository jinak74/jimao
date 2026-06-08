use std::collections::BTreeSet;

use crate::rules::ares_switch::KeyReads;
use crate::util::kratos_launch::KratosSetting;

pub(crate) fn kratos_read<T>(read: impl FnOnce() -> T) -> T {
    let _kratos = crate::rules::ares_switch::kratos_reads();
    read()
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct KratosInputs {

    keys: BTreeSet<(String, String)>,

    #[serde(default)]
    setting: KratosSetting,
}

impl KratosInputs {
    pub(crate) fn from_passes(reads: &KeyReads, setting: KratosSetting) -> Self {
        Self {
            keys: reads
                .kratos_only()
                .map(|(section, key)| (section.to_owned(), key.to_owned()))
                .collect(),
            setting,
        }
    }

    pub(crate) fn decide(&self, projection: &KeyReads) -> bool {
        let key = || {
            self.keys
                .iter()
                .map(|(section, key)| (section.as_str(), key.as_str()))
                .chain(projection.kratos_only())
                .min()
        };
        match self.setting {
            KratosSetting::On => {
                log::info!("Kratos plays in this game: the Kratos setting is On");
                true
            }
            KratosSetting::Off => {
                if let Some((section, key)) = key() {
                    log::info!(
                        "Kratos stays off in this game, as the Kratos setting Off says: \
                         [{section}] {key} is a Kratos key"
                    );
                }
                false
            }
            KratosSetting::Auto => match key() {
                Some((section, key)) => {
                    log::info!("Kratos plays in this game: [{section}] {key} is a Kratos key");
                    true
                }
                None => false,
            },
        }
    }
}
