use crate::sim::world::FrameEffects;

use crate::map::entities::EntityCategory;
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::production::{SellOrder, sell_back};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::leave_team;
use crate::sim::world::Simulation;

const RESCHEDULE_BASE_FRAMES: i32 = 105;

pub(crate) fn update_strategy(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let frame = sim.session.binary_frame() as i32;
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    if !house.strategy_timer().expired(frame) {
        return;
    }
    if house.is_controlled_by_human(sim.session.rule_policy()) {

        if rules.ares_form() {
            crate::sim::superweapon::ai_fire::try_fire(sim, rules, owner, registry, frame_effects);
        }
        return;
    }
    if house.multiplay_passive() {
        return;
    }
    let delay = building_strategy(sim, rules, owner, registry, frame_effects);
    if let Some(house) = sim.houses.get_mut(&owner) {
        house.restart_strategy_timer(frame, delay);
    }
}

fn building_strategy(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let policy = sim.session.rule_policy();
    pick_enemy(
        &sim.interner,
        &sim.session,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        rules.ares_form(),
        rules.general.ai_nearest_enemy,
    );
    forget_defeated_enemy(
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        owner,
        policy,
        rules.ares_form(),
        rules.general.ai_nearest_enemy,
    );

    if policy.runs_ai_strategy()
        || sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.current_iq() >= rules.general.iq_super_weapons)
    {
        crate::sim::superweapon::ai_fire::try_fire(sim, rules, owner, registry, frame_effects);
    }

    let money = crate::sim::credit_income::available_money(&sim.houses, owner);
    let frame = sim.session.binary_frame() as i32;
    let emergency = sim
        .houses
        .get_mut(&owner)
        .is_some_and(|house| house.strategy_emergency_mut().advance(frame, || money));
    if emergency {
        sell_off_and_hunt(sim, rules, owner, "state four", registry, frame_effects);
    }

    let no_factory = policy.runs_ai_strategy()
        && sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.strategy_emergency().mode() != 3)
        && !has_live_factory(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            owner,
        );
    let build_need = policy.runs_ai_strategy()
        && crate::sim::ai_build_need::check_build_need(
            &sim.substrate.entities,
            &sim.interner,
            &sim.production,
            &sim.session,
            &sim.houses,
            rules,
            owner,
        );
    if no_factory {
        last_legs_actions(sim, rules, owner, registry, frame_effects);
    }

    if build_need
    {
        crate::sim::ai_build_need::manage_build_queue(sim, rules, owner, registry, frame_effects);
    }

    sim.scenario_rng
        .next_range_i32_inclusive(1, 7)
        .wrapping_add(RESCHEDULE_BASE_FRAMES)
}

fn sell_off_and_hunt(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    why: &str,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    log::debug!(
        "{} sells off and hunts ({why})",
        sim.interner.resolve(owner)
    );

    fire_sale(sim, rules, owner, registry, frame_effects);
    all_to_hunt(sim, rules, owner, registry, frame_effects);
}

fn last_legs_actions(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if rules.phobos() {
        phobos_last_legs_actions(sim, rules, owner, registry, frame_effects);
    } else {
        sell_off_and_hunt(sim, rules, owner, "no factory", registry, frame_effects);
    }
}

fn phobos_last_legs_actions(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    if rules.general.ai_fire_sale {
        let frame = sim.session.binary_frame() as i32;
        let delay = rules.general.ai_fire_sale_delay;
        let sale_due = if delay <= 0 {
            true
        } else {
            match sim
                .houses
                .get(&owner)
                .map(|house| house.strategy_emergency().ai_fire_sale_delay_timer())
            {
                Some(Some(timer)) => timer.expired(frame),
                Some(None) => {
                    if let Some(house) = sim.houses.get_mut(&owner) {
                        house
                            .strategy_emergency_mut()
                            .start_ai_fire_sale_delay(frame, delay);
                    }
                    false
                }
                None => false,
            }
        };
        if sale_due
        {
            log::debug!("{} sells off on its last legs", sim.interner.resolve(owner));
            fire_sale(sim, rules, owner, registry, frame_effects);
        }
    }
    if rules.general.ai_all_to_hunt
    {
        all_to_hunt(sim, rules, owner, registry, frame_effects);
    }
}

