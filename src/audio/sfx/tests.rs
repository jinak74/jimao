use super::*;

struct TestAudioService {
    clock: arbiter::AudioServiceClock,
    main: crate::sim::rng::MainRng,
}
impl Default for TestAudioService {
    fn default() -> Self {
        Self {
            clock: arbiter::AudioServiceClock::default(),
            main: crate::sim::rng::MainRng::new(31),
        }
    }
}
impl TestAudioService {
    fn pump(
        &mut self,
        player: &mut SfxPlayer,
        now: u64,
        registry: &SoundRegistry,
        eva_registry: &EvaRegistry,
        assets: &AssetManager,
        index: Option<&crate::assets::audio_bag::AudioIndex>,
    ) {
        let main = self.main.draws();
        let mut draw = PlaybackDraws::new(move |low, high| main.ranged(low, high));
        player.service_device_outputs(now);
        if self.clock.admit(now) {
            player.service_events(now, registry, eva_registry, assets, index, &mut draw);
        }
    }
}

#[test]
fn sfx_buffer_period_stays_below_the_pump_interval() {
    use rodio::cpal::SupportedBufferSize;
    assert_eq!(
        sfx_buffer_frames(48_000, &SupportedBufferSize::Unknown),
        512
    );
    assert_eq!(
        sfx_buffer_frames(44_100, &SupportedBufferSize::Unknown),
        512
    );
    let range = SupportedBufferSize::Range {
        min: 1024,
        max: 4096,
    };
    assert_eq!(sfx_buffer_frames(48_000, &range), 1024);
    let range = SupportedBufferSize::Range { min: 64, max: 256 };
    assert_eq!(sfx_buffer_frames(48_000, &range), 256);
}
use crate::rules::ini_parser::IniFile;

struct ScriptedRng {
    draws: Vec<i32>,
    requests: Vec<(i32, i32)>,
}

impl ScriptedRng {
    fn new(draws: &[i32]) -> Self {
        Self {
            draws: draws.iter().rev().copied().collect(),
            requests: Vec::new(),
        }
    }
}

impl SampleRng for ScriptedRng {
    fn ranged(&mut self, low: i32, high: i32) -> i32 {
        if low == high {
            return low;
        }
        self.requests.push((low, high));
        self.draws.pop().unwrap_or(low)
    }
}

fn entry(body: &str) -> SoundEntry {
    let registry =
        SoundRegistry::from_ini(&IniFile::from_str(&format!("[SoundList]\n1=T\n{body}")));
    registry.get("T").expect("entry").clone()
}

const LISTENER_W: f32 = 1024.0;
const LISTENER_H: f32 = 600.0;

fn source(range_cells: i32, type_flags: u32, min_volume: f32) -> SpatialSource {
    SpatialSource {
        range_cells,
        type_flags,
        min_volume,
    }
}

fn gain(client_x: i32, client_y: i32, src: SpatialSource) -> Option<SpatialGain> {
    calc_volume_and_pan(client_x, client_y, LISTENER_W, LISTENER_H, src, false)
}

#[test]
fn calc_volume_and_pan_screen_type_matches_the_native_transcription() {
    let screen = source(10, sound_type::SCREEN, 0.5);

    assert_eq!(
        gain(512, 300, screen),
        Some(SpatialGain {
            volume: 1.0,
            pan: PAN_CENTRE
        })
    );

    let edge = gain(1023, 599, screen).unwrap();
    assert_eq!(edge.volume, 1.0);
    assert_eq!(
        edge.pan,
        X87Chop53::ftol_f64_low_masked(511.0 * 8192.0 / 1024.0 + 8192.0)
    );

    assert_eq!(
        gain(1324, 300, screen),
        Some(SpatialGain {
            volume: 0.5,
            pan: 14688
        })
    );

    assert_eq!(gain(512, 700, screen).unwrap().volume, 400.0 / 600.0);

    assert_eq!(gain(1224, 750, screen).unwrap().volume, 300.0 / 600.0);

    assert_eq!(gain(1600, 300, screen), None);
    assert_eq!(gain(1584, 300, screen).unwrap().volume, 40.0 / 600.0);

    assert_eq!(gain(1624, 300, screen), None);
    assert_eq!(gain(-1000, 300, screen), None);

    assert_eq!(gain(512, 300, source(0, sound_type::SCREEN, 0.0)), None);
}

#[test]
fn calc_volume_and_pan_local_global_and_shroud_gates() {

    let local = source(10, sound_type::LOCAL, 0.5);
    assert_eq!(gain(612, 300, local).unwrap().volume, 500.0 / 600.0);

    let far = source(100, sound_type::LOCAL, 0.0);
    assert_eq!(gain(-1500, 300, far).unwrap().pan, 0);
    assert_eq!(gain(3000, 300, far).unwrap().pan, PAN_SCALE);

    let global = source(10, sound_type::SCREEN | sound_type::GLOBAL, 0.5);
    assert_eq!(gain(1614, 300, global).unwrap().volume, 0.5);
    assert_eq!(gain(1614, 300, source(10, sound_type::SCREEN, 0.5)), None);

    assert_eq!(gain(1324, 300, global).unwrap().volume, 0.5);
    assert_eq!(gain(1224, 300, global).unwrap().volume, 400.0 / 600.0);

    let shroud = source(10, sound_type::SCREEN | sound_type::SHROUD, 0.5);
    assert_eq!(
        calc_volume_and_pan(512, 300, LISTENER_W, LISTENER_H, shroud, true),
        None
    );
    assert!(calc_volume_and_pan(512, 300, LISTENER_W, LISTENER_H, shroud, false).is_some());
    let unshrouded = source(10, sound_type::SCREEN | sound_type::UNSHROUD, 0.5);
    assert!(calc_volume_and_pan(512, 300, LISTENER_W, LISTENER_H, unshrouded, true).is_some());
}

#[test]
fn calc_volume_and_pan_truncates_distances_like_ftol() {
    let src = source(10, sound_type::LOCAL, 0.0);

    let g = calc_volume_and_pan(512, 300, 1023.0, LISTENER_H, src, false).unwrap();
    assert_eq!(g.volume, 1.0);
    assert_eq!(
        g.pan,
        X87Chop53::ftol_f64_low_masked(0.5 * 8192.0 / 1023.0 + 8192.0)
    );

    let g = calc_volume_and_pan(511, 300, 1023.0, LISTENER_H, src, false).unwrap();
    assert_eq!(g.volume, 1.0);
    assert_eq!(
        g.pan,
        X87Chop53::ftol_f64_low_masked(-0.5 * 8192.0 / 1023.0 + 8192.0)
    );
}

fn zoom_listener(zoom: f32) -> SpatialListener {
    SpatialListener {
        tactical_width: LISTENER_W as i32,
        tactical_height: LISTENER_H as i32,
        origin_x: 0.0,
        origin_y: 0.0,
        zoom,
    }
}

