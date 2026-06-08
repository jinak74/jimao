use super::dispatch_sim_sound_events;
use crate::app::match_runtime::frame_effects::FrameClientBoundary;
use crate::audio::events::SoundEventQueue;
use crate::rules::ini_parser::IniFile;
use crate::rules::ruleset::RuleSet;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::world::{ClientWorld, SimSoundEvent, Simulation, SoundBoundary};

#[test]
fn verdict_eva_follows_authored_campaign_construction_in_lockstep() {
    use crate::audio::events::GameSoundEvent;
    use crate::rules::rule_policy::RulePolicy;
    use crate::sim::house_state::{HouseOutcomeKind, HouseState};
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::skirmish_modes::MpModeClass;

    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    let owner = sim.intern("Americans");
    sim.register_house(HouseState::new(owner, 0, Some(owner), true, 0, 0));
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));

    for (class, victory, defeat) in [
        (None, "EVA_MissionAccomplished", "EVA_MissionFailed"),
        (
            Some(MpModeClass::Cooperative),
            "EVA_YouAreVictorious",
            "EVA_YouHaveLost",
        ),
    ] {
        sim.install_session_admission(ScenarioGameMode::Lan, class, RulePolicy::stock_campaign());
        let mut output = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [
                SimSoundEvent::MatchOutcome {
                    owner,
                    kind: HouseOutcomeKind::Victory,
                },
                SimSoundEvent::MatchOutcome {
                    owner,
                    kind: HouseOutcomeKind::Defeat,
                },
            ],
            sim.client_world(),
            &rules,
            Some("Americans"),
            &mut |_| false,
            &mut output,
            None,
        );
        assert!(matches!(
            output.drain().as_slice(),
            [GameSoundEvent::Eva { event: won, .. }, GameSoundEvent::Eva { event: lost, .. }]
                if won == victory && lost == defeat
        ));
    }
}

#[test]
#[ignore = "requires an audio output device; run when changing Foot sound delivery"]
fn foot_phase_position_updates_the_existing_client_handle_without_recreating_a_release() {
    use crate::app::presentation::building_anim::SoundPlaybackInputs;
    use crate::audio::sfx::{SfxPlayer, SpatialGain, SpatialListener};
    use crate::sim::anim_class::AnimWorldCoord;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let mut process = crate::app::process_assets::ProcessAssets::new(
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        true,
    );
    process.initialize_sources_if_needed(&assets).unwrap();
    let catalog = process.audio_catalog().unwrap();
    let mut player =
        SfxPlayer::new().expect("selected device-dependent regression needs audio output");
    player.set_volume(0.0);
    let near = AnimWorldCoord {
        x: 2688,
        y: 2688,
        z: 0,
    };
    let source = super::anim_world_sound_source(near);
    let inputs = || SoundPlaybackInputs {
        assets: &assets,
        catalog,
        listener: SpatialListener {
            tactical_width: 640,
            tactical_height: 480,
            origin_x: source.screen_x - 320.0,
            origin_y: source.screen_y - 240.0,
            zoom: 1.0,
        },
    };
    assert!(player.play_animation_sound_spatial(
        41,
        "YuriPrimeMoveLoop",
        SpatialGain::CENTRED_FULL,
        catalog.sounds()
    ));
    assert_eq!(player.active_count(), 1);
    let sim = Simulation::new();
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut output = SoundEventQueue::new();
    let mut radar = |_, _, _: &RuleSet| false;
    {
        let mut boundary =
            FrameClientBoundary::new(Some((&mut player, inputs())), None, &mut output, &mut radar);
        boundary.update_looping_sound(
            sim.client_world(),
            41,
            AnimWorldCoord {
                y: near.y + 25600,
                ..near
            },
        );
    }

    assert!(
        player.loop_handle_sound_id(41).is_none(),
        "inaudible phase clears the live-event binding"
    );
    assert!(
        player.handle_sound_id(41).is_some(),
        "loop identity remains kept"
    );
    {
        let mut boundary =
            FrameClientBoundary::new(Some((&mut player, inputs())), None, &mut output, &mut radar);
        boundary.update_looping_sound(sim.client_world(), 41, near);
    }
    assert!(
        player.loop_handle_sound_id(41).is_some(),
        "audible phase resumes the kept loop"
    );
    {
        let mut boundary =
            FrameClientBoundary::new(Some((&mut player, inputs())), None, &mut output, &mut radar);
        boundary.consume(
            sim.client_world(),
            &rules,
            &[SimSoundEvent::ObjectSoundReleased { owner: 41 }],
        );
        boundary.update_looping_sound(sim.client_world(), 41, near);
    }
    assert!(
        player.handle_sound_id(41).is_none(),
        "a released owner cannot be resurrected"
    );
}

