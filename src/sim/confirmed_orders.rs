use super::command::Command;

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum ConfirmedOrder {
    LocalView,
    Gameplay,
    Leave,
    Excluded,
}

impl ConfirmedOrder {
    pub(crate) fn classify(command: &Command) -> Self {
        match command {
            Command::Select { .. }
            | Command::MoveFlash { .. }
            | Command::AssignControlGroup { .. } => Self::LocalView,
            Command::ExitMatch => Self::Leave,
            Command::PlanningRecord { .. }
            | Command::SynchronizedRecord { .. }
            | Command::OpenOptions
            | Command::RemovePlayer { .. }
            | Command::SetGameSpeed { .. }
            | Command::LiveGameSpeed { .. }
            | Command::SetLatencyFudge { .. } => Self::Excluded,
            _ => Self::Gameplay,
        }
    }
}
