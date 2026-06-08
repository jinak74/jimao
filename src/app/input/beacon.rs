use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::beacons::{self, BeaconTarget};
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BeaconModeRequest {

    Toggle,

    Off,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct DisplayModes {
    pub(crate) repair: bool,
    pub(crate) sell: bool,
    pub(crate) beacon: bool,
}

pub(crate) fn place_beacon_mode_transition(
    request: BeaconModeRequest,
    modes: DisplayModes,
    placement_armed: bool,
    can_place: bool,
) -> Option<DisplayModes> {
    let target = match request {
        BeaconModeRequest::Toggle => !modes.repair,
        BeaconModeRequest::Off => false,
    };
    if target == modes.beacon || placement_armed {
        return None;
    }
    Some(DisplayModes {
        repair: false,
        sell: false,
        beacon: target && can_place,
    })
}

pub(crate) fn set_place_beacon_mode(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    request: BeaconModeRequest,
) {
    let gadgets = &match_state.match_presentation.sidebar_gadget_state;
    let modes = DisplayModes {
        repair: gadgets.repair_mode_on,
        sell: gadgets.sell_mode_on,
        beacon: gadgets.place_beacon_mode_on,
    };
    let can_place = beacons::local_house_index(&match_state.sim_runtime)
        .is_some_and(|house| match_state.match_presentation.beacons.can_place(house));
    let Some(next) = place_beacon_mode_transition(
        request,
        modes,
        match_state.input.armed_building_type().is_some(),
        can_place,
    ) else {
        return;
    };
    let gadgets = &mut match_state.match_presentation.sidebar_gadget_state;
    gadgets.repair_mode_on = next.repair;
    gadgets.sell_mode_on = next.sell;
    gadgets.place_beacon_mode_on = next.beacon;
    gadgets.power_mode_on = false;
    if next.beacon {
        crate::app::input::dispatch::unselect_all(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
    }
}

pub(crate) fn execute_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    if beacons::feedback_mode(match_state.session_mode()) {
        enter_placement_mode(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
    }
}

pub(crate) fn enter_placement_mode(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let defeated = match_state
        .sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.local_player_defeated());
    if !defeated {
        set_place_beacon_mode(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            BeaconModeRequest::Toggle,
        );
    }
}

pub(crate) fn mode_active(presentation: &MatchPresentationState) -> bool {
    presentation.sidebar_gadget_state.place_beacon_mode_on
}

fn cell_coord(sim_runtime: &SimHost, cell: (u16, u16)) -> [i32; 3] {
    let level = sim_runtime
        .runtime()
        .and_then(|runtime| runtime.simulation.resolved_terrain())
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .map_or(0, |cell| i32::from(cell.level as i8));
    [
        i32::from(cell.0 as i16) * 256 + 128,
        i32::from(cell.1 as i16) * 256 + 128,
        level * crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS,
    ]
}

pub(crate) fn beacon_at_cell(match_state: &MatchState, cell: (u16, u16)) -> bool {
    match_state
        .match_presentation
        .beacons
        .find_at(cell_coord(&match_state.sim_runtime, cell))
        .is_some()
}

pub(crate) fn place_at_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    cell: (u16, u16),
) {
    let defeated = match_state
        .sim_runtime
        .runtime()
        .is_none_or(|runtime| runtime.simulation.local_player_defeated());
    if !defeated && let Some(house) = beacons::local_house_index(&match_state.sim_runtime) {
        let coord = cell_coord(&match_state.sim_runtime, cell);
        beacons::place_beacon(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            house,
            coord,
            None,
        );
    }
    set_place_beacon_mode(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        BeaconModeRequest::Off,
    );
}

pub(crate) fn select_at_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    cell: (u16, u16),
) {
    let coord = cell_coord(&match_state.sim_runtime, cell);
    if let Some((house, slot)) = match_state.match_presentation.beacons.find_at(coord) {
        crate::app::input::dispatch::unselect_all(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
        );
        match_state
            .match_presentation
            .beacons
            .set_selected(house, slot);
    }
}

pub(crate) fn delete_selected(match_state: &mut MatchState) {
    beacons::delete_beacon(match_state, BeaconTarget::Selected);
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::*;
    use crate::app::match_runtime::beacons::feedback_mode;
    use crate::app::match_runtime::session::SessionMode;

    const OFF: DisplayModes = DisplayModes {
        repair: false,
        sell: false,
        beacon: false,
    };

    #[test]
    fn the_key_admits_network_modes_and_the_toggle_reads_repair_mode() {
        assert!(feedback_mode(SessionMode::Lan) && feedback_mode(SessionMode::Jol));
        assert!(!feedback_mode(SessionMode::Skirmish) && !feedback_mode(SessionMode::Campaign));
        let toggle = BeaconModeRequest::Toggle;
        let on = DisplayModes {
            beacon: true,
            ..OFF
        };
        assert_eq!(
            place_beacon_mode_transition(toggle, DisplayModes { sell: true, ..OFF }, false, true),
            Some(on),
            "entry clears Sell"
        );
        assert_eq!(
            place_beacon_mode_transition(toggle, on, false, true),
            None,
            "a second press leaves the mode on"
        );
        assert_eq!(
            place_beacon_mode_transition(
                toggle,
                DisplayModes {
                    repair: true,
                    ..OFF
                },
                false,
                true
            ),
            None,
            "with Repair on the toggle asks for off, which it already is"
        );
        assert_eq!(
            place_beacon_mode_transition(BeaconModeRequest::Off, on, false, true),
            Some(OFF)
        );
    }

    #[test]
    fn full_slots_or_a_pending_placement_keep_the_mode_off() {
        let toggle = BeaconModeRequest::Toggle;
        let sell = DisplayModes { sell: true, ..OFF };
        assert_eq!(
            place_beacon_mode_transition(toggle, sell, false, false),
            Some(OFF),
            "no free slot: off, Sell cleared anyway"
        );
        assert_eq!(place_beacon_mode_transition(toggle, sell, true, true), None);
    }
}
