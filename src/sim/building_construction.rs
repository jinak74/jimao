use crate::sim::game_options::GameOptions;
use crate::sim::stage::StageClass;

const ARCHIVE_LESS_UNDEPLOY_STAGE: i32 = 0x17;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BuildingBodyMode {
    Construction,
    Idle,
    Active,
    Aux1,
    Aux2,
}

impl BuildingBodyMode {
    const fn raw(self) -> i32 {
        match self {
            Self::Construction => 0,
            Self::Idle => 1,
            Self::Active => 2,
            Self::Aux1 => 4,
            Self::Aux2 => 5,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingBody {
    state: i32,
    queued: i32,
    construction_control: [i32; 3],

    #[serde(default)]
    sell_rate: Option<i32>,
}

impl std::hash::Hash for BuildingBody {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.state.hash(hasher);
        self.queued.hash(hasher);
        self.construction_control.hash(hasher);
        if let Some(rate) = self.sell_rate {
            b"ares-building-sell-rate-v1".hash(hasher);
            rate.hash(hasher);
        }
    }
}

impl Default for BuildingBody {
    fn default() -> Self {
        Self {
            state: -1,
            queued: -1,
            construction_control: crate::rules::buildup_asset_catalog::NO_BUILDUP,
            sell_rate: None,
        }
    }
}

impl BuildingBody {
    pub(crate) fn bind_control(&mut self, control: [i32; 3]) {
        self.construction_control = control;

        if self.sell_rate.is_some() {
            self.sell_rate = Some(control[2]);
        }
    }

    pub(crate) fn bind_sell_rate(&mut self, rate: i32) {
        self.sell_rate = Some(rate);
    }
    pub(crate) const fn construction_control(&self) -> [i32; 3] {
        self.construction_control
    }
    pub(crate) const fn state(&self) -> i32 {
        self.state
    }
    pub(crate) const fn queued(&self) -> i32 {
        self.queued
    }

    pub(crate) const fn is_queued(&self) -> bool {
        self.queued != -1
    }
    fn control(&self) -> [i32; 3] {
        if self.state == 0 {
            self.construction_control
        } else {
            crate::rules::buildup_asset_catalog::NO_BUILDUP
        }
    }

    pub(crate) fn begin(
        &mut self,
        mode: BuildingBodyMode,
        stage: &mut StageClass,
        now: i32,
        selling: bool,
    ) {
        self.queued = mode.raw();
        if self.state == -1 || mode == BuildingBodyMode::Construction {
            self.apply(stage, now, false, &GameOptions::default(), selling);
        }
    }
    pub(crate) fn initialize_idle(&mut self, stage: &mut StageClass, now: i32) {
        self.queued = 1;
        self.apply(stage, now, false, &GameOptions::default(), false);
    }

    pub(crate) fn apply_queued(
        &mut self,
        stage: &mut StageClass,
        now: i32,
        options: &GameOptions,
        selling: bool,
    ) {
        if self.is_queued() {
            if self.queued != self.state {
                self.apply(stage, now, true, options, selling);
            } else {
                self.queued = -1;
            }
        }
    }
    fn apply(
        &mut self,
        stage: &mut StageClass,
        now: i32,
        queued_tail: bool,
        options: &GameOptions,
        selling: bool,
    ) {
        self.state = self.queued;
        self.queued = -1;
        let [start, _, mut rate] = self.control();

        if selling && let Some(sell_rate) = self.sell_rate {
            rate = sell_rate;
        }
        if queued_tail {
            rate = options.speed_normalize(rate);
        }

        stage.restart(start, now, rate);
    }

    pub(crate) fn update(
        &self,
        stage: &mut StageClass,
        now: i32,
        archive_less_sale: bool,
        ready_allowed: bool,
        options: &GameOptions,
    ) -> bool {
        let stepped = stage.advance(now);
        if !ready_allowed {
            return false;
        }
        if !stepped {
            return self.ready_unstepped(stage);
        }
        let [start, count, control_rate] = self.control();
        let end = start.wrapping_add(count);
        let done = stage.value() == end.wrapping_sub(1)
            || (archive_less_sale && stage.value() == ARCHIVE_LESS_UNDEPLOY_STAGE);
        if stage.value() >= end {
            stage.restart(start, now, options.speed_normalize(control_rate));
        }
        done
    }

    pub(crate) fn ready_unstepped(&self, stage: &StageClass) -> bool {
        self.state == -1 || stage.rate() == 0
    }
}

pub fn player_placement_frames_to_complete(
    control: [i32; 3],
    _options: &GameOptions,
) -> Option<i32> {
    let [_, count, rate] = control;
    if rate == 0 {
        Some(3)
    } else if count > 1 && rate > 0 {
        Some(2i32.saturating_add(count.saturating_sub(1).saturating_mul(rate)))
    } else {
        None
    }
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy)]
enum ConstructionEntry {
    Queued,
    Commenced,
    DeployReady,
    WatchingReady,
}

#[cfg(any(test, feature = "test-support"))]
#[derive(Debug, Clone, Copy)]
pub struct BuildingUp {
    control: [i32; 3],
    entry: ConstructionEntry,
}

#[cfg(any(test, feature = "test-support"))]
impl BuildingUp {
    pub(crate) const fn placed_by_player(control: [i32; 3], _now: i32) -> Self {
        Self {
            control,
            entry: ConstructionEntry::Queued,
        }
    }
    pub(crate) const fn placed_by_computer(control: [i32; 3], _now: i32) -> Self {
        Self {
            control,
            entry: ConstructionEntry::Commenced,
        }
    }
    pub(crate) const fn deployed(control: [i32; 3], _now: i32) -> Self {
        Self {
            control,
            entry: ConstructionEntry::DeployReady,
        }
    }
    pub(crate) fn install(self, entity: &mut crate::sim::game_entity::GameEntity, now: i32) {
        use crate::sim::mission::{MissionId, MissionType};
        entity.bind_building_construction_control(self.control);
        entity.begin_building_body(BuildingBodyMode::Construction, now);
        crate::sim::mission::authority::queue_entity_mission_deferred(
            entity,
            MissionId::from_known(MissionType::Construction),
        );
        match self.entry {
            ConstructionEntry::Queued => {}
            ConstructionEntry::Commenced => {
                crate::sim::mission::authority::commence_entity_mission(entity, now as u32);
            }
            ConstructionEntry::DeployReady => entity.mission_leaf.set_building_ready_latch(1),
            ConstructionEntry::WatchingReady => {
                crate::sim::mission::authority::commence_entity_mission(entity, now as u32);
                entity.mission.set_handler_state(1);
                entity.mission_leaf.set_building_ready_latch(1);
            }
        }
    }
    pub fn completing_in_ticks(ticks: i32, current_frame: i32) -> Self {
        assert!(ticks >= 1);
        if ticks == 1 {
            Self {
                control: crate::rules::buildup_asset_catalog::NO_BUILDUP,
                entry: ConstructionEntry::WatchingReady,
            }
        } else {
            Self::placed_by_computer([0, ticks, 1], current_frame)
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct BuildingDown {
    undeploy_order: bool,

    delegated_owner: Option<crate::sim::intern::InternedId>,
}

impl std::hash::Hash for BuildingDown {
    fn hash<H: std::hash::Hasher>(&self, hasher: &mut H) {
        self.undeploy_order.hash(hasher);
        if let Some(owner) = self.delegated_owner {
            b"delegated-redeploy".hash(hasher);
            owner.hash(hasher);
        }
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PackUpFrame {
    StageZero,
    StageOne,
    Waiting,
    Complete,
}
impl BuildingDown {
    pub(crate) const fn commenced(_now: i32, undeploy_order: bool) -> Self {
        Self {
            undeploy_order,
            delegated_owner: None,
        }
    }
    pub(crate) const fn with_delegated_owner(
        mut self,
        owner: crate::sim::intern::InternedId,
    ) -> Self {
        self.delegated_owner = Some(owner);
        self
    }
    pub(crate) const fn delegated_owner(self) -> Option<crate::sim::intern::InternedId> {
        self.delegated_owner
    }
    pub(crate) const fn undeploy_order(self) -> bool {
        self.undeploy_order
    }
    pub(crate) fn visit(self, status: &mut u32, ready: bool, has_upgrades: bool) -> PackUpFrame {
        match *status {

            0 if has_upgrades => PackUpFrame::StageZero,
            0 => {
                *status = 1;
                PackUpFrame::StageZero
            }
            1 => PackUpFrame::StageOne,
            _ if ready => PackUpFrame::Complete,
            _ => PackUpFrame::Waiting,
        }
    }
}

#[cfg(test)]
pub(crate) mod native_route {
    use serde_json::Value;

    pub(crate) fn control(row: &Value) -> [i32; 3] {
        serde_json::from_value(row["input"]["control"].clone()).unwrap()
    }

    pub(crate) fn assert_frame(
        entity: &crate::sim::game_entity::GameEntity,
        frame: &Value,
        context: &str,
    ) -> bool {
        assert_eq!(
            i64::from(entity.mission.current().raw()),
            frame["mission"].as_i64().unwrap(),
            "{context}: mission"
        );
        assert_eq!(
            i64::from(entity.mission.queued().raw()),
            frame["queue"].as_i64().unwrap(),
            "{context}: queue"
        );
        assert_eq!(
            u64::from(entity.mission.handler_state()),
            frame["status"].as_u64().unwrap(),
            "{context}: status"
        );
        assert_eq!(
            entity.building_body_state().map(i64::from),
            frame["bstate"].as_i64(),
            "{context}: BState"
        );
        assert_eq!(
            entity.queued_building_body_state().map(i64::from),
            frame["queued_bstate"].as_i64(),
            "{context}: queued BState"
        );
        assert_eq!(
            entity.building_art.actually_placed(),
            frame["grand_opening"].as_bool().unwrap(),
            "{context}: opening is visible to the next object"
        );
        assert_eq!(
            u64::from(entity.building_ready_latch()),
            frame["done"].as_u64().unwrap(),
            "{context}: sole ready byte"
        );
        assert_eq!(
            i64::from(entity.construction_stage_value()),
            frame["stage"].as_i64().unwrap(),
            "{context}: stage"
        );
        entity.building_art.actually_placed()
    }
}

#[cfg(all(test, tests_sim_a_b))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::intern::test_intern;
    use serde_json::Value;

    fn options(speed: i64) -> GameOptions {
        GameOptions {
            game_speed: speed as i32,
            ..GameOptions::default()
        }
    }

    fn control(input: &Value) -> [i32; 3] {
        serde_json::from_value(input["control"].clone()).unwrap()
    }

    fn actor(origin: i32) -> GameEntity {
        GameEntity::new_at_frame_for_test(
            1,
            0,
            0,
            0,
            0,
            test_intern("OracleOwner"),
            Health::new(100),
            test_intern("OracleBuilding"),
            EntityCategory::Structure,
            0,
            0,
            false,
            origin as u32,
        )
    }

    fn int(frame: &Value, key: &str) -> i64 {
        frame[key].as_i64().unwrap()
    }

    fn broadcast(call: &Value, message: i64) -> bool {
        call[0] == "radio" && call[1] == message
    }

    fn replay_sell_visits(row: &Value, archive_less_sale: bool, tethered: impl Fn(i32) -> bool) {
        let input = &row["input"];
        let name = input["name"].as_str().unwrap();
        let mut actor = actor(0);

        actor.bind_building_construction_control(control(input));
        actor.begin_building_body(BuildingBodyMode::Idle, 0);
        actor.install_building_down(BuildingDown::commenced(0, false));
        let mut status = 0;
        let mut completed = false;
        for frame in row["frames"].as_array().unwrap() {
            let now = int(frame, "frame") as i32;
            let context = format!("{name} frame {now}");

            let step = if now == 0 {
                None
            } else {
                actor.advance_building_body(now, archive_less_sale, false, &options(0));
                Some(actor.advance_building_down(&mut status))
            };
            let calls = frame["calls"].as_array().unwrap();
            assert_eq!(
                step == Some(PackUpFrame::StageZero),
                calls.iter().any(|call| broadcast(call, 0x17)),
                "{context}: stage 0"
            );
            assert_eq!(
                step == Some(PackUpFrame::StageOne),
                calls.iter().any(|call| broadcast(call, 3)),
                "{context}: stage 1"
            );
            if step == Some(PackUpFrame::StageOne) && !tethered(now) {
                actor.begin_building_pack_up_stage_two(&mut status, now);
            }
            assert_eq!(
                step == Some(PackUpFrame::Complete),
                frame["converts"] == true,
                "{context}: completes"
            );
            if step == Some(PackUpFrame::Complete) {
                completed = true;
                break;
            }
            assert_eq!(
                i64::from(status),
                int(frame, "status"),
                "{context}: Sell stage"
            );
            let construction = status >= 2;
            assert_eq!(
                i64::from(!construction),
                int(frame, "bstate"),
                "{context}: BState"
            );
            let stage = actor.native_stage();
            assert_eq!(
                i64::from(stage.value()),
                int(frame, "stage"),
                "{context}: stage"
            );
            assert_eq!(
                u64::from(actor.building_ready_latch()),
                frame["done"].as_u64().unwrap(),
                "{context}: +0x6DD"
            );
        }
        assert!(completed, "{name}: the row completes");
    }

}
