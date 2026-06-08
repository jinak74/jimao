use super::*;
use crate::map::map_file::MapFile;
use crate::rules::process_owner::NativeScenarioRulesPrefix;
use crate::rules::ruleset::RuleSet;
use crate::sim::scenario_session::{ScenarioLightingProfile, ScenarioLightingState};
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::timer::CdTimer;
use crate::sim::world::intern_rule_type_ids;
use crate::sim::world::tick_scenario_lighting_transition;
use serde_json::{Value, json};

fn run(sim: &mut Simulation, rules: &RuleSet, entry: crate::map::actions::ActionEntry) -> bool {
    let action = RuntimeDefinitions::default().resolve_action(entry, None, None, None);
    sim.apply_live_trigger_action(
        &action,
        TriggerActionContext {
            live_index: None,
            incoming_house: None,
            input: TagEventInput::default(),
        },
        &mut Vec::new(),
        rules,
        None,
        &mut FrameEffects::default(),
    )
}

fn action(kind: i32, value: i32) -> crate::map::actions::ActionEntry {
    crate::map::actions::ActionEntry {
        kind,
        params: vec![
            "0".into(),
            value.to_string(),
            "0".into(),
            "0".into(),
            "0".into(),
            "0".into(),
            "A".into(),
        ],
        waypoint_index: Some(0),
    }
}

#[test]
fn ambient_rate_and_step_match_original_action_bits_and_due_logic_rung() {

    let controls: &[(i32, &str, i32, u64, i32, [i32; 2], bool)] = &[
        (71, "0", 0, 0x0000000000000000, 60, [20, 180], true),
        (71, "1", 1, 0x36a0000000000000, 60, [20, 180], true),
        (71, "10", 10, 0x36d4000000000000, 60, [20, 180], true),
        (
            71,
            "1036831949",
            1036831949,
            0x3fb99999a0000000,
            70,
            [20, 180],
            true,
        ),
        (
            71,
            "1045220557",
            1045220557,
            0x3fc99999a0000000,
            80,
            [20, 180],
            true,
        ),
        (
            71,
            "1050253722",
            1050253722,
            0x3fd3333340000000,
            90,
            [20, 180],
            true,
        ),
        (
            71,
            "-1110651699",
            -1110651699,
            0xbfb99999a0000000,
            50,
            [20, 180],
            true,
        ),
        (
            71,
            "1065353216",
            1065353216,
            0x3ff0000000000000,
            100,
            [20, 180],
            true,
        ),
        (
            71,
            "-2147483648",
            -2147483648,
            0x8000000000000000,
            60,
            [20, 180],
            true,
        ),
        (
            71,
            "1325400065",
            1325400065,
            0x41e0000020000000,
            100,
            [20, 180],
            true,
        ),
        (
            71,
            "2139095040",
            2139095040,
            0x7ff0000000000000,
            60,
            [20, 180],
            true,
        ),
        (
            71,
            "2143289344",
            2143289344,
            0x7ff8000000000000,
            60,
            [20, 180],
            true,
        ),
        (71, ".2", 0, 0x0000000000000000, 60, [20, 180], true),
        (
            71,
            "1036831949suffix",
            1036831949,
            0x3fb99999a0000000,
            70,
            [20, 180],
            true,
        ),
        (72, "0", 0, 0x0000000000000000, 60, [12, 8], false),
        (72, "1", 1, 0x36a0000000000000, 70, [20, 0], true),
        (72, "10", 10, 0x36d4000000000000, 70, [20, 0], true),
        (
            72,
            "1036831949",
            1036831949,
            0x3fb99999a0000000,
            70,
            [20, 90],
            true,
        ),
        (
            72,
            "1045220557",
            1045220557,
            0x3fc99999a0000000,
            70,
            [20, 180],
            true,
        ),
        (
            72,
            "1050253722",
            1050253722,
            0x3fd3333340000000,
            70,
            [20, 270],
            true,
        ),
        (
            72,
            "-1110651699",
            -1110651699,
            0xbfb99999a0000000,
            70,
            [20, -90],
            true,
        ),
        (
            72,
            "1065353216",
            1065353216,
            0x3ff0000000000000,
            70,
            [20, 900],
            true,
        ),
        (
            72,
            "-2147483648",
            -2147483648,
            0x8000000000000000,
            60,
            [12, 8],
            false,
        ),
        (
            72,
            "1325400065",
            1325400065,
            0x41e0000020000000,
            70,
            [20, 230400],
            true,
        ),
        (
            72,
            "2139095040",
            2139095040,
            0x7ff0000000000000,
            70,
            [20, 0],
            true,
        ),
        (
            72,
            "2143289344",
            2143289344,
            0x7ff8000000000000,
            60,
            [12, 8],
            false,
        ),
        (72, ".2", 0, 0x0000000000000000, 60, [12, 8], false),
        (
            72,
            "1036831949suffix",
            1036831949,
            0x3fb99999a0000000,
            70,
            [20, 90],
            true,
        ),
    ];
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::empty()).unwrap();
    for &(kind, operand, value, stored, current, timer, relight) in controls {
        let mut sim = Simulation::with_seed(0);
        sim.session.lighting_mut().set_current_ambient_for_test(60);
        sim.session.lighting_mut().set_target_ambient_for_test(100);
        sim.session
            .lighting_mut()
            .set_transition_timer_for_test(CdTimer::started(12, 8));
        let rng = (
            sim.main_rng.native_state_hex(),
            sim.scenario_rng.native_state_hex(),
            sim.mapgen_rng.native_state_hex(),
        );
        let parsed =
            crate::map::actions::parse_actions(&crate::rules::ini_parser::IniFile::from_str(
                &format!("[Actions]\nA=1,{kind},0,{operand},0,0,0,0,A\n"),
            ));
        let entry = parsed["A"].entries()[0].clone();
        assert_eq!(entry.literal_value(), Some(value));
        assert!(run(&mut sim, &rules, entry), "Action{kind}: {operand}");
        assert_eq!(sim.session.lighting().current_ambient(), 60);
        assert_eq!(
            *sim.session.lighting().transition_timer(),
            CdTimer::started(12, 8)
        );
        assert!(sim.lighting_sources.pending().is_empty());
        sim.session.set_binary_frame_for_test(20);
        tick_scenario_lighting_transition(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
            &mut sim.trigger_runtime,
            &rules,
        );
        assert_eq!(
            sim.session.lighting().current_ambient(),
            current,
            "{kind}: {operand}"
        );
        assert_eq!(sim.session.lighting().target_ambient(), 100);
        assert_eq!(
            [
                sim.session.lighting().transition_timer().start_frame(),
                sim.session.lighting().transition_timer().duration()
            ],
            timer,
            "{kind}: {operand}"
        );
        assert_eq!(!sim.lighting_sources.pending().is_empty(), relight);
        let changed = sim.session.lighting_mut().retire_ambient_change_inputs();
        assert_eq!(changed[usize::from(kind == 71)].unwrap().bits(), stored);
        assert!(changed[usize::from(kind == 72)].is_none());
        assert_eq!(
            (
                sim.main_rng.native_state_hex(),
                sim.scenario_rng.native_state_hex(),
                sim.mapgen_rng.native_state_hex()
            ),
            rng
        );
    }
}

