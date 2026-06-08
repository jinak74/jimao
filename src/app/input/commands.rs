use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::sim_host::{SimHost, SimWrite};
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::intern::InternedId;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "ground_command_native_tests.rs"]
mod ground_command_native_tests;

fn intern_in_sim(sim_runtime: &mut SimHost, s: &str) -> InternedId {
    sim_runtime
        .write_sim(SimWrite::Command)
        .map(|rt| &mut rt.simulation)
        .map(|sim| sim.intern(s))
        .unwrap_or_default()
}

pub(crate) fn queue_build_by_type(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    type_id: &str,
    repeat: u32,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    for _ in 0..repeat.max(1) {
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &owner,
            Command::QueueProduction {
                type_id: type_interned,
            },
        );
    }
    log::info!(
        "Build command queued: owner={} type={} count={} issue_frame=current",
        owner,
        type_id,
        repeat.max(1)
    );
}

pub(crate) fn suspend_build(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    type_id: &str,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let record = match_state.sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        sim.encode_production_record(
            sim.interner().get(&owner)?,
            crate::sim::command::ProductionEvent::Suspend,
            sim.interner().get(type_id)?,
            &runtime.resources.rules,
        )
    });
    if let Some(record) = record {
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &owner,
            Command::SynchronizedRecord { record },
        );
    }
    log::info!(
        "Build hold command queued: owner={} type={} issue_frame=current",
        owner,
        type_id
    );
}

pub(crate) fn cancel_build_by_type(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    type_id: &str,
    all: bool,
) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    schedule_command(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        &owner,
        Command::CancelProductionByType {
            type_id: type_interned,
            all,
        },
    );
    log::info!(
        "Build cancel-by-type queued: owner={} type={} all={} issue_frame=current",
        owner,
        type_id,
        all
    );
}

pub(super) fn visible_object_under_point(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    let sim = match_state.sim_runtime.runtime().map(|rt| &rt.simulation)?;
    let owner = preferred_local_owner(match_state)?;
    crate::app::input::entity_pick::hover_target_at_point(
        crate::app::input::entity_pick::presented(platform, frontend, match_state, sim),
        world_x,
        world_y,
        &owner,
        match_state.sandbox_full_visibility,
    )
    .map(|hover| hover.stable_id)
}

fn super_weapon_pointer_target_is_valid(
    sim: &crate::sim::world::Simulation,
    viewer: InternedId,
    kind: crate::rules::superweapon_type::SuperWeaponKind,
    picked: Option<u64>,
) -> bool {
    if kind != crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
        return true;
    }
    picked
        .and_then(|id| sim.entities().get(id))
        .is_some_and(|target| {
            target.category() == crate::map::entities::EntityCategory::Structure
                && crate::map::houses::is_allied_with(
                    sim.house_alliances().as_map(),
                    sim.interner().resolve(target.owner()),
                    sim.interner().resolve(viewer),
                )
        })
}

pub(crate) fn super_weapon_pointer_target_at_cursor_is_valid(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    section: &str,
) -> bool {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return true;
    };
    let Some(sw) = runtime.resources.rules.super_weapon(section) else {
        return true;
    };
    if sw.kind != crate::rules::superweapon_type::SuperWeaponKind::ForceShield {
        return true;
    }
    let Some(viewer) = preferred_local_owner(match_state)
        .and_then(|owner| runtime.simulation.interner().get(&owner))
    else {
        return false;
    };
    let world = crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    super_weapon_pointer_target_is_valid(
        &runtime.simulation,
        viewer,
        sw.kind,
        visible_object_under_point(platform, frontend, match_state, world.0, world.1),
    )
}

fn own_building_id(sim_runtime: &SimHost, stable_id: u64) -> Option<u64> {
    let sim = sim_runtime.runtime().map(|rt| &rt.simulation)?;
    let control = sim.control_projection();
    let owner = control.local_command_house()?;
    let entity = sim.entities().get(stable_id)?;
    (entity.category() == EntityCategory::Structure
        && control.can_manage_from(entity.owner(), owner))
    .then_some(stable_id)
}

pub(crate) fn own_repairable_building_under_point(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_repairable_building_id(
        frontend,
        match_state,
        visible_object_under_point(platform, frontend, match_state, world_x, world_y)?,
    )
}

fn own_repairable_building_id(
    frontend: &FrontendState,
    match_state: &MatchState,
    stable_id: u64,
) -> Option<u64> {
    let id = own_building_id(&match_state.sim_runtime, stable_id)?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    crate::sim::production::can_repair_building(
        sim.entities(),
        sim.interner(),
        crate::app::state::active_rules(frontend, match_state)?,
        id,
    )
    .then_some(id)
}

pub(crate) fn own_sellable_building_under_point(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_sellable_building_id(
        frontend,
        match_state,
        visible_object_under_point(platform, frontend, match_state, world_x, world_y)?,
    )
}

fn own_sellable_building_id(
    frontend: &FrontendState,
    match_state: &MatchState,
    stable_id: u64,
) -> Option<u64> {
    let id = own_building_id(&match_state.sim_runtime, stable_id)?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    crate::sim::production::can_sell_building(
        sim,
        crate::app::state::active_rules(frontend, match_state)?,
        id,
    )
    .then_some(id)
}

pub(crate) fn own_sellable_unit_under_point(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
    world_x: f32,
    world_y: f32,
) -> Option<u64> {
    own_sellable_unit_id(
        frontend,
        match_state,
        visible_object_under_point(platform, frontend, match_state, world_x, world_y)?,
    )
}

fn own_sellable_unit_id(
    frontend: &FrontendState,
    match_state: &MatchState,
    stable_id: u64,
) -> Option<u64> {
    let rules =
        crate::app::state::active_rules(frontend, match_state).filter(|rules| rules.ares())?;
    let sim = &match_state.sim_runtime.runtime()?.simulation;
    let control = sim.control_projection();
    let owner = control.local_command_house()?;
    let entity = sim.entities().get(stable_id)?;
    (control.can_manage_from(entity.owner(), owner)
        && crate::sim::production::foot_can_be_sold(
            sim.entities(),
            sim.interner(),
            sim.resolved_terrain(),
            rules,
            stable_id,
        ))
    .then_some(stable_id)
}

pub(crate) fn sell_wall_under_cursor_is_eligible(
    platform: &PlatformState,
    frontend: &FrontendState,
    match_state: &MatchState,
) -> bool {
    let (world_x, world_y) = crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    if visible_object_under_point(platform, frontend, match_state, world_x, world_y).is_some() {
        return false;
    }
    let (rx, ry) = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let Some(owner) = preferred_local_owner(match_state) else {
        return false;
    };
    match (
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_overlay_registry(frontend, match_state),
    ) {
        (Some(sim), Some(overlays)) => sell_wall_command_for_cell(
            sim,
            overlays,
            &owner,
            rx,
            ry,
            match_state.sandbox_full_visibility,
            false,
        )
        .is_some(),
        _ => false,
    }
}

