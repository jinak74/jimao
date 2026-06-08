use crate::sim::combat::TargetKind;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::movement::path_batch::batch_path_searches;
use crate::sim::world::sim_frame_upkeep::hash_state_every;
use crate::sim::world::techno_ai::batch_target_scans;
use crate::sim::world::{FrameEffects, TickLane};
