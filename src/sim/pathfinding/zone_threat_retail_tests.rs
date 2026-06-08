use crate::rules::locomotor_type::MovementZone;
use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::world::{FrameEffects, TickLane};

const MINER_CELL: (u16, u16) = (165, 147);
const GOAL_CELL: (u16, u16) = (96, 26);