#[test]
fn coordinate_stop_transport_keeps_exact_words_flags_and_action_order() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let sim = Simulation::new();
    let coordinate = crate::sim::components::DriveCoord {
        x: -257,
        y: 1537,
        z: 104,
    };
    let mut output = SoundEventQueue::new();
    dispatch_sim_sound_events(
        [
            SimSoundEvent::VocAtCoord {
                sound_id: crate::rules::ruleset::SoundName::Unlisted("First".into()),
                coordinate,
                flags: 3,
            },
            SimSoundEvent::VocStopAtCoord {
                coordinate,
                flags: 1,
            },
            SimSoundEvent::VocAtCoord {
                sound_id: crate::rules::ruleset::SoundName::Unlisted("Later".into()),
                coordinate,
                flags: 0,
            },
        ],
        sim.client_world(),
        &rules,
        None,
        &mut |_| panic!("coordinate stop has no radar or owner gate"),
        &mut output,
        None,
    );
    let events = output.drain();
    assert!(matches!(events.as_slice(), [
        crate::audio::events::GameSoundEvent::VocAtCoord { sound_id: first, coordinate: a, flags: 3, .. },
        crate::audio::events::GameSoundEvent::VocStopAtCoord { coordinate: b, flags: 1 },
        crate::audio::events::GameSoundEvent::VocAtCoord { sound_id: later, coordinate: c, flags: 0, .. },
    ] if first.resolve(None) == Some("First") && later.resolve(None) == Some("Later") && *a == [-257, 1537, 104] && a == b && b == c));
}

#[test]
fn frame_boundary_consumes_each_prefix_once_and_preserves_later_facts() {
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_tick_for_test(17);
    let local = sim.intern("Local");
    let remote = sim.intern("Remote");
    let before_main = sim.rng_views().main.native_state_hex();
    let repaired = |owner, rx| SimSoundEvent::UnitRepaired {
        owner,
        owner_admitted: false,
        radar: RadarEventRequest::new(RadarEventType::UnitRepaired, rx, 7),
    };
    let mut facts = vec![repaired(remote, 1), repaired(local, 2), repaired(local, 99)];
    let mut output = SoundEventQueue::new();
    let mut admitted = Vec::new();
    let delivered;
    {
        let mut admit_radar = |request: RadarEventRequest, tick, bound_rules: &RuleSet| {
            assert!(std::ptr::eq(bound_rules, &rules));
            admitted.push((tick, request.rx));
            request.rx != 99
        };

        let mut boundary =
            FrameClientBoundary::new(None, Some("LOCAL"), &mut output, &mut admit_radar);
        boundary.consume(sim.client_world(), &rules, &facts);
        boundary.consume(sim.client_world(), &rules, &facts);
        facts.push(SimSoundEvent::UnitVoiceVisit { owner: 41 });
        boundary.consume(sim.client_world(), &rules, &facts);
        facts.push(repaired(local, 3));
        boundary.consume(sim.client_world(), &rules, &facts);
        delivered = boundary.delivered();
    }
    assert_eq!(admitted, [(17, 2), (17, 99), (17, 3)]);
    assert_eq!(delivered, 5);
    assert_eq!(facts.len(), 5, "inline audio must preserve the frame facts");
    assert!(matches!(
        facts[3],
        SimSoundEvent::UnitVoiceVisit { owner: 41 }
    ));
    assert!(
        output.is_empty(),
        "inline delivery drains the existing queue"
    );

    facts.push(repaired(local, 4));
    dispatch_sim_sound_events(
        facts.into_iter().skip(delivered),
        sim.client_world(),
        &rules,
        Some("LOCAL"),
        &mut |request| {
            admitted.push((sim.session().tick(), request.rx));
            true
        },
        &mut output,
        None,
    );
    assert_eq!(admitted, [(17, 2), (17, 99), (17, 3), (17, 4)]);
    assert_eq!(output.drain().len(), 1);

    sim.session_mut_for_test().set_tick_for_test(18);
    {
        let mut admit_radar = |request: RadarEventRequest, tick, _: &RuleSet| {
            admitted.push((tick, request.rx));
            true
        };
        let mut boundary =
            FrameClientBoundary::new(None, Some("LOCAL"), &mut output, &mut admit_radar);
        boundary.consume(sim.client_world(), &rules, &[repaired(local, 2)]);
        assert_eq!(boundary.delivered(), 1);
    }
    assert_eq!(admitted.last(), Some(&(18, 2)));
    assert_eq!(sim.rng_views().main.native_state_hex(), before_main);
}

