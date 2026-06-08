use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::{ScanMission, TargetKind};
use crate::sim::mission::MissionType;
use crate::sim::team_script_vm::leave_team;
use crate::sim::world::{ObjectAiCtx, Simulation};

#[cfg(all(test, tests_sim_a_b))]
#[path = "hunt_mission_tests.rs"]
mod tests;

const HARVESTER_MASK: u32 = 0x40;

struct HuntFacts {

    ammo: i32,

    team: bool,

    game_mode: bool,
}

trait HuntHost {

    type Threat;

    fn target(&mut self) -> bool;

    fn greatest_threat(&mut self, mask: u32) -> Option<Self::Threat>;

    fn assign_target(&mut self, threat: Option<Self::Threat>);

    fn queue(&mut self, mission: MissionType);

    fn enter_idle_mode(&mut self);

    fn leave_team(&mut self);

    fn epilogue(&mut self) -> i32;
}

fn hunt_visit<H: HuntHost>(facts: &HuntFacts, host: &mut H) -> i32 {
    if facts.ammo == 0 {
        if facts.team {
            host.leave_team();
        }
        host.enter_idle_mode();
        return host.epilogue();
    }
    if !host.target() {
        if facts.game_mode {
            let threat = host.greatest_threat(HARVESTER_MASK);
            host.assign_target(threat);
        }
        if !host.target() {
            let threat = host.greatest_threat(0);
            host.assign_target(threat);
        }
        if !host.target() {
            host.enter_idle_mode();
            return 1;
        }
    }
    host.queue(MissionType::Attack);
    1
}

impl Simulation {

    pub(crate) fn aircraft_mission_hunt(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut ObjectAiCtx<'_>,
    ) -> i32 {
        let entity = self.substrate.entities.get(id).expect("aircraft dispatch");
        debug_assert_eq!(entity.category(), EntityCategory::Aircraft);
        let facts = HuntFacts {
            ammo: entity.ammo().map_or(-1, |ammo| ammo.current()),
            team: self.team_script_vm.team_of(id).is_some(),
            game_mode: self.session.game_mode_nonzero(),
        };
        hunt_visit(
            &facts,
            &mut WorldHunt {
                sim: self,
                id,
                rules,
                ctx: ctx.reborrow(),
            },
        )
    }
}

struct WorldHunt<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    ctx: ObjectAiCtx<'a>,
}

impl HuntHost for WorldHunt<'_> {

    type Threat = TargetKind;

    fn target(&mut self) -> bool {
        let entity = self.sim.substrate.entities.get(self.id).unwrap();
        crate::sim::combat::target_present(
            entity.attack_target.target(),
            &self.sim.substrate.entities,
            &self.sim.terrain_objects,
        )
    }

    fn greatest_threat(&mut self, mask: u32) -> Option<TargetKind> {
        let mission = match mask {
            0 => ScanMission::Hunt,
            mask => ScanMission::Quarry {
                mask,
                only_target_house_enemy: false,
            },
        };
        crate::sim::world::direct_greatest_threat(
            self.sim.playfield_bounds(),
            self.sim.playfield_size_height(),
            &mut self.sim.substrate,
            &self.sim.interner,
            &self.sim.type_tech_levels,
            &self.sim.terrain_objects,
            &self.sim.session,
            &mut self.sim.scenario_rng,
            &self.sim.fog,
            &self.sim.house_alliances,
            &self.sim.active_wave_links,
            &self.sim.team_script_vm,
            &self.sim.houses,
            &mut self.sim.scan_batch,
            self.sim.zone_grid.as_ref(),
            self.sim.path_grid.as_deref(),
            self.sim.resolved_terrain.as_ref(),
            self.sim.overlay_grid.as_ref(),
            &self.sim.power_states,
            self.rules,
            self.ctx.overlay_registry,
            self.id,
            mission,
        )
    }

    fn assign_target(&mut self, threat: Option<TargetKind>) {
        self.sim
            .assign_target_represented(
                self.id,
                threat,
                self.rules,
                &mut crate::sim::world::FrameEffects::default(),
            )
            .expect("hunting aircraft");
    }

    fn queue(&mut self, mission: MissionType) {
        crate::sim::mission::authority::queue_mission(
            &mut self.sim.substrate.entities,
            self.id,
            mission,
        );
    }

    fn enter_idle_mode(&mut self) {
        super::enter_idle_mode_for(self.sim, self.id, self.rules, &mut self.ctx.effects);
    }

    fn leave_team(&mut self) {
        leave_team(
            self.sim.object_placement_scope_depth(),
            &mut self.sim.substrate.entities,
            &mut self.sim.substrate.call_follow_ups,
            &self.sim.session,
            &mut self.sim.team_script_vm,
            &self.sim.houses,
            &mut self.sim.trigger_runtime,
            self.id,
            false,
        );
        self.sim
            .apply_call_follow_ups(self.rules, &mut self.ctx.effects);
    }

    fn epilogue(&mut self) -> i32 {
        Simulation::mission_rate_epilogue_for(
            &mut self.sim.scenario_rng,
            &self.sim.substrate,
            self.rules,
            self.id,
            MissionType::Hunt,
        )
    }
}
