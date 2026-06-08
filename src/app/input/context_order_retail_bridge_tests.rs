use super::*;
use crate::app::input::cursor::{
    ActionDistanceTarget, capability_cursor_for_hover, cursor_id_for_feedback,
    select_best_for_action,
};
use crate::app::types::{CursorFeedbackKind, CursorId};
use crate::headless_scenario::HeadlessScenario;
use crate::rules::ruleset::RuleSet;
use crate::sim::world::Simulation;
use crate::sim::world::bridge_test_evidence;
use serde_json::{Value, json};
use std::cell::{Cell, RefCell};

fn hut_hover(sim: &Simulation, engineer: u64, hut: u64) -> HoverTargetKindWithId {
    let actor = sim.entities().get(engineer).unwrap();
    let target = sim.entities().get(hut).unwrap();
    let friendly = crate::map::houses::is_allied_with(
        sim.house_alliances().as_map(),
        sim.resolve(actor.owner()),
        sim.resolve(target.owner()),
    );
    HoverTargetKindWithId {
        kind: if friendly {
            HoverTargetKind::FriendlyStructure
        } else {
            HoverTargetKind::EnemyStructure
        },
        stable_id: hut,
    }
}