#[test]
fn spatial_gain_measures_one_frame_at_every_zoom() {
    let src = source(10, sound_type::SCREEN, 0.5);

    for x in [0.0f32, 256.0, 512.0, 1324.0, 1584.0] {
        assert_eq!(
            spatial_gain(src, x, 300.0, &zoom_listener(1.0), false),
            calc_volume_and_pan(x as i32, 300, LISTENER_W, LISTENER_H, src, false),
            "zoom 1.0 must equal the native device-pixel call at x={x}"
        );
    }

    for (zoom, view_w, centre_y) in [
        (1.0f32, 1024.0f32, 300.0f32),
        (2.0, 512.0, 150.0),
        (0.5, 2048.0, 600.0),
    ] {
        let gain = spatial_gain(src, view_w + 300.0, centre_y, &zoom_listener(zoom), false)
            .unwrap_or_else(|| panic!("audible at zoom {zoom}"));
        assert_eq!(gain.volume, 0.5, "zoom {zoom} falloff");
    }

    for (zoom, view_w, centre_y) in [
        (1.0f32, 1024.0f32, 300.0f32),
        (2.0, 512.0, 150.0),
        (0.5, 2048.0, 600.0),
    ] {
        let gain = spatial_gain(src, view_w * 0.25, centre_y, &zoom_listener(zoom), false)
            .unwrap_or_else(|| panic!("audible at zoom {zoom}"));
        assert_eq!(
            (gain.volume, gain.pan),
            (1.0, 6144),
            "zoom {zoom} quarter-width pan"
        );
    }

    let fixed = (1324.0f32, 300.0f32);
    assert_eq!(
        spatial_gain(src, fixed.0, fixed.1, &zoom_listener(1.0), false),
        Some(SpatialGain {
            volume: 0.5,
            pan: 14688
        })
    );

    assert_eq!(
        spatial_gain(src, fixed.0, fixed.1, &zoom_listener(2.0), false),
        None
    );

    assert_eq!(
        spatial_gain(src, fixed.0, fixed.1, &zoom_listener(0.5), false),
        Some(SpatialGain {
            volume: 1.0,
            pan: 9392
        })
    );

    assert!(spatial_gain(src, 0.0, 0.0, &zoom_listener(0.0), false).is_some());
}

#[test]
fn spatial_listener_projects_world_pixels_to_client_points() {
    let listener = SpatialListener {
        tactical_width: LISTENER_W as i32,
        tactical_height: LISTENER_H as i32,
        origin_x: 1000.25,
        origin_y: 2000.0,
        zoom: 1.0,
    };
    assert_eq!(listener.client_point(1512.25, 2300.0), (512, 300));
    assert_eq!(listener.client_point(999.75, 1999.0), (0, -1));
    let src = source(10, sound_type::SCREEN, 0.5);
    assert_eq!(
        spatial_gain(src, 1512.25, 2300.0, &listener, false),
        Some(SpatialGain {
            volume: 1.0,
            pan: PAN_CENTRE
        })
    );
}

#[test]
fn dsound_attenuation_table_and_index_follow_the_binary() {
    for (i, &entry) in DSOUND_ATTENUATION_TABLE.iter().enumerate().skip(1) {
        let expected = (1000.0 * (i as f64 / 100.0).log2()).round() as i16;
        assert_eq!(entry, expected, "table[{i}]");
    }
    assert_eq!(DSOUND_ATTENUATION_TABLE[0], -10000);
    assert_eq!(DSOUND_ATTENUATION_TABLE[100], 0);
    assert_eq!(native_volume_amplitude(VOLUME_SCALE), 1.0);
    assert!((native_volume_amplitude(8192) - 10f32.powf(-0.5)).abs() < 1e-6);
    assert_eq!(native_volume_amplitude(0), 0.0);

    assert!((native_volume_amplitude(16383) - 10f32.powf(-14.0 / 2000.0)).abs() < 1e-6);
    assert_eq!(combine_linear(13107, VOLUME_SCALE), 13107);
    assert_eq!(combine_linear(8192, 8192), 4096);
    assert_eq!(combine_linear(VOLUME_SCALE, VOLUME_SCALE), VOLUME_SCALE);
}

#[test]
fn pan_channel_gains_attenuate_the_far_side_through_the_table() {
    assert_eq!(pan_channel_gains(PAN_CENTRE), (1.0, 1.0));

    assert_eq!(pan_channel_gains(PAN_SCALE), (0.0, 1.0));
    assert_eq!(pan_channel_gains(0), (1.0, 0.0));

    let (left, right) = pan_channel_gains(12288);
    assert!((left - 10f32.powf(-0.5)).abs() < 1e-6);
    assert_eq!(right, 1.0);
    let (left, right) = pan_channel_gains(4096);
    assert_eq!(left, 1.0);
    assert!((right - 10f32.powf(-0.5)).abs() < 1e-6);
    let samples: Vec<f32> = playback::ClipSource::new(
        vec![1.0, 1.0, 0.5, 0.5].into(),
        NonZero::new(2).unwrap(),
        NonZero::new(22050).unwrap(),
    )
    .panned(12288)
    .collect();
    assert!((samples[0] - 10f32.powf(-0.5)).abs() < 1e-6);
    assert_eq!(samples[1], 1.0);
    assert_eq!(samples[3], 0.5);
}

#[test]
fn play_shifts_draw_fshift_vshift_then_predelay_in_native_order() {
    let e =
        entry("[T]\nSounds=a\nFShift= -10 10\nVShift=20\nControl= random predelay\nDelay=0 400\n");
    let mut rng = ScriptedRng::new(&[7, 13, 250]);
    let shifts = PlayShifts::draw(&e, &mut rng);
    assert_eq!(rng.requests, vec![(-10, 10), (0, 20), (0, 400)]);
    assert_eq!(shifts.frequency_pct, 107);
    assert_eq!(shifts.volume_shift_pct, 13);

    assert_eq!(shifts.volume_linear(), 16384 - 2129);
    assert_eq!(shifts.shifted_sample_rate(22050), 22050 * 107 / 100);

    assert_eq!(shifts.predelay_ms, 250);

    let ambient = entry("[T]\nSounds=a\nControl= loop ambient\nDelay=5000 8000\n");
    let mut rng = ScriptedRng::new(&[6000]);
    let shifts = PlayShifts::draw(&ambient, &mut rng);
    assert_eq!(rng.requests, vec![(0x21, 8000)]);
    assert_eq!(shifts.frequency_pct, 100);
    assert_eq!(shifts.volume_linear(), VOLUME_SCALE);
    assert_eq!(shifts.shifted_sample_rate(22050), 22050);
    assert_eq!(shifts.predelay_ms, 6000);

    let plain = entry("[T]\nSounds=a\nDelay=0 400\n");
    let mut rng = ScriptedRng::new(&[]);
    let shifts = PlayShifts::draw(&plain, &mut rng);
    assert!(rng.requests.is_empty());
    assert_eq!(shifts.predelay_ms, 0);
}

