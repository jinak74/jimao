use super::coordinate_sound_tests::with_player;
use super::unit_voice_tests::retained_draws;
use super::*;
use crate::sim::rng::{MainRng, SimRng, trace_draws};
use serde_json::{Value, json};
use std::sync::Mutex;

fn main_hex<'a>(native: &'a Value, snapshot: &Value) -> &'a str {
    native["complete_rng_states"][snapshot["rng"]["main"].as_str().unwrap()]["bytes"]
        .as_str()
        .unwrap()
}

struct Allocation {
    pointer: u64,
    serial: u64,
    token: EventToken,
    sound: String,
    pan: i32,
}

fn assert_pool(player: &SfxPlayer, expected: &Value, allocations: &[Allocation], label: &str) {
    let events = expected["events"].as_array().unwrap();
    assert_eq!(
        player.arbiter.live_event_count(),
        expected["live_count"].as_u64().unwrap() as usize,
        "{label}: physical event census"
    );
    assert_eq!(
        player.arbiter.busy_channel_count(),
        events.iter().filter(|event| event["channel"] != 0).count(),
        "{label}: ordinary bound channels"
    );
    assert_eq!(
        player.pending.len(),
        events.iter().filter(|event| event["state"] == 0).count(),
        "{label}: retained requests"
    );
    assert_eq!(
        player.live.len(),
        events.iter().filter(|event| event["state"] == 3).count(),
        "{label}: retained outputs"
    );
    for allocation in allocations {
        let expected = events.iter().find(|event| {
            event["pointer"] == allocation.pointer && event["serial"] == allocation.serial
        });
        let Some(expected) = expected else {
            assert!(
                player.arbiter.is_token_retired(allocation.token),
                "{label}: retired allocation {}",
                allocation.sound
            );
            continue;
        };
        assert_eq!(expected["sound_name"], allocation.sound);
        assert!(matches!(expected["state"].as_u64(), Some(0 | 3 | 4)));
        let actual = player
            .arbiter
            .native_event_snapshot(allocation.token.event)
            .unwrap();
        assert_eq!(actual["state"], expected["state"], "{label}: event state");
        assert_eq!(actual["flags"], expected["flags"], "{label}: event flags");
        assert_eq!(actual["serial"], allocation.token.serial);
        assert_eq!(
            actual["volume_current_fixed"], expected["volume_fixed16"],
            "{label}: entry gain"
        );
        assert_eq!(
            actual["pan_current_fixed"].as_i64().unwrap() >> 16,
            i64::from(allocation.pan),
            "{label}: centered request"
        );
        if let Some(output) = player.live.get(&allocation.token.event) {
            let shifts = output.parked.as_ref().unwrap().shifts.unwrap();
            assert_eq!(
                i64::from(shifts.frequency_pct),
                expected["pitch"].as_i64().unwrap()
            );
            assert_eq!(
                i64::from(shifts.volume_shift_pct),
                expected["volume_shift"].as_i64().unwrap()
            );
            assert_eq!(
                i64::from(output.gain.buffer_linear),
                expected["channel_parameters"]["volume_words"][1]
                    .as_i64()
                    .unwrap()
                    >> 16,
                "{label}: admitted channel gain"
            );
        }
    }
}
