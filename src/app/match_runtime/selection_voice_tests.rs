use super::selection_voice_event;
use crate::app::match_runtime::sound_dispatch;
use crate::audio::events::{GameSoundEvent, SoundEventQueue};
use crate::audio::voice_queue::VoiceQueue;
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::snapshot::GameSnapshot;
use crate::sim::world::Simulation;
use crate::util::save_codec;


#[test]
#[ignore = "slow; run when changing what it covers"]
fn pack_voice_destroyed_before_a_head_is_forgotten_by_the_production_consumer() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = crate::audio::sfx::SfxPlayer::new() else {
        eprintln!("pack-voice production consumer check needs an audio device");
        return;
    };
    player.set_volume(0.0);
    player
        .observe_pcm(crate::audio::sfx::PcmObservationConfig {
            sound_ids: vec!["SlaveMinerUnDeployVoice".into()],
            max_events: 1,
            max_samples_per_event: 1,
        })
        .unwrap();
    let mut process = crate::app::process_assets::ProcessAssets::new(
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        true,
    );
    process.initialize_sources_if_needed(&assets).unwrap();
    let playback = crate::app::presentation::building_anim::SoundPlaybackInputs {
        assets: &assets,
        catalog: process.audio_catalog().unwrap(),
        listener: crate::audio::sfx::SpatialListener {
            tactical_width: 640,
            tactical_height: 480,
            origin_x: 0.0,
            origin_y: 0.0,
            zoom: 1.0,
        },
    };
    let mut sim = simulation("YAREFN", EntityCategory::Structure, "Local", false);
    let mut events = SoundEventQueue::new();
    crate::sim::production::sell_stage_zero(
        &mut sim,
        &retail.rules,
        1,
        &mut crate::sim::world::FrameEffects::empty(),
    );
    let requests = sim.take_sound_events_for_test();
    sound_dispatch::dispatch_sim_sound_events(
        requests,
        sim.client_world(),
        &retail.rules,
        Some("Local"),
        &mut |_| false,
        &mut events,
        None,
    );
    playback.consume(
        &mut player,
        &events.drain(),
        Some(sim.client_world()),
        Some(retail.rules.sound_names()),
        Some("Local"),
    );
    assert!(player.pending_unit_voice_owners().contains(&1));

    sim.uninit_with_context(1, crate::sim::world::UninitContext::new(&retail.rules));
    assert!(player.pending_unit_voice_owners().contains(&1));
    sim.process_pending_delete_with(
        &retail.rules,
        &mut crate::sim::world::FrameEffects::empty(),
        1,
        true,
    );
    assert!(sim.entities().get(1).is_none());
    let destruction = sim.take_sound_events_for_test();
    sound_dispatch::dispatch_sim_sound_events(
        destruction,
        sim.client_world(),
        &retail.rules,
        Some("Local"),
        &mut |_| false,
        &mut events,
        None,
    );
    playback.consume(
        &mut player,
        &events.drain(),
        Some(sim.client_world()),
        Some(retail.rules.sound_names()),
        Some("Local"),
    );
    assert!(!player.pending_unit_voice_owners().contains(&1));

    playback.consume(
        &mut player,
        &[GameSoundEvent::UnitVoiceVisit { owner: 1 }],
        Some(sim.client_world()),
        Some(retail.rules.sound_names()),
        Some("Local"),
    );
    let report = player.finish_pcm_observation().unwrap().into_json();
    assert!(report["outputs"].as_array().unwrap().is_empty());
    let actions: Vec<_> = report["voice_actions"]
        .as_array()
        .unwrap()
        .iter()
        .filter(|action| action["owner"] == 1)
        .collect();
    assert_eq!(actions.len(), 2);
    assert_eq!(actions[0]["action"]["kind"], "queued");
    assert_eq!(actions[0]["after"]["pending"], "SLAVEMINERUNDEPLOYVOICE");
    assert_eq!(actions[1]["action"]["kind"], "destroyed");
    assert_eq!(actions[1]["before"]["pending"], "SLAVEMINERUNDEPLOYVOICE");
    assert!(actions[1]["after"]["pending"].is_null());
    assert!(actions[1]["after"]["playing"].is_null());
    player.stop_all();
}

fn sound_name(id: i64) -> String {
    if id == -1 {
        String::new()
    } else {
        format!("Sound{id}")
    }
}

fn simulation(
    type_id: &str,
    category: EntityCategory,
    owner_name: &str,
    passive: bool,
) -> Simulation {
    let mut sim = Simulation::with_seed(1234);
    let local = sim.intern("Local");
    let owner = sim.intern(owner_name);
    let type_ref = sim.intern(type_id);
    let mut house = HouseState::new(owner, 0, None, owner == local, 0, 10);
    house.set_multiplay_passive_for_test(passive);
    sim.houses_mut_for_test().register(house);
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    sim.entities_mut_for_test()
        .insert(GameEntity::new_at_frame_zero_for_test(
            1,
            10,
            10,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            category,
            0,
            5,
            false,
        ));
    sim
}

#[test]
fn select_wrapper_gates_precede_voice_draw_and_passive_queue_rejection_follows_it() {
    let rules = RuleSet::from_ini_with_sounds_for_test(
        &crate::rules::ini_parser::IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[TANK]\nVoiceSelect=Sound101,Sound202,Sound303\n",
        ),
        &["Sound101", "Sound202", "Sound303"],
    )
    .unwrap();
    for (owner, passive, enabled, drew, queued) in [
        ("Local", false, true, true, true),
        ("Local", false, false, false, false),
        ("Other", false, true, false, false),
        ("Other", true, true, true, false),
        ("Other", true, false, false, false),
    ] {
        let mut sim = simulation("TANK", EntityCategory::Unit, owner, passive);
        let before_sim = sim.scenario_rng().native_state_hex();
        let before = sim.main_rng().native_state_hex();
        let event = selection_voice_event(&mut sim, &rules, 1, enabled);
        assert_eq!(event.is_some(), queued, "{owner}/{passive}/{enabled}");
        assert_eq!(
            before != sim.main_rng().native_state_hex(),
            drew,
            "{owner}/{passive}/{enabled}"
        );
        assert_eq!(sim.scenario_rng().native_state_hex(), before_sim);
    }
}