fn sell_wall_command_for_cell(
    sim: &crate::sim::world::Simulation,
    overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
    local_owner: &str,
    rx: u16,
    ry: u16,
    ignore_visibility: bool,
    object_under_cursor: bool,
) -> Option<Command> {
    if object_under_cursor || (rx, ry) == (0, 0) {
        return None;
    }
    let local_owner_id = sim.interner().get(local_owner)?;
    if crate::app::presentation::instances::cell_visibility_for_local_owner(
        Some(local_owner_id),
        Some(sim.fog()),
        rx,
        ry,
        ignore_visibility,
        sim.resolved_terrain(),
    ) != crate::app::presentation::instances::CellVisibilityState::Visible
    {
        return None;
    }
    let grid = sim.overlay_grid()?;
    if rx >= grid.width() || ry >= grid.height() {
        return None;
    }
    let cell = grid.cell(rx, ry);
    let overlay_id = cell.overlay_id?;
    if !overlays.flags(overlay_id).is_some_and(|flags| flags.wall) {
        return None;
    }

    sim.control_projection()
        .can_manage(cell.wall_owner?)
        .then_some(Command::SellWallAtCell {
            x: rx as i16,
            y: ry as i16,
        })
}

pub(crate) fn try_repair_sell_mode_click(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) -> bool {
    let repair = match_state
        .match_presentation
        .sidebar_gadget_state
        .repair_mode_on;
    let sell = match_state
        .match_presentation
        .sidebar_gadget_state
        .sell_mode_on;
    if !repair && !sell {
        return false;
    }
    let (world_x, world_y) = crate::app::match_runtime::sim_tick::screen_point_to_world(
        &match_state.input,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let object_under_cursor =
        visible_object_under_point(platform, frontend, match_state, world_x, world_y);
    let building = object_under_cursor.and_then(|id| {
        if repair {
            own_repairable_building_id(frontend, match_state, id)
        } else {
            own_sellable_building_id(frontend, match_state, id)
        }
    });

    let building = building.or_else(|| {
        object_under_cursor
            .filter(|_| !repair)
            .and_then(|id| own_sellable_unit_id(frontend, match_state, id))
    });
    if let Some(entity_id) = building {
        let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
            return true;
        };
        let payload = if repair {
            Command::ToggleRepair { entity_id }
        } else {
            Command::SellBuilding { entity_id }
        };
        schedule_command(
            platform,
            renderer,
            diag,
            frontend,
            match_state,
            process_assets,
            sfx_player,
            persistence,
            &owner,
            payload,
        );
    } else if sell && object_under_cursor.is_none() {
        let (rx, ry) = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
            match_state,
            match_state.input.cursor_x,
            match_state.input.cursor_y,
        );
        let Some(owner) = preferred_local_owner(match_state) else {
            return true;
        };
        let payload = match (
            match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
            crate::app::state::active_overlay_registry(frontend, match_state),
        ) {
            (Some(sim), Some(overlays)) => sell_wall_command_for_cell(
                sim,
                overlays,
                &owner,
                rx,
                ry,
                match_state.sandbox_full_visibility,
                false,
            ),
            _ => None,
        };
        if let Some(payload) = payload {
            if let Some(command_owner) = preferred_command_owner(&match_state.sim_runtime) {
                schedule_command(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    &command_owner,
                    payload,
                );
            }
        }
    }
    true
}

pub(crate) fn place_ready_building_at_cell(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    type_id: &str,
    cursor_cell: (u16, u16),
) {

    let Some(issuer) = match_state.input.building_placement_issuer() else {
        return;
    };
    let Some(owner) = match_state
        .sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.interner().resolve(issuer).to_string())
    else {
        return;
    };

    let (origin, in_build_area) = match_state
        .sim_runtime
        .runtime()
        .and_then(|runtime| {
            let sim = &runtime.simulation;
            let rules = &runtime.resources.rules;
            rules.object(type_id).map(|object| {

                let origin = object.foundation.placement_origin_at_cursor(cursor_cell);

                let in_build_area =
                    sim.is_within_build_area(rules, &owner, object, origin.0, origin.1);
                (origin, in_build_area)
            })
        })
        .unwrap_or((cursor_cell, false));
    let (rx, ry) = origin;

    let visible = match_state
        .input
        .building_placement_preview
        .as_ref()
        .is_none_or(|preview| preview.foundation_visible);
    if !in_build_area || !visible {
        if let Some(reason) = match_state
            .input
            .building_placement_preview
            .as_ref()
            .and_then(|preview| preview.reason.as_ref())
        {
            log::warn!(
                "Ready building placement rejected locally: owner={} type={} cell=({}, {}) reason={}",
                owner,
                type_id,
                rx,
                ry,
                reason.label()
            );
        }

        crate::app::input::dispatch::push_local_eva(
            &mut match_state.match_audio,
            crate::app::input::sidebar_eva::EVA_CANNOT_DEPLOY_HERE,
        );
        return;
    }
    let type_interned = intern_in_sim(&mut match_state.sim_runtime, type_id);
    schedule_command(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        &owner,
        Command::PlaceReadyBuilding {
            type_id: type_interned,
            rx,
            ry,
        },
    );

    match_state
        .input
        .submit_building_placement(&mut match_state.match_presentation.sidebar_projection.model);
    log::info!(
        "Ready building placement queued: owner={} type={} cell=({}, {}) execute_tick=current",
        owner,
        type_id,
        rx,
        ry
    );
}

pub(crate) fn launch_super_weapon_at_cursor(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    section: &str,
) {

    if crate::app::presentation::sidebar_render::is_cursor_over_minimap(
        platform,
        renderer,
        frontend,
        match_state,
        persistence,
    ) || crate::app::input::cursor::current_sidebar_view_hit(
        platform,
        renderer,
        &frontend.screen,
        match_state,
        persistence,
    ) {
        return;
    }

    if !super_weapon_pointer_target_at_cursor_is_valid(platform, frontend, match_state, section) {
        return;
    }

    let cell = crate::app::match_runtime::sim_tick::screen_point_to_world_cell(
        match_state,
        match_state.input.cursor_x,
        match_state.input.cursor_y,
    );
    let Some(action) = crate::app::state::active_rules(frontend, match_state)
        .and_then(|rules| rules.super_weapon(section))
        .map(|super_weapon| super_weapon.action.as_deref().unwrap_or("None").to_owned())
    else {
        return;
    };
    launch_super_weapon_at_cell(
        frontend,
        match_state,
        section,
        PlaceAction::Stock(&action),
        cell,
    );
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlaceAction<'a> {

    Stock(&'a str),

    Ares,
}

pub(crate) fn special_place_type<'a>(
    rules: &'a crate::rules::ruleset::RuleSet,
    armed: &'a str,
    action: PlaceAction<'_>,
) -> Option<&'a str> {
    match action {
        PlaceAction::Ares => Some(armed),
        PlaceAction::Stock(action) if rules.ares_form() => rules
            .super_weapon(armed)
            .is_some_and(|sw| sw.has_action(action))
            .then_some(armed),
        PlaceAction::Stock(action) => {
            crate::sim::superweapon::first_super_type_with_action(rules, action)
        }
    }
}

