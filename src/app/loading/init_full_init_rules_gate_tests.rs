use super::*;

#[test]
fn generated_rules_are_read_before_generation_and_carried_once_through_failure() {

    crate::test_fixture::on_game_stack(generated_rules_read_before_generation_and_carried);
}

fn generated_rules_read_before_generation_and_carried() {
    use crate::app::match_runtime::session::SessionMode;
    use crate::map::source::test_support::TestDirectory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::powerups::POWERUP_MONEY;
    use crate::rules::process_owner::NativeRulesProcessOwner;
    use std::sync::Arc;

    struct Progress {
        fail: bool,
    }
    impl crate::app::loading::pump::LoadingProgressSink for Progress {
        fn milestone(&mut self, _: u32) -> anyhow::Result<()> {
            anyhow::ensure!(!self.fail, "stop after generated-map preparation");
            Ok(())
        }
    }
    let directory = TestDirectory::new("rmg-early-rules");
    directory.write(
        "temperatmd.ini",
        b"[General]\nClearTile=0\n[TileSet0000]\nFileName=clear\nTilesInSet=1\n",
    );
    directory.write("isotem.pal", &[0; 768]);
    directory.write("unittem.pal", &[0; 768]);
    let Some((_, retail)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    directory.write("aimd.ini", retail.get_ref("AIMD.INI").unwrap());
    directory.write(
        "mode.ini",
        b"[Animations]\n0=MODE\n[Powerups]\nMoney=7,MODE,yes,125\n[Clear]\nWheel=0%\n",
    );
    directory.write(
        "TMCJ4F.INI",
        b"[Animations]\n0=TAIL\n[Powerups]\nMoney=9,TAIL,yes,250\n[Clear]\nWheel=100%\n",
    );
    let options = crate::map::rmg::RmgOptions {
        map_type: 0,
        resources: 0,
        vegetation: 0,
        seed: 4242,
        ..Default::default()
    };
    directory.write("early.sed", &options.to_sed_bytes(false));
    let seed_path = directory.path().join("early.sed");
    let root = IniFile::from_str("[Countries]\n0=C]\n[Animations]\n0=BASE\n[Clear]\nWheel=25%\n");
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        root,
        None,
        IniFile::empty(),
        Arc::default(),
        Arc::default(),
    )
    .unwrap();
    let mut assets = AssetManager::from_loose_root_for_test(directory.path());
    let initial = load_map_initial_with_assets(
        directory.path().to_owned(),
        &mut assets,
        Some(&mut owner),
        None,
        Some(seed_path.to_str().unwrap()),
        Some("mode.ini"),
        SessionMode::Skirmish,
        crate::rules::retail_sources::AiFile::GameFolder,
        true,
        None,
        &mut Progress { fail: false },
    )
    .unwrap();
    assert!(initial.has_generated_rules());
    assert_eq!(
        initial
            .map_data
            .ini
            .section("C]")
            .unwrap()
            .read_int("TechLevel", -1),
        0
    );
    assert_eq!(
        initial
            .map_data
            .ini
            .section("Basic")
            .unwrap()
            .read_name("Player", 32)
            .as_deref(),
        Some("C]")
    );
    let saved_hash = owner.saved_scenario_rules().unwrap().content_hash();
    let prepared = initial.generated_rules.unwrap();
    assert_eq!(prepared.native.rules().powerups.weights[POWERUP_MONEY], 9);
    assert_eq!(
        prepared.native.rules().anim_type_name_by_index(2),
        Some("TAIL")
    );
    assert_eq!(
        prepared.rules_at_ai_read.as_ref().unwrap().powerups.weights[POWERUP_MONEY],
        7,
        "AI reads before TMCJ4F"
    );
    let (rules, ..) = prepared.into_parts();
    assert_eq!(rules.powerups.weights[POWERUP_MONEY], 9);
    assert_eq!(
        owner.saved_scenario_rules().unwrap().content_hash(),
        saved_hash,
        "consuming the carried result does not replay Process"
    );

    directory.write("TMCJ4F.INI", b"[Powerups]\nMoney=11,MODE,no,333\n");
    let mut assets = AssetManager::from_loose_root_for_test(directory.path());
    assert!(
        load_map_initial_with_assets(
            directory.path().to_owned(),
            &mut assets,
            Some(&mut owner),
            None,
            Some(seed_path.to_str().unwrap()),
            Some("mode.ini"),
            SessionMode::Skirmish,
            crate::rules::retail_sources::AiFile::GameFolder,
            true,
            None,
            &mut Progress { fail: true },
        )
        .is_err()
    );
    assert_eq!(
        owner.saved_scenario_rules().unwrap().powerups().weights[POWERUP_MONEY],
        11
    );
}

fn rules_owner() -> crate::rules::process_owner::NativeRulesProcessOwner {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::process_owner::NativeRulesProcessOwner;
    use std::sync::Arc;

    NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::from_str("[InfantryTypes]\n0=E1\n[E1]\nStrength=100\nTechLevel=1\n"),
        None,
        IniFile::empty(),
        Arc::default(),
        Arc::default(),
    )
    .unwrap()
}

fn color_add(rules: &crate::rules::ruleset::RuleSet) -> [[u8; 3]; 2] {
    [
        rules.color_add.entries()[0].rgb,
        rules.color_add.entries()[1].rgb,
    ]
}
