#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct SecretLabRules {
    enabled: bool,

    overrides: [Option<String>; 3],
}

impl SecretLabRules {
    pub fn enabled(&self) -> bool {
        self.enabled
    }

    pub fn production_override(&self) -> Option<(crate::rules::object_type::ObjectCategory, &str)> {
        use crate::rules::object_type::ObjectCategory;
        [
            ObjectCategory::Infantry,
            ObjectCategory::Vehicle,
            ObjectCategory::Building,
        ]
        .into_iter()
        .zip(&self.overrides)
        .find_map(|(category, name)| name.as_deref().map(|name| (category, name)))
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn overrides_for_test(&self) -> &[Option<String>; 3] {
        &self.overrides
    }

    pub(super) fn read_flag(&mut self, section: &crate::rules::ini_parser::IniSection) {

        self.enabled = section.read_bool("SecretLab", self.enabled);
    }

    pub(super) fn set_override(&mut self, family: usize, value: Option<String>) {
        self.overrides[family] = value;
    }
}