#[test]
fn entry_facts_carry_the_registry_priority_limit_control_and_loop() {
    let registry = SoundRegistry::from_ini(&IniFile::from_str(
        "[Defaults]\nLimit=5\nPriority=NORMAL\n\
         [SoundList]\n1=RocketeerMoveLoop\n\
         [RocketeerMoveLoop]\nSounds=a b c d e\n\
         Control= loop random all decay attack\nPriority=Low\nLimit=3\nVolume=25\n",
    ));
    let facts = entry_facts("RocketeerMoveLoop", &registry);
    assert_eq!(facts.priority, 1);
    assert_eq!(facts.limit, 3);
    assert_eq!(facts.loop_count, 0);
    assert!(facts.control & control::LOOP != 0);

    assert!(facts.is_loopable());

    let bag = entry_facts("ImNotAnEntry", &registry);
    assert_eq!(bag.limit, 5);
    assert_eq!(bag.priority, 2);
    assert!(!bag.is_loopable());
}

#[test]
fn a_random_predelay_move_sound_is_not_a_sustained_loop() {
    let registry = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n1=GrizzlyTankMoveStart\n\
         [GrizzlyTankMoveStart]\nSounds=vgristaa vgristab vgristac\n\
         Control= random predelay\nDelay=0 400\nPriority=low\nVolume=40\n",
    ));
    let facts = entry_facts("GrizzlyTankMoveStart", &registry);
    assert!(facts.control & control::LOOP == 0);
    assert!(!facts.is_loopable());
    assert_eq!(facts.delay_ms, (0, 400));
}

#[test]
fn one_unresolvable_sample_name_silences_the_whole_entry() {
    use crate::assets::audio_bag::{AudioIndex, test_support::build_idx};
    use crate::rules::sound_ini::MAX_SAMPLES;
    let index =
        AudioIndex::from_idx_bag(&build_idx(&[("known", 0, 0, 22050, 0)]), Vec::new()).unwrap();
    let full = vec!["known"; MAX_SAMPLES].join(" ");
    let registry = SoundRegistry::from_ini_admitting(
        &IniFile::from_str(&format!(
            "[SoundList]\n1=Mixed\n2=Clean\n3=Full\n[Mixed]\nSounds=$known missing\n\
             [Clean]\nSounds=#KNOWN\n[Full]\nSounds={full} missing\n"
        )),
        Some(&index),
    );
    assert_eq!(registry.get("Mixed").unwrap().sounds, ["known"]);
    let mut arbiter = SoundArbiter::new(0);
    let mut play = |id: &str| {
        let request = PlayRequest {
            key: registry_key(id),
            facts: entry_facts(id, &registry),
            volume_linear: VOLUME_SCALE,
            pan: VOLUME_SCALE / 2,
        };
        arbiter.submit(&request, 0).is_some()
    };
    assert!(!play("Mixed"));
    assert!(play("Clean"));
    assert!(play("Full"));
}

#[test]
fn select_playout_random_picks_one_body_sample() {
    let e = entry("[T]\nSounds=a b c\nControl=random\n");
    let mut rng = ScriptedRng::new(&[1]);
    assert_eq!(select_playout(&e, &mut rng), vec![1]);
    assert_eq!(rng.requests, vec![(0, 2)]);
}

#[test]
fn select_playout_sequential_forms_play_first_or_all() {
    let first = entry("[T]\nSounds=a b c\n");
    let mut rng = ScriptedRng::new(&[]);
    assert_eq!(select_playout(&first, &mut rng), vec![0]);
    assert_eq!(select_playout(&first, &mut rng), vec![0]);
    assert!(rng.requests.is_empty());

    let all = entry("[T]\nSounds=a b c\nControl=all\n");
    assert_eq!(select_playout(&all, &mut rng), vec![0, 1, 2]);
    assert!(rng.requests.is_empty());
}

#[test]
fn select_playout_random_all_shuffles_by_pick_and_remove() {
    let e = entry("[T]\nSounds=a b c\nControl= random all\n");
    let mut rng = ScriptedRng::new(&[2, 0]);
    assert_eq!(select_playout(&e, &mut rng), vec![2, 0, 1]);
    assert_eq!(rng.requests, vec![(0, 2), (0, 1)]);
}

#[test]
fn select_playout_attack_body_decay_order_and_draws() {
    let e = entry(
        "[T]\nSounds=a1 a2 a3 b1 b2 d1 d2 d3\nControl= random all attack decay\nAttack=3\nDecay=3\n",
    );
    let mut rng = ScriptedRng::new(&[1, 6, 1]);
    assert_eq!(select_playout(&e, &mut rng), vec![1, 4, 3, 6]);
    assert_eq!(rng.requests, vec![(0, 2), (5, 7), (0, 1)]);

    let single = entry("[T]\nSounds=a b1 b2 d\nControl= random attack decay\nAttack=1\nDecay=1\n");

    let mut rng = ScriptedRng::new(&[2]);
    assert_eq!(select_playout(&single, &mut rng), vec![0, 2, 3]);
    assert_eq!(rng.requests, vec![(1, 2)]);
}

fn clip(value: f32, frames: usize, sample_rate: u32) -> DecodedAudio {
    DecodedAudio {
        samples: vec![value; frames * 2].into(),
        sample_rate,
        channels: 2,
        native_channels: 1,
        native_sample_bytes: 2,
    }
}

#[test]
fn resolve_entry_playback_chains_samples_and_applies_the_shifts() {
    let e = entry("[T]\nSounds=a b c\nVolume=80\nControl= all\nFShift=10 10\nVShift=50\n");
    let mut rng = ScriptedRng::new(&[50]);
    let resolved = resolve_entry_playback(&e, &mut rng, |name| match name {
        "a" => Some(clip(0.1, 2, 22050)),
        "b" => None,
        "c" => Some(clip(0.3, 1, 22050)),
        _ => unreachable!(),
    })
    .expect("resolved");
    assert_eq!(*resolved.decoded.samples, [0.1, 0.1, 0.1, 0.1, 0.3, 0.3]);
    assert_eq!(resolved.decoded.sample_rate, 22050 * 110 / 100);
    assert_eq!(rng.requests, vec![(0, 50)]);

    let mut rng = ScriptedRng::new(&[0]);
    let resolved = resolve_entry_playback(&e, &mut rng, |name| match name {
        "a" => Some(clip(0.1, 1, 22050)),
        _ => Some(clip(0.2, 1, 11025)),
    })
    .expect("resolved");
    assert_eq!(*resolved.decoded.samples, [0.1, 0.1, 0.2, 0.2, 0.2, 0.2]);
    assert_eq!(resolved.decoded.sample_rate, 22050 * 110 / 100);

    assert!(resolve_entry_playback(&e, &mut rng, |_| None).is_none());
}