fn pick_enemy(
    interner: &StringInterner,
    session: &ScenarioSession,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    owner: InternedId,
    ares: bool,
    nearest_enemy: bool,
) {
    let policy = session.rule_policy();
    if !policy.runs_ai_strategy() {
        return;
    }
    let Some(house) = houses.get(&owner) else {
        return;
    };
    if !house
        .enemy_search_timer()
        .expired(session.binary_frame() as i32)
        || house.enemy_house().is_some()
        || house.multiplay_passive()
        || house.base_origin() == (0, 0)
    {
        return;
    }
    let first = houses.order().iter().copied().find(|&peer| {
        peer != owner
            && houses
                .get(&peer)
                .is_some_and(|peer| !peer.multiplay_passive() && !peer.is_defeated())
    });

    let nearest = nearest_enemy
        .then(|| {
            let origin = house.base_origin();
            houses
                .order()
                .iter()
                .copied()
                .filter(|&peer| {
                    peer != owner
                        && houses
                            .get(&peer)
                            .is_some_and(|peer| !peer.multiplay_passive() && !peer.is_defeated())
                        && !house_alliances.is_allied(interner, owner, peer)
                })
                .min_by_key(|peer| base_distance_squared(origin, houses[peer].base_origin()))
        })
        .flatten();
    if let Some(peer) = nearest.or(first) {
        update_anger_nodes(
            houses,
            house_alliances,
            interner,
            owner,
            peer,
            1,
            policy,
            ares,
            nearest_enemy,
        );
    }
}

fn forget_defeated_enemy(
    interner: &StringInterner,
    house_alliances: &HouseAlliances,
    houses: &mut Houses,
    owner: InternedId,
    policy: RulePolicy,
    ares: bool,
    nearest_enemy: bool,
) {
    let Some(enemy) = houses.get(&owner).and_then(|house| house.enemy_house()) else {
        return;
    };
    if !houses.get(&enemy).is_some_and(|house| house.is_defeated()) {
        return;
    }
    let anger = houses[&owner]
        .grudge_scores()
        .get(&enemy)
        .copied()
        .unwrap_or(0);
    update_anger_nodes(
        houses,
        house_alliances,
        interner,
        owner,
        enemy,
        anger.wrapping_neg(),
        policy,
        ares,
        nearest_enemy,
    );
    if let Some(house) = houses.get_mut(&owner) {
        house.forget_enemy();
    }
}

fn has_live_factory(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    houses.get(&owner).is_some_and(|house| {
        house.base_projection().buildings().iter().any(|&id| {
            entities.get(id).is_some_and(|building| {
                building.is_ai_alive()
                    && !building.lifecycle.in_limbo()
                    && interner
                        .object_type(building.type_ref(), rules)
                        .is_some_and(|ty| ty.has_factory())
            })
        })
    })
}

pub(crate) fn fire_sale(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(house) = sim.houses.get(&owner) else {
        return;
    };
    if house.tracking().buildings() <= 0 {
        return;
    }
    for slot in 0..house.base_projection().buildings().len() {
        let Some(id) = sim
            .houses
            .get(&owner)
            .and_then(|house| house.base_projection().buildings().get(slot).copied())
        else {
            break;
        };
        let sells = sim.substrate.entities.get(id).is_some_and(|building| {
            !building.lifecycle.in_limbo() && building.health.current() > 0
        });
        if sells {
            sell_back(sim, rules, id, SellOrder::Computer, registry, frame_effects);
        }
    }
}

