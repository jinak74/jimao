use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::preferred_local_owner_name;
use crate::app::match_runtime::state::MatchState;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;
use crate::ui::sidebar::gadget_flash::SidebarGadgetState;

pub(crate) fn exit_sell_mode_without_buildings(
    gadgets: &mut SidebarGadgetState,
    sim: &Simulation,
    local_house: Option<InternedId>,
    placement_armed: bool,
) {
    if !gadgets.sell_mode_on {
        return;
    }
    let holds_no_building = local_house
        .and_then(|house| sim.houses().get(&house))
        .is_some_and(|house| house.tracking().buildings() == 0);
    if holds_no_building {
        gadgets.disable_selection_modes(placement_armed);
    }
}

pub(crate) fn sidebar_action_visits(
    sidebar_action: bool,
    single_player: bool,
    tick: u64,
    last_tick: u64,
) -> u64 {
    if !sidebar_action {
        0
    } else if single_player {
        tick.saturating_sub(last_tick)
    } else {
        1
    }
}

pub(crate) fn current_sidebar_action_visits(match_state: &MatchState, sidebar_action: bool) -> u64 {
    let tick = match_state
        .sim_runtime
        .presentation()
        .map_or(0, |rt| rt.simulation.session().tick());
    sidebar_action_visits(
        sidebar_action,
        match_state.session_mode().is_single_player(),
        tick,
        match_state
            .match_presentation
            .sidebar_gadget_state
            .last_sim_tick,
    )
}

pub(crate) fn update_sidebar_gadget_state(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    visits: u64,
) {

    let planning = match_state.input.planning.active();
    match_state
        .match_presentation
        .sidebar_gadget_state
        .command_pressed[9] = planning;

    match_state.sim_runtime.ensure_frame();
    let Some(frame) = match_state.sim_runtime.frame() else {
        return;
    };
    let Some(sim) = match_state
        .sim_runtime
        .presentation()
        .map(|rt| &rt.simulation)
    else {
        return;
    };
    let Some(rules) = crate::app::state::active_rules(frontend, match_state) else {
        return;
    };
    let Some(owner) = preferred_local_owner_name(match_state) else {
        return;
    };
    let owner_iid = sim.interner().get(&owner).unwrap_or_default();
    let superweapon_views =
        crate::sim::superweapon::superweapon_views_for_owner(sim, rules, &owner_iid);
    let ready = sim.interner().get(&owner).map_or([false; 2], |owner| {
        match_state
            .match_presentation
            .sidebar_projection
            .model
            .ready_building_tabs(sim, frame, owner)
    });
    let (tick, frame) = (sim.session().tick(), sim.session().binary_frame() as i32);
    let presentation = &mut match_state.match_presentation;

    if let Some(rows) = presentation
        .sidebar_projection
        .view()
        .map(|view| view.layout.side2_tile_count)
    {
        presentation
            .sidebar_projection
            .model
            .step_pending_scroll(rows, visits);
    }
    update_tab_flashes_for_owner(
        &mut presentation.sidebar_gadget_state,
        ready,
        &superweapon_views,
        visits,
        frame,
    );
    presentation.sidebar_gadget_state.last_sim_tick = tick;
}

fn update_tab_flashes_for_owner(
    gadgets: &mut SidebarGadgetState,
    ready_building_tabs: [bool; 2],
    superweapon_views: &[crate::sim::superweapon::SuperWeaponView],
    visits: u64,
    frame: i32,
) {
    let has_flash_eligible_super = superweapon_views
        .iter()
        .any(|sw| sw.ares_show_cameo && sw.should_flash_tab);
    gadgets.update_tab_flashes(
        visits,
        frame,
        [
            ready_building_tabs[0],
            ready_building_tabs[1] || has_flash_eligible_super,
            false,
            false,
        ],
    );
}

#[cfg(all(test, tests_app_presentation))]
#[path = "sidebar_gadgets_tests.rs"]
mod tests;
