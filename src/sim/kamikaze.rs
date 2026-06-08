use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::mission::authority::mission_queue_exact;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::timer::CdTimer;
use crate::sim::world::{FrameEffects, Simulation};
use crate::util::lepton::lepton_to_cell_packed;

const UPDATE_PERIOD_FRAMES: i32 = 30;

const PUSH_RESTART_FRAMES: i32 = 2;

const CLEAR_RESTART_FRAMES: i32 = 1;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct KamikazeTracker {

    #[serde(skip)]
    timer: CdTimer,

    nodes: Vec<KamikazeNode>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
struct KamikazeNode {

    child: u64,

    cell: (i16, i16),
}

impl Default for KamikazeTracker {

    fn default() -> Self {
        Self {
            timer: CdTimer::started(0, CLEAR_RESTART_FRAMES),
            nodes: Vec::new(),
        }
    }
}

impl KamikazeTracker {

    fn restart_after_push(&mut self, frame: u32) {
        self.timer = CdTimer::started(frame as i32, PUSH_RESTART_FRAMES);
    }

    pub(crate) fn remove(&mut self, child: u64) {
        if let Some(index) = self.nodes.iter().rposition(|node| node.child == child) {
            self.nodes.remove(index);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    fn clear(&mut self, frame: u32) {
        self.nodes.clear();
        self.timer = CdTimer::started(frame as i32, CLEAR_RESTART_FRAMES);
    }

    pub(crate) fn restart_after_load(&mut self, frame: u32) {
        self.timer = CdTimer::started(frame as i32, CLEAR_RESTART_FRAMES);
    }

    pub(crate) fn saved_continuation_timer(&self) -> CdTimer {
        self.timer
    }

    pub(crate) fn restore_continuation_timer(&mut self, timer: CdTimer) {
        self.timer = timer;
    }

    pub(crate) fn contains(&self, child: u64) -> bool {
        self.nodes.iter().any(|node| node.child == child)
    }

    pub(crate) fn fold_hash(&self, hasher: &mut impl Hasher) {

        if self.nodes.is_empty() {
            return;
        }
        b"kamikaze-tracker-v1".hash(hasher);
        self.timer.hash(hasher);
        self.nodes.hash(hasher);
    }
}

pub(crate) trait KamikazeHost {
    fn tracker(&mut self) -> &mut KamikazeTracker;

    fn missile_spawn(&self, child: u64) -> bool;

    fn crash(&mut self, child: u64);

    fn location_xy(&self, child: u64) -> [i32; 2];

    fn facing(&self, child: u64) -> u16;

    fn arm(&mut self, child: u64);

    fn reload(&mut self, child: u64);

    fn assign_target(&mut self, child: u64, cell: (i16, i16));

    fn queue_attack(&mut self, child: u64);
}

pub(crate) fn push(host: &mut impl KamikazeHost, child: u64, target_xy: Option<[i32; 2]>) {
    if !host.missile_spawn(child) {
        host.crash(child);
        return;
    }
    let cell = match target_xy {
        Some([x, y]) => (lepton_to_cell_packed(x), lepton_to_cell_packed(y)),
        None => {
            let [x, y] = host.location_xy(child);
            let direction = crate::util::direction_tables::dir_from_facing16(host.facing(child));
            let (dx, dy) = crate::util::direction::cell_delta_unchecked(direction);

            (
                lepton_to_cell_packed(x).wrapping_add(dx as i16),
                lepton_to_cell_packed(y).wrapping_add(dy as i16),
            )
        }
    };
    host.arm(child);
    host.tracker().nodes.push(KamikazeNode { child, cell });
}

pub(crate) fn update(host: &mut impl KamikazeHost, frame: u32) {
    let tracker = host.tracker();
    if !tracker.timer.expired(frame as i32) {
        return;
    }
    tracker.timer = CdTimer::started(frame as i32, UPDATE_PERIOD_FRAMES);
    let mut index = 0;
    while let Some(node) = host.tracker().nodes.get(index).copied() {

        host.reload(node.child);
        host.assign_target(node.child, node.cell);
        host.queue_attack(node.child);
        index += 1;
    }
}

struct WorldHost<'a> {
    sim: &'a mut Simulation,
    rules: &'a RuleSet,
    effects: FrameEffects<'a>,
}

impl KamikazeHost for WorldHost<'_> {
    fn tracker(&mut self) -> &mut KamikazeTracker {
        &mut self.sim.kamikaze
    }

    fn missile_spawn(&self, child: u64) -> bool {
        self.sim
            .substrate
            .entities
            .get(child)
            .and_then(|entity| self.sim.object_type(entity.type_ref(), self.rules))
            .is_some_and(|kind| kind.missile_spawn)
    }

    fn crash(&mut self, child: u64) {
        self.sim
            .foot_crash(child, None, self.rules, &mut self.effects);
    }

    fn location_xy(&self, child: u64) -> [i32; 2] {
        self.sim
            .substrate
            .entities
            .get(child)
            .map(|entity| crate::sim::movement::ground_pose::position_world_xy(&entity.position))
            .unwrap_or_default()
    }

    fn facing(&self, child: u64) -> u16 {
        self.sim
            .substrate
            .entities
            .get(child)
            .map(|entity| entity.body_facing_current(self.sim.session.binary_frame()))
            .unwrap_or_default()
    }

    fn arm(&mut self, child: u64) {
        self.reload(child);
    }

    fn reload(&mut self, child: u64) {
        if let Some(ammo) = self
            .sim
            .substrate
            .entities
            .get_mut(child)
            .and_then(|entity| entity.ammo_mut())
        {
            ammo.load_single_round();
        }
    }

    fn assign_target(&mut self, child: u64, (x, y): (i16, i16)) {
        let cell = u16::try_from(x)
            .ok()
            .zip(u16::try_from(y).ok())
            .map(|(x, y)| TargetKind::Cell(x, y));
        let _ = self.sim.assign_target_represented(
            child,
            cell,
            self.rules,
            &mut FrameEffects::default(),
        );
    }

    fn queue_attack(&mut self, child: u64) {
        let now = self.sim.session.binary_frame();
        let _ = mission_queue_exact(
            &self.sim.substrate.occupancy,
            &mut self.sim.substrate.entities,
            &self.sim.interner,
            &self.sim.houses,
            self.sim.resolved_terrain.as_ref(),
            self.sim.session.binary_frame(),
            child,
            MissionId::from_known(MissionType::Attack),
            0,
            now,
            &crate::sim::mission::authority::LiveReadyInputProvider { rules: self.rules },
        );
    }
}

impl Simulation {

    pub(crate) fn kamikaze_push(
        &mut self,
        child: u64,
        target: Option<TargetKind>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let target_xy = target.and_then(|target| {
            let cells = self
                .resolved_terrain
                .as_ref()
                .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            crate::sim::movement::ground_pose::target_get_coords(
                target,
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &self.terrain_objects,
                cells.as_ref(),
            )
            .map(|coord| [coord.x, coord.y])
        });
        push(
            &mut WorldHost {
                sim: self,
                rules,
                effects: effects.reborrow(),
            },
            child,
            target_xy,
        );
    }

    pub(crate) fn kamikaze_restart_after_push(
        session: &ScenarioSession,
        kamikaze: &mut KamikazeTracker,
    ) {
        let frame = session.binary_frame();
        kamikaze.restart_after_push(frame);
    }

    pub(crate) fn kamikaze_update(&mut self, rules: &RuleSet, effects: &mut FrameEffects<'_>) {
        let frame = self.session.binary_frame();
        update(
            &mut WorldHost {
                sim: self,
                rules,
                effects: effects.reborrow(),
            },
            frame,
        );
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use serde_json::{Value, json};

    use super::*;
    use crate::sim::movement::facing_class::FacingClass;

    struct Child {
        missile_spawn: bool,
        location: [i32; 2],
        facing: FacingClass,
        ammo: i64,
        flag: i64,
    }

    struct FixtureHost {
        tracker: KamikazeTracker,
        children: Vec<Child>,
        frame: u32,
        events: Vec<Value>,
    }

    impl KamikazeHost for FixtureHost {
        fn tracker(&mut self) -> &mut KamikazeTracker {
            &mut self.tracker
        }
        fn missile_spawn(&self, child: u64) -> bool {
            self.children[child as usize].missile_spawn
        }
        fn crash(&mut self, child: u64) {
            self.events.push(json!(["crash", child, 0]));
        }
        fn location_xy(&self, child: u64) -> [i32; 2] {
            self.children[child as usize].location
        }
        fn facing(&self, child: u64) -> u16 {
            self.children[child as usize].facing.current(self.frame)
        }
        fn arm(&mut self, child: u64) {
            let child = &mut self.children[child as usize];
            child.ammo = 1;
            child.flag = 1;
        }
        fn reload(&mut self, child: u64) {
            self.children[child as usize].ammo = 1;
        }
        fn assign_target(&mut self, child: u64, cell: (i16, i16)) {
            self.events
                .push(json!(["assign_target", child, [cell.0, cell.1]]));
        }
        fn queue_attack(&mut self, child: u64) {
            self.events.push(json!(["queue_mission", child, 1, 0]));
        }
    }

    fn int(value: &Value) -> i64 {
        value.as_i64().expect("integer")
    }

    fn observed(host: &FixtureHost) -> Value {
        json!({
            "nodes": host.tracker.nodes.iter()
                .map(|node| json!([node.child, [node.cell.0, node.cell.1]]))
                .collect::<Vec<_>>(),
            "timer": [host.tracker.timer.start_frame(), host.tracker.timer.duration()],
            "children": host.children.iter()
                .map(|child| json!([child.ammo, child.flag]))
                .collect::<Vec<_>>(),
        })
    }

}