#[test]
fn stock_pillbox_report_reaches_sound_boundary_inline_before_death() {
    use crate::sim::combat::TargetKind;
    use crate::sim::world::{FrameEffects, TickLane};
    use std::cell::RefCell;

    struct Shots<'a> {
        client: FrameClientBoundary<'a>,

        heard: &'a RefCell<Vec<(String, bool)>>,
        inline: bool,

        target: u64,
    }
    impl SoundBoundary for Shots<'_> {
        fn consume(&mut self, sim: ClientWorld<'_>, rules: &RuleSet, events: &[SimSoundEvent]) {
            for event in &events[self.delivered()..] {
                let sound_id = match event {
                    SimSoundEvent::VocAt { sound_id, .. } => sound_id,
                    SimSoundEvent::EntityDied { die_sound_id, .. } => die_sound_id,
                    _ => continue,
                };
                let name = sound_id.name_in(rules);
                if name == "PillboxAttack" {
                    assert_eq!(
                        sim.entities()
                            .get(self.target)
                            .map(|conscript| conscript.health.current()),
                        Some(5),
                        "the Report plays before the shot lands"
                    );
                }
                if matches!(name, "PillboxAttack" | "ConscriptDie") {
                    self.heard
                        .borrow_mut()
                        .push((name.to_string(), self.inline));
                }
            }
            self.client.consume(sim, rules, events);
        }
        fn delivered(&self) -> usize {
            self.client.delivered()
        }
    }

    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules_for_map("XMP03T4.MAP")
    else {
        return;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let mut rules = retail.rules;
    let flashes = rules.weapon("Vulcan2").unwrap().anim.clone();
    assert!(!flashes.is_empty());
    for flash in flashes {
        rules.bind_authored_load_anim(&flash, &assets, "tem", "TEMPERATE");
    }
    let mut sim = Simulation::new();
    crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
    let gun = sim
        .spawn_object("GAPILL", "Americans", 12, 12, 0, &rules)
        .unwrap();
    let target = sim
        .spawn_object("E2", "Russians", 14, 12, 0, &rules)
        .unwrap();

    sim.entity_mut_for_test(target)
        .unwrap()
        .health
        .set_for_test(5);
    sim.assign_target_represented(
        gun,
        Some(TargetKind::Entity(target)),
        &rules,
        &mut FrameEffects::empty(),
    )
    .unwrap();
    let heard = RefCell::new(Vec::new());
    let mut output = SoundEventQueue::new();
    for _ in 0..300 {
        let mut admit_radar = |_, _, _: &RuleSet| false;
        let mut boundary = Shots {
            client: FrameClientBoundary::new(
                None,
                Some("Americans"),
                &mut output,
                &mut admit_radar,
            ),
            heard: &heard,
            inline: true,
            target,
        };
        let frame = sim
            .advance_app_frame(
                &[],
                &rules,
                67,
                TickLane::Ordinary,
                &mut FrameEffects::for_sound(&mut boundary),
            )
            .unwrap();

        boundary.inline = false;
        boundary.consume(sim.client_world(), &rules, &frame.sound_events);
        if heard
            .borrow()
            .iter()
            .any(|(name, _)| name == "ConscriptDie")
        {
            break;
        }
    }
    let heard = heard.into_inner();
    assert_eq!(heard.len(), 2);
    assert_eq!(heard[0], ("PillboxAttack".into(), true));
    assert_eq!(heard[1].0, "ConscriptDie");
    assert!(
        output.is_empty(),
        "the production boundary consumes the cues inline"
    );
}