#[test]
fn cloak_sound_registered_resolution_rejects_raw_sample_and_invalid_names() {
    let registry = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n1=NavalUnitEmerge\n[NavalUnitEmerge]\nSounds=vnavupa\nVolume=55\n",
    ));
    let entry = registered_entry("NavalUnitEmerge", &registry)
        .expect("the retail Voc/event identity resolves to its registered entry");
    assert_eq!(entry.sounds, vec!["vnavupa"]);
    assert_eq!(entry.volume_linear, 9011);
    for invalid in ["", "MissingCloakEvent", "vnavupa"] {
        assert!(
            registered_entry(invalid, &registry).is_none(),
            "an invalid Voc identity must not become a raw-bag fallback: {invalid}"
        );
    }
}

fn test_decoded_audio() -> DecodedAudio {
    DecodedAudio {
        samples: vec![0.0, 0.0].into(),
        sample_rate: 22_050,
        channels: 2,
        native_channels: 1,
        native_sample_bytes: 2,
    }
}

fn test_output_scales(
    sound_volume: f32,
    voice_volume: f32,
    sound_master_linear: i32,
    focus_output_scale: f32,
) -> SfxOutputScales {
    SfxOutputScales {
        sound_volume,
        voice_volume,
        sound_master_linear,
        eva_master_linear: VOLUME_SCALE,
        focus_output_scale,

        many_sounds_linear: VOLUME_SCALE,
    }
}

#[test]
fn gsi_01_02_focus_gate_restores_distinct_live_sfx_gains_absolutely() {
    let inactive = test_output_scales(1.0, 0.4, VOLUME_SCALE, 0.0);
    let quiet = prepare_normal_sfx_output(test_decoded_audio(), 3277, inactive);
    let loud = prepare_normal_sfx_output(test_decoded_audio(), 12288, inactive);

    assert_eq!(quiet.initial_volume, 0.0);
    assert_eq!(loud.initial_volume, 0.0);
    let active = test_output_scales(1.0, 0.4, VOLUME_SCALE, 1.0);
    assert_eq!(quiet.gain.effective(active), native_volume_amplitude(3277));
    assert_eq!(loud.gain.effective(active), native_volume_amplitude(12288));
}

#[test]
fn gsi_01_02_sfx_armed_while_inactive_retains_gain_for_restore() {

    let armed_while_inactive = prepare_normal_sfx_output(
        test_decoded_audio(),
        5734,
        test_output_scales(1.0, 0.4, VOLUME_SCALE, 0.0),
    );

    assert_eq!(armed_while_inactive.initial_volume, 0.0);
    assert!(
        (armed_while_inactive
            .gain
            .effective(test_output_scales(1.0, 0.4, VOLUME_SCALE, 1.0))
            - native_volume_amplitude(5734))
        .abs()
            < f32::EPSILON
    );
}

#[test]
fn options_profile_production_routes_sound_and_eva_independently() {
    let half = native_volume_amplitude(8192);
    for (sound_volume, voice_volume, expected_sound, expected_voice) in
        [(0.0, 1.0, 0.0, half), (1.0, 0.0, half, 0.0)]
    {
        let scales = test_output_scales(sound_volume, voice_volume, VOLUME_SCALE, 1.0);
        let sound = prepare_normal_sfx_output(test_decoded_audio(), 8192, scales);
        let eva = prepare_eva_stream_output(test_decoded_audio(), 8192, scales);

        assert_eq!(sound.initial_volume, expected_sound);
        assert_eq!(eva.initial_volume, expected_voice);
    }
    let full = prepare_normal_sfx_output(
        test_decoded_audio(),
        VOLUME_SCALE,
        test_output_scales(0.5, 1.0, VOLUME_SCALE, 1.0),
    );
    assert_eq!(full.initial_volume, half);
}

#[test]
fn options_profile_queued_eva_uses_current_voice_master_at_dequeue() {
    let started_with_voice_enabled = prepare_eva_stream_output(
        test_decoded_audio(),
        13107,
        test_output_scales(0.0, 1.0, VOLUME_SCALE, 1.0),
    );
    assert!(
        (started_with_voice_enabled.initial_volume - native_volume_amplitude(13107)).abs()
            < f32::EPSILON
    );
    let started_with_voice_muted = prepare_eva_stream_output(
        test_decoded_audio(),
        13107,
        test_output_scales(1.0, 0.0, VOLUME_SCALE, 1.0),
    );
    assert_eq!(started_with_voice_muted.initial_volume, 0.0);
}

#[test]
fn scenario_exit_master_fade_leaves_the_eva_stream_alone() {
    let full = native_volume_amplitude(13107);
    let faded = test_output_scales(1.0, 1.0, 4096, 1.0);
    let voice = prepare_normal_sfx_output(test_decoded_audio(), 13107, faded);
    assert_eq!(voice.initial_volume, native_volume_amplitude(3276));
    assert!((20.0 * voice.initial_volume.log10() - -23.96).abs() < 0.01);
    let eva = prepare_eva_stream_output(test_decoded_audio(), 13107, faded);
    assert!((eva.initial_volume - full).abs() < f32::EPSILON);

    let silenced = test_output_scales(1.0, 1.0, 0, 1.0);
    assert_eq!(
        prepare_normal_sfx_output(test_decoded_audio(), 13107, silenced).initial_volume,
        0.0
    );
    assert!(
        (prepare_eva_stream_output(test_decoded_audio(), 13107, silenced).initial_volume - full)
            .abs()
            < f32::EPSILON
    );

    let limited = SfxOutputScales {
        many_sounds_linear: VOLUME_SCALE / 2,
        ..test_output_scales(1.0, 1.0, VOLUME_SCALE, 1.0)
    };
    assert!(prepare_normal_sfx_output(test_decoded_audio(), 13107, limited).initial_volume < full);
    assert!(
        (prepare_eva_stream_output(test_decoded_audio(), 13107, limited).initial_volume - full)
            .abs()
            < f32::EPSILON
    );

    let background = test_output_scales(1.0, 1.0, VOLUME_SCALE, 0.0);
    assert_eq!(
        prepare_eva_stream_output(test_decoded_audio(), 13107, background).initial_volume,
        0.0
    );
}

#[test]
fn the_taunt_stream_takes_no_master_and_no_exit_fade() {
    let silent_masters = test_output_scales(0.0, 0.0, 0, 1.0);
    let gain = SfxOutputGain::new(VOLUME_SCALE, SfxChannel::TauntStream);
    assert_eq!(
        gain.effective(silent_masters),
        native_volume_amplitude(VOLUME_SCALE)
    );

    assert_eq!(
        gain.effective(test_output_scales(1.0, 1.0, VOLUME_SCALE, 0.0)),
        0.0
    );
}

