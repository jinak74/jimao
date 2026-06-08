use super::dialog_page::InGameDialog;
use crate::app::App;
use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::session::SessionMode;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::sim_host::SimWrite;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::house_ui::HouseUiSources;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ExecutionTopology;
use crate::sim::world::Simulation;
use crate::ui::pause_menu::InGameMenuState;
use crate::ui::shell::diplomacy::{
    self, DIPLOMACY_ROWS, DiplomacyAlliesBox, DiplomacyChatBox, DiplomacyControl, DiplomacyLayout,
    DiplomacyRow, DiplomacyView, diplomacy_layout,
};
use crate::ui::shell::page::PageEvent;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum DiplomacyRequest {

    SidebarButton,

    Hotkey,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum RequestedState {
    Nothing,

    Diplomacy,

    MissionBriefing,
}

pub(crate) fn requested_state(
    request: DiplomacyRequest,
    topology: ExecutionTopology,
    rule_policy: RulePolicy,
) -> RequestedState {
    match request {
        DiplomacyRequest::Hotkey if rule_policy.uses_campaign_diplomacy() => {
            RequestedState::Nothing
        }
        DiplomacyRequest::Hotkey => RequestedState::Diplomacy,
        DiplomacyRequest::SidebarButton
            if rule_policy.uses_campaign_diplomacy()
                || (topology.is_lockstep()
                    && rule_policy.restates_mission_for_network_diplomacy()) =>
        {
            RequestedState::MissionBriefing
        }
        DiplomacyRequest::SidebarButton => RequestedState::Diplomacy,
    }
}

pub(crate) fn open(
    platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &mut PersistenceState,
    request: DiplomacyRequest,
) {
    let mode = match_state.session_mode();
    let (topology, rule_policy) = match_state.sim_runtime.runtime().map_or_else(
        || (mode.execution_topology(), mode.stock_rule_policy(None)),
        |runtime| {
            let session = runtime.simulation.session();
            (session.execution_topology(), session.rule_policy())
        },
    );
    match requested_state(request, topology, rule_policy) {
        RequestedState::Nothing => {}
        RequestedState::Diplomacy => {
            App::enter_in_game_menu_state(
                platform,
                renderer,
                frontend,
                match_state,
                process_assets,
                audio,
                persistence,
                InGameMenuState::Diplomacy,
            );
        }
        RequestedState::MissionBriefing => crate::app::input::restate::open(
            platform,
            renderer,
            frontend,
            match_state,
            process_assets,
            audio,
            persistence,
        ),
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DiplomacyRules<'a> {

    pub allies_allowed: bool,

    pub quick_coop: bool,

    pub local_inactive: bool,

    pub listeners: &'a [bool],
}

pub(crate) struct ResolvedRows {
    pub rows: Vec<Option<DiplomacyRow>>,

    pub allies_header: bool,

    pub chat_header: bool,
}

fn house_for_row(row: usize, player_index: usize) -> usize {
    match row {
        0 => player_index,
        row if row == player_index => 0,
        row => row,
    }
}

pub(crate) fn resolve_rows(
    sim: &Simulation,
    rules: &RuleSet,
    switches: DiplomacyRules,
    sources: &HouseUiSources<'_>,
    country_name: impl Fn(InternedId) -> Option<String>,
) -> ResolvedRows {
    let empty = ResolvedRows {
        rows: Vec::new(),
        allies_header: false,
        chat_header: false,
    };
    let order = sim.houses().order();
    let rule_policy = sim.session().rule_policy();
    let Some(local) = sim.session().current_house() else {
        return empty;
    };
    let Some(player_index) = sim.houses().index_of(local) else {
        return empty;
    };
    let allied = |asker, other| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            asker,
            other,
        )
    };
    let multiplay = |house: InternedId| {
        sim.houses()
            .get(&house)
            .and_then(|state| state.country())
            .is_some_and(|country| rules.country_multiplay(sim.interner().resolve(country)))
    };
    let house_for_row = |row| house_for_row(row, player_index);
    let allies_shown =
        switches.allies_allowed && !sim.session().is_observer_house(local) && !switches.quick_coop;
    let mut allies_header = false;
    let mut chat_header = false;

    let mut rows: Vec<_> = (0..order.len().max(DIPLOMACY_ROWS))
        .map(|row| {
            let house = *order.get(house_for_row(row))?;
            let state = sim.houses().get(&house)?;

            if !multiplay(house) {
                return None;
            }
            let human = state.is_controlled_by_human(rule_policy);
            let allies = (row > 0 && allies_shown).then(|| {
                allies_header = true;
                DiplomacyAlliesBox {
                    checked: allied(local, house),
                    partner: allied(house, local),
                    enabled: !switches.local_inactive && human,
                }
            });
            if row > 0 && human {
                chat_header = true;
            }

            let chat = (row > 0 && human && !state.left_game()).then(|| DiplomacyChatBox {
                checked: switches.local_inactive
                    || switches
                        .listeners
                        .get(house_for_row(row))
                        .copied()
                        .unwrap_or(false),
                enabled: !switches.local_inactive,
            });

            if house != local && state.multiplay_passive() {
                return Some(DiplomacyRow {
                    insignia: None,
                    name: String::new(),
                    rgb: [0; 3],
                    kills: None,
                    allies,
                    chat,
                });
            }
            let is_observer = sim.session().is_observer_house(house);

            let named = |name| sources.named_scheme_rgb(name).unwrap_or([0xFF; 3]);
            let rgb = if is_observer {
                named("LightGrey")
            } else if state.is_defeated() {
                named("Grey")
            } else {
                sources.text_rgb(sim, house)
            };
            let insignia = if is_observer {
                crate::app::frontend::skirmish_shell_render::flag_pcx_for_side_item_data(-3)
                    .map(str::to_owned)
            } else {
                state
                    .country()
                    .and_then(|country| {
                        rules.country_flag_surface(sim.interner().resolve(country))
                    })
                    .or_else(|| {
                        state
                            .country()
                            .and_then(|country| {
                                rules.country_index(sim.interner().resolve(country))
                            })
                            .and_then(|index| {
                                crate::app::frontend::skirmish_shell_render::flag_pcx_for_side_item_data(
                                    i32::from(index.0),
                                )
                            })
                            .map(str::to_owned)
                    })
            };
            Some(DiplomacyRow {
                insignia,
                name: sources.ui_name(sim, house, state.country(), &country_name),
                rgb,

                kills: Some(state.stats().kills() as i32),

                allies: allies.filter(|_| !state.is_defeated()),
                chat,
            })
        })
        .collect();

    while rows.len() > DIPLOMACY_ROWS && rows.last().is_some_and(Option::is_none) {
        rows.pop();
    }
    ResolvedRows {
        rows,
        allies_header,
        chat_header,
    }
}

