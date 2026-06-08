use crate::rules::ini_parser::IniSection;

const DESCRIPTION_UNITS: usize = 128;

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct SeedDescription(Vec<u16>);

impl SeedDescription {
    pub fn from_units(units: impl IntoIterator<Item = u16>) -> Self {
        Self(units.into_iter().take_while(|unit| *unit != 0).collect())
    }

    pub fn units(&self) -> &[u16] {
        &self.0
    }

    pub fn is_empty(&self) -> bool {
        self.0.is_empty()
    }

    pub fn display_text(&self) -> String {
        String::from_utf16_lossy(&self.0)
    }
}

impl From<&str> for SeedDescription {
    fn from(text: &str) -> Self {
        Self::from_units(text.encode_utf16())
    }
}

impl From<String> for SeedDescription {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}

impl PartialEq<&str> for SeedDescription {
    fn eq(&self, other: &&str) -> bool {
        self.0.iter().copied().eq(other.encode_utf16())
    }
}

pub(super) fn read_description(section: &IniSection, default: &SeedDescription) -> SeedDescription {
    SeedDescription(section.read_comma_hex_utf16("Description", default.units(), DESCRIPTION_UNITS))
}

#[cfg(all(test, tests_map))]
mod tests {
    use super::*;

    fn random_map(raw: Option<&str>) -> IniSection {
        let mut section = IniSection::new("RandomMap".to_string());
        if let Some(raw) = raw {
            section.set("Description", raw);
        }
        section
    }

}
