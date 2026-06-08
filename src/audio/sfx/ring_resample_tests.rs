use super::*;
use crate::rules::ini_parser::IniFile;
use std::num::NonZero;

fn ring_source(frames: usize, shifts: PlayShifts) -> RingSource {
    let registry = SoundRegistry::from_ini(&IniFile::from_str(
        "[SoundList]\n1=Test\n[Test]\nSounds=body\n",
    ));
    let entry = registry.get("Test").unwrap();
    let mut draws = PlaybackDraws::new(|low, _| low);
    let loaded = LoadedPlayback::load(entry, &mut draws, |_| {
        Some(DecodedAudio {
            samples: vec![0.25; frames * 2].into(),
            sample_rate: 22_050,
            channels: 2,
            native_channels: 1,
            native_sample_bytes: 2,
        })
    })
    .unwrap();
    let mut cursor = PlaylistCursor::new(loaded.selected.clone(), entry.control, (0, 0), 1);
    let initial = cursor.prepare(&mut draws, true).unwrap();
    RingSource::new(loaded, cursor, initial, draws, shifts, 0x2000, None)
        .unwrap()
        .0
}

fn seconds_until_empty(frames: usize, shifts: PlayShifts) -> Option<f64> {
    const DEVICE: u32 = 192_000;
    let (mixer, mut device) =
        rodio::mixer::mixer(NonZero::new(2).unwrap(), NonZero::new(DEVICE).unwrap());
    let player = rodio::Player::connect_new(&mixer);
    player.append(ring_source(frames, shifts));
    for period in 1..=DEVICE as usize * 3 / 2048 {
        device.by_ref().take(2048 * 2).for_each(drop);
        if player.empty() {
            return Some((period * 2048) as f64 / f64::from(DEVICE));
        }
    }
    None
}

#[test]
fn shifted_cues_empty_their_player_on_a_192_khz_device() {

    let shifts = PlayShifts {
        frequency_pct: 103,
        volume_shift_pct: 0,
        predelay_ms: 0,
    };
    let rate = shifts.shifted_sample_rate(22_050);
    assert_eq!(rate, 22_711);

    for (frames, limit_s) in [(529, 0.5), (33_075, 2.0)] {
        let seconds = seconds_until_empty(frames, shifts);
        assert!(
            seconds.is_some_and(|s| s <= limit_s),
            "{frames}-frame cue at {rate} Hz emptied after {seconds:?} device seconds"
        );
    }
}