#[test]
fn ambient_action_values_survive_save_and_transfer_to_retained_rules_at_retirement() {
    use crate::rules::ini_parser::IniFile;
    use crate::rules::process_owner::NativeRulesProcessOwner;
    let mut owner = NativeRulesProcessOwner::from_cold_start_sources(
        IniFile::empty(),
        None,
        IniFile::empty(),
        std::sync::Arc::default(),
        Default::default(),
    )
    .unwrap();
    let rules = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap()
        .into_parts()
        .0;
    let mut sim = Simulation::with_seed(0);
    let initial_hash = sim.state_hash();
    assert!(run(&mut sim, &rules, action(71, 1045220557)));
    assert!(run(&mut sim, &rules, action(72, 1036831949)));
    let changed_hash = sim.state_hash();
    assert_ne!(changed_hash, initial_hash);
    let saved = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "Ambient", 0);
    let mut restored = crate::sim::snapshot::GameSnapshot::load(&saved)
        .unwrap()
        .sim;
    assert_eq!(restored.state_hash(), changed_hash);
    assert_eq!(
        restored.session.lighting().ambient_change_terms(&rules),
        (true, 90, 20)
    );
    let mut reversed = Simulation::with_seed(0);
    assert!(run(&mut reversed, &rules, action(72, 1036831949)));
    assert!(run(&mut reversed, &rules, action(71, 1045220557)));
    assert_eq!(
        reversed.state_hash(),
        changed_hash,
        "hash current values, not action order"
    );
    for sim in [&mut sim, &mut restored] {
        sim.session.lighting_mut().set_current_ambient_for_test(60);
        sim.session.lighting_mut().set_target_ambient_for_test(100);
        sim.session.set_binary_frame_for_test(20);
        tick_scenario_lighting_transition(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
            &mut sim.trigger_runtime,
            &rules,
        );
    }
    assert_eq!(restored.session.lighting(), sim.session.lighting());
    owner
        .consume_outgoing_scenario_rules(
            restored.retire_object_type_tech_levels(),
            restored
                .session
                .lighting_mut()
                .retire_ambient_change_inputs(),
            restored.retire_building_upgrade_art_names(),
            restored.retire_voxel_type_damage(),
        )
        .unwrap();
    assert_eq!(
        restored
            .session
            .lighting_mut()
            .retire_ambient_change_inputs(),
        [None; 2]
    );
    assert!(owner.saved_scenario_rules().is_none());
    let retained = owner
        .load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::empty())
        .unwrap()
        .into_parts()
        .0;
    assert_eq!(
        (
            retained.general.ambient_change_interval_frames,
            retained.general.ambient_change_step
        ),
        (90, 20)
    );

    let overridden = owner.load_scenario(NativeScenarioRulesPrefix::Campaign(None), &IniFile::from_str(
        "[General]\nAmbientChangeRate=9\n[AudioVisual]\nAmbientChangeStep=.3\nambientchangerate=9\n",
    )).unwrap().into_parts().0;
    assert_eq!(
        (
            overridden.general.ambient_change_interval_frames,
            overridden.general.ambient_change_step
        ),
        (90, 30)
    );
}