#[test]
#[ignore = "slow; CI runs it"]
fn reached_unit_voice_uses_sound_master_with_sound_muted() {
    assert_reached_unit_voice_uses_sound_master(1_000, 0.0, 1.0, false);
}

#[test]
#[ignore = "slow; CI runs it"]
fn reached_unit_voice_uses_sound_master_with_voice_muted() {
    assert_reached_unit_voice_uses_sound_master(2_000, 1.0, 0.0, true);
}

fn assert_reached_unit_voice_uses_sound_master(
    now: u64,
    sound_volume: f64,
    voice_volume: f64,
    audible: bool,
) {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let index = loaded_index.map(|loaded| &loaded.index);
    let mut service = TestAudioService::default();
    player.set_sound_volume(sound_volume);
    player.set_voice_volume(voice_volume);
    player
        .observe_pcm(PcmObservationConfig {
            sound_ids: vec!["GIMove".into()],
            max_events: 1,
            max_samples_per_event: 262_144,
        })
        .unwrap();
    player.queue_unit_voice(7, "GIMove");
    player.visit_unit_voice(7, definitions.sounds());
    service.pump(
        &mut player,
        now,
        definitions.sounds(),
        definitions.eva(),
        &assets,
        index,
    );
    assert!(player.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
    assert_eq!(
        player.eva_player.as_ref().unwrap().player.volume() > 0.0,
        voice_volume > 0.0,
        "EVA retains its independent VoiceVolume group"
    );
    let event = player
        .arbiter
        .validate_loop_handle(HandleOwner::UnitVoice(7))
        .expect("reached head has an admitted handle");
    let started_gain = player.live[&event].player.volume();
    assert_eq!(
        started_gain > 0.0,
        audible,
        "unit voice must use SoundVolume={sound_volume}, not VoiceVolume={voice_volume}"
    );
    player.set_voice_volume(1.0 - voice_volume);
    assert_eq!(player.live[&event].player.volume(), started_gain);
    assert_eq!(
        player.eva_player.as_ref().unwrap().player.volume() > 0.0,
        voice_volume == 0.0
    );
    player.set_voice_volume(voice_volume);
    if audible {
        player.set_sound_volume(0.0);
        assert_eq!(player.live[&event].player.volume(), 0.0);
        player.set_sound_volume(sound_volume);
        assert_eq!(player.live[&event].player.volume(), started_gain);
    }
    player.live[&event].player.sleep_until_end();
    player.report_finished_outputs();
    let report = player.finish_pcm_observation().unwrap();
    assert!(!report.truncated);
    assert_eq!(report.outputs.len(), 1);
    let output = &report.outputs[0];
    assert!(output.sample_bits.len() >= output.source_sample_count);
    assert!(output.source_sample_count > 0);
    assert!(
        output
            .sample_bits
            .iter()
            .all(|bits| f32::from_bits(*bits).is_finite())
    );
    let nonzero = output
        .sample_bits
        .iter()
        .filter(|bits| f32::from_bits(**bits) != 0.0)
        .count();
    assert_eq!(nonzero > 0, audible, "post-Player device pulls");
    eprintln!(
        "GI SoundVolume={sound_volume} VoiceVolume={voice_volume}: {} pulls, {nonzero} nonzero",
        output.sample_bits.len()
    );
    player.stop_all();

    player
        .observe_pcm(PcmObservationConfig {
            sound_ids: vec!["GIMove".into()],
            max_events: 1,
            max_samples_per_event: 262_144,
        })
        .unwrap();
    player.queue_unit_voice(7, "GIMove");
    player.visit_unit_voice(7, definitions.sounds());
    service.pump(
        &mut player,
        now + 1_000,
        definitions.sounds(),
        definitions.eva(),
        &assets,
        index,
    );
    assert!(
        player
            .arbiter
            .validate_loop_handle(HandleOwner::UnitVoice(7))
            .is_some()
    );
    player.stop_all();
}

#[test]
fn movie_hold_pauses_eva_but_not_a_playing_sound() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let index = loaded_index.map(|loaded| &loaded.index);
    let mut service = TestAudioService::default();
    player.set_volume(0.0);
    player.queue_unit_voice(7, "GIMove");
    player.visit_unit_voice(7, definitions.sounds());
    service.pump(
        &mut player,
        1_000,
        definitions.sounds(),
        definitions.eva(),
        &assets,
        index,
    );
    let event = player
        .arbiter
        .validate_loop_handle(HandleOwner::UnitVoice(7))
        .expect("reached head has an admitted handle");
    assert!(player.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));

    player.set_movie_held(true, 1_000);
    assert!(!player.live[&event].player.is_paused());
    assert!(player.eva_player.as_ref().unwrap().player.is_paused());
    player.set_movie_sounds_suspended(true, 1_000);
    assert!(player.live[&event].player.is_paused());
    player.stop_all();
}

#[test]
fn movie_hold_keeps_the_paused_eva_line_through_a_stop() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = output_player() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let index = loaded_index.map(|loaded| &loaded.index);
    player.set_volume(0.0);
    player.set_paused(false, 1_000);
    assert!(player.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
    player.set_movie_held(true, 1_000);
    assert!(!player.voices_active());
    player.stop_eva(true);
    assert!(player.eva_player.is_some());
    player.set_movie_held(false, 1_000);
    assert!(player.voices_active());
    player.stop_eva(true);
    assert!(player.eva_player.is_none());
    player.stop_all();
}

#[test]
fn a_taunt_waits_out_no_pause_but_a_movie_hold_drops_it() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = output_player() else {
        return;
    };
    player.set_volume(0.0);
    player.set_movie_held(true, 1_000);
    player.play_taunt(0x01, &assets, None);
    assert!(player.taunt_player.is_none());
    player.set_movie_held(false, 1_000);
    player.set_paused(true, 1_000);
    player.play_taunt(0x01, &assets, None);
    let taunt = player.taunt_player.as_ref().expect("retail TAUAM01.WAV");
    assert!(!taunt.player.is_paused());
    player.stop_all();
}

fn output_player() -> Option<SfxPlayer> {
    let player = SfxPlayer::new();
    if player.is_none() {
        eprintln!("SKIPPED: no audio output device");
    }
    player
}

#[test]
fn the_radar_pass_lifts_an_eva_suspend_unless_chrono_screen_holds() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = output_player() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let eva = definitions.eva();
    player.set_volume(0.0);
    player.suspend_eva();
    player.set_chrono_screen_active(true);
    player.resume_eva_unless_chrono_screen();
    assert!(!player.play_eva("EVA_UnitReady", None, eva, &assets, None));
    player.set_chrono_screen_active(false);
    player.resume_eva_unless_chrono_screen();
    assert!(player.play_eva("EVA_UnitReady", None, eva, &assets, None));
    player.stop_all();
}