pub(crate) fn all_to_hunt(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {

    let count = sim.substrate.entities.techno_registry_len();
    let human = sim.houses.get(&owner).is_some_and(|house| house.is_human());
    let hunt = MissionId::from_known(MissionType::Hunt);
    for index in (0..count).rev() {
        let Some(id) = sim.substrate.entities.techno_registry_at(index) else {
            continue;
        };
        let Some(techno) = sim.substrate.entities.get(id) else {
            continue;
        };
        if techno.owner() != owner || !techno.lifecycle.cell_marked() || techno.lifecycle.in_limbo()
        {
            continue;
        }
        let dominated_strength = (techno.seldom.mind_control.permanent() && !human)
            .then(|| sim.interner.object_type(techno.type_ref(), rules))
            .flatten()
            .filter(|object| object.insignificant)
            .map(|object| object.strength);
        if let Some(strength) = dominated_strength {
            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                strength,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                sim.rule_handles().c4,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            );
            sim.commit_direct_damage_receiver(rules, registry, event, frame_effects);
            continue;
        }
        if techno.category() == EntityCategory::Structure {

            crate::sim::passenger::garrison_eject::sell_building_occupants(
                sim,
                rules,
                id,
                crate::sim::passenger::garrison_eject::GarrisonEjectMode::Hunt,
                frame_effects,
            );
            continue;
        }
        leave_team(
            sim.object_placement_scope_depth(),
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &sim.session,
            &mut sim.team_script_vm,
            &sim.houses,
            &mut sim.trigger_runtime,
            id,
            false,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        let _ = sim.mission_queue_exact(
            id,
            hunt,
            0,
            sim.session.binary_frame(),
            &LiveReadyInputProvider { rules },
        );
    }
    if let Some(house) = sim.houses.get_mut(&owner) {
        house.strategy_emergency_mut().set_all_to_hunt_bias();
    }
}

pub(crate) fn update_anger_nodes(
    houses: &mut crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    interner: &StringInterner,
    owner: InternedId,
    peer: InternedId,
    delta: i32,
    policy: RulePolicy,
    ares: bool,
    nearest_enemy: bool,
) {
    let passive_peer = ares
        && policy.runs_ai_strategy()
        && houses.get(&peer).is_some_and(HouseState::multiplay_passive);
    let peer_is_registered = peer != owner && houses.contains_key(&peer);
    if peer_is_registered
        && !passive_peer
        && let Some(house) = houses.get_mut(&owner)
    {
        house.add_anger(peer, delta);
    }

    let Some(house) = houses.get(&owner) else {
        return;
    };
    let origin = house.base_origin();
    let mut best_score = 0;
    let mut best_distance = u64::MAX;
    let mut best_house = None;
    for &candidate_id in houses.order() {
        if candidate_id == owner {
            continue;
        }
        let Some(candidate) = houses.get(&candidate_id) else {
            continue;
        };
        let score = house
            .grudge_scores()
            .get(&candidate_id)
            .copied()
            .unwrap_or(0);
        let distance = if nearest_enemy {
            base_distance_squared(origin, candidate.base_origin())
        } else {
            0
        };
        let nearer_tie = nearest_enemy
            && best_house.is_some()
            && score == best_score
            && distance < best_distance;
        if (score > best_score || nearer_tie)
            && !candidate.is_defeated()
            && !alliances.is_allied(interner, owner, candidate_id)
        {
            best_score = score;
            best_distance = distance;
            best_house = Some(candidate_id);
        }
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.assign_enemy(best_house);
    }
}

fn base_distance_squared(origin: (u16, u16), peer: (u16, u16)) -> u64 {
    if origin == (0, 0) {
        return 0;
    }
    if peer == (0, 0) {
        return u64::MAX;
    }
    let dx = u64::from(origin.0.abs_diff(peer.0));
    let dy = u64::from(origin.1.abs_diff(peer.1));
    dx * dx + dy * dy
}

pub(crate) fn all_to_hunt_score_override(
    attacker_house: &HouseState,
    candidate_owner: InternedId,
) -> Option<i32> {
    if attacker_house.strategy_emergency().all_to_hunt_bias()
        && attacker_house
            .enemy_house()
            .is_some_and(|enemy| candidate_owner != enemy)
    {
        Some(1)
    } else {
        None
    }
}

#[cfg(all(test, tests_sim_h_o))]
#[path = "house_strategy_tests.rs"]
mod tests;