pub(crate) fn view(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
) -> DiplomacyView {
    let mut view = DiplomacyView::default();
    let mode = match_state.session_mode();
    let (Some(sim), Some(rules)) = (
        match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation),
        crate::app::state::active_rules(frontend, match_state),
    ) else {
        return view;
    };
    let computer = process_assets.csf_text("TXT_COMPUTER");
    let listeners: Vec<_> = (0..sim.houses().order().len())
        .map(|index| match_state.match_presentation.chat.listens(index))
        .collect();
    let switches = DiplomacyRules {
        allies_allowed: rules.general.allies_allowed,
        quick_coop: false,
        local_inactive: sim.local_player_defeated(),
        listeners: &listeners,
    };
    let resolved = resolve_rows(
        sim,
        rules,
        switches,
        &HouseUiSources::from_state(frontend, match_state, &process_assets.csf, &computer),
        |country| {
            crate::app::presentation::house_ui::country_display_name(
                frontend,
                match_state,
                &process_assets.csf,
                sim,
                country,
            )
        },
    );
    let paging = match_state.match_presentation.diplomacy_page;
    let range = paging.range(resolved.rows.len(), DIPLOMACY_ROWS);
    view.first_row = range.start;
    view.page_index = paging.index(resolved.rows.len(), DIPLOMACY_ROWS);
    view.page_count = crate::ui::shell::paging::RowPage::count(resolved.rows.len(), DIPLOMACY_ROWS);
    view.rows =
        std::array::from_fn(|slot| resolved.rows.get(range.start + slot).cloned().flatten());
    view.allies_header = resolved.allies_header;
    view.chat_header = resolved.chat_header;
    if mode.execution_topology().is_lockstep() {

        view.mode_name = match_state
            .jol_match
            .as_ref()
            .and_then(|round| {
                crate::skirmish_modes::mode_by_id(
                    &frontend.skirmish_modes,
                    round.replay_start().0.mode.id,
                )
            })
            .map(|mode| process_assets.csf_text(&mode.ui_name_key));
    }

    view.taunts = frontend.multiplayer_shell_runtime.taunts_on(mode);
    view.map_name = if mode.execution_topology().is_lockstep() {
        let map_file = sim.session().map_name();
        frontend.scenario_catalog.display_name(map_file)
            .unwrap_or(map_file)
    } else {
        crate::app::frontend::skirmish_shell_render::skirmish_selected_map_name(frontend)
            .unwrap_or_default()
    }
    .to_owned();
    view
}

