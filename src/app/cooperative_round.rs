use crate::app::frontend::skirmish_session::cooperative::CooperativeMissionRow;

pub(crate) fn applies(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    match_state.session_mode().is_network()
        && match_state
            .sim_runtime
            .runtime()
            .and_then(|runtime| runtime.simulation.session().multiplayer_mode_class())
            == Some(crate::skirmish_modes::MpModeClass::Cooperative)
}

pub(crate) fn mission_ended(
    platform: &crate::app::state::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &mut crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    persistence: &crate::app::persistence::PersistenceState,
    elapsed_ticks: i32,
) {
    let Some(sim) = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| &runtime.simulation)
    else {
        return;
    };
    let won = sim.cooperative_humans_won();
    let rows: Vec<CooperativeMissionRow> = sim
        .cooperative_score_rows()
        .into_iter()
        .map(|row| CooperativeMissionRow {
            name: crate::app::presentation::house_ui::house_ui_name(
                frontend,
                match_state,
                process_assets,
                row.owner,
            )
            .map(|name| crate::util::native_string::narrow_utf16_c_string(name.encode_utf16()))
            .unwrap_or_default(),
            kills: row.kills as i32,
            built: row.built as i32,
            lost: row.losses as i32,
            score: row.score,
        })
        .collect();
    if won {
        let house = [(-1, -1); 2];

        let missing = CooperativeMissionRow::default();
        let rows = [
            rows.first().unwrap_or(&missing),
            rows.get(1).unwrap_or(&missing),
        ];
        if let Some(saved) =
            frontend
                .multiplayer_shell_runtime
                .record_cooperative_win(rows, elapsed_ticks, house)
        {
            crate::app::input::messages::post_cooperative_save_result(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                saved,
            );
        }
    }
    let next = frontend
        .multiplayer_shell_runtime
        .cooperative_next_scenario_token()
        .map(|token| format!("{token}.MAP"));
    let index = next.and_then(|file| {
        frontend
            .scenario_catalog
            .records()
            .iter()
            .position(|record| record.file_name == file)
    });
    if let Some(index) = index {
        frontend.multiplayer_shell_runtime.set_scenario_index(index);
    }
}