pub(crate) fn launch_super_weapon_at_cell(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    armed: &str,
    action: PlaceAction<'_>,
    (rx, ry): (u16, u16),
) {
    let Some(section) = crate::app::state::active_rules(frontend, match_state)
        .and_then(|rules| special_place_type(rules, armed, action))
        .map(str::to_owned)
    else {
        return;
    };
    let section = section.as_str();
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let sw_type_id = intern_in_sim(&mut match_state.sim_runtime, section);
    queue_super_weapon_click(match_state, &owner, sw_type_id, (rx, ry));
    log::info!(
        "SuperWeapon launch queued: owner={} section={} cell=({}, {}) issue_frame=current",
        owner,
        section,
        rx,
        ry
    );
}

pub(crate) fn queue_super_weapon_click(
    match_state: &mut MatchState,
    owner: &str,
    sw_type_id: InternedId,
    cell: (u16, u16),
) {
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(owner_id) = sim.interner().get(owner) else {
        return;
    };
    let Some(command) =
        super_weapon_click_command(sim, &runtime.resources.rules, owner_id, sw_type_id, cell)
    else {
        return;
    };
    try_schedule_command(match_state, owner, command);
}

fn super_weapon_click_command(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner_id: InternedId,
    sw_type_id: InternedId,
    cell: (u16, u16),
) -> Option<Command> {
    let ticket = sim
        .paid_super_weapon_selection(owner_id)
        .filter(|ticket| ticket.destination == sw_type_id);
    let command = if let Some(selection) = ticket {
        Command::CompletePaidSuperWeapon {
            selection,
            target_rx: cell.0,
            target_ry: cell.1,
        }
    } else if let Some(mut selection) =
        sim.next_paid_super_weapon_selection(rules, owner_id, sw_type_id)
    {
        if let Some(queued) = sim.pending_paid_super_weapon_sequence(owner_id, sw_type_id, rules) {
            let next = queued.checked_add(1)?;
            selection.sequence = selection.sequence.max(next);
        }
        Command::BeginPaidSuperWeapon {
            selection,
            target_rx: cell.0,
            target_ry: cell.1,
        }
    } else {
        Command::LaunchSuperWeapon {
            sw_type_id,
            target_rx: cell.0,
            target_ry: cell.1,
        }
    };
    Some(command)
}

pub(crate) fn reconcile_paid_super_weapon_cursor(match_state: &mut MatchState) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &runtime.simulation;
    let Some(owner_id) = sim.interner().get(&owner) else {
        return;
    };
    let selected = match_state
        .input
        .targeting_mode
        .as_ref()
        .and_then(crate::app::types::TargetingMode::as_super_weapon);
    if let Some(command) =
        paid_super_weapon_cursor_cancellation(sim, &runtime.resources.rules, owner_id, selected)
    {
        try_schedule_command(match_state, &owner, command);
    }
}

fn paid_super_weapon_cursor_cancellation(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: InternedId,
    selected: Option<&str>,
) -> Option<Command> {
    let (selection, in_queue) = sim.projected_paid_super_weapon_selection(owner, rules)?;
    let expected = if in_queue {
        selection.source
    } else {
        selection.destination
    };
    (!selected.is_some_and(|name| name.eq_ignore_ascii_case(sim.interner().resolve(expected))))
        .then_some(Command::CancelPaidSuperWeapon { selection })
}

pub(crate) fn schedule_stress_attack_moves(
    sim: &mut crate::sim::world::Simulation,
    owner: &str,
    entity_ids: &[u64],
    (rx, ry): (u16, u16),
) -> usize {
    entity_ids
        .iter()
        .filter(|&&entity_id| {
            schedule_command_in_sim(
                sim,
                owner,
                Command::AttackMove {
                    entity_id,
                    target: None,
                    destination: Some(crate::sim::combat::TargetKind::Cell(rx, ry)),
                },
            )
            .is_some()
        })
        .count()
}

pub(crate) fn preferred_local_owner_name(match_state: &MatchState) -> Option<String> {
    preferred_local_owner(match_state)
}

pub(crate) fn preferred_local_owner(match_state: &MatchState) -> Option<String> {
    match_state.local_player_owner().map(str::to_owned)
}

pub(crate) fn preferred_command_owner(sim_runtime: &SimHost) -> Option<String> {
    let sim = &sim_runtime.runtime()?.simulation;
    let owner = sim.control_projection().local_command_house()?;
    Some(sim.interner().resolve(owner).to_owned())
}

