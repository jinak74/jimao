use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::rules::ruleset::RuleSet;
use crate::sim::mission::authority::queue_entity_mission_deferred;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::movement::ground_pose;
use crate::sim::pathfinding::zone_map::ZoneQueryCell;
use crate::sim::timer::CdTimer;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::util::fixed_math::ra2_speed_to_leptons_per_frame;
use crate::util::native_x87::{NativeF64Bits, X87Chop53, object_distance};

use super::TargetKind;
use super::threat_posed::live_threat_posed;

const RESPONSE_LIST_CAPACITY: usize = 6;
const FRAMES_PER_MINUTE: i32 = 900;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResponderClass {
    Infantry,
    Unit,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ExistingTargetDisposition {
    NoneOrUnarmed,
    RequestedAttacker,
    OtherArmedTarget,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct ThreatFacts {
    pub(crate) threat_posed: i32,
    pub(crate) speed_leptons_per_frame: i32,
    pub(crate) current_coord: [i32; 3],
    pub(crate) attacker_coord: Option<[i32; 3]>,
    pub(crate) primary_range_leptons: i32,
    pub(crate) existing_target: ExistingTargetDisposition,
    pub(crate) in_non_base_defense_team: bool,
    pub(crate) mission_is_harvest: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct RankedResponder {
    pub(crate) entity_id: u64,
    pub(crate) score: i32,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(crate) struct ResponseSelection {
    remaining_budget: i32,
    minimum_score: i32,
    responders: Vec<RankedResponder>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum ResponseMission {
    Rescue,
    AreaGuard,
}

pub(crate) fn response_delay_frames(delay_minutes: f64) -> i32 {
    let loaded = X87Chop53::load_f64(NativeF64Bits::from_bits(delay_minutes.to_bits()));
    let Ok(delay) = loaded else {
        return i32::MIN;
    };
    X87Chop53::ftol_i32_low_masked(X87Chop53::mul(
        delay,
        X87Chop53::load_i32(FRAMES_PER_MINUTE),
    ))
}

pub(crate) fn evaluate_target_threat(facts: ThreatFacts) -> i32 {
    let Some(attacker_coord) = facts.attacker_coord else {
        return 0;
    };
    match facts.existing_target {
        ExistingTargetDisposition::RequestedAttacker => return facts.threat_posed.wrapping_neg(),
        ExistingTargetDisposition::OtherArmedTarget => return 0,
        ExistingTargetDisposition::NoneOrUnarmed => {}
    }
    if facts.in_non_base_defense_team || facts.mission_is_harvest || facts.threat_posed == 0 {
        return 0;
    }

    let distance = object_distance(facts.current_coord, attacker_coord, None)
        .wrapping_sub(facts.primary_range_leptons);
    let base = facts.threat_posed.wrapping_shl(10);
    if distance <= 0 {
        return base;
    }

    let travel_frames = if facts.speed_leptons_per_frame as u32 <= 1 {
        distance
    } else if facts.speed_leptons_per_frame > 0 {
        distance.wrapping_div(facts.speed_leptons_per_frame).max(1)
    } else {
        1
    };
    base.wrapping_div(travel_frames).max(1)
}

fn class_adjusted_score(score: i32, class: ResponderClass, victim_is_self_anchor: bool) -> i32 {
    if !victim_is_self_anchor || score == 0 {
        return score;
    }
    match class {

        ResponderClass::Infantry => score.wrapping_mul(100),

        ResponderClass::Unit if score > 0 => score.wrapping_mul(10),
        ResponderClass::Unit => score,
    }
}

impl ResponseSelection {
    pub(crate) fn new(budget: i32) -> Self {
        Self {
            remaining_budget: budget,
            minimum_score: 0,
            responders: Vec::with_capacity(RESPONSE_LIST_CAPACITY),
        }
    }

    pub(crate) fn can_scan(&self) -> bool {
        self.remaining_budget > 0
    }

    pub(crate) fn consider(
        &mut self,
        entity_id: u64,
        raw_score: i32,
        class: ResponderClass,
        victim_is_self_anchor: bool,
    ) {

        if raw_score == 0 {
            return;
        }
        let score = class_adjusted_score(raw_score, class, victim_is_self_anchor);
        if score < 0 {
            self.remaining_budget = self.remaining_budget.wrapping_add(score);
            return;
        }
        if self.responders.len() < RESPONSE_LIST_CAPACITY {
            self.responders.push(RankedResponder { entity_id, score });
            return;
        }
        if score <= self.minimum_score {
            return;
        }

        let old_minimum = self.minimum_score;
        let mut replaced = [false; RESPONSE_LIST_CAPACITY];
        for (index, responder) in self.responders.iter_mut().enumerate() {
            if responder.score == old_minimum {
                *responder = RankedResponder { entity_id, score };
                replaced[index] = true;
            }
        }

        self.minimum_score = score;
        for (index, responder) in self.responders.iter().enumerate() {
            if !replaced[index] && responder.score < self.minimum_score {
                self.minimum_score = responder.score;
            }
        }
    }

    pub(crate) fn into_ranked(mut self) -> (i32, Vec<RankedResponder>) {
        for index in 0..self.responders.len() {
            for later in index + 1..self.responders.len() {
                if self.responders[index].score < self.responders[later].score {
                    self.responders.swap(index, later);
                }
            }
        }
        (self.remaining_budget, self.responders)
    }

    fn dispatch(
        self,
        world: &mut Simulation,
        rules: &RuleSet,
        victim_id: u64,
        attacker_id: u64,
    ) -> i32 {
        let current_frame = world.session.binary_frame() as i32;
        let (budget, responders) = self.into_ranked();
        let mut accumulated = 0;

        if budget > 0 {
            for responder in responders {
                let in_base_defense_team = world
                    .team_script_vm
                    .team_for_member(responder.entity_id)
                    .is_some_and(|(_, is_base_defense)| is_base_defense);
                let draw = world.scenario_rng.next_range_u32_inclusive(0, 99);
                let mission = match response_mission(draw, in_base_defense_team) {
                    ResponseMission::Rescue => MissionType::Rescue,
                    ResponseMission::AreaGuard => MissionType::AreaGuard,
                };
                let Some(responder_entity) = world.substrate.entities.get_mut(responder.entity_id)
                else {
                    continue;
                };
                queue_entity_mission_deferred(responder_entity, MissionId::from_known(mission));
                responder_entity.set_archive_target(Some(TargetKind::Entity(victim_id)));
                world
                    .assign_target_represented(
                        responder.entity_id,
                        Some(TargetKind::Entity(attacker_id)),
                        rules,
                        &mut FrameEffects::default(),
                    )
                    .expect(
                        "selected responder remains present during synchronous target assignment",
                    );
                let Some(responder_entity) = world.substrate.entities.get(responder.entity_id)
                else {
                    continue;
                };
                let threat = live_threat_posed(
                    responder_entity,
                    world
                        .interner
                        .object_type(responder_entity.type_ref(), rules),
                    &world.substrate.entities,
                    rules,
                    &world.interner,
                );
                let (next, overshot) = add_assigned_threat(accumulated, threat, budget);
                accumulated = next;
                if overshot {
                    break;
                }
            }
        }

        if accumulated > budget
            && let Some(attacker) = world.substrate.entities.get_mut(attacker_id)
        {
            attacker.seldom.base_defense_response.cooldown.start(
                current_frame,
                response_delay_frames(rules.general.base_defense_delay_minutes),
            );
        }
        accumulated
    }
}

pub(crate) fn response_mission(draw_0_to_99: u32, in_base_defense_team: bool) -> ResponseMission {
    debug_assert!(draw_0_to_99 <= 99);
    if !in_base_defense_team && draw_0_to_99 <= 65 {
        ResponseMission::Rescue
    } else {
        ResponseMission::AreaGuard
    }
}

pub(crate) fn add_assigned_threat(accumulated: i32, threat: i32, budget: i32) -> (i32, bool) {
    let accumulated = accumulated.wrapping_add(threat);
    (accumulated, accumulated > budget)
}

mod admission;

use super::combat_weapon::is_armed;
use crate::sim::movement::foot_should_be_on_bridge;
use crate::sim::world::owner_is_human;
use admission::{
    candidate_admitted, current_target_disposition, destination_cell, primary_range_leptons,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct BaseDefenseResponseState {

    recruitable_a: bool,

    recruitable_b: bool,
    archive_target: Option<TargetKind>,

    cooldown: CdTimer,
}

impl Default for BaseDefenseResponseState {
    fn default() -> Self {
        Self {
            recruitable_a: true,
            recruitable_b: true,
            archive_target: None,
            cooldown: CdTimer::from_raw(-1, 0),
        }
    }
}

impl BaseDefenseResponseState {

    pub(crate) fn recruitable_a(&self) -> bool {
        self.recruitable_a
    }

    pub(crate) fn recruitable_b(&self) -> bool {
        self.recruitable_b
    }

    pub(crate) fn author_recruitable(&mut self, recruitable_a: bool, recruitable_b: bool) {
        self.recruitable_a = recruitable_a;
        self.recruitable_b = recruitable_b;
    }

    pub(crate) fn set_team_recruitable(&mut self, recruitable: bool) {
        self.recruitable_b = recruitable;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cooldown(&self) -> CdTimer {
        self.cooldown
    }

    pub(crate) fn archive_target(&self) -> Option<TargetKind> {
        self.archive_target
    }

    pub(crate) fn set_archive_target(&mut self, target: Option<TargetKind>) {
        self.archive_target = target;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_recruitable_a_for_test(&mut self, recruitable: bool) {
        self.recruitable_a = recruitable;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_recruitable_b_for_test(&mut self, recruitable: bool) {
        self.recruitable_b = recruitable;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_cooldown_for_test(&mut self, cooldown: CdTimer) {
        self.cooldown = cooldown;
    }
}

pub(crate) fn respond_to_base_attack(
    world: &mut Simulation,
    rules: &RuleSet,
    victim_id: u64,
    attacker_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let entities = &world.substrate.entities;
    let interner = &world.interner;
    let Some(victim) = entities.get(victim_id) else {
        return;
    };
    let Some(attacker) = entities.get(attacker_id) else {
        return;
    };
    let Some(victim_object) = interner.object_type(victim.type_ref(), rules) else {
        return;
    };
    let Some(attacker_object) = interner.object_type(attacker.type_ref(), rules) else {
        return;
    };
    let victim_owner = victim.owner();
    let attacker_owner = attacker.owner();
    let budget = live_threat_posed(attacker, Some(attacker_object), entities, rules, interner)
        .wrapping_mul(rules.general.computer_base_defense_response);
    let current_frame = world.session.binary_frame() as i32;
    let campaign_base_defense = world.session.rule_policy().uses_campaign_base_defense();

    if world
        .house_alliances
        .is_allied(interner, victim_owner, attacker_owner)

        || owner_is_human(&world.session, &world.houses, victim_owner)
        || attacker.lifecycle.in_limbo()

        || (campaign_base_defense
            && is_armed(victim, victim_object, entities, rules, interner))
        || !matches!(
            attacker.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
        || victim_object.insignificant
        || !attacker
            .seldom.base_defense_response
            .cooldown
            .expired(current_frame)
    {
        return;
    }

    if budget > 0
        && (world.zone_grid.is_none()
            || world.resolved_terrain.is_none()
            || world.playfield_bounds().is_none()
            || world.playfield_size_height().is_none())
    {
        return;
    }

    world.suspend_teams_for_base_defense(
        victim_owner,
        rules.general.suspend_priority,
        response_delay_frames(rules.general.suspend_delay_minutes),
        rules,
        frame_effects,
    );

    let mut selection = ResponseSelection::new(budget);

    let sim: &Simulation = world;
    let entities = &sim.substrate.entities;
    let (Some(victim), Some(attacker)) = (entities.get(victim_id), entities.get(attacker_id))
    else {
        return;
    };
    let attacker_coord = ground_pose::object_get_coords(attacker, sim.resolved_terrain.as_ref());
    let attacker_coord = [attacker_coord.x, attacker_coord.y, attacker_coord.z];
    let victim_is_self_anchor = victim.archive_target() == Some(TargetKind::Entity(victim_id));
    for class in [ResponderClass::Infantry, ResponderClass::Unit] {
        let expected_category = match class {
            ResponderClass::Infantry => EntityCategory::Infantry,
            ResponderClass::Unit => EntityCategory::Unit,
        };

        for &candidate_id in entities.owned_ids(victim.owner(), expected_category) {
            if !selection.can_scan() {
                break;
            }
            let Some(candidate) = entities.get(candidate_id) else {
                continue;
            };
            let Some(candidate_object) = sim.interner.object_type(candidate.type_ref(), rules)
            else {
                continue;
            };
            if !candidate_admitted(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.fog,
                &sim.house_alliances,
                &sim.active_wave_links,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.power_states,
                rules,
                candidate,
                candidate_object,
                victim,
                attacker_id,
                campaign_base_defense,
            ) {
                continue;
            }

            let terrain = sim
                .resolved_terrain
                .as_ref()
                .expect("positive scan validated terrain");

            let Ok(victim_destination) = destination_cell(
                victim,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.terrain_objects,
                Some(terrain),
                rules,
                &sim.interner,
            ) else {
                continue;
            };
            let Ok(destination) = destination_cell(
                candidate,
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.terrain_objects,
                Some(terrain),
                rules,
                &sim.interner,
            ) else {
                continue;
            };
            let cells = NativeCellQuery::canonical(terrain);

            let Ok(source_should_be_on_bridge) = foot_should_be_on_bridge(
                &sim.substrate.entities,
                sim.resolved_terrain.as_ref(),
                candidate_id,
            ) else {
                continue;
            };
            let bounds = sim
                .playfield_bounds()
                .expect("positive scan validated bounds");
            let size = (
                bounds.base,
                sim.playfield_size_height()
                    .expect("positive scan validated Size"),
            );
            if !sim
                .zone_grid
                .as_ref()
                .expect("positive scan validated zone grid")
                .can_reach_native(
                    &cells,
                    ZoneQueryCell::Copied((destination.0 as i16, destination.1 as i16)),
                    ZoneQueryCell::Copied((
                        victim_destination.0 as i16,
                        victim_destination.1 as i16,
                    )),
                    candidate_object.movement_zone,
                    source_should_be_on_bridge,
                    false,
                    false,
                    bounds,
                    size,
                )
                .unwrap_or(false)
            {
                continue;
            }

            let current_coord = ground_pose::object_get_coords(candidate, Some(terrain));
            let raw_score = evaluate_target_threat(ThreatFacts {
                threat_posed: live_threat_posed(
                    candidate,
                    Some(candidate_object),
                    entities,
                    rules,
                    &sim.interner,
                ),

                speed_leptons_per_frame: crate::sim::limpet::max_speed(
                    candidate,
                    ra2_speed_to_leptons_per_frame(candidate_object.speed),
                ),
                current_coord: [current_coord.x, current_coord.y, current_coord.z],
                attacker_coord: Some(attacker_coord),
                primary_range_leptons: primary_range_leptons(
                    candidate,
                    candidate_object,
                    entities,
                    rules,
                    &sim.interner,
                ),
                existing_target: current_target_disposition(
                    candidate,
                    attacker_id,
                    entities,
                    rules,
                    &sim.interner,
                ),
                in_non_base_defense_team: sim
                    .team_script_vm
                    .team_for_member(candidate_id)
                    .is_some_and(|(_, is_base_defense)| !is_base_defense),
                mission_is_harvest: candidate.mission.current().known()
                    == Some(MissionType::Harvest),
            });
            if raw_score == 0 {
                continue;
            }

            if class == ResponderClass::Unit && victim.seldom.slave.owner().is_some() {
                continue;
            }
            selection.consider(candidate_id, raw_score, class, victim_is_self_anchor);
        }
    }

    selection.dispatch(world, rules, victim_id, attacker_id);
}

#[cfg(all(test, tests_sim_combat_a_c))]
#[path = "base_defense_response_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_combat_a_c))]
#[path = "base_defense_response_oracle_tests.rs"]
mod oracle_tests;
