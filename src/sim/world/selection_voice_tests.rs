use super::Simulation;
use crate::sim::rng::trace_draws;
use crate::sim::scenario_bootstrap::terrain_load_draws;
use crate::sim::world::selection_voice::order_voice_request;
use crate::sim::world::selection_voice::voice_request_from_list;

fn sound_name(id: i64) -> String {
    if id == -1 {
        String::new()
    } else {
        format!("Sound{id}")
    }
}
