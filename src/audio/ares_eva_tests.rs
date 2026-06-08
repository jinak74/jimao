use super::*;
use crate::rules::ini_parser::IniFile;
use crate::rules::process_owner::{NativeRulesProcessOwner, NativeScenarioRulesPrefix};
use crate::rules::ruleset::RuleSet;
use crate::rules::sound_ini::SoundRegistry;
use std::sync::Arc;

fn rules(tag: &str, eva: Arc<EvaRegistry>) -> RuleSet {
    let root = IniFile::from_str(&format!(
        "[Sides]\nGDI=ONE\nNod=TWO\nThirdSide=THREE\nSyntheticSide=FOUR\n\
         [SyntheticSide]\nEVA.Tag={tag}\n",
    ));
    let mut process = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        Arc::new(SoundRegistry::from_ini(&IniFile::empty())),
        eva,
    )
    .unwrap();
    process
        .load_scenario(
            NativeScenarioRulesPrefix::NonCampaign(None),
            &IniFile::empty(),
        )
        .unwrap()
        .into_parts()
        .0
}
