use crate::app::loading::init::MapMenuEntry;
use crate::map::skirmish_scenarios::SkirmishScenarioRecord;

pub(crate) struct ScenarioCatalog {
    records: Vec<SkirmishScenarioRecord>,

    shell_maps: Vec<MapMenuEntry>,
}

impl ScenarioCatalog {
    pub(crate) fn from_records(records: Vec<SkirmishScenarioRecord>) -> Self {
        let mut catalog = Self {
            records,
            shell_maps: Vec::new(),
        };
        catalog.reproject();
        catalog
    }

    pub(crate) fn records(&self) -> &[SkirmishScenarioRecord] {
        &self.records
    }

    pub(crate) fn first_local_index(&self) -> Option<usize> {
        self.records.iter().position(|record| !record.is_online())
    }

    pub(crate) fn shell_maps(&self) -> &[MapMenuEntry] {
        &self.shell_maps
    }

    pub(crate) fn display_name(&self, map_file: &str) -> Option<&str> {
        self.shell_maps
            .iter()
            .find(|map| map.file_name.eq_ignore_ascii_case(map_file))
            .map(|map| map.display_name.as_str())
    }

    pub(crate) fn records_mut(&mut self) -> RecordsMut<'_> {
        RecordsMut { catalog: self }
    }

    fn reproject(&mut self) {
        self.shell_maps = self
            .records
            .iter()
            .map(SkirmishScenarioRecord::to_map_menu_entry)
            .collect();
    }
}

pub(crate) struct RecordsMut<'a> {
    catalog: &'a mut ScenarioCatalog,
}

impl std::ops::Deref for RecordsMut<'_> {
    type Target = Vec<SkirmishScenarioRecord>;
    fn deref(&self) -> &Self::Target {
        &self.catalog.records
    }
}

impl std::ops::DerefMut for RecordsMut<'_> {
    fn deref_mut(&mut self) -> &mut Self::Target {
        &mut self.catalog.records
    }
}

impl Drop for RecordsMut<'_> {
    fn drop(&mut self) {
        self.catalog.reproject();
    }
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::map::skirmish_scenarios::SkirmishScenarioSource;

    #[test]
    fn first_local_index_skips_online_rows() {
        let record = |online: bool| {
            let mut record = SkirmishScenarioRecord::random_map_sentinel(0, "Map", 4);
            if online {
                record.source = SkirmishScenarioSource::Online("a".repeat(64));
            }
            record
        };
        let index = |rows| ScenarioCatalog::from_records(rows).first_local_index();
        assert_eq!(index(vec![record(true), record(false)]), Some(1));
        assert_eq!(index(vec![record(true)]), None);
    }
}