pub(crate) fn schedule_command_in_sim(
    sim: &mut crate::sim::world::Simulation,
    owner: &str,
    payload: Command,
) -> Option<u64> {

    if sim.session().input_locked()
        && !matches!(
            &payload,
            Command::SetGameSpeed { .. }
                | Command::LiveGameSpeed { .. }
                | Command::SetLatencyFudge { .. }
                | Command::ExitMatch
                | Command::Destruct
                | Command::RemovePlayer { .. }
                | Command::Ally { .. }
        )
    {
        return None;
    }
    let execute_tick = sim.session().tick();
    let owner_id = match &payload {
        Command::SetGameSpeed { speed } => {
            if !crate::sim::game_options::is_selectable_game_speed(*speed) {
                return None;
            }
            let owner_id = sim.interner().get(owner)?;
            if !sim.houses().contains_key(&owner_id) {
                return None;
            }
            let requested_speed = sim
                .projected_in_game_options_speed()
                .map(i32::from)
                .unwrap_or(sim.session().game_options().game_speed);
            if requested_speed == i32::from(*speed) {
                return Some(execute_tick);
            }
            owner_id
        }
        _ => sim.intern(owner),
    };
    let envelope = match payload {
        Command::SetLatencyFudge { value } => {
            let record = sim.encode_latency_fudge_record(owner_id, value)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Scatter { entity_id } => {
            let record = sim.encode_scatter_record(owner_id, entity_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Cheer => {
            let record = sim.encode_cheer_record(owner_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::ExitMatch => {
            let record = sim.encode_exit_record(owner_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Destruct => {
            let record = sim.encode_destruct_record(owner_id)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::RemovePlayer { source } => {
            let record = sim.encode_remove_player_record(owner_id, source)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::Ally { house_index } => {
            let record = sim.encode_ally_record(owner_id, house_index)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        Command::SellWallAtCell { x, y } => {
            let record = sim.encode_sell_wall_at_cell_record(owner_id, x, y)?;
            CommandEnvelope::synchronized(record, execute_tick)
        }
        payload => CommandEnvelope::new(owner_id, execute_tick, payload),
    };
    let envelope = encode_ordinary_local_command(sim, envelope)?;

    if !sim.issue_local_command(envelope) {
        return None;
    }
    Some(execute_tick)
}

pub(crate) fn ordinary_cell_move_goal(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    clicked: (u16, u16),
    shift: bool,
) -> Option<(u16, u16)> {
    ordinary_cell_move_goal_with(
        sim,
        &sim.control_projection(),
        rules,
        viewer,
        entity_id,
        clicked,
        shift,
    )
}

pub(crate) fn ordinary_cell_move_goal_with(
    sim: &crate::sim::world::Simulation,
    control: &crate::sim::world::ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    clicked: (u16, u16),
    shift: bool,
) -> Option<(u16, u16)> {
    sim.cell_click_destination_with(control, viewer, entity_id, clicked, shift, rules)
        .unwrap_or_else(|cause| {
            log::warn!("Cell click input: {cause}");
            None
        })
}

pub(crate) fn object_move_destination(
    sim: &crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    target_id: u64,
    action: crate::sim::world::MoveAction,
    force_move_key: bool,
) -> Option<crate::sim::combat::TargetKind> {
    object_move_destination_with(
        sim,
        &sim.control_projection(),
        rules,
        viewer,
        entity_id,
        target_id,
        action,
        force_move_key,
    )
}

pub(crate) fn object_move_destination_with(
    sim: &crate::sim::world::Simulation,
    control: &crate::sim::world::ControlProjection<'_>,
    rules: &crate::rules::ruleset::RuleSet,
    viewer: InternedId,
    entity_id: u64,
    target_id: u64,
    action: crate::sim::world::MoveAction,
    force_move_key: bool,
) -> Option<crate::sim::combat::TargetKind> {
    sim.object_move_click_with(
        control,
        viewer,
        entity_id,
        target_id,
        action,
        force_move_key,
        rules,
    )
    .unwrap_or_else(|cause| {
        log::warn!("Move click over an object: {cause}");
        None
    })
}

pub(crate) fn encode_ordinary_local_command(
    sim: &crate::sim::world::Simulation,
    envelope: CommandEnvelope,
) -> Option<CommandEnvelope> {
    let CommandEnvelope {
        owner,
        execute_tick,
        payload,
    } = envelope;
    match payload {
        Command::Move { .. }
        | Command::MoveToObject { .. }
        | Command::Attack { .. }
        | Command::ForceAttackCell { .. }
        | Command::AttackMove { .. }
        | Command::Guard { .. }
        | Command::DeployMcv { .. }
        | Command::ToggleInfantryDeploy { .. }
        | Command::UnloadPassengers { .. }
        | Command::PlantC4 { .. }
        | Command::CaptureBuilding { .. }
        | Command::MegaMission { .. } => {
            let record = sim.encode_megamission_record(owner, &payload)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::SellBuilding { .. }
        | Command::TogglePrimaryFactory { .. }
        | Command::EjectBunker { .. } => {
            let record = sim.encode_object_action_record(owner, &payload)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::CycleProducerFocus { category } => {
            let record = sim.encode_cycle_producer_record(owner, category)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::LiveGameSpeed { speed } => {
            let record = sim.encode_game_speed_record(owner, speed)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::Stop { entity_id } => {
            let record = sim.encode_stop_record(owner, entity_id)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        Command::ToggleRepair { entity_id } => {
            let record = sim.encode_repair_record(owner, entity_id)?;
            Some(CommandEnvelope::synchronized(record, execute_tick))
        }
        payload => Some(CommandEnvelope::new(owner, execute_tick, payload)),
    }
}

#[cfg(test)]
pub(crate) fn roundtrip_ordinary_local_megamission(
    sim: &crate::sim::world::Simulation,
    envelope: CommandEnvelope,
) -> Option<CommandEnvelope> {
    let command = encode_ordinary_local_command(sim, envelope)?;
    if let Command::SynchronizedRecord { record } = &command.payload {
        sim.decode_native_command_record(record, command.execute_tick)
    } else {
        Some(command)
    }
}

pub(crate) fn try_schedule_command(
    match_state: &mut MatchState,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    if match_state.match_diagnostics.is_replay_playback() {
        return None;
    }

    let runtime = match_state.sim_runtime.write_sim(SimWrite::Command)?;
    let sim = &runtime.simulation;
    let command_owner = if sim.session().has_custom_control_grants() {
        sim.control_projection()
            .local_command_house()
            .map(|house| sim.interner().resolve(house).to_owned())
    } else {
        None
    };
    schedule_rules_command_in_sim(
        &mut runtime.simulation,
        &runtime.resources.rules,
        command_owner.as_deref().unwrap_or(owner),
        payload,
    )
}

const EXECUTE_MARGIN: u64 = 90;

pub(crate) fn command_executed_by(match_state: &MatchState, now: u64) -> u64 {
    let relay_head = None;
    executed_by(
        now,
        relay_head,
        match_state
            .sim_runtime
            .runtime()
            .and_then(|runtime| runtime.simulation.session().network_max_ahead_frames()),
    )
}

fn executed_by(now: u64, relay_head: Option<u32>, max_ahead: Option<i32>) -> u64 {
    let ahead = max_ahead.map_or(0, |frames| u64::try_from(frames).unwrap_or(0));
    now.max(relay_head.map_or(0, u64::from)) + ahead + EXECUTE_MARGIN
}

pub(super) fn schedule_rules_command_in_sim(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    owner: &str,
    payload: Command,
) -> Option<u64> {
    if !sim.can_issue_local_command(&payload, rules) {
        return None;
    }

    let record = match &payload {
        Command::QueueProduction { type_id } => Some(sim.encode_production_record(
            sim.interner().get(owner)?,
            crate::sim::command::ProductionEvent::Produce,
            *type_id,
            rules,
        )?),
        Command::CancelProductionByType { type_id, all } => Some(sim.encode_production_record(
            sim.interner().get(owner)?,
            if *all {
                crate::sim::command::ProductionEvent::AbandonAll
            } else {
                crate::sim::command::ProductionEvent::Abandon
            },
            *type_id,
            rules,
        )?),
        Command::LaunchSuperWeapon { .. }
        | Command::BeginPaidSuperWeapon { .. }
        | Command::CompletePaidSuperWeapon { .. }
        | Command::CancelPaidSuperWeapon { .. } => {
            Some(sim.encode_superweapon_record(sim.interner().get(owner)?, &payload, rules)?)
        }
        Command::PlaceReadyBuilding { type_id, rx, ry } => Some(sim.encode_place_building_record(
            sim.interner().get(owner)?,
            *type_id,
            (*rx, *ry),
            rules,
        )?),
        _ => None,
    };
    let payload = record.map_or(payload, |record| Command::SynchronizedRecord { record });
    schedule_command_in_sim(sim, owner, payload)
}

pub(crate) fn schedule_command(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    owner: &str,
    payload: Command,
) {
    if try_schedule_command(match_state, owner, payload).is_none()
        && match_state
            .sim_runtime
            .runtime()
            .is_some_and(|runtime| runtime.simulation.available_local_command_slots() == 0)
    {
        super::messages::post_command_backpressure(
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

pub(super) fn selection_input_has_capacity(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    count: usize,
) -> bool {
    let blocked = match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| count > runtime.simulation.available_local_command_slots());
    if blocked {
        super::messages::post_command_backpressure(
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
    !blocked
}

pub(crate) fn queue_house_cheer(match_state: &mut MatchState) {
    let Some(owner) = preferred_command_owner(&match_state.sim_runtime) else {
        return;
    };
    let Some(runtime) = match_state.sim_runtime.write_sim(SimWrite::Command) else {
        return;
    };
    let _ = queue_house_cheer_in_sim(
        &mut runtime.simulation,
        &runtime.resources.rules,
        &mut match_state.input,
        &owner,
    );
}

pub(super) fn queue_house_cheer_in_sim(
    sim: &mut crate::sim::world::Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    input: &mut crate::app::input::state::MatchInputState,
    owner: &str,
) -> Option<u64> {

    if sim.session().input_locked() {
        return None;
    }
    let current_frame = sim.session().binary_frame() as i32;
    let local_defeated = sim.local_player_defeated();
    input.try_issue_cheer(
        current_frame,
        rules.general.maximum_cheer_rate(),
        local_defeated,
        || schedule_command_in_sim(sim, owner, Command::Cheer),
    )
}

#[cfg(all(test, tests_app_input_a_c))]
mod tests {
    use super::{
        EXECUTE_MARGIN, executed_by, schedule_command_in_sim, schedule_stress_attack_moves,
        sell_wall_command_for_cell,
    };

    #[test]
    fn a_command_has_executed_by_the_relay_head_or_max_ahead() {
        assert_eq!(executed_by(100, None, None), 100 + EXECUTE_MARGIN);
        assert_eq!(executed_by(100, Some(40), None), 100 + EXECUTE_MARGIN);
        assert_eq!(executed_by(100, Some(1000), None), 1000 + EXECUTE_MARGIN);
        assert_eq!(executed_by(100, None, Some(260)), 360 + EXECUTE_MARGIN);
    }

    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::combat::{Health, TargetKind};
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::game_entity::GameEntity;
    use crate::sim::house_state::HouseState;
    use crate::sim::intern::InternedId;
    use crate::sim::world::Simulation;

    #[test]
    fn repair_click_publishes_a_raw_target_and_is_refused_by_a_full_queue() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let rules = retail.rules;
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x4AC0BE);
        let building = sim
            .spawn_object("GAPILE", "Americans", 8, 8, 0, &rules)
            .unwrap();
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(77);
        let command = Command::ToggleRepair {
            entity_id: building,
        };
        let before = sim.state_hash();
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Americans", command.clone()),
            Some(41)
        );
        assert_eq!(
            sim.state_hash(),
            before,
            "input cannot toggle before dispatch"
        );
        let record = sim.network_command_queues().local_records().unwrap()[0].clone();
        assert_eq!(
            (record.opcode(), record.house_id(), record.frame_stamp()),
            (0x15, 1, 77)
        );
        assert_eq!(&record.payload()[..4], &(building as i32).to_le_bytes());
        assert_eq!(record.payload()[4], 0x34);
        let free = sim.available_local_command_slots();
        let repair = CommandEnvelope::synchronized(record, 41);
        assert!(sim.issue_local_commands(std::iter::repeat_n(repair, free)));
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Americans", command),
            None,
            "a full queue refuses the click instead of dropping it"
        );
        assert_eq!(sim.pending_local_command_count(), free + 1);
        assert_eq!(sim.state_hash(), before);
    }

    #[test]
    fn ordinary_attacks_reach_the_raw_network_queue_before_stop() {
        let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
            return;
        };
        let (mut sim, rules, _) = Simulation::walk_cell_input_test_scene_with(retail.rules, false);
        let gi = sim.spawn_object("E1", "Local", 3, 5, 0, &rules).unwrap();
        let target = sim.spawn_object("E1", "Local", 5, 5, 0, &rules).unwrap();
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(77);
        let commands = [
            Command::Attack {
                attacker_id: gi,
                target_id: target,
            },
            Command::ForceAttackCell {
                attacker_id: gi,
                target_rx: 6,
                target_ry: 5,
            },
            Command::AttackMove {
                entity_id: gi,
                target: Some(TargetKind::Entity(target)),
                destination: None,
            },
            Command::Stop { entity_id: gi },
        ];
        for command in &commands {
            assert_eq!(
                schedule_command_in_sim(&mut sim, "Local", command.clone()),
                Some(41)
            );
        }
        let records = sim
            .network_command_queues()
            .local_records()
            .unwrap()
            .into_iter()
            .cloned()
            .collect::<Vec<_>>();
        assert_eq!(
            records
                .iter()
                .map(|record| record.opcode())
                .collect::<Vec<_>>(),
            [4, 4, 4, 6]
        );
        for (record, command) in records.iter().zip(commands) {
            assert_eq!(record.frame_stamp(), 77);
            assert_eq!(
                sim.decode_native_command_record(record, 41)
                    .unwrap()
                    .payload,
                command
            );
        }
    }


    #[test]
    fn stress_march_queues_one_attack_move_per_object_through_the_local_gate() {
        let (mut sim, rules, first) = Simulation::walk_cell_input_test_scene(false);
        let second = sim.spawn_object("E1", "Local", 3, 5, 0, &rules).unwrap();
        let third = sim.spawn_object("E1", "Local", 4, 5, 0, &rules).unwrap();

        let accepted =
            schedule_stress_attack_moves(&mut sim, "Local", &[first, second, third], (40, 60));
        assert_eq!(
            accepted, 3,
            "every object of the stress army gets its own order"
        );
        let queued = sim.pending_command_snapshot();
        assert_eq!(queued.len(), 3);
        assert!(
            queued.iter().all(|command| matches!(
                command.payload,
                Command::AttackMove {
                    target: None,
                    destination: Some(TargetKind::Cell(40, 60)),
                    ..
                }
            )),
            "one click, one destination for the whole army: {queued:?}"
        );

        sim.session_mut_for_test().set_input_locked_for_test(true);
        assert_eq!(
            schedule_stress_attack_moves(&mut sim, "Local", &[14], (40, 60)),
            0,
            "the lock that rejects a player's click rejects the stress army too"
        );
        assert_eq!(sim.pending_command_snapshot().len(), 3);
    }

    #[test]
    fn cinematic_lock_rejects_tactical_commands_but_keeps_escape_options_usable() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let kind = sim.intern("FixtureType");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_input_locked_for_test(true);
        let before_hash = sim.state_hash();
        let before_names = sim.interner().len();
        for payload in [
            Command::Stop { entity_id: 11 },
            Command::SellBuilding { entity_id: 12 },
            Command::ToggleRepair { entity_id: 13 },
            Command::PlaceReadyBuilding {
                type_id: kind,
                rx: 20,
                ry: 21,
            },
            Command::LaunchSuperWeapon {
                sw_type_id: kind,
                target_rx: 22,
                target_ry: 23,
            },
        ] {
            assert_eq!(schedule_command_in_sim(&mut sim, "Unknown", payload), None);
        }
        assert!(sim.pending_command_snapshot().is_empty());
        assert_eq!(sim.interner().len(), before_names);
        assert_eq!(sim.state_hash(), before_hash);

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::SetGameSpeed { speed: 4 }),
            Some(0)
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch),
            Some(0)
        );
        assert_eq!(sim.pending_command_snapshot().len(), 2);
        sim.session_mut_for_test().set_input_locked_for_test(false);
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::Stop { entity_id: 11 }),
            Some(0)
        );
        assert_eq!(sim.pending_command_snapshot().len(), 3);
    }

    #[test]
    fn options_game_speed_queues_once_without_immediate_sim_mutation() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        let before_hash = sim.state_hash();

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::SetGameSpeed { speed: 4 }),
            Some(0)
        );
        assert_eq!(sim.session().game_options().game_speed, 1);
        assert_eq!(sim.state_hash(), before_hash);
        assert_eq!(sim.pending_command_snapshot().len(), 1);

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::SetGameSpeed { speed: 4 }),
            Some(0),
            "reopening Options before admission accepts the existing request"
        );
        assert_eq!(
            sim.pending_command_snapshot().len(),
            1,
            "duplicate request is elided"
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::SetGameSpeed { speed: 7 }),
            None,
            "the in-game trackbar cannot emit stored speed 7"
        );

        let interned_before_unknown = sim.interner().len();
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Unknown", Command::SetGameSpeed { speed: 3 }),
            None
        );
        assert_eq!(sim.interner().len(), interned_before_unknown);
    }

    fn two_human_sim() -> (Simulation, InternedId, InternedId) {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let peer = sim.intern("Peer");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(peer, 0, None, true, 0, 10));
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(73);
        (sim, local, peer)
    }

    #[test]
    fn full_local_queue_refuses_clicks_but_keeps_local_options() {
        let (mut sim, _, _) = two_human_sim();

        for _ in 1..sim.available_local_command_slots() {
            assert_eq!(
                schedule_command_in_sim(&mut sim, "Local", Command::Stop { entity_id: 42 }),
                Some(41)
            );
        }
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::LiveGameSpeed { speed: 4 }),
            Some(41)
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Peer", Command::LiveGameSpeed { speed: 6 }),
            None,
            "a full queue refuses the click instead of dropping it"
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::SetGameSpeed { speed: 2 }),
            Some(41),
            "offline Options is outside EventClass OutList admission"
        );
        let due = sim.take_due_commands();
        assert_eq!(due.len(), 1, "only local Options uses pre-Logic ingress");

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Peer", Command::LiveGameSpeed { speed: 6 }),
            None
        );
        sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(
            sim.session().game_options().game_speed,
            4,
            "local Options runs first, then the last slot; the refused peer event never ran"
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Peer", Command::LiveGameSpeed { speed: 6 }),
            Some(42)
        );
        run_due(&mut sim);
        assert_eq!(
            sim.session().game_options().game_speed,
            6,
            "transfer reopens the queue"
        );
    }

    fn run_due(sim: &mut Simulation) -> bool {
        let due = sim.take_due_commands();
        sim.advance_tick(&due, None, None, None, 33).frame_committed
    }

    #[test]
    fn a_remote_exit_marks_the_house_without_quitting_or_killing_it() {

        let (mut sim, local, peer) = two_human_sim();
        schedule_command_in_sim(&mut sim, "Peer", Command::ExitMatch).unwrap();
        assert!(run_due(&mut sim), "a remote EXIT does not end the frame");
        assert!(!sim.quit_requested());
        assert_eq!(sim.take_executed_exit_owner(), None);
        assert_eq!(
            sim.take_departed_senders(),
            [sim.houses().index_of(peer).unwrap() as i8]
        );
        assert!(sim.houses()[&peer].left_game());

        assert!(!sim.houses()[&peer].is_to_die());
        assert!(!sim.houses()[&local].left_game());

        schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch).unwrap();
        assert!(!run_due(&mut sim));
        assert!(sim.quit_requested());
        assert_eq!(sim.take_executed_exit_owner(), Some(local));
        assert!(sim.take_departed_senders().is_empty());
    }

    #[test]
    fn an_exit_with_no_other_undefeated_human_flags_the_sender_to_die() {
        let (mut sim, local, peer) = two_human_sim();
        sim.houses_mut_for_test()
            .get_mut(&local)
            .unwrap()
            .set_is_defeated_for_test(true);
        schedule_command_in_sim(&mut sim, "Peer", Command::ExitMatch).unwrap();
        run_due(&mut sim);
        assert!(sim.houses()[&peer].is_to_die());
    }

    #[test]
    fn remove_player_flags_only_a_human_house_to_die() {

        let (mut sim, _, peer) = two_human_sim();
        let ai = sim.intern("Ai");
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 0, None, false, 0, 10));
        for index in [1, 2] {
            schedule_command_in_sim(&mut sim, "Local", Command::RemovePlayer { source: index })
                .unwrap();
        }
        let record = sim
            .encode_remove_player_record(sim.interner().get("Local").unwrap(), 1)
            .unwrap();
        assert_eq!(record.opcode(), crate::sim::command::REMOVE_PLAYER_OPCODE);
        assert_eq!(&record.payload()[..4], &1i32.to_le_bytes());
        run_due(&mut sim);
        assert!(sim.houses()[&peer].is_to_die());
        assert!(!sim.houses()[&ai].is_to_die());
    }

    #[test]
    fn a_jol_tournament_remove_player_skips_the_human_test() {

        let (mut sim, _, _) = two_human_sim();
        let ai = sim.intern("Ai");
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 0, None, false, 0, 10));
        sim.session_mut_for_test()
            .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::Jol);
        sim.install_network_timing(10);
        sim.install_jol_start(1, Default::default());
        schedule_command_in_sim(&mut sim, "Local", Command::RemovePlayer { source: 2 }).unwrap();
        run_due(&mut sim);
        assert!(sim.houses()[&ai].is_to_die());
    }

    #[test]
    fn the_ally_record_carries_the_other_house_index_through_the_queue() {

        let (mut sim, local, peer) = two_human_sim();
        let record = sim.encode_ally_record(local, 1).unwrap();
        assert_eq!(record.opcode(), crate::sim::command::ALLY_OPCODE);
        assert_eq!(&record.payload()[..4], &1i32.to_le_bytes());
        schedule_command_in_sim(&mut sim, "Local", Command::Ally { house_index: 1 }).unwrap();
        let due = sim.take_frame_commands_for_test();
        assert!(matches!(
            due.as_slice(),
            [envelope] if envelope.owner == local
                && envelope.payload == Command::Ally { house_index: 1 }
        ));
        let _ = peer;
    }

    #[test]
    fn gsi_01_04_abort_waits_for_one_due_exit_dispatch_before_terminal_edge() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(73);

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch),
            Some(41)
        );
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert_eq!(
            sim.pending_command_snapshot()[0].payload,
            Command::ExitMatch
        );
        assert!(!sim.quit_requested(), "confirmation only queues EXIT");
        assert_eq!(
            sim.take_executed_exit_owner(),
            None,
            "confirmation cannot trigger app teardown"
        );

        let due = sim.take_due_commands();
        assert!(
            due.is_empty(),
            "the local EXIT remains staged until the tail"
        );
        let result = sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(result.executed_commands, 1);
        assert!(
            !result.frame_committed,
            "EXIT terminates its dispatch frame"
        );
        assert!(sim.quit_requested());
        assert_eq!(
            sim.take_executed_exit_owner(),
            Some(local),
            "the app cascade receives exactly one executed edge"
        );
        assert_eq!(
            crate::app::match_runtime::scenario_exit::route_scenario_termination(
                crate::app::match_runtime::scenario_exit::TerminationRequests {
                    exit: true,
                    ..Default::default()
                }
            ),
            Some(crate::app::match_runtime::scenario_exit::TerminationRoute::Exit),
            "standalone EXIT keeps the abort route"
        );
        assert_eq!(
            sim.take_executed_exit_owner(),
            None,
            "repeated drains cannot duplicate the cascade trigger"
        );
    }

    #[test]
    fn destruct_queues_a_header_only_type_8_event_that_flags_the_house_to_die() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let ai = sim.intern("Ai");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 1, None, false, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(73);

        let record = sim.encode_destruct_record(local).expect("record");
        assert_eq!(record.opcode(), crate::sim::command::DESTRUCT_OPCODE);
        assert_eq!(record.house_id(), 0);
        assert_eq!(record.frame_stamp(), 73);
        assert!(record.payload().iter().all(|byte| *byte == 0));

        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::Destruct),
            Some(41)
        );

        let pending = sim.pending_command_snapshot();
        assert_eq!(pending.len(), 1);
        assert!(pending.iter().all(|c| c.payload == Command::Destruct));
        assert!(!sim.houses()[&local].is_to_die());

        let due = sim.take_due_commands();
        let result = sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(result.executed_commands, 1);
        assert!(sim.apply_command("Ai", &Command::Destruct, None));
        assert!(sim.houses()[&local].is_to_die());
        assert!(sim.houses()[&ai].is_to_die());
        assert!(!sim.quit_requested());
        assert_eq!(sim.houses()[&local].outcome(), None);
    }

    #[test]
    fn leave_beside_observe_runs_destruct_before_exit_in_one_frame() {

        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        schedule_command_in_sim(&mut sim, "Local", Command::Destruct).unwrap();
        schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch).unwrap();
        let order: Vec<_> = sim
            .pending_command_snapshot()
            .iter()
            .map(|c| c.payload.clone())
            .collect();
        assert_eq!(order, [Command::Destruct, Command::ExitMatch]);

        let due = sim.take_due_commands();
        let result = sim.advance_tick(&due, None, None, None, 33);
        assert_eq!(result.executed_commands, 2);
        assert!(sim.houses()[&local].is_to_die());
        assert_eq!(sim.take_executed_exit_owner(), Some(local));
    }

    #[test]
    fn gsi_01_04_same_frame_outcome_expiry_preempts_due_exit_after_consuming_edge() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let enemy = sim.intern("Enemy");
        let mut local_house = HouseState::new(local, 0, None, true, 0, 10);
        let mut enemy_house = HouseState::new(enemy, 1, None, false, 0, 10);
        local_house
            .tracking_mut_for_test()
            .set_buildings_for_test(1);
        enemy_house
            .tracking_mut_for_test()
            .set_buildings_for_test(1);
        sim.houses_mut_for_test().register(local_house);
        sim.houses_mut_for_test().register(enemy_house);
        sim.session_mut_for_test()
            .game_options_mut_for_test()
            .short_game = false;
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.session_mut_for_test().set_binary_frame_for_test(42);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        assert!(
            sim.houses_mut_for_test()
                .get_mut(&local)
                .expect("local house")
                .accept_win_result(41, 1, false)
        );
        assert_eq!(
            schedule_command_in_sim(&mut sim, "Local", Command::ExitMatch),
            Some(41)
        );

        let due = sim.take_due_commands();
        let result = sim.advance_tick(&due, None, None, None, 33);
        let local_outcome_exit_ready = sim.ready_outcome_for_owner(local).is_some();

        assert!(!result.frame_committed);
        assert!(local_outcome_exit_ready, "House expiry happened this frame");
        assert_eq!(sim.take_executed_exit_owner(), Some(local));
        assert_eq!(
            crate::app::match_runtime::scenario_exit::route_scenario_termination(
                crate::app::match_runtime::scenario_exit::TerminationRequests {
                    outcome_ready: local_outcome_exit_ready,
                    exit: true,
                    ..Default::default()
                }
            ),
            Some(crate::app::match_runtime::scenario_exit::TerminationRoute::Outcome),
            "Main_Game's victory/loss route has priority over simultaneous EXIT"
        );
        assert_eq!(
            sim.take_executed_exit_owner(),
            None,
            "the suppressed abort edge is still consumed exactly once"
        );
    }

    #[test]
    fn all_app_command_producers_use_identical_batch_ingress_order() {
        fn fixture() -> (
            Simulation,
            crate::sim::intern::InternedId,
            crate::sim::intern::InternedId,
        ) {
            let mut sim = Simulation::new();
            let local = sim.intern("Local");
            let remote = sim.intern("Remote");
            sim.session_mut_for_test().set_tick_for_test(40);
            sim.set_input_delay_ticks(9);
            (sim, local, remote)
        }

        let (mut singles, local, remote) = fixture();
        let (mut batches, batch_local, batch_remote) = fixture();
        assert_eq!((batch_local, batch_remote), (local, remote));

        let commands = vec![
            CommandEnvelope::new(remote, 40, Command::Stop { entity_id: 11 }),
            CommandEnvelope::new(local, 42, Command::Stop { entity_id: 12 }),
            CommandEnvelope::new(local, 40, Command::Stop { entity_id: 13 }),
            CommandEnvelope::new(remote, 40, Command::Stop { entity_id: 14 }),
        ];
        let single_hash_before = singles.state_hash();
        let batch_hash_before = batches.state_hash();
        let single_rng_before = singles.rng_state();
        let batch_rng_before = batches.rng_state();

        for command in commands.iter().cloned() {
            singles.queue_command(command);
        }
        batches.queue_commands(commands[..2].iter().cloned());
        batches.queue_commands(commands[2..].iter().cloned());

        assert_eq!(
            singles.pending_command_snapshot(),
            batches.pending_command_snapshot(),
            "single and context/minimap-shaped batches append identically"
        );
        assert_eq!(batches.pending_command_snapshot(), commands.as_slice());
        assert_eq!(singles.state_hash(), single_hash_before);
        assert_eq!(batches.state_hash(), batch_hash_before);
        assert_eq!(singles.rng_state(), single_rng_before);
        assert_eq!(batches.rng_state(), batch_rng_before);

        let due_from_singles = singles.take_frame_commands_for_test();
        let due_from_batches = batches.take_frame_commands_for_test();
        let expected_due = vec![
            commands[0].clone(),
            commands[2].clone(),
            commands[3].clone(),
        ];
        assert_eq!(due_from_singles, expected_due);
        assert_eq!(due_from_batches, due_from_singles);
        assert_eq!(
            singles.pending_command_snapshot(),
            std::slice::from_ref(&commands[1])
        );
        assert_eq!(
            batches.pending_command_snapshot(),
            singles.pending_command_snapshot()
        );
    }

    #[test]
    fn gsi_16_01_local_scheduler_sends_ordinary_moves_through_their_bytes() {
        let mut sim = Simulation::new();
        let local = sim.intern("Local");
        let type_ref = sim.intern("TESTUNIT");
        sim.houses_mut_for_test()
            .register(HouseState::new(local, 0, None, false, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(123);
        sim.session_mut_for_test().set_binary_frame_for_test(77);
        let mut entity = GameEntity::new_at_frame_zero_for_test(
            42,
            1,
            1,
            0,
            0,
            local,
            Health::new(100),
            type_ref,
            EntityCategory::Unit,
            0,
            5,
            false,
        );
        entity.lifecycle.set_in_limbo_for_test(false);
        sim.entities_mut_for_test().insert(entity);

        assert_eq!(
            schedule_command_in_sim(
                &mut sim,
                "Local",
                Command::Move {
                    entity_id: 42,
                    target_rx: u16::MAX,
                    target_ry: 12,
                },
            ),
            None
        );
        assert!(sim.pending_command_snapshot().is_empty());

        assert_eq!(
            schedule_command_in_sim(
                &mut sim,
                "Local",
                Command::Move {
                    entity_id: 42,
                    target_rx: 34,
                    target_ry: 12,
                },
            ),
            Some(123)
        );
        assert_eq!(
            sim.pending_command_snapshot()[0],
            CommandEnvelope::new(
                local,
                123,
                Command::Move {
                    entity_id: 42,
                    target_rx: 34,
                    target_ry: 12,
                }
            ),
            "an ordinary Move keeps its cell through its Megamission bytes"
        );

        schedule_command_in_sim(
            &mut sim,
            "Local",
            Command::MoveToObject {
                entity_id: 42,
                target_id: 7,
            },
        )
        .unwrap();
        assert_eq!(
            sim.pending_command_snapshot()[1].payload,
            Command::MoveToObject {
                entity_id: 42,
                target_id: 7,
            },
            "a Move onto an object keeps it through its Megamission bytes"
        );
    }

    #[test]
    fn recorded_scheduler_stamps_the_current_raw_issue_ordinal() {
        let mut sim = Simulation::new();
        let owner = sim.intern("Russians");
        sim.houses_mut_for_test()
            .register(HouseState::new(owner, 0, None, true, 0, 10));
        sim.session_mut_for_test().set_tick_for_test(41);
        sim.set_input_delay_ticks(7);
        let command = Command::CycleProducerFocus {
            category: crate::sim::production::ProductionCategory::Building,
        };

        let execute_tick = schedule_command_in_sim(&mut sim, "Russians", command.clone()).unwrap();

        assert_eq!(execute_tick, 41);
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert_eq!(sim.pending_command_snapshot()[0].execute_tick, execute_tick);
        assert_eq!(
            sim.interner()
                .resolve(sim.pending_command_snapshot()[0].owner),
            "Russians"
        );
        assert_eq!(sim.pending_command_snapshot()[0].payload, command);
    }

    #[test]
    fn gsi_04_07_wall_sell_scheduler_uses_current_tick_and_signed_cell_payload() {
        let mut sim = Simulation::new();
        sim.session_mut_for_test().set_tick_for_test(23);
        let local = sim.intern("Local");
        let remote = sim.intern("Remote");
        let ai = sim.intern("AI");
        let missing_house = sim.intern("MissingHouse");
        let mut local_house = HouseState::new(local, 0, None, false, 0, 10);
        local_house.set_player_control_for_test(true);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(local));
        sim.houses_mut_for_test().register(local_house);
        sim.houses_mut_for_test()
            .register(HouseState::new(remote, 1, None, true, 0, 10));
        sim.houses_mut_for_test()
            .register(HouseState::new(ai, 2, None, false, 0, 10));
        sim.session_mut_for_test().set_binary_frame_for_test(23);

        let issued = sim
            .encode_sell_wall_at_cell_record(local, 0, 1)
            .expect("registered local house encodes");
        assert_eq!(
            issued.opcode(),
            crate::sim::command::SELL_WALL_AT_CELL_OPCODE
        );
        assert_eq!(issued.house_id(), 0);
        assert_eq!(issued.frame_stamp(), 23);
        assert_eq!(&issued.payload()[..4], &[0, 0, 1, 0]);
        assert_eq!(
            sim.decode_native_command_record(&issued, 23).unwrap(),
            CommandEnvelope::new(local, 23, Command::SellWallAtCell { x: 0, y: 1 })
        );

        let overlay_ini = IniFile::from_str(
            "[OverlayTypes]\n0=GAWALL\n1=ORE\n\
             [GAWALL]\nWall=yes\n\
             [ORE]\nWall=no\n",
        );
        let overlays =
            crate::rules::overlay_types::OverlayTypeRegistry::from_ini(&overlay_ini, None);
        *sim.overlay_grid_mut_for_test() = Some(crate::sim::overlay_grid::OverlayGrid::new(4, 4));
        for cell in [(0, 1), (1, 1), (3, 3)] {
            sim.fog_mut_for_test()
                .mark_visible_for_owner(local, cell.0, cell.1);
        }

        fn attempt(
            sim: &mut Simulation,
            overlays: &crate::rules::overlay_types::OverlayTypeRegistry,
            cell: (u16, u16),
            object_under_cursor: bool,
        ) -> Option<u64> {
            let payload = sell_wall_command_for_cell(
                sim,
                overlays,
                "Local",
                cell.0,
                cell.1,
                false,
                object_under_cursor,
            )?;
            schedule_command_in_sim(sim, "Local", payload)
        }

        assert_eq!(attempt(&mut sim, &overlays, (0, 0), false), None);
        assert_eq!(attempt(&mut sim, &overlays, (3, 3), false), None);

        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(1, 1, 1, 0, local);
        assert_eq!(attempt(&mut sim, &overlays, (1, 1), false), None);

        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(2, 2, 0, 0, local);
        assert_eq!(attempt(&mut sim, &overlays, (2, 2), false), None);

        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_overlay(1, 1, 0, 0);
        assert_eq!(attempt(&mut sim, &overlays, (1, 1), false), None);
        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(1, 1, 0, 0, missing_house);
        assert_eq!(attempt(&mut sim, &overlays, (1, 1), false), None);
        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(1, 1, 0, 0, ai);
        assert_eq!(attempt(&mut sim, &overlays, (1, 1), false), None);

        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(0, 1, 0, 0, remote);
        assert_eq!(attempt(&mut sim, &overlays, (0, 1), false), Some(23));
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert_eq!(sim.pending_command_snapshot()[0].execute_tick, 23);
        assert_eq!(
            sim.pending_command_snapshot()[0].payload,
            Command::SellWallAtCell { x: 0, y: 1 }
        );
        assert_eq!(sim.take_frame_commands_for_test().len(), 1);

        sim.session_mut_for_test().set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(1, 1, 0, 0, remote);
        assert_eq!(attempt(&mut sim, &overlays, (1, 1), false), None);
        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(1, 1, 0, 0, local);
        assert_eq!(attempt(&mut sim, &overlays, (1, 1), true), None);
        assert!(sim.pending_command_snapshot().is_empty());

        sim.overlay_grid_mut_for_test()
            .as_mut()
            .unwrap()
            .place_owned_wall(0, 1, 0, 0, local);
        assert_eq!(attempt(&mut sim, &overlays, (0, 1), false), Some(23));
        assert_eq!(sim.pending_command_snapshot().len(), 1);
        assert_eq!(sim.pending_command_snapshot()[0].execute_tick, 23);
        assert_eq!(
            sim.pending_command_snapshot()[0].payload,
            Command::SellWallAtCell { x: 0, y: 1 }
        );
    }
}

#[cfg(all(test, tests_app_input_a_c))]
#[path = "local_owner_tests.rs"]
mod local_owner_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "paid_superweapon_tests.rs"]
mod paid_superweapon_tests;

#[cfg(all(test, tests_app_input_a_c))]
#[path = "force_shield_target_tests.rs"]
mod force_shield_target_tests;