#[test]
fn ordered_timer_trigger_updates_live_ambient_inputs_before_the_next_fade() {
    let (mut sim, rules, overlays, _) = super::tests::event_ingress_fixture();
    super::tests::install_event_ingress_map(
        &mut sim,
        &rules,
        "[Triggers]\nAMBIENT=Country0,<none>,Ambient,0,1,1,1,0\n\
         [Events]\nAMBIENT=1,13,0,0\n\
         [Actions]\nAMBIENT=3,71,0,1045220557,0,0,0,0,A,72,0,1036831949,0,0,0,0,A,73,0,100,0,0,0,0,A\n\
         [Tags]\nAMBIENTTAG=0,Ambient,AMBIENT\n",
    );
    sim.session.lighting_mut().set_current_ambient_for_test(60);
    sim.session.lighting_mut().set_target_ambient_for_test(60);
    sim.session
        .lighting_mut()
        .set_transition_timer_for_test(CdTimer::started(12, 8));
    sim.session.set_binary_frame_for_test(20);
    sim.advance_triggers(&rules, Some(&overlays), &mut FrameEffects::default());
    assert_eq!(
        sim.trigger_runtime
            .action_trace
            .iter()
            .map(|entry| entry.0)
            .collect::<Vec<_>>(),
        [71, 72, 73]
    );
    assert_eq!(sim.session.lighting().current_ambient(), 60);
    assert_eq!(sim.session.lighting().target_ambient(), 100);
    assert_eq!(
        *sim.session.lighting().transition_timer(),
        CdTimer::started(12, 8)
    );
    tick_scenario_lighting_transition(
        &mut sim.session,
        &mut sim.lighting_sources,
        &sim.lightning_storm,
        &sim.psychic_dominator,
        &mut sim.trigger_runtime,
        &rules,
    );
    assert_eq!(sim.session.lighting().current_ambient(), 80);
    assert_eq!(
        *sim.session.lighting().transition_timer(),
        CdTimer::started(20, 90)
    );
}

#[test]
fn live_normal_rate_still_gates_nuke_fades_and_the_step_is_shared() {
    let rules = RuleSet::from_ini(&crate::rules::ini_parser::IniFile::empty()).unwrap();
    for (bits, enabled) in [
        (1036831949, true),
        (0, false),
        (-2147483648, false),
        (2143289344, false),
    ] {
        let mut sim = Simulation::with_seed(0);
        sim.session.lighting_mut().set_nuke_flash_for_test(1, 0, 10);
        sim.session.lighting_mut().set_current_ambient_for_test(60);
        sim.session.lighting_mut().set_target_ambient_for_test(100);
        assert!(run(&mut sim, &rules, action(71, 1045220557)));
        assert!(run(&mut sim, &rules, action(72, bits)));
        sim.session.set_binary_frame_for_test(20);
        tick_scenario_lighting_transition(
            &mut sim.session,
            &mut sim.lighting_sources,
            &sim.lightning_storm,
            &sim.psychic_dominator,
            &mut sim.trigger_runtime,
            &rules,
        );
        assert_eq!(
            sim.session.lighting().current_ambient(),
            if enabled { 80 } else { 60 }
        );
        if enabled {
            assert_eq!(
                sim.session.lighting().transition_timer().duration(),
                crate::map::lighting::NUKE_CHANGE_RATE_DEFAULT
            );
        }
    }
}
