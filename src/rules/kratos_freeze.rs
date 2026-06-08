use super::ini_parser::IniSection;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct FreezeRules {

    wreck: bool,
}

impl FreezeRules {

    pub(crate) fn read(section: &IniSection) -> Self {
        Self {
            wreck: crate::rules::kratos_switch::kratos_read(|| section.read_bool("Wreck", false)),
        }
    }

    pub(crate) fn frozen(&self) -> bool {
        self.wreck
    }
}
