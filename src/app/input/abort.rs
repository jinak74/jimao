use super::dialog_page::InGameDialog;
use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::ui::pause_menu::{AbortConfirmAction, resolve_abort_action};
use crate::ui::shell::abort::{self, AbortButton, AbortLayout, AbortSecondary, abort_layout};
use crate::ui::shell::page::PageEvent;

fn select_abort_secondary(match_state: &MatchState) -> AbortSecondary {
    secondary_for(
        match_state.session_mode(),
        match_state.startup.installed_campaign().is_some(),
        match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation),
    )
}

fn secondary_for(
    mode: SessionMode,
    campaign_installed: bool,
    sim: Option<&crate::sim::world::Simulation>,
) -> AbortSecondary {
    let live_humans = sim.map_or(0, |sim| {
        sim.houses()
            .values()
            .filter(|house| house.is_human() && !house.is_defeated())
            .count()
    });
    let local_defeated = sim.is_some_and(|sim| sim.local_player_defeated());
    let secondary = AbortSecondary::for_mode(
        (mode == SessionMode::Campaign).then_some(campaign_installed),
        mode.is_network(),
        live_humans,
        local_defeated,
    );

    if secondary == AbortSecondary::Observe
        && sim.is_some_and(crate::sim::world::Simulation::local_house_has_teammate)
    {
        AbortSecondary::Hidden
    } else {
        secondary
    }
}

pub(crate) fn on_open(match_state: &mut MatchState) {
    match_state.match_presentation.abort_secondary = select_abort_secondary(match_state);
}

pub(crate) const DIALOG: InGameDialog = InGameDialog {
    id: abort::DIALOG,
    title: None,
    lower: (0x686, ("GUI:ResumeMission", "Resume Mission")),
    label: "Active Abort Shell B6",
    ui: super::dialog_page::shared_ui,
    ui_mut: super::dialog_page::shared_ui_mut,
    own_checkbox_sound: false,
    help_under_held: false,
    help_fallback: |_| "",
};

pub(crate) fn current_abort_layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<AbortLayout> {
    let secondary = match_state.match_presentation.abort_secondary;
    super::dialog_page::layout(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        |w, h, shell, size| abort_layout(w, h, shell, size, secondary),
    )
}

pub(crate) fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> Option<AbortLayout> {
    let layout = current_abort_layout(platform, renderer, frontend, match_state, persistence)?;
    let nodes = || abort::spec(layout.secondary_kind);
    let rect_of = |id| layout.rect(id);
    DIALOG.sync(
        &mut match_state.match_presentation,
        nodes,
        rect_of,
        super::dialog_page::no_sync,
    );
    Some(layout)
}

pub(super) fn pointer(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    down: Option<bool>,
) {
    let Some(layout) = current_abort_layout(platform, renderer, frontend, match_state, persistence)
    else {
        return;
    };
    let nodes = || abort::spec(layout.secondary_kind);
    let events = DIALOG.route(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        persistence,
        down,
        nodes,
        |id| layout.rect(id),
        super::dialog_page::no_sync,
    );
    for event in events {
        if let PageEvent::Activated(id) = event
            && let Some(button) = AbortButton::from_id(id)
        {
            activate(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                button,
            );
        }
    }
}

pub(crate) fn activate(
    platform: &mut PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    button: AbortButton,
) {
    let Some(layout) = current_abort_layout(platform, renderer, frontend, match_state, persistence)
    else {
        return;
    };
    let action = match (button, layout.secondary_kind) {
        (AbortButton::Leave, AbortSecondary::Observe) => AbortConfirmAction::LeaveDestruct,
        (AbortButton::Leave, _) => AbortConfirmAction::Leave,
        (AbortButton::Secondary, AbortSecondary::Restart) => AbortConfirmAction::Restart,
        (AbortButton::Secondary, AbortSecondary::Observe) => AbortConfirmAction::Observe,
        (AbortButton::Secondary, AbortSecondary::Hidden) => return,
        (AbortButton::Resume, _) => AbortConfirmAction::Cancel,
    };
    App::apply_in_game_modal_outcome(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        resolve_abort_action(action),
    );
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn observe_counts_undefeated_humans_and_the_local_house() {
        let mut sim = Simulation::new();
        let names = ["Local", "Peer", "Ai"];
        let ids = names.map(|name| sim.intern(name));
        for (index, id) in ids.iter().enumerate() {
            sim.houses_mut_for_test().register(HouseState::new(
                *id,
                index as i32,
                None,
                index < 2,
                0,
                10,
            ));
        }
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(ids[0]));
        let secondary = |sim: &Simulation, mode| secondary_for(mode, false, Some(sim));
        assert_eq!(secondary(&sim, SessionMode::Lan), AbortSecondary::Observe);
        assert_eq!(secondary(&sim, SessionMode::Jol), AbortSecondary::Observe);
        assert_eq!(
            secondary(&sim, SessionMode::Skirmish),
            AbortSecondary::Hidden
        );
        assert_eq!(
            secondary_for(SessionMode::Campaign, true, Some(&sim)),
            AbortSecondary::Restart
        );

        sim.houses_mut_for_test()
            .get_mut(&ids[1])
            .unwrap()
            .set_is_defeated_for_test(true);
        assert_eq!(secondary(&sim, SessionMode::Lan), AbortSecondary::Hidden);
    }

    #[test]
    fn a_player_whose_teammate_still_plays_their_house_only_leaves() {

        let secondary = |admitted: &[i8]| {
            let mut sim = Simulation::new();
            let ids = ["Shared", "Rival"].map(|name| sim.intern(name));
            for (index, id) in ids.iter().enumerate() {
                sim.houses_mut_for_test().register(HouseState::new(
                    *id,
                    index as i32,
                    None,
                    true,
                    0,
                    10,
                ));
            }
            let session = sim.session_mut_for_test();
            session.set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Lan);
            session.install_network_timing(10);
            session.set_current_house_for_test(Some(ids[0]));
            session.install_shared_house_sources_for_test(vec![0, 0, 1], Some(0));
            sim.network_command_queues().install_timing(
                0,
                std::num::NonZeroU8::new(5).unwrap(),
                admitted.iter().copied(),
            );
            secondary_for(SessionMode::Lan, false, Some(&sim))
        };
        assert_eq!(secondary(&[0, 1, 2]), AbortSecondary::Hidden);

        assert_eq!(secondary(&[0, 2]), AbortSecondary::Observe);
    }
}
