use std::collections::{BTreeMap, BTreeSet};

use jimao_jol_protocol::{Frame, Seat, Tick};
use thiserror::Error;

use crate::sim::command::{Command, CommandEnvelope};
use crate::sim::confirmed_orders::ConfirmedOrder;
use crate::sim::intern::InternedId;
use crate::sim::runtime::SimRuntime;
use crate::sim::world::{FrameAdvanceError, FrameEffects, SimFrameOutput, TickLane};

#[derive(Debug, Error)]
pub enum FrameError {
    #[error("invalid JOL seat roster")]
    Roster,
    #[error("JOL frame {actual} arrived while expecting {expected}")]
    Order { expected: Tick, actual: Tick },
    #[error("invalid input from JOL seat {0}")]
    Seat(Seat),
    #[error("command is not a JOL gameplay order")]
    Command,
    #[error("invalid JOL gameplay order: {0}")]
    Decode(#[from] serde_json::Error),
    #[error("simulation did not commit JOL frame {0}")]
    Incomplete(Tick),
    #[error(transparent)]
    Sim(#[from] FrameAdvanceError),
}

pub fn encode_order(command: &Command) -> Result<jimao_jol_protocol::Command, FrameError> {
    validate_order(command)?;
    Ok(serde_json::to_value(command)?)
}

fn validate_order(command: &Command) -> Result<(), FrameError> {
    // 로컬 표시와 이전 네트워크 레코드는 게임 명령 스트림에 들어가지 않는다.
    if ConfirmedOrder::classify(command) != ConfirmedOrder::Gameplay {
        return Err(FrameError::Command);
    }
    Ok(())
}

pub struct FrameApplier {
    seats: BTreeMap<Seat, InternedId>,
}

impl FrameApplier {
    pub fn match_finished(&self, simulation: &crate::sim::world::Simulation) -> bool {
        let mut living = 0;
        for owner in self.seats.values() {
            let Some(house) = simulation.houses().get(owner) else { return false; };
            if house.has_won() { return true; }
            if !house.has_lost() { living += 1; }
        }
        living <= 1
    }
    pub fn new(seats: impl IntoIterator<Item = (Seat, InternedId)>) -> Result<Self, FrameError> {
        let mut owners = BTreeSet::new();
        let mut roster = BTreeMap::new();
        for (seat, owner) in seats {
            if !owners.insert(owner) || roster.insert(seat, owner).is_some() {
                return Err(FrameError::Roster);
            }
        }
        if roster.is_empty() {
            return Err(FrameError::Roster);
        }
        Ok(Self { seats: roster })
    }

    pub fn advance(
        &mut self,
        runtime: &mut SimRuntime,
        frame: Frame,
        tick_ms: u32,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameError> {
        self.advance_with_local(runtime, frame, &[], tick_ms, effects)
    }

    pub fn advance_with_local(
        &mut self,
        runtime: &mut SimRuntime,
        frame: Frame,
        local: &[CommandEnvelope],
        tick_ms: u32,
        effects: &mut FrameEffects<'_>,
    ) -> Result<SimFrameOutput, FrameError> {
        let expected = runtime.simulation.session().tick().saturating_add(1);
        let expected = Tick::try_from(expected).map_err(|_| FrameError::Incomplete(frame.tick))?;
        if frame.tick != expected {
            return Err(FrameError::Order {
                expected,
                actual: frame.tick,
            });
        }

        if local
            .iter()
            .any(|command| ConfirmedOrder::classify(&command.payload) != ConfirmedOrder::LocalView)
        {
            return Err(FrameError::Command);
        }
        let mut commands = local.to_vec();
        let mut departed = BTreeSet::new();
        let tick = u64::from(frame.tick);
        for &seat in &frame.departed {
            let owner = *self.seats.get(&seat).ok_or(FrameError::Seat(seat))?;
            if !departed.insert(seat) {
                return Err(FrameError::Seat(seat));
            }
            commands.push(CommandEnvelope::new(owner, tick, Command::ExitMatch));
        }
        let mut previous = None;
        for batch in frame.inputs {
            let seat = batch.seat;
            let key = (seat, batch.serial);
            let owner = *self.seats.get(&seat).ok_or(FrameError::Seat(seat))?;
            if departed.contains(&seat) || previous.is_some_and(|previous| previous >= key) {
                return Err(FrameError::Seat(seat));
            }
            previous = Some(key);
            for encoded in batch.commands {
                let command: Command = serde_json::from_value(encoded)?;
                validate_order(&command)?;
                if command
                    .interned_ids()
                    .any(|id| id.index() as usize >= runtime.simulation.interner().len())
                {
                    return Err(FrameError::Command);
                }
                commands.push(CommandEnvelope::new(owner, tick, command));
            }
        }

        let output = runtime.advance_frame(&commands, tick_ms, TickLane::Ordinary, effects)?;
        if !output.tick.frame_committed || runtime.simulation.session().tick() != tick {
            return Err(FrameError::Incomplete(frame.tick));
        }
        for seat in departed {
            self.seats.remove(&seat);
        }
        Ok(output)
    }
}

#[cfg(all(test, tests_net))]
mod tests {
    use super::*;
    use crate::sim::scenario_session::ScenarioGameMode;
    use crate::sim::world::Simulation;
    use jimao_jol_protocol::SeatInput;

    #[test]
    fn rejected_jol_frames_leave_the_world_unchanged() {
        let mut simulation = Simulation::with_seed(73);
        let owner = simulation.interner.intern("Alpha");
        simulation.session.set_game_mode(ScenarioGameMode::Jol);
        let mut runtime = SimRuntime::from_simulation(simulation);
        let mut frames = FrameApplier::new([(0, owner)]).unwrap();
        let tick = runtime.simulation.session().tick();
        let expected = Tick::try_from(tick + 1).unwrap();
        let initial = runtime.simulation.state_hash();
        let mut effects = FrameEffects::empty();

        let gap = Frame {
            tick: expected + 1,
            departed: vec![],
            inputs: vec![],
        };
        assert!(matches!(
            frames.advance(&mut runtime, gap, 66, &mut effects),
            Err(FrameError::Order { expected: next, .. }) if next == expected
        ));

        let batch = SeatInput {
            seat: 0,
            serial: 1,
            commands: vec![encode_order(&Command::Move {
                entity_id: 1,
                target_rx: 14,
                target_ry: 12,
            })
            .unwrap()],
        };
        let repeated_batch = Frame {
            tick: expected,
            departed: vec![],
            inputs: vec![batch.clone(), batch],
        };
        assert!(matches!(
            frames.advance(&mut runtime, repeated_batch, 66, &mut effects),
            Err(FrameError::Seat(0))
        ));
        assert_eq!(runtime.simulation.session().tick(), tick);
        assert_eq!(runtime.simulation.state_hash(), initial);
    }
}
