use super::dialog_page::InGameDialog;
use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::page::PageEvent;
use crate::ui::shell::restate::{self, RestateControl};

fn scenario_file_name(sim_runtime: &SimHost) -> Option<String> {
    let runtime = sim_runtime.runtime()?;
    Some(runtime.simulation.session().map_name().to_owned())
}

pub(crate) fn open(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
) {
    let Some(file_name) = scenario_file_name(&match_state.sim_runtime) else {
        log::info!("Mission briefing: no scenario file name to read MISSIONMD under");
        return;
    };
    let Some(assets) = process_assets.manager() else {
        return;
    };
    let Ok(selected) =
        crate::rules::retail_sources::select_ini(assets, assets.ini_roots().mission())
    else {

        return;
    };
    let key = crate::rules::campaign_loading::restate_briefing_key(&selected.ini, &file_name);
    let text = process_assets.csf_text(&key);
    match_state.match_presentation.restate_text = text;
    App::enter_in_game_menu_state(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        InGameMenuState::MissionBriefing,
    );
}

pub(crate) const DIALOG: InGameDialog = InGameDialog {
    id: restate::DIALOG,
    title: Some(restate::TITLE_LABEL),
    lower: (0x423, restate::RETURN_LABEL),
    label: "Active Restate Shell 10C",
    ui: super::dialog_page::shared_ui,
    ui_mut: super::dialog_page::shared_ui_mut,
    own_checkbox_sound: false,
    help_under_held: false,
    help_fallback: |_| "",
};

pub(crate) fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
) -> Option<restate::RestateLayout> {
    let layout = super::dialog_page::layout(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        restate::restate_layout,
    )?;
    let rect = |id| layout.rect(id);

    let presentation = &mut match_state.match_presentation;
    let briefing = std::mem::take(&mut presentation.restate_text);
    DIALOG.sync(
        &mut match_state.match_presentation,
        restate::spec,
        rect,
        |gui, root| {
            let content = RestateControl::Content.id();
            crate::ui::shell::page::set_text(
                gui,
                root,
                content,
                jimao_gui::Prop::Text,
                &briefing,
            );
        },
    );
    match_state.match_presentation.restate_text = briefing;
    Some(layout)
}

pub(super) fn pointer(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    down: Option<bool>,
) {
    let Some(layout) = super::dialog_page::layout(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        restate::restate_layout,
    ) else {
        return;
    };
    let rect = |id| layout.rect(id);
    let events = DIALOG.route(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        persistence,
        down,
        restate::spec,
        rect,
        super::dialog_page::no_sync,
    );
    if events.contains(&PageEvent::Activated(RestateControl::Return.id())) {

        App::enter_in_game_menu_state(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
            InGameMenuState::Closed,
        );
    }
}