#[test]
fn the_quiet_switch_queues_eva_but_never_plays_it() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = output_player() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let index = loaded_index.map(|loaded| &loaded.index);
    player.set_volume(0.0);
    player.set_paused(false, 1_000);
    player.set_eva_quiet(true);
    assert!(player.play_eva("EVA_UnitReady", None, definitions.eva(), &assets, index));
    assert!(player.eva_player.is_none());
    player.stop_all();
}

#[test]
#[ignore = "slow; CI runs it"]
fn a_late_pump_measures_the_eva_gap_from_the_real_end() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = output_player() else {
        return;
    };
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let index = loaded_index.map(|loaded| &loaded.index);
    let eva = definitions.eva();
    player.set_volume(0.0);
    let started = crate::util::time::Instant::now();
    player.set_paused(false, 1_000);
    assert!(player.play_eva("EVA_UnitReady", None, eva, &assets, index));
    assert!(player.play_eva("EVA_ConstructionComplete", None, eva, &assets, index));
    assert_eq!(player.current_eva_event(), Some("EVA_UNITREADY"));
    player.eva_player.as_ref().unwrap().player.sleep_until_end();
    std::thread::sleep(std::time::Duration::from_millis(600));
    let elapsed = u64::try_from(started.elapsed().as_millis()).unwrap();
    player.set_paused(false, 1_000 + elapsed);
    player.advance_voice_queue(eva, &assets, index);
    assert_eq!(player.current_eva_event(), Some("EVA_CONSTRUCTIONCOMPLETE"));
    player.stop_all();
}

#[test]
fn two_e1_acknowledgements_hold_two_shared_pool_events() {
    let Some(definitions) = crate::rules::retail_ini_fixture::retail_audio_definitions() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    player.set_volume(0.0);
    player.queue_unit_voice(3, "GIMove");
    player.queue_unit_voice(2, "GIMove");
    player.visit_unit_voice(2, definitions.sounds());
    player.visit_unit_voice(3, definitions.sounds());
    assert_eq!(
        player.arbiter.live_event_count(),
        2,
        "both Techno+4DC handles must own shared-pool events before service"
    );
    assert_eq!(player.arbiter.busy_channel_count(), 0);
    player.stop_all();
}

#[test]
fn a_deploy_conversion_keeps_the_speaking_units_line() {
    let Some(definitions) = crate::rules::retail_ini_fixture::retail_audio_definitions() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    player.set_volume(0.0);
    player.queue_unit_voice(3, "GISelect");
    player.visit_unit_voice(3, definitions.sounds());
    player.queue_unit_voice(3, "GIMove");
    player.visit_unit_voice(3, definitions.sounds());
    let line = player
        .arbiter
        .validate_loop_handle(HandleOwner::UnitVoice(3));
    assert!(line.is_some());

    player.move_unit_voice(3, 9);
    player.destroy_unit_voice(3);

    assert_eq!(
        player
            .arbiter
            .validate_loop_handle(HandleOwner::UnitVoice(9)),
        line,
        "the unit's destructor must not stop the line the building took"
    );
    assert_eq!(player.voice_queue.playing_for(9), Some("GISELECT"));
    assert_eq!(player.voice_queue.pending_for(9), Some("GIMOVE"));
    assert_eq!(player.pending_unit_voice_owners(), BTreeSet::from([9]));
    player.stop_all();
}

#[test]
fn unit_voice_does_not_cut_eva_stream() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    player.set_volume(0.0);
    let mut service = TestAudioService::default();
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);

    service.pump(
        &mut player,
        1_000,
        definitions.sounds(),
        definitions.eva(),
        &assets,
        audio_index,
    );
    assert!(player.play_eva(
        "EVA_UnitReady",
        None,
        definitions.eva(),
        &assets,
        audio_index
    ));
    assert!(player.eva_stream_busy());
    let eva_current = player.vox.current().cloned();
    assert!(eva_current.is_some());

    player.queue_unit_voice(7, "GISelect");
    player.visit_unit_voice(7, definitions.sounds());
    assert!(
        player
            .arbiter
            .validate_loop_handle(HandleOwner::UnitVoice(7))
            .is_some()
    );
    assert_eq!(player.voice_queue.playing_for(7), Some("GISELECT"));
    assert!(player.eva_stream_busy(), "unit voice cut the EVA stream");
    assert_eq!(player.vox.current().cloned(), eva_current);
    assert!(player.voices_active());

    player.stop_eva_stream();
    assert!(!player.eva_stream_busy());
    assert!(
        player
            .arbiter
            .validate_loop_handle(HandleOwner::UnitVoice(7))
            .is_some()
    );
    player.stop_all();
}

#[test]
fn stopped_eva_line_lets_the_queue_resume_after_the_gap() {
    let Some((_root, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
        return;
    };
    let Some(mut player) = SfxPlayer::new() else {
        return;
    };
    player.set_volume(0.0);
    let mut service = TestAudioService::default();
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);
    let mut pump = |player: &mut SfxPlayer, now| {
        service.pump(
            player,
            now,
            definitions.sounds(),
            definitions.eva(),
            &assets,
            audio_index,
        );
    };
    pump(&mut player, 1_000);
    assert!(player.play_eva(
        "EVA_UnitReady",
        None,
        definitions.eva(),
        &assets,
        audio_index
    ));
    assert!(player.eva_stream_busy());
    pump(&mut player, 1_100);
    player.stop_eva(true);
    assert!(player.play_eva(
        "EVA_LowPower",
        None,
        definitions.eva(),
        &assets,
        audio_index
    ));
    pump(&mut player, 1_600);
    assert!(player.vox.current().is_none(), "the gap runs from the stop");
    pump(&mut player, 1_700);
    assert_eq!(player.current_eva_event(), Some("EVA_LOWPOWER"));
    player.stop_all();
}

