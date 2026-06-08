use super::*;
use crate::app::input::cursor::{
    ActionDistanceTarget, capability_cursor_for_hover, select_best_for_action,
};
use crate::app::types::CursorFeedbackKind;
use crate::map::entities::EntityCategory;
use crate::sim::world::TickLane;
use serde_json::Value;

fn advance_garrison_frame(runtime: &mut crate::sim::runtime::SimRuntime) {
    let due = runtime.simulation.take_due_commands();
    runtime
        .advance_frame(
            &due,
            crate::app::types::SIM_TICK_MS,
            TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .unwrap();
}

fn queue_ordinary_order(runtime: &mut crate::sim::runtime::SimRuntime, order: Command) {
    let sim = &runtime.simulation;
    let envelope = CommandEnvelope::new(
        sim.session().current_house().unwrap(),
        sim.session().tick(),
        order,
    );
    let envelope =
        crate::app::input::commands::roundtrip_ordinary_local_megamission(sim, envelope).unwrap();
    runtime.simulation.queue_commands(vec![envelope]);
}