#[test]
fn synchronous_sound_prefix_keeps_eva_text_rows() {
    use crate::app::input::messages::HudMessage;

    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_tick_for_test(17);
    let local = sim.intern("Local");
    let building = sim.intern("GAPOWR");
    let unit = sim.intern("HTNK");
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    let facts = vec![
        SimSoundEvent::BuildingComplete {
            owner: local,
            type_id: building,
        },
        SimSoundEvent::UnitComplete {
            owner: local,
            radar: RadarEventRequest::new(RadarEventType::UnitReady, 15, 15),
            type_id: unit,
        },
    ];
    let mut output = SoundEventQueue::new();
    let mut rows: Vec<HudMessage> = Vec::new();
    {
        let mut admit_radar = |_request: RadarEventRequest, _tick, _rules: &RuleSet| true;
        let mut boundary =
            FrameClientBoundary::new(None, Some("Local"), &mut output, &mut admit_radar)
                .with_eva_text(Some(&mut rows));
        boundary.consume(sim.client_world(), &rules, &facts);
        assert_eq!(boundary.delivered(), facts.len());
    }
    assert_eq!(
        rows,
        vec![
            HudMessage::EvaObjectLine {
                label: "JIM:EvaConstructionComplete",
                type_id: building
            },
            HudMessage::EvaObjectLine {
                label: "JIM:EvaUnitReady",
                type_id: unit
            },
        ]
    );
}

#[test]
fn under_attack_and_infiltration_keep_text_only_eva_rows() {
    use crate::app::input::messages::HudMessage;
    use crate::sim::radar::{RadarEventRequest, RadarEventType};
    use crate::sim::spy_infiltration::InfiltrationEffect;

    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let mut sim = Simulation::new();
    sim.session_mut_for_test().set_tick_for_test(17);
    let local = sim.intern("Local");
    let enemy = sim.intern("Enemy");
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Skirmish);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(local));
    let radar = || RadarEventRequest::new(RadarEventType::BaseUnderAttack, 15, 15);
    let facts = vec![
        SimSoundEvent::UnderAttack {
            rx: 15,
            ry: 15,
            owner: local,
            miner: false,
            radar: radar(),
        },
        SimSoundEvent::UnderAttack {
            rx: 15,
            ry: 15,
            owner: local,
            miner: true,
            radar: radar(),
        },
        SimSoundEvent::AllyUnderAttack {
            owner: local,
            radar: radar(),
        },
        SimSoundEvent::BuildingInfiltrated {
            owner: enemy,
            infiltrator: local,
            effect: InfiltrationEffect::Cash,
            radar: radar(),
        },
    ];
    let mut output = SoundEventQueue::new();
    let mut rows: Vec<HudMessage> = Vec::new();
    {
        let mut admit_radar = |_request: RadarEventRequest, _tick, _rules: &RuleSet| true;
        let mut boundary =
            FrameClientBoundary::new(None, Some("Local"), &mut output, &mut admit_radar)
                .with_eva_text(Some(&mut rows));
        boundary.consume(sim.client_world(), &rules, &facts);
    }
    assert_eq!(
        rows,
        vec![
            HudMessage::EvaTextLine {
                label: "JIM:EvaBaseUnderAttack"
            },
            HudMessage::EvaTextLine {
                label: "JIM:EvaHarvesterUnderAttack"
            },
            HudMessage::EvaTextLine {
                label: "JIM:EvaAllyUnderAttack"
            },
            HudMessage::EvaTextLine {
                label: "JIM:EvaCashStolen"
            },
        ]
    );
}