#[test]
#[ignore = "requires active-retail RA2_DIR and an audio output device"]
fn retail_power_on_position_stop_precedes_one_shot_release() {
    use std::time::{Duration, Instant};

    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets().unwrap();
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions().unwrap();
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);
    let entry = definitions.sounds().get("PowerOn").unwrap();
    assert_eq!(entry.control, 0);
    assert_eq!(entry.sounds, ["gpowon"]);
    let mut player = SfxPlayer::new().expect("selected regression requires audio output");
    let mut service = TestAudioService::default();
    let epoch = Instant::now();
    for position_first in [false, true] {
        player.stop_all();
        player
            .observe_pcm(PcmObservationConfig {
                sound_ids: vec!["PowerOn".into()],
                max_events: 1,
                max_samples_per_event: 262_144,
            })
            .unwrap();
        assert!(player.play_animation_sound_spatial(
            7,
            "PowerOn",
            SpatialGain::CENTRED_FULL,
            definitions.sounds(),
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            service.pump(
                &mut player,
                epoch.elapsed().as_millis() as u64,
                definitions.sounds(),
                definitions.eva(),
                &assets,
                audio_index,
            );
            if player.pcm_observer.as_ref().unwrap().pulled_nonzero() {
                break;
            }
            assert!(Instant::now() < deadline, "the device did not pull PowerOn");
            std::thread::sleep(Duration::from_millis(10));
        }
        let before = player.pcm_observer.as_ref().unwrap().recorded_samples();
        if position_first {
            player.update_looping_sound(7, None, definitions.sounds());
        }
        player.release_animation_sound(7);
        assert!(player.handle_sound_id(7).is_none());
        while !player.observed_pcm_settled() {
            service.pump(
                &mut player,
                epoch.elapsed().as_millis() as u64,
                definitions.sounds(),
                definitions.eva(),
                &assets,
                audio_index,
            );
            assert!(
                Instant::now() < deadline,
                "the device did not finish PowerOn"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let report = player.finish_pcm_observation().unwrap();
        assert!(!report.truncated);
        assert_eq!(report.outputs.len(), 1);
        let output = &report.outputs[0];
        assert!(output.source_ended && !output.truncated);
        assert_eq!(output.resolved_samples, ["gpowon"]);
        if position_first {
            assert!(
                output.sample_bits.len() < output.source_sample_count,
                "zero-gain position must cut the actual source short before Release"
            );
        } else {
            assert!(output.sample_bits.len() >= output.source_sample_count);
            assert!(
                output.sample_bits[before..]
                    .iter()
                    .any(|bits| f32::from_bits(*bits) != 0.0),
                "Release alone leaves the current one-shot audible"
            );
            assert_eq!(output.actions.last().unwrap().kind, "completed");
        }
        eprintln!(
            "PowerOn position_first={position_first}: before={before} pulled={} decoded={}",
            output.sample_bits.len(),
            output.source_sample_count
        );
    }
    player.stop_all();
}

#[test]
#[ignore = "requires active-retail RA2_DIR and an audio output device"]
fn retail_squid_one_shot_device_release_detach_and_hard_stop() {
    let mut service = TestAudioService::default();
    use std::io::Write;
    use std::time::{Duration, Instant};

    let (_root, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("explicit device witness requires active-retail assets");
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);
    let entry = definitions.sounds().get("SquidMove").unwrap();
    assert_eq!(entry.control, control::RANDOM);
    assert_eq!(entry.loop_count, 0);
    assert_eq!(entry.sounds, ["vsqumova", "vsqumovb"]);
    let mut player = SfxPlayer::new().expect("explicit witness requires an output device");
    let epoch = Instant::now();
    let mut reports = Vec::new();
    for operation in ["release", "detach", "hard_stop"] {
        player.stop_all();
        player
            .observe_pcm(PcmObservationConfig {
                sound_ids: vec!["SquidMove".to_owned()],
                max_events: 1,
                max_samples_per_event: 262_144,
            })
            .unwrap();
        assert!(player.play_animation_sound_spatial(
            7_u64,
            "SquidMove",
            SpatialGain::CENTRED_FULL,
            definitions.sounds()
        ));
        let deadline = Instant::now() + Duration::from_secs(10);
        loop {
            service.pump(
                &mut player,
                epoch.elapsed().as_millis() as u64,
                definitions.sounds(),
                definitions.eva(),
                &assets,
                audio_index,
            );
            if player.pcm_observer.as_ref().unwrap().pulled_nonzero() {
                break;
            }
            assert!(
                Instant::now() < deadline,
                "{operation}: real device did not pull nonzero PCM"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let before = player.pcm_observer.as_ref().unwrap().recorded_samples();
        match operation {
            "release" => player.release_animation_sound(7_u64),
            "detach" => player.detach_animation_sound(7_u64),
            _ => player.stop_animation_sound(7_u64),
        }
        assert!(player.handle_sound_id(7).is_none());
        while !player.observed_pcm_settled() {
            service.pump(
                &mut player,
                epoch.elapsed().as_millis() as u64,
                definitions.sounds(),
                definitions.eva(),
                &assets,
                audio_index,
            );
            assert!(
                Instant::now() < deadline,
                "{operation}: real device queue did not end"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
        let report = player.finish_pcm_observation().unwrap();
        assert!(!report.truncated);
        assert_eq!(report.outputs.len(), 1);
        let output = &report.outputs[0];
        assert!(output.source_ended && !output.truncated);
        assert_eq!(output.owner, Some(7));
        assert_eq!(output.resolved_samples.len(), 1);
        assert!(entry.sounds.contains(&output.resolved_samples[0]));
        assert!(
            output
                .sample_bits
                .iter()
                .all(|bits| f32::from_bits(*bits).is_finite())
        );
        if operation != "release" {
            assert!(
                output.sample_bits.len() < output.source_sample_count,
                "device continued the entire one-shot after {operation}"
            );
            assert!(
                matches!(output.actions.last().unwrap().kind, "stopped" | "completed"),
                "device completion and next state3 retirement may race"
            );
        } else {
            assert!(output.sample_bits.len() >= output.source_sample_count);
            assert!(
                output.sample_bits[before..]
                    .iter()
                    .any(|bits| f32::from_bits(*bits) != 0.0),
                "current playout must remain audible after {operation}"
            );
            assert_eq!(output.actions.last().unwrap().kind, "completed");
        }
        eprintln!(
            "SquidMove {operation}: sample={} before={before} pulled={} decoded={} source_ended={}",
            output.resolved_samples[0],
            output.sample_bits.len(),
            output.source_sample_count,
            output.source_ended
        );
        reports.push(
            serde_json::json!({"operation": operation, "samples_before_operation": before,
            "observation": report.into_json()}),
        );
    }
    player.queue_unit_voice(7, "SquidSelect");
    player.stop_all();
    assert!(player.voice_queue.pending_for(7).is_none());
    assert!(player.voice_queue.playing_for(7).is_none());
    assert!(player.looping_owners().is_empty());
    if let Some(path) = std::env::var_os("JIMAO_SFX_PCM_TEST_OUTPUT") {
        let path = std::path::PathBuf::from(path);
        assert!(
            path.is_absolute(),
            "witness output must name a scratch absolute path"
        );
        let bytes = serde_json::to_vec(
            &serde_json::json!({"schema_version": "jimao.sfx-device-control.v1",
            "point": "post_player_pre_device_mixer", "controls": reports}),
        )
        .unwrap();
        std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(path)
            .unwrap()
            .write_all(&bytes)
            .unwrap();
    }
}

#[test]
#[ignore = "requires active-retail RA2_DIR and an audio output device"]
fn retail_above_floor_gap_parks_the_record_until_the_next_start_pass() {
    use std::time::{Duration, Instant};
    let mut service = TestAudioService::default();
    let (_root, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("explicit device witness requires active-retail assets");
    let definitions = crate::rules::retail_ini_fixture::retail_audio_definitions()
        .expect("retail audio definitions");
    let loaded_index = crate::rules::retail_ini_fixture::retail_audio_index();
    let audio_index = loaded_index.map(|loaded| &loaded.index);
    let sounds = definitions.sounds();
    let entry = sounds.get("_Amb_OceanLight").unwrap();
    assert_eq!(
        entry.control,
        control::RANDOM | control::LOOP | control::ALL | control::AMBIENT
    );
    assert_eq!((entry.delay_ms, entry.sounds.len()), ((2000, 4000), 4));
    let mut player = SfxPlayer::new().expect("explicit witness requires an output device");
    assert!(player.play_animation_sound_spatial(
        7_u64,
        "_Amb_OceanLight",
        SpatialGain::CENTRED_FULL,
        sounds
    ));
    let event = player
        .arbiter
        .validate_loop_handle(HandleOwner::Positional(7))
        .unwrap();
    let token = player.arbiter.event_token(event).unwrap();
    let epoch = Instant::now();
    let deadline = epoch + Duration::from_secs(40);
    let mut pump = |player: &mut SfxPlayer| {
        service.pump(
            player,
            epoch.elapsed().as_millis() as u64,
            sounds,
            definitions.eva(),
            &assets,
            audio_index,
        );
        assert!(Instant::now() < deadline, "the device did not progress");
        std::thread::sleep(Duration::from_millis(5));
    };
    let parked_queue = |player: &SfxPlayer| {
        let output = &player.live[&event];
        assert_eq!(output.token, Some(token));
        output.parked.as_ref().unwrap().queue.count()
    };

    while !player.live.contains_key(&event) {
        pump(&mut player);
    }
    assert!(!player.pending.contains_key(&event));
    assert_eq!(parked_queue(&player), 3);

    while player.live.contains_key(&event) {
        pump(&mut player);
    }
    assert_eq!(
        player.arbiter.native_event_snapshot(event).unwrap()["state"],
        2,
        "OnChannelDone keeps the event through its gap"
    );
    assert_eq!(player.pending[&event].token, token);

    while !player.live.contains_key(&event) {
        pump(&mut player);
    }
    assert_eq!(parked_queue(&player), 2);
    player.stop_all();
}

pub(super) fn build_test_wav(
    sample_rate: u32,
    bits: u16,
    channels: u16,
    samples: &[u8],
) -> Vec<u8> {
    let data_size: u32 = samples.len() as u32;
    let fmt_size: u32 = 16;
    let byte_rate: u32 = sample_rate * channels as u32 * bits as u32 / 8;
    let block_align: u16 = channels * bits / 8;
    let riff_size: u32 = 4 + (8 + fmt_size) + (8 + data_size);

    let mut wav: Vec<u8> = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&fmt_size.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&byte_rate.to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&bits.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    wav.extend_from_slice(samples);
    wav
}

#[test]
fn test_decode_wav_16bit_mono() {

    let pcm: Vec<u8> = vec![0, 0, 0, 0, 0, 0, 0, 0];
    let wav = build_test_wav(22050, 16, 1, &pcm);
    let decoded = decode_wav(&wav, "test.wav").expect("should decode");
    assert_eq!(decoded.sample_rate, 22050);
    assert_eq!(decoded.channels, 2);
    assert_eq!(decoded.samples.len(), 8);
}

fn build_test_ima_wav(sample_rate: u32, channels: u16, block_align: u16, blocks: &[u8]) -> Vec<u8> {
    let data_size: u32 = blocks.len() as u32;
    let fmt_size: u32 = 20;
    let riff_size: u32 = 4 + (8 + fmt_size) + (8 + data_size);
    let samples_per_block: u16 = 1 + (block_align - 4 * channels) * 2 / channels;

    let mut wav: Vec<u8> = Vec::new();
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&riff_size.to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&fmt_size.to_le_bytes());
    wav.extend_from_slice(&0x0011u16.to_le_bytes());
    wav.extend_from_slice(&channels.to_le_bytes());
    wav.extend_from_slice(&sample_rate.to_le_bytes());
    wav.extend_from_slice(&(sample_rate / 2).to_le_bytes());
    wav.extend_from_slice(&block_align.to_le_bytes());
    wav.extend_from_slice(&4u16.to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&samples_per_block.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_size.to_le_bytes());
    wav.extend_from_slice(blocks);
    wav
}

const ABIRJ01A_TAIL_BLOCK: &[u8] = &[
    0xf8, 0xff, 0x01, 0x00, 0x17, 0xbc, 0x33, 0xa1, 0x1b, 0x00, 0x90, 0x3a, 0xb5, 0x2c, 0x92, 0x10,
    0xb2, 0x9c, 0x32, 0xb3, 0x2d, 0x21, 0xcb, 0x79, 0xa1, 0x0a, 0x31, 0xc0, 0x1a, 0x23, 0xbb, 0x4b,
    0xb2, 0x1b, 0x13, 0x11, 0xd9, 0x39, 0x92, 0xa9, 0x30, 0x90, 0x0a, 0x11, 0x11, 0x1a, 0x91, 0x09,
    0x11, 0x09, 0x00, 0x00,
];

#[test]
fn decode_wav_ima_adpcm_mono_matches_the_shared_block_decoder() {
    let wav = build_test_ima_wav(22050, 1, 52, ABIRJ01A_TAIL_BLOCK);
    let decoded = decode_wav(&wav, "ima.wav").expect("format tag 0x11 must decode");
    assert_eq!(decoded.sample_rate, 22050);
    assert_eq!(decoded.channels, 2, "mono is upmixed for playback");

    assert_eq!(decoded.samples.len(), 97 * 2);
    let want = crate::assets::ima_adpcm::decode_blocks(ABIRJ01A_TAIL_BLOCK, 1, 52);
    for (i, &s) in want.iter().enumerate() {
        let f = s as f32 / 32768.0;
        assert_eq!(decoded.samples[i * 2], f, "left at {i}");
        assert_eq!(decoded.samples[i * 2 + 1], f, "right at {i}");
    }
}

#[test]
fn decode_wav_ima_adpcm_stereo_keeps_the_channels_apart() {

    let mut block: Vec<u8> = vec![0x00, 0x10, 0x00, 0x00, 0x00, 0xF0, 0x00, 0x00];
    block.extend_from_slice(&[0x11, 0x22, 0x33, 0x44, 0x55, 0x66, 0x77, 0x00]);
    let wav = build_test_ima_wav(22050, 2, 16, &block);
    let decoded = decode_wav(&wav, "ima2.wav").expect("stereo IMA must decode");
    assert_eq!(decoded.channels, 2);

    assert_eq!(decoded.samples.len(), 18);
    assert_eq!(decoded.samples[0], 0x1000 as f32 / 32768.0);
    assert_eq!(decoded.samples[1], -4096.0 / 32768.0);
    let want = crate::assets::ima_adpcm::decode_blocks(&block, 2, 16);
    let got: Vec<i16> = decoded
        .samples
        .iter()
        .map(|&f| (f * 32768.0) as i16)
        .collect();
    assert_eq!(got, want);
}
