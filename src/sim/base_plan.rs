use std::hash::Hash;
#[cfg(any(test, feature = "test-support"))]
use std::hash::Hasher;

use crate::rules::rule_policy::AiBasePolicy;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct BasePlanNode {

    pub type_or_control: i32,

    pub packed_cell: u32,
    pub filled: bool,
    pub retry_count: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BasePlanState {
    percent_built: i32,
    nodes: Vec<BasePlanNode>,
}

pub(crate) const fn pack_base_plan_cell(x: i32, y: i32) -> u32 {
    (x as i16 as u16 as u32) | ((y as i16 as u16 as u32) << 16)
}

pub(crate) const fn unpack_base_plan_cell(packed: u32) -> (i16, i16) {
    (packed as u16 as i16, (packed >> 16) as u16 as i16)
}

impl BasePlanState {

    pub const fn percent_built(&self) -> i32 {
        self.percent_built
    }

    pub fn nodes(&self) -> &[BasePlanNode] {
        &self.nodes
    }

    pub(crate) fn read_scenario(
        &mut self,
        percent_built: i32,
        nodes: impl IntoIterator<Item = BasePlanNode>,
    ) {
        self.percent_built = percent_built;
        self.nodes = nodes.into_iter().collect();
    }

    pub(crate) fn rebuild(&mut self, types_or_controls: impl IntoIterator<Item = i32>) {
        self.nodes.clear();
        self.nodes.extend(
            types_or_controls
                .into_iter()
                .map(|type_or_control| BasePlanNode {
                    type_or_control,
                    packed_cell: 0,
                    filled: false,
                    retry_count: 0,
                }),
        );
    }

    pub(crate) fn anchor_first_node(&mut self, packed_cell: u32) {
        if let Some(node) = self.nodes.first_mut() {
            node.packed_cell = packed_cell;
        }
    }

    pub(crate) fn insert(&mut self, index: usize, node: BasePlanNode) {
        self.nodes.insert(index, node);
    }

    pub(crate) fn assign_site(&mut self, index: usize, packed_cell: u32) {
        if let Some(node) = self.nodes.get_mut(index) {
            node.packed_cell = packed_cell;
        }
    }

    pub(crate) fn place_defense(&mut self, index: usize, defense_type: i32, packed_cell: u32) {
        let Some(node) = self.nodes.get_mut(index) else {
            return;
        };
        if node.type_or_control < 0 {
            node.type_or_control = defense_type;
            node.packed_cell = packed_cell;
            return;
        }
        node.packed_cell = packed_cell;
        if let Some(next) = self.nodes.get_mut(index + 1)
            && next.type_or_control == -1
        {
            next.type_or_control = defense_type;
            next.packed_cell = packed_cell;
        }
    }

    pub(crate) fn insert_rebuild_node(
        &mut self,
        index: usize,
        node: BasePlanNode,
        slot_zero: Option<BasePlanNode>,
        drop_later_same_type: bool,
    ) {
        if index > self.nodes.len() {
            self.nodes.extend(slot_zero);
            return;
        }
        self.nodes.insert(index, node);
        if drop_later_same_type {
            let dropped = node.type_or_control;
            let mut write = index + 1;
            for read in index + 1..self.nodes.len() {
                if self.nodes[read].type_or_control == dropped {
                    continue;
                }
                if write != read {
                    self.nodes[write] = self.nodes[read];
                }
                write += 1;
            }
            self.nodes.truncate(write);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_percent_built_for_test(&mut self, percent_built: i32) {
        self.percent_built = percent_built;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_nodes_for_test(&mut self, nodes: Vec<BasePlanNode>) {
        self.nodes = nodes;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn nodes_mut_for_test(&mut self) -> &mut Vec<BasePlanNode> {
        &mut self.nodes
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn hash_native_checksum_fields(&self, hasher: &mut impl Hasher) {
        (self.nodes.len() as i32).hash(hasher);
        for node in &self.nodes {
            node.type_or_control.hash(hasher);
            let (x, y) = unpack_base_plan_cell(node.packed_cell);
            x.hash(hasher);
            y.hash(hasher);
        }
    }

    pub(crate) fn fill_successful_building(
        &mut self,
        building_type_index: i32,
        packed_cell: u32,
        has_undeploy_target: bool,
    ) -> Option<usize> {
        let mut exact = None;
        let mut unfilled = None;
        for (index, node) in self.nodes.iter().enumerate() {
            if node.type_or_control != building_type_index {
                continue;
            }
            if node.packed_cell == packed_cell {
                exact = Some(index);
                break;
            }
            if has_undeploy_target && unfilled.is_none() && !node.filled {
                unfilled = Some(index);
            }
        }
        let selected = exact.or(unfilled);
        if let Some(index) = selected {
            self.nodes[index].filled = true;
            self.nodes[index].retry_count = 0;
        }
        selected
    }

    pub(crate) fn invalidate_limbo_building(
        &mut self,
        building_type_index: i32,
        packed_cell: u32,
        is_base_defense: bool,
        policy: AiBasePolicy,
    ) -> Option<usize> {
        let matched = self.nodes.iter().position(|node| {
            node.type_or_control == building_type_index && node.packed_cell == packed_cell
        })?;

        for (index, node) in self.nodes.iter_mut().enumerate() {
            if index != matched && node.packed_cell == packed_cell {
                node.packed_cell = 0;
            }
        }

        if is_base_defense && policy == AiBasePolicy::ReplaceUnavailableNodes {
            self.nodes[matched].type_or_control = -1;
            self.nodes[matched].packed_cell = 0;
        }
        Some(matched)
    }

    pub(crate) fn clear_failed_site(&mut self, packed_cell: u32) {
        for node in &mut self.nodes {
            if node.packed_cell == packed_cell {
                node.packed_cell = 0;
            }
        }
    }

    pub(crate) fn count_placement_failure(
        &mut self,
        index: usize,
        policy: AiBasePolicy,
        maximum_failures: i32,
    ) -> bool {
        let Some(node) = self.nodes.get_mut(index) else {
            return false;
        };
        node.retry_count = node.retry_count.wrapping_add(1);
        if policy == AiBasePolicy::ReplaceUnavailableNodes && node.retry_count > maximum_failures {
            self.nodes.remove(index);
            return true;
        }
        false
    }

    pub(crate) fn insert_after(&mut self, index: usize, node: BasePlanNode) {
        self.nodes.insert(index + 1, node);
    }

    pub(crate) fn remove(&mut self, index: usize) {
        if index < self.nodes.len() {
            self.nodes.remove(index);
        }
    }

    pub(crate) fn remove_equal(&mut self, copy: BasePlanNode) {
        if let Some(index) = self.nodes.iter().position(|node| {
            node.type_or_control == copy.type_or_control && node.packed_cell == copy.packed_cell
        }) {
            self.nodes.remove(index);
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use std::hash::Hasher;

    use super::*;

    fn node(type_or_control: i32, x: i32, y: i32, filled: bool, retry_count: i32) -> BasePlanNode {
        BasePlanNode {
            type_or_control,
            packed_cell: pack_base_plan_cell(x, y),
            filled,
            retry_count,
        }
    }

    fn native_checksum(plan: &BasePlanState) -> u64 {
        let mut hasher = std::collections::hash_map::DefaultHasher::new();
        plan.hash_native_checksum_fields(&mut hasher);
        hasher.finish()
    }

    #[test]
    fn gsi_04_05_native_base_plan_checksum_excludes_runtime_fields() {
        let mut plan = BasePlanState {
            percent_built: 73,
            nodes: vec![node(8, -2, 32_769, false, -10)],
        };
        let expected = native_checksum(&plan);
        plan.percent_built = -9;
        plan.nodes[0].filled = true;
        plan.nodes[0].retry_count = i32::MAX;
        assert_eq!(native_checksum(&plan), expected);

        let mut changed_order = plan.clone();
        changed_order.nodes.push(node(-3, 7, 9, false, 0));
        let mut reverse = changed_order.clone();
        reverse.nodes.reverse();
        assert_ne!(native_checksum(&changed_order), native_checksum(&reverse));
    }

    #[test]
    fn gsi_04_05_unlimbo_fill_prioritizes_exact_then_undeploy_fallback() {
        let exact_cell = pack_base_plan_cell(20, 30);
        let mut exact = BasePlanState {
            percent_built: 0,
            nodes: vec![node(4, 1, 1, false, 11), node(4, 20, 30, true, -7)],
        };
        assert_eq!(exact.fill_successful_building(4, exact_cell, true), Some(1));
        assert_eq!(exact.nodes[0].retry_count, 11);
        assert!(exact.nodes[1].filled, "filled does not gate the exact scan");
        assert_eq!(exact.nodes[1].retry_count, 0);

        let mut fallback = BasePlanState {
            percent_built: 0,
            nodes: vec![
                node(4, 2, 3, true, 9),
                node(4, 88, 99, false, 6),
                node(4, 21, 31, false, 5),
            ],
        };
        assert_eq!(
            fallback.fill_successful_building(4, exact_cell, true),
            Some(1),
            "fallback skips filled nodes and ignores cell"
        );
        assert!(fallback.nodes[1].filled);
        assert_eq!(fallback.nodes[1].retry_count, 0);

        let unchanged = fallback.clone();
        assert_eq!(
            fallback.fill_successful_building(4, pack_base_plan_cell(7, 7), false),
            None
        );
        assert_eq!(fallback, unchanged);
    }

    #[test]
    fn gsi_04_05_limbo_invalidation_preserves_required_node_fields() {
        let cell = pack_base_plan_cell(5, 6);
        let original = BasePlanState {
            percent_built: 12,
            nodes: vec![
                node(7, 5, 6, true, 4),
                node(9, 5, 6, true, -8),
                node(7, 5, 6, false, 2),
            ],
        };

        let replacement = AiBasePolicy::ReplaceUnavailableNodes;
        for (is_defense, policy) in [
            (false, replacement),
            (true, AiBasePolicy::RetainAuthoredNodes),
        ] {
            let mut plan = original.clone();
            assert_eq!(
                plan.invalidate_limbo_building(7, cell, is_defense, policy),
                Some(0)
            );
            assert_eq!(plan.nodes[0], original.nodes[0]);
            assert_eq!(plan.nodes[1].packed_cell, 0);
            assert_eq!(plan.nodes[1].type_or_control, 9);
            assert!(plan.nodes[1].filled);
            assert_eq!(plan.nodes[1].retry_count, -8);
            assert_eq!(plan.nodes[2].packed_cell, 0);
        }

        let mut skirmish_defense = original;
        skirmish_defense.invalidate_limbo_building(7, cell, true, replacement);
        assert_eq!(skirmish_defense.nodes[0].type_or_control, -1);
        assert_eq!(skirmish_defense.nodes[0].packed_cell, 0);
        assert!(skirmish_defense.nodes[0].filled);
        assert_eq!(skirmish_defense.nodes[0].retry_count, 4);
    }

    #[test]
    fn gsi_04_05_failure_site_clear_preserves_non_cell_fields() {
        let target = pack_base_plan_cell(-9, 14);
        let mut plan = BasePlanState {
            percent_built: 1,
            nodes: vec![
                node(-3, -9, 14, true, -6),
                node(5, 8, 8, false, 2),
                node(7, -9, 14, false, 11),
            ],
        };
        plan.clear_failed_site(target);
        assert_eq!(plan.nodes[0], node(-3, 0, 0, true, -6));
        assert_eq!(plan.nodes[1], node(5, 8, 8, false, 2));
        assert_eq!(plan.nodes[2], node(7, 0, 0, false, 11));
    }

    #[test]
    fn gsi_04_05_retry_counts_before_the_signed_strict_limit() {
        let source = BasePlanState {
            percent_built: 0,
            nodes: vec![
                node(1, 1, 1, false, 0),
                node(2, 2, 2, true, 2),
                node(3, 3, 3, false, 7),
            ],
        };

        let replacement = AiBasePolicy::ReplaceUnavailableNodes;
        let mut retail = source.clone();
        assert!(!retail.count_placement_failure(1, replacement, 3));
        assert_eq!(retail.nodes[1].retry_count, 3);
        assert!(retail.count_placement_failure(1, replacement, 3));
        assert_eq!(
            retail
                .nodes
                .iter()
                .map(|n| n.type_or_control)
                .collect::<Vec<_>>(),
            [1, 3]
        );

        let mut equality = source.clone();
        equality.nodes[1].retry_count = 2;
        assert!(!equality.count_placement_failure(1, replacement, 3));
        assert_eq!(equality.nodes[1].retry_count, 3);

        let mut campaign = source.clone();
        assert!(!campaign.count_placement_failure(1, AiBasePolicy::RetainAuthoredNodes, -100));
        assert_eq!(campaign.nodes[1].retry_count, 3);

        let mut negative = source.clone();
        negative.nodes[0].retry_count = 0;
        assert!(negative.count_placement_failure(0, replacement, -1));
        assert_eq!(
            negative
                .nodes
                .iter()
                .map(|n| n.type_or_control)
                .collect::<Vec<_>>(),
            [2, 3]
        );

        let mut wrapping = source;
        wrapping.nodes[0].retry_count = i32::MAX;
        assert!(!wrapping.count_placement_failure(0, replacement, 3));
        assert_eq!(wrapping.nodes[0].retry_count, i32::MIN);
        assert!(!wrapping.count_placement_failure(99, replacement, 3));
    }
}
