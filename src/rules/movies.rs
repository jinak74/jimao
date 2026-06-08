use crate::rules::ini_parser::IniFile;

#[derive(Debug, Default)]
pub struct MovieRegistry {
    names: Vec<String>,
}

impl MovieRegistry {
    pub(crate) fn from_art(art: &IniFile) -> Self {
        let mut registry = Self::default();
        if let Some(section) = art.section("Movies") {
            for key in section.keys() {
                let name = section.read_string(key, "<none>", 32);

                if !name.is_empty() && registry.find_index(&name) == -1 {
                    registry.names.push(name);
                }
            }
        }
        registry
    }

    pub fn find_index(&self, name: &str) -> i32 {

        if name.is_empty() || name.eq_ignore_ascii_case("<none>") {
            return -1;
        }
        self.names
            .iter()
            .position(|entry| entry.eq_ignore_ascii_case(name))
            .map_or(-1, |index| index as i32)
    }

    pub fn name(&self, index: i32) -> Option<&str> {
        usize::try_from(index)
            .ok()
            .and_then(|index| self.names.get(index))
            .map(String::as_str)
    }
}
