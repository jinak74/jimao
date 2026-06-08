use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::skirmish_session::MultiplayerShellRuntime;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;

const TAUNT_INTERVAL_MS: i32 = 5000;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct TauntClock {
    last_ms: Option<u32>,
}

impl TauntClock {

    pub(crate) fn admits(self, now_ms: u64) -> bool {
        self.last_ms
            .is_none_or(|last| (now_ms as u32).wrapping_sub(last) as i32 > TAUNT_INTERVAL_MS)
    }

    pub(crate) fn sent(&mut self, now_ms: u64) {
        self.last_ms = Some(now_ms as u32);
    }
}

fn taunt_byte(country: u16, number: u8) -> u8 {
    ((country as u8) << 4) | (number & 0xF)
}

pub(crate) fn execute(
    shell_runtime: &mut MultiplayerShellRuntime,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    number: u8,
    now_ms: u64,
) {
    let mode = match_state.session_mode();
    if !mode.is_network() {
        return;
    }
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    if sim.local_player_defeated() {
        return;
    }
    let Some(local) = sim.session().current_house() else {
        return;
    };
    let country = sim
        .houses()
        .get(&local)
        .and_then(|house| house.country())
        .and_then(|country| {
            runtime
                .resources
                .rules
                .country_index(sim.interner().resolve(country))
        });
    if !shell_runtime.admit_taunt(mode, now_ms) {
        return;
    }

    let byte = taunt_byte(country.map_or(0, |index| index.0), number);
    let pattern = runtime
        .resources
        .rules
        .country_taunt_pattern_by_index(u16::from(byte >> 4))
        .map(str::to_owned);
    play(process_assets, audio, byte, pattern.as_deref());
}

pub(crate) fn receive(
    shell_runtime: &MultiplayerShellRuntime,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    byte: u8,
) {
    let mode = match_state.session_mode();
    if shell_runtime.taunts_on(mode) == Some(true) {
        let pattern = match_state
            .sim_runtime
            .runtime()
            .and_then(|runtime| {
                runtime
                    .resources
                    .rules
                    .country_taunt_pattern_by_index(u16::from(byte >> 4))
            })
            .map(str::to_owned);
        play(process_assets, audio, byte, pattern.as_deref());
    }
}

fn play(
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    byte: u8,
    pattern: Option<&str>,
) {
    if let (Some(sfx), Some(assets)) = (audio.sfx_player.as_mut(), process_assets.manager()) {
        sfx.play_taunt(byte, assets, pattern);
    }
}

#[cfg(all(test, tests_app_input_d_z))]
mod tests {
    use super::*;

    #[test]
    fn the_clock_admits_the_first_taunt_then_one_per_five_seconds() {
        let fresh = TauntClock::default();
        assert!(fresh.admits(0), "-1 admits at any time");
        let mut sent = TauntClock::default();
        sent.sent(10_000);
        assert!(!sent.admits(15_000), "5000 ms is not more than 5000");
        assert!(sent.admits(15_001));
        assert!(!sent.admits(9_000), "an earlier time is a negative delta");
        let mut wrapped = TauntClock::default();
        wrapped.sent(u64::from(u32::MAX - 1_000));
        assert!(!wrapped.admits(1u64 << 32), "1001 ms across the wrap");
        assert!(
            wrapped.admits((1u64 << 32) + 4_000),
            "5001 ms across the wrap"
        );
    }

    #[test]
    fn the_byte_packs_the_country_over_the_taunt_number() {
        assert_eq!(taunt_byte(0, 1), 0x01);
        assert_eq!(taunt_byte(8, 8), 0x88);
        assert_eq!(taunt_byte(9, 3), 0x93);
    }
}
