#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CheckboxFace {

    Unchecked,

    Checked,

    CheckedAlone,

    AnsweredAlone,
}

impl CheckboxFace {

    pub fn dual_state(checked: bool, partner: bool) -> Self {
        match (checked, partner) {
            (false, false) => Self::Unchecked,
            (false, true) => Self::AnsweredAlone,
            (true, false) => Self::CheckedAlone,
            (true, true) => Self::Checked,
        }
    }
}
