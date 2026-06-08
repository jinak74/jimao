use crate::map::entities::EntityCategory;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub enum MissionLeafState {
    Unit(UnitMissionLeaf),
    Infantry(InfantryMissionLeaf),
    Aircraft(AircraftMissionLeaf),
    Building(BuildingMissionLeaf),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct UnitMissionLeaf {

    #[serde(default)]
    idle_entry_latch: u8,

    firing_sequence_latch: u8,

    deployed: u8,
    deploy_begin_active: u8,
    deploy_reverse_active: u8,
    tracker_byte_18: u8,
    tracker_byte_19: u8,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct InfantryMissionLeaf {
    #[serde(default)]
    idle_entry_latch: u8,
    firing_sequence_latch: u8,
    doing: i32,

    #[serde(default = "initial_infantry_water_state")]
    water_state: i32,

    #[serde(default)]
    pending_deploy: u8,
}

const fn initial_infantry_water_state() -> i32 {
    2
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AircraftMissionLeaf {
    #[serde(default)]
    idle_entry_latch: u8,

    firing_sequence_latch: u8,

    action_latch: u8,

    transition_ready_latch: u8,

    #[serde(default = "initial_paradrop_passes")]
    paradrop_passes: i8,
}

const fn initial_paradrop_passes() -> i8 {
    5
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingMissionLeaf {
    ready_latch: u8,

    repair_progress: crate::sim::stage::StageClass,

    #[serde(default = "no_firing_super_weapon")]
    firing_super_weapon: i32,

    #[serde(default)]
    own_nuke_target: Option<(u16, u16)>,
}

const fn no_firing_super_weapon() -> i32 {
    -1
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, thiserror::Error)]
#[error("Infantry Doing value is outside the verified writer domain: {0}")]
pub struct InvalidInfantryDoing(pub(crate) i32);

impl MissionLeafState {

    pub(crate) const fn foot_idle_entry_latch(&self) -> u8 {
        match self {
            Self::Unit(leaf) => leaf.idle_entry_latch,
            Self::Infantry(leaf) => leaf.idle_entry_latch,
            Self::Aircraft(leaf) => leaf.idle_entry_latch,
            Self::Building(_) => 0,
        }
    }

    pub(crate) fn set_foot_idle_entry_latch(&mut self, raw: u8) {
        match self {
            Self::Unit(leaf) => leaf.idle_entry_latch = raw,
            Self::Infantry(leaf) => leaf.idle_entry_latch = raw,
            Self::Aircraft(leaf) => leaf.idle_entry_latch = raw,
            Self::Building(_) => panic!("Foot idle writer used for a Building"),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn for_entity_category(category: EntityCategory) -> Self {
        Self::constructed(category, 0)
    }

    pub(crate) const fn constructed(category: EntityCategory, now: i32) -> Self {
        match category {
            EntityCategory::Unit => Self::Unit(UnitMissionLeaf::initial()),
            EntityCategory::Infantry => Self::Infantry(InfantryMissionLeaf::initial()),
            EntityCategory::Aircraft => Self::Aircraft(AircraftMissionLeaf::initial()),
            EntityCategory::Structure => Self::Building(BuildingMissionLeaf {
                ready_latch: 0,
                repair_progress: crate::sim::stage::StageClass::constructed(now),
                firing_super_weapon: no_firing_super_weapon(),
                own_nuke_target: None,
            }),
        }
    }

    pub(crate) fn reconstruct_building_repair_progress_after_player_load(&mut self, now: i32) {
        if let Self::Building(leaf) = self {
            leaf.repair_progress = crate::sim::stage::StageClass::constructed(now);
        }
    }

    pub(crate) fn start_building_repair_progress(&mut self, now: i32) {
        self.expect_building_mut()
            .repair_progress
            .restart(0, now, 1);
    }

    pub(crate) fn advance_building_repair_progress(&mut self, now: i32) -> i32 {
        let stage = &mut self.expect_building_mut().repair_progress;
        if stage.rate() == 0 {
            stage.set_rate(1);
        }
        stage.advance(now);
        stage.value()
    }

    pub(crate) fn reset_building_repair_progress(&mut self) {
        self.expect_building_mut().repair_progress.set_value(0);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_building_repair_progress_fixture(
        &mut self,
        stage: crate::sim::stage::StageClass,
    ) {
        self.expect_building_mut().repair_progress = stage;
    }

    pub const fn as_unit(&self) -> Option<&UnitMissionLeaf> {
        match self {
            Self::Unit(leaf) => Some(leaf),
            _ => None,
        }
    }

    pub const fn as_infantry(&self) -> Option<&InfantryMissionLeaf> {
        match self {
            Self::Infantry(leaf) => Some(leaf),
            _ => None,
        }
    }

    pub(crate) const fn as_aircraft(&self) -> Option<&AircraftMissionLeaf> {
        match self {
            Self::Aircraft(leaf) => Some(leaf),
            _ => None,
        }
    }

    pub(crate) const fn as_building(&self) -> Option<&BuildingMissionLeaf> {
        match self {
            Self::Building(leaf) => Some(leaf),
            _ => None,
        }
    }

    pub(crate) fn set_unit_deployed(&mut self, raw: u8) {
        self.expect_unit_mut().deployed = raw;
    }

    pub(crate) fn set_unit_deploy_begin_active(&mut self, raw: u8) {
        self.expect_unit_mut().deploy_begin_active = raw;
    }

    pub(crate) fn set_unit_deploy_reverse_active(&mut self, raw: u8) {
        self.expect_unit_mut().deploy_reverse_active = raw;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_unit_tracker_byte_18(&mut self, raw: u8) {
        self.expect_unit_mut().tracker_byte_18 = raw;
    }

    pub const fn foot_firing_sequence_latch(&self) -> u8 {
        match self {
            Self::Unit(leaf) => leaf.firing_sequence_latch,
            Self::Infantry(leaf) => leaf.firing_sequence_latch,
            Self::Aircraft(leaf) => leaf.firing_sequence_latch,
            Self::Building(_) => 0,
        }
    }

    #[track_caller]
    pub(crate) fn set_foot_firing_sequence(&mut self, raw: u8) {
        match self {
            Self::Unit(leaf) => leaf.firing_sequence_latch = raw,
            Self::Infantry(leaf) => leaf.firing_sequence_latch = raw,
            Self::Aircraft(leaf) => leaf.firing_sequence_latch = raw,
            Self::Building(_) => panic!("Foot firing writer used for a Building"),
        }
    }

    pub fn set_infantry_doing_verified(&mut self, doing: i32) -> Result<(), InvalidInfantryDoing> {
        let leaf = self.expect_infantry_mut();
        if doing != -1 && !(0..=crate::rules::infantry_sequence::DO_STRUGGLE).contains(&doing) {
            return Err(InvalidInfantryDoing(doing));
        }
        leaf.doing = doing;
        Ok(())
    }

    pub(crate) fn set_infantry_water_state(&mut self, on_land: bool) {
        self.expect_infantry_mut().water_state = i32::from(on_land);
    }

    pub(crate) fn reset_infantry_water_state(&mut self) {
        self.expect_infantry_mut().water_state = initial_infantry_water_state();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn install_infantry_water_state_fixture(&mut self, raw: i32) {
        self.expect_infantry_mut().water_state = raw;
    }

    pub(crate) fn set_aircraft_transition_ready(&mut self, raw: u8) {
        self.expect_aircraft_mut().transition_ready_latch = raw;
    }

    pub(crate) fn clear_aircraft_action_for_commence(&mut self) {
        self.set_aircraft_action_latch(false);
    }

    pub(crate) fn set_aircraft_action_latch(&mut self, active: bool) {
        self.expect_aircraft_mut().action_latch = u8::from(active);
    }

    pub(crate) fn take_paradrop_pass(&mut self) {
        let leaf = self.expect_aircraft_mut();
        leaf.paradrop_passes = leaf.paradrop_passes.wrapping_sub(1);
    }

    pub(crate) fn restore_paradrop_passes(&mut self) {
        self.expect_aircraft_mut().paradrop_passes = initial_paradrop_passes();
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_paradrop_passes_for_test(&mut self, passes: i8) {
        self.expect_aircraft_mut().paradrop_passes = passes;
    }

    pub(crate) fn set_building_ready_latch(&mut self, raw: u8) {
        self.expect_building_mut().ready_latch = raw;
    }

    pub(crate) fn set_building_firing_super_weapon(&mut self, super_weapon_type: i32) {
        self.expect_building_mut().firing_super_weapon = super_weapon_type;
    }

    pub(crate) fn set_building_own_nuke_target(&mut self, cell: (u16, u16)) {
        self.expect_building_mut().own_nuke_target = Some(cell);
    }

    #[track_caller]
    fn expect_unit_mut(&mut self) -> &mut UnitMissionLeaf {
        match self {
            Self::Unit(leaf) => leaf,
            _ => panic!("Unit Mission leaf writer used for another category"),
        }
    }

    #[track_caller]
    fn expect_infantry_mut(&mut self) -> &mut InfantryMissionLeaf {
        match self {
            Self::Infantry(leaf) => leaf,
            _ => panic!("Infantry Mission leaf writer used for another category"),
        }
    }

    pub(crate) fn set_infantry_pending_deploy(&mut self, raw: u8) {
        self.expect_infantry_mut().pending_deploy = raw;
    }

    pub(crate) fn take_infantry_pending_deploy(&mut self) -> bool {
        let leaf = self.expect_infantry_mut();
        let pending = leaf.pending_deploy != 0;
        leaf.pending_deploy = 0;
        pending
    }

    #[track_caller]
    fn expect_aircraft_mut(&mut self) -> &mut AircraftMissionLeaf {
        match self {
            Self::Aircraft(leaf) => leaf,
            _ => panic!("Aircraft Mission leaf writer used for another category"),
        }
    }

    #[track_caller]
    fn expect_building_mut(&mut self) -> &mut BuildingMissionLeaf {
        match self {
            Self::Building(leaf) => leaf,
            _ => panic!("Building Mission leaf writer used for another category"),
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn unit_raw_for_test(
        deploy_begin_active: u8,
        deploy_reverse_active: u8,
        tracker_byte_18: u8,
        tracker_byte_19: u8,
    ) -> Self {
        Self::Unit(UnitMissionLeaf {
            idle_entry_latch: 0,
            firing_sequence_latch: 0,
            deployed: 0,
            deploy_begin_active,
            deploy_reverse_active,
            tracker_byte_18,
            tracker_byte_19,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn infantry_raw_for_test(firing_sequence_latch: u8, doing: i32) -> Self {
        Self::Infantry(InfantryMissionLeaf {
            idle_entry_latch: 0,
            firing_sequence_latch,
            doing,
            water_state: initial_infantry_water_state(),
            pending_deploy: 0,
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) const fn aircraft_raw_for_test(
        action_latch: u8,
        transition_ready_latch: u8,
    ) -> Self {
        Self::Aircraft(AircraftMissionLeaf {
            idle_entry_latch: 0,
            firing_sequence_latch: 0,
            action_latch,
            transition_ready_latch,
            paradrop_passes: initial_paradrop_passes(),
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn building_raw_for_test(ready_latch: u8) -> Self {
        let mut leaf = Self::constructed(EntityCategory::Structure, 0);
        leaf.set_building_ready_latch(ready_latch);
        leaf
    }
}

impl UnitMissionLeaf {
    const fn initial() -> Self {
        Self {
            idle_entry_latch: 0,
            firing_sequence_latch: 0,
            deployed: 0,
            deploy_begin_active: 0,
            deploy_reverse_active: 0,
            tracker_byte_18: 0,
            tracker_byte_19: 0,
        }
    }

    pub const fn deployed(&self) -> u8 {
        self.deployed
    }

    pub const fn deploy_begin_active(&self) -> u8 {
        self.deploy_begin_active
    }

    pub const fn deploy_reverse_active(&self) -> u8 {
        self.deploy_reverse_active
    }

    pub(crate) const fn tracker_byte_18(&self) -> u8 {
        self.tracker_byte_18
    }

    pub(crate) const fn tracker_byte_19(&self) -> u8 {
        self.tracker_byte_19
    }
}

impl InfantryMissionLeaf {
    const fn initial() -> Self {
        Self {
            idle_entry_latch: 0,
            firing_sequence_latch: 0,
            doing: -1,
            water_state: initial_infantry_water_state(),
            pending_deploy: 0,
        }
    }

    pub(crate) const fn firing_sequence_latch(&self) -> u8 {
        self.firing_sequence_latch
    }

    pub const fn doing(&self) -> i32 {
        self.doing
    }

    pub(crate) const fn water_state(&self) -> i32 {
        self.water_state
    }

    pub(crate) const fn pending_deploy(&self) -> u8 {
        self.pending_deploy
    }
}

impl AircraftMissionLeaf {
    const fn initial() -> Self {
        Self {
            idle_entry_latch: 0,
            firing_sequence_latch: 0,
            action_latch: 0,
            transition_ready_latch: 1,
            paradrop_passes: initial_paradrop_passes(),
        }
    }

    pub(crate) const fn paradrop_passes(&self) -> i8 {
        self.paradrop_passes
    }

    pub(crate) const fn action_latch(&self) -> u8 {
        self.action_latch
    }

    pub(crate) const fn transition_ready_latch(&self) -> u8 {
        self.transition_ready_latch
    }
}

impl BuildingMissionLeaf {
    pub(crate) const fn repair_progress(&self) -> &crate::sim::stage::StageClass {
        &self.repair_progress
    }

    pub(crate) const fn ready_latch(&self) -> u8 {
        self.ready_latch
    }

    pub(crate) const fn firing_super_weapon(&self) -> i32 {
        self.firing_super_weapon
    }

    pub(crate) const fn own_nuke_target(&self) -> Option<(u16, u16)> {
        self.own_nuke_target
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;

    #[test]
    fn mission_leaf_category_defaults_are_exact() {
        let unit = MissionLeafState::for_entity_category(EntityCategory::Unit);
        let unit = unit.as_unit().expect("Unit view");
        assert_eq!(unit.deploy_begin_active(), 0);
        assert_eq!(unit.deploy_reverse_active(), 0);
        assert_eq!(unit.tracker_byte_18(), 0);
        assert_eq!(unit.tracker_byte_19(), 0);

        let infantry = MissionLeafState::for_entity_category(EntityCategory::Infantry);
        let infantry = infantry.as_infantry().expect("Infantry view");
        assert_eq!(infantry.firing_sequence_latch(), 0);
        assert_eq!(infantry.doing(), -1);

        let aircraft = MissionLeafState::for_entity_category(EntityCategory::Aircraft);
        let aircraft = aircraft.as_aircraft().expect("Aircraft view");
        assert_eq!(aircraft.action_latch(), 0);
        assert_eq!(aircraft.transition_ready_latch(), 1);

        let building = MissionLeafState::for_entity_category(EntityCategory::Structure);
        assert_eq!(
            building.as_building().expect("Building view").ready_latch(),
            0
        );
    }

    #[test]
    fn mission_leaf_invalid_doing_does_not_mutate() {
        for invalid in [i32::MIN, -2, 43, i32::MAX] {
            let mut leaf = MissionLeafState::infantry_raw_for_test(7, 5);
            let before = leaf;
            assert_eq!(
                leaf.set_infantry_doing_verified(invalid),
                Err(InvalidInfantryDoing(invalid))
            );
            assert_eq!(leaf, before);
        }
    }

    #[test]
    fn mission_leaf_serde_round_trip_preserves_every_raw_field() {

        let mut paradrop = MissionLeafState::aircraft_raw_for_test(1, 2);
        paradrop.set_paradrop_passes_for_test(-1);
        let fixtures = [
            MissionLeafState::unit_raw_for_test(1, 2, 3, u8::MAX),
            MissionLeafState::infantry_raw_for_test(u8::MAX, 41),
            MissionLeafState::aircraft_raw_for_test(u8::MAX, 0),
            paradrop,
            MissionLeafState::building_raw_for_test(u8::MAX),
        ];

        for fixture in fixtures {
            let bytes =
                crate::util::save_codec::serialize(&fixture).expect("serialize Mission leaf");
            let restored: MissionLeafState =
                crate::util::save_codec::deserialize(&bytes).expect("deserialize Mission leaf");
            assert_eq!(restored, fixture);
        }
    }
}
