use super::{context_order_receiver, finish_order, move_click_command, push_move_flash};
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::preferred_local_owner;
use crate::app::input::dispatch::selected_stable_ids_in_order;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::audio::sfx::SfxPlayer;
use crate::map::entities::EntityCategory;
use crate::sim::combat::TargetKind;
use crate::sim::command::CommandEnvelope;
use crate::sim::intern::InternedId;

fn formation_units(
    sim: &crate::sim::world::Simulation,
    current_objects: &[u64],
    place: impl Fn(&crate::sim::game_entity::GameEntity) -> (i32, i32),
    ares: bool,
) -> Vec<(u64, (i32, i32))> {
    let control = sim.control_projection();
    sim.click_order_receivers(current_objects, ares)
        .into_iter()
        .filter(|&id| context_order_receiver(sim, &control, id))
        .filter_map(|id| {
            let entity = sim.entities().get(id)?;
            (entity.category() != EntityCategory::Structure).then(|| (id, place(entity)))
        })
        .collect()
}

pub(crate) fn formation_unit_count(frontend: &FrontendState, match_state: &MatchState) -> usize {
    let Some(rt) = match_state.sim_runtime.runtime() else {
        return 0;
    };
    let current_objects = selected_stable_ids_in_order(
        Some(&rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    formation_units(
        &rt.simulation,
        &current_objects,
        standing_cell,
        rt.resources.rules.ares(),
    )
    .len()
}

fn standing_cell(entity: &crate::sim::game_entity::GameEntity) -> (i32, i32) {
    (
        i32::from(entity.position.rx()),
        i32::from(entity.position.ry()),
    )
}

fn heading_cell(entity: &crate::sim::game_entity::GameEntity) -> (i32, i32) {
    let heading = entity
        .navigation
        .nav_queue()
        .last()
        .copied()
        .or(entity.navigation.nav_com());
    match heading {
        Some(crate::sim::components::NavTargetRef::Cell { rx, ry }) => {
            (i32::from(rx), i32::from(ry))
        }
        _ => standing_cell(entity),
    }
}

pub(crate) fn queue_formation_line(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    path: &crate::app::input::formation_line::FormationPath,
) -> bool {
    let order_mode = match_state.input.queued_order_mode;
    let Some(owner) = preferred_local_owner(match_state) else {
        return false;
    };
    let current_objects = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    if match_state.input.planning.active() {
        return false;
    }
    let Some(rt) = match_state.sim_runtime.runtime() else {
        return false;
    };
    let resources = &rt.resources;
    let sim = &rt.simulation;
    let owner_id: InternedId = sim.interner().get(&owner).unwrap_or_default();
    let execute_tick = sim.session().tick();
    let control = sim.control_projection();
    let mut current_objects = current_objects;
    current_objects.retain(|&actor| context_order_receiver(sim, &control, actor));
    let units = formation_units(sim, &current_objects, standing_cell, resources.rules.ares());
    if units.len() < 2 {
        return false;
    }
    let cells = crate::app::match_runtime::sim_tick::tactical_cells(sim);
    let points: Vec<(i32, i32)> = path
        .points(units.len())
        .into_iter()
        .map(|(x, y)| {
            let cell = sim.clamped_click_cell(
                crate::app::match_runtime::sim_tick::world_point_to_cell(x, y, cells),
            );
            (i32::from(cell.0), i32::from(cell.1))
        })
        .collect();
    let mut queued: Vec<CommandEnvelope> = Vec::new();
    for (stable_id, cell) in crate::app::input::formation_line::assign(&units, &points) {
        let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
            continue;
        };
        push_move_flash(
            &mut queued,
            sim,
            &control,
            &resources.rules,
            owner_id,
            execute_tick,
            &current_objects,
            stable_id,
            (rx, ry),
            false,
        );
        let Some(goal) = crate::app::input::commands::ordinary_cell_move_goal_with(
            sim,
            &control,
            &resources.rules,
            owner_id,
            stable_id,
            (rx, ry),
            false,
        ) else {
            continue;
        };
        queued.push(CommandEnvelope::new(
            owner_id,
            execute_tick,
            move_click_command(
                sim,
                &resources.rules,
                order_mode,
                stable_id,
                TargetKind::Cell(goal.0, goal.1),
            ),
        ));
    }
    if queued.is_empty() {
        return false;
    }
    finish_order(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        queued,
        current_objects.first().copied(),
        false,
        None,
    )
}

fn clamp_to_cell(cell: (i32, i32)) -> (u16, u16) {
    let edge = |value: i32| value.clamp(0, i32::from(i16::MAX)) as u16;
    (edge(cell.0), edge(cell.1))
}

pub(crate) fn toggle_formation_lock(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let current_objects = selected_stable_ids_in_order(
        match_state.sim_runtime.runtime().map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        &match_state.input.selection_order,
        match_state.input.selection_order_pending,
    );
    let Some(rt) = match_state.sim_runtime.runtime() else {
        return;
    };
    let sim = &rt.simulation;
    let units = formation_units(
        sim,
        &current_objects,
        heading_cell,
        rt.resources.rules.ares(),
    );
    let ids: Vec<u64> = units.iter().map(|&(id, _)| id).collect();
    let locks = &mut match_state.input.formation_locks;
    locks.retain(|id| sim.entities().get(id).is_some());
    let locked = if locks.is_one_formation(&ids) {
        locks.unlock(&ids);
        false
    } else if units.len() >= 2 {
        locks.lock(&units);
        true
    } else {
        return;
    };
    crate::app::input::messages::post_formation_lock(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        locked,
        units.len(),
    );
}

pub(super) fn locked_move_cells(
    sim: &crate::sim::world::Simulation,
    locks: &crate::app::input::formation_lock::FormationLocks,
    receivers: &[u64],
    click: (u16, u16),
) -> Option<std::collections::HashMap<u64, (u16, u16)>> {
    let units: Vec<(u64, (i32, i32))> = receivers
        .iter()
        .map(|&id| Some((id, standing_cell(sim.entities().get(id)?))))
        .collect::<Option<_>>()?;
    let cells = locks.move_cells(&units, (i32::from(click.0), i32::from(click.1)))?;
    Some(
        cells
            .into_iter()
            .map(|(id, cell)| (id, sim.clamped_click_cell(clamp_to_cell(cell))))
            .collect(),
    )
}