#[test]
#[ignore = "requires an audio output device; run when changing trigger audio delivery"]
fn network_trigger_audio_resolves_only_in_the_local_playback_consumer() {
    use crate::app::presentation::building_anim::SoundPlaybackInputs;
    use crate::audio::events::GameSoundEvent;
    use crate::audio::sfx::{SfxPlayer, SpatialListener};
    use crate::rules::sound_ini::SoundReference;
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::world::TriggerSoundTarget;
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let mut process = crate::app::process_assets::ProcessAssets::new(
        crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        true,
    );
    process.initialize_sources_if_needed(&assets).unwrap();
    let catalog = process.audio_catalog().unwrap();
    let mut player =
        SfxPlayer::new().expect("selected device-dependent regression needs audio output");
    player.set_volume(0.0);
    let world = AnimWorldCoord {
        x: 2688,
        y: 2688,
        z: 0,
    };
    let source = super::anim_world_sound_source(world);
    let inputs = SoundPlaybackInputs {
        assets: &assets,
        catalog,
        listener: SpatialListener {
            tactical_width: 640,
            tactical_height: 480,
            origin_x: source.screen_x - 320.0,
            origin_y: source.screen_y - 240.0,
            zoom: 1.0,
        },
    };
    let sim = Simulation::new();
    let rules = RuleSet::from_ini(&IniFile::from_str("")).unwrap();
    let deliver = |player: &mut SfxPlayer, event: SimSoundEvent| {
        let mut queue = SoundEventQueue::new();
        dispatch_sim_sound_events(
            [event],
            sim.client_world(),
            &rules,
            None,
            &mut |_| panic!("trigger audio has no radar admission"),
            &mut queue,
            None,
        );
        let events = queue.drain();
        assert!(
            matches!(events.as_slice(), [GameSoundEvent::TriggerAudio { .. }]),
            "the dispatcher keeps the authored operand"
        );
        inputs.consume(
            player,
            &events,
            Some(sim.client_world()),
            Some(rules.sound_names()),
            None,
        );
    };

    let eva = catalog.eva().entry_by_index(0).unwrap().name.clone();
    assert!(player.eva_entry_done(0, catalog.eva()));
    deliver(
        &mut player,
        SimSoundEvent::TriggerAudio {
            reference: SoundReference::Name(eva.to_ascii_uppercase()),
            target: TriggerSoundTarget::Eva,
        },
    );

    assert!(
        !player.eva_entry_done(0, catalog.eva()),
        "the listener's catalog resolves the name and queues its line"
    );

    let owner = 44;
    let object = |index| SimSoundEvent::TriggerAudio {
        reference: SoundReference::Index(index),
        target: TriggerSoundTarget::Object { owner, world },
    };
    let slot = 1;
    let sound = catalog.sounds().entry_by_index(slot).unwrap().id.clone();
    deliver(&mut player, object(slot));
    assert!(
        player
            .handle_sound_id(owner)
            .is_some_and(|id| id.eq_ignore_ascii_case(&sound))
    );
    let missing = i32::try_from(catalog.sounds().len()).unwrap();
    deliver(&mut player, object(missing));
    assert_eq!(
        player.handle_sound_id(owner),
        None,
        "a slot missing locally stops the object's custom sound"
    );
}