pub(crate) const DIALOG: InGameDialog = InGameDialog {
    id: diplomacy::DIALOG,
    title: Some(diplomacy::TITLE_LABEL),
    lower: (0x423, diplomacy::RETURN_LABEL),
    label: "Active Diplomacy Shell 73",
    ui: super::dialog_page::shared_ui,
    ui_mut: super::dialog_page::shared_ui_mut,

    own_checkbox_sound: true,
    help_under_held: false,
    help_fallback: |_| "",
};

pub(crate) fn layout(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> Option<DiplomacyLayout> {
    super::dialog_page::layout(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
        diplomacy_layout,
    )
}

pub(crate) fn sync(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
) -> Option<(DiplomacyLayout, DiplomacyView)> {
    let layout = layout(platform, renderer, frontend, match_state, persistence)?;
    let view = view(frontend, match_state, process_assets);
    let rect = |id| view.rect(&layout, id);
    let sync = |gui: &mut jimao_gui::Gui, root| view.sync(&layout, gui, root);
    DIALOG.sync(
        &mut match_state.match_presentation,
        diplomacy::spec,
        rect,
        sync,
    );
    Some((layout, view))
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
    let Some(layout) = layout(platform, renderer, frontend, match_state, persistence) else {
        return;
    };
    let view = view(frontend, match_state, process_assets);
    let rect = |id| view.rect(&layout, id);
    let sync = |gui: &mut jimao_gui::Gui, root| view.sync(&layout, gui, root);
    for event in DIALOG.route(
        platform,
        renderer,
        frontend,
        match_state,
        process_assets,
        &mut audio.sfx_player,
        persistence,
        down,
        diplomacy::spec,
        rect,
        sync,
    ) {
        let (PageEvent::Activated(id) | PageEvent::Toggled(id, _)) = event else {
            continue;
        };
        match DiplomacyControl::from_id(id) {

            Some(DiplomacyControl::Return) => {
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
            Some(control @ (DiplomacyControl::PreviousPage | DiplomacyControl::NextPage)) => {
                match_state.match_presentation.diplomacy_page.change(
                    control == DiplomacyControl::NextPage,
                    view.page_count * DIPLOMACY_ROWS,
                    DIPLOMACY_ROWS,
                );
                platform.window.request_redraw();
            }
            Some(DiplomacyControl::Chat(row)) => toggle_chat_box(
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                &view,
                row,
            ),
            Some(DiplomacyControl::Allies(row)) => press_allies_box(
                frontend,
                match_state,
                process_assets,
                &mut audio.sfx_player,
                &view,
                row,
            ),
            Some(DiplomacyControl::Taunts) => {
                toggle_taunts_box(frontend, match_state, process_assets, &mut audio.sfx_player)
            }
            _ => {}
        }
    }
}

fn press_allies_box(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    view: &DiplomacyView,
    row: usize,
) {
    let logical_row = view.first_row + row;
    let Some(house) = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let player = sim.houses().index_of(sim.session().current_house()?)?;
        sim.houses()
            .order()
            .get(house_for_row(logical_row, player))
            .copied()
    }) else {
        return;
    };
    play_checkbox_sound(frontend, match_state, process_assets, sfx_player);
    ally(&mut match_state.sim_runtime, house);
}

