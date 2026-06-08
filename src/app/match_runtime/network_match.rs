pub(crate) fn frame_budget(
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<u16> {
    let timing = match_state
        .sim_runtime
        .runtime()?
        .simulation
        .session()
        .network_command_timing()?;
    Some(timing.frames_per_second())
}

pub(crate) fn game_frame_ms(
    platform: &crate::app::PlatformState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Option<f32> {
    let speed = crate::sim::game_options::clamp_game_speed(
        match_state
            .sim_runtime
            .runtime()?
            .simulation
            .session()
            .game_options()
            .game_speed,
    );
    platform
        .frame_pacer
        .budget_ms(speed, frame_budget(match_state))
}
