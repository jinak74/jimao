use super::*;
use crate::sim::pathfinding::zone_build::find_high_bridge_record_index;

impl BridgeRuntimeState {

    fn first_query_record(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        query: (u16, u16),
    ) -> Option<usize> {
        let first = find_high_bridge_record_index(&self.endpoint_records, 0, query, 3);
        if first.is_some() {
            return first;
        }
        self.endpoint_records =
            record_scan::compute_bridge_endpoints(terrain, self.native_zone_source_size);
        find_high_bridge_record_index(&self.endpoint_records, 0, query, 3)
    }

    pub(crate) fn validate_repaired_zones(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        query: (i16, i16),
        mut activated: impl FnMut(&BridgeEndpointRecord) -> Result<bool, String>,
    ) -> Result<bool, String> {
        let query = (query.0 as u16, query.1 as u16);
        let mut next = self.first_query_record(terrain, query);
        let mut connectivity = false;
        while let Some(index) = next {
            let record = &mut self.endpoint_records[index];
            if !record.active {
                record.active = true;
                connectivity |= activated(record)?;
            }
            next = find_high_bridge_record_index(&self.endpoint_records, index + 1, query, 3);
        }
        Ok(connectivity)
    }

    pub(crate) fn invalidate_bridge_zones(
        &mut self,
        terrain: &ResolvedTerrainGrid,
        query: (i16, i16),
    ) -> bool {
        let query = (query.0 as u16, query.1 as u16);
        let mut next = self.first_query_record(terrain, query);
        let mut changed = false;
        while let Some(index) = next {
            let record = &mut self.endpoint_records[index];
            if record.active {
                record.active = false;
                changed = true;
            }
            next = find_high_bridge_record_index(&self.endpoint_records, index + 1, query, 3);
        }
        changed
    }
}