fn play_checkbox_sound(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    App::play_shell_rules_sound(frontend, match_state, process_assets, sfx_player, |rules| {
        rules.general.gui_checkbox_sound.as_deref()
    });
}

pub(crate) fn ally(sim_runtime: &mut SimHost, house: InternedId) {
    let Some(local) = crate::app::input::commands::preferred_command_owner(sim_runtime) else {
        return;
    };
    let Some(runtime) = sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let rules = &runtime.resources.rules;
    let sim = &mut runtime.simulation;
    if !alliance_change_allowed(sim.session(), rules) {
        return;
    }
    let Some(index) = sim.houses().index_of(house) else {
        return;
    };
    crate::app::input::commands::schedule_command_in_sim(
        sim,
        &local,
        crate::sim::command::Command::Ally {
            house_index: index as i32,
        },
    );
}

fn alliance_change_allowed(
    session: &crate::sim::scenario_session::ScenarioSession,
    rules: &RuleSet,
) -> bool {
    session.rule_policy().allows_manual_alliances()
        && !session.fixed_alliance()
        && rules.general.allies_allowed
        && rules.general.ally_change_allowed
        && session.game_options().ally_change_allowed
}

pub(crate) fn toggle_alliance_hotkey(frontend: &FrontendState, match_state: &mut MatchState) {
    let first = crate::app::input::dispatch::selected_stable_ids_in_order(
        match_state
            .sim_runtime
            .runtime()
            .map(|runtime| &runtime.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    )
    .first()
    .copied();
    let Some(owner) = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let local = sim.session().current_house()?;
        if sim.houses().get(&local)?.is_defeated() {
            return None;
        }
        let owner = sim.entities().get(first?)?.owner();
        (owner != local && sim.houses().get(&owner)?.is_human()).then_some(owner)
    }) else {
        return;
    };
    ally(&mut match_state.sim_runtime, owner);
}

fn toggle_chat_box(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    view: &DiplomacyView,
    row: usize,
) {
    let logical_row = view.first_row + row;
    let Some(chat) = view.rows.get(row).and_then(|row| row.as_ref()?.chat) else {
        return;
    };
    let Some(index) = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        let player = sim.houses().index_of(sim.session().current_house()?)?;

        Some(house_for_row(logical_row, player))
    }) else {
        return;
    };
    match_state
        .match_presentation
        .chat
        .set_listens(index, !chat.checked);
    play_checkbox_sound(frontend, match_state, process_assets, sfx_player);
}

fn toggle_taunts_box(
    frontend: &mut FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
) {
    let mode = match_state.session_mode();
    let runtime = &mut frontend.multiplayer_shell_runtime;
    let Some(on) = runtime.taunts_on(mode) else {
        return;
    };
    runtime.set_taunts_on(mode, !on);
    play_checkbox_sound(frontend, match_state, process_assets, sfx_player);
}

#[cfg(all(test, tests_app_input_d_z))]
#[path = "diplomacy_tests.rs"]
mod tests;
