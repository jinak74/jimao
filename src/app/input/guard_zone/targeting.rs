use std::collections::{BTreeMap, BTreeSet};

use super::{
    AIR_OVERKILL_HARD_CAP_PCT, AIR_OVERKILL_SOFT_CAP_PCT, Cell, GROUND_HOLD_RADIUS_CELLS,
    GROUND_LEASH_RADIUS_CELLS, GUARD_RADIUS_CELLS, GuardKind, OVERKILL_SOFT_CAP_PCT,
    RANGED_STANDOFF_THRESHOLD_CELLS, cell_dist_sq, within,
};
use crate::app::input::context_order::{AttackAction, attack_action_with};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::weapon_type::WeaponType;
use crate::sim::cloak_disguise::cloak_rejects_candidate;
use crate::sim::combat::{TargetKind, combat_weapon};
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::{ControlProjection, Simulation};
use crate::util::lepton::LEPTONS_PER_CELL_I32;

#[derive(Clone, Copy)]
pub(super) struct TargetScanCtx<'a> {
    pub sim: &'a Simulation,
    pub control: &'a ControlProjection<'a>,
    pub rules: &'a RuleSet,
    pub owner: InternedId,
    pub viewer: InternedId,
}

#[derive(Clone, Copy)]
pub(super) struct ActorRef<'a> {
    pub id: u64,
    pub entity: &'a GameEntity,
    pub object: &'a ObjectType,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct WeaponProfile {
    pub range_cells: i64,
    pub min_range_cells: i64,
}

impl WeaponProfile {
    pub(super) fn is_ranged_standoff(self) -> bool {
        self.range_cells >= RANGED_STANDOFF_THRESHOLD_CELLS
    }

    pub(super) fn hold_radius(self) -> i64 {
        if self.is_ranged_standoff() {
            (self.range_cells - 1).clamp(GROUND_HOLD_RADIUS_CELLS, GUARD_RADIUS_CELLS)
        } else {
            GROUND_HOLD_RADIUS_CELLS
        }
    }

    pub(super) fn leash_radius(self) -> i64 {
        if self.is_ranged_standoff() {
            GUARD_RADIUS_CELLS
        } else {
            GROUND_LEASH_RADIUS_CELLS
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
struct CandidateRank {
    saturated: bool,
    saturation_pct: i64,
    needs_advance: bool,
    tier: u8,
    neg_priority_score: i32,
    dist_actor_sq: i64,
    dist_center_sq: i64,
    candidate_id: u64,
}

pub(super) fn overkill_caps(hp: i32, finite_ammo_air: bool) -> (i64, i64) {
    let hp = i64::from(hp.max(1));
    let soft_pct = if finite_ammo_air {
        AIR_OVERKILL_SOFT_CAP_PCT
    } else {
        OVERKILL_SOFT_CAP_PCT
    };
    let soft = ((hp * soft_pct) / 100).max(hp + 1);
    let hard = ((hp * AIR_OVERKILL_HARD_CAP_PCT) / 100).max(hp + 1);
    (soft, hard)
}

pub(super) fn guard_unit_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType)> {
    let entity = sim.entities().get(id)?;
    if !entity.is_alive()
        || entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
        || entity.passenger_role().is_inside_transport()
        || !matches!(
            entity.category(),
            EntityCategory::Infantry | EntityCategory::Unit | EntityCategory::Aircraft
        )
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let armed = object.primary().is_some()
        || combat_weapon::is_armed(entity, object, sim.entities(), rules, sim.interner());
    if !armed {
        return None;
    }

    let heals =
        combat_weapon::weapon_damage_value(entity, object, sim.entities(), rules, sim.interner())
            < 0;
    if heals {
        return None;
    }
    Some((entity, object))
}

pub(super) fn guard_unit_orderable_now(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    id: u64,
    entity: &GameEntity,
) -> bool {
    !entity.berserk.is_active()
        && !entity.is_warped_out()
        && !entity.is_mission_only()
        && sim.local_techno_controllable_with(control, id, rules)
        && sim.local_techno_is_active_with(control, id, rules)
}

pub(super) fn guard_kind_for(entity: &GameEntity) -> GuardKind {
    if entity.category() == EntityCategory::Aircraft {
        GuardKind::Air
    } else {
        GuardKind::Ground
    }
}

pub(super) fn unit_weapon_profile(
    sim: &Simulation,
    rules: &RuleSet,
    entity: &GameEntity,
    object: &ObjectType,
) -> WeaponProfile {
    let weapon =
        combat_weapon::current_weapon(entity, object, sim.entities(), rules, sim.interner())
            .or_else(|| {
                combat_weapon::get_weapon(entity, object, 0, sim.entities(), rules, sim.interner())
            });
    let Some(weapon) = weapon else {
        return WeaponProfile {
            range_cells: 5,
            min_range_cells: 0,
        };
    };
    let range_cells = if weapon.range_leptons > 0 {
        i64::from(weapon.range_leptons / LEPTONS_PER_CELL_I32).max(1)
    } else {
        5
    };
    let min_range_cells = i64::from(weapon.minimum_range_leptons.max(0) / LEPTONS_PER_CELL_I32);
    WeaponProfile {
        range_cells,
        min_range_cells,
    }
}

fn candidate_threat_capabilities(
    sim: &Simulation,
    rules: &RuleSet,
    candidate: &GameEntity,
    candidate_obj: &ObjectType,
) -> (bool, bool) {
    if candidate.deactivated.is_offline() {
        return (false, false);
    }
    let mut can_hit_air = false;
    let mut can_hit_ground = false;
    for slot in [0_i32, 1_i32] {
        let Some(weapon) = combat_weapon::get_weapon(
            candidate,
            candidate_obj,
            slot,
            sim.entities(),
            rules,
            sim.interner(),
        ) else {
            continue;
        };
        if weapon.damage <= 0 {
            continue;
        }
        if let Some(projectile) = rules.weapon_projectile(weapon) {
            if projectile.aa {
                can_hit_air = true;
            }
            if projectile.ag && !projectile.aa_only {
                can_hit_ground = true;
            }
        } else {
            can_hit_ground = true;
        }
    }
    (can_hit_air, can_hit_ground)
}

fn actor_weapon_against<'r>(
    sim: &Simulation,
    rules: &'r RuleSet,
    actor: ActorRef<'r>,
    target_id: u64,
) -> Option<&'r WeaponType> {
    let facts = combat_weapon::attacker_facts(actor.entity, actor.object);
    let target_kind = TargetKind::Entity(target_id);
    if let Some((_, Some(selected))) = combat_weapon::select_weapon_against_in_query(
        rules,
        actor.entity,
        actor.object,
        &facts,
        Some(&target_kind),
        sim.entities(),
        sim.terrain_objects(),
        sim.overlay_grid(),
        sim.session().binary_frame(),
        sim.interner(),
        None,
        Some(sim.house_alliances()),
    ) && let Some(weapon) = rules.weapon(selected.weapon_id)
    {
        return Some(weapon);
    }
    combat_weapon::current_weapon(
        actor.entity,
        actor.object,
        sim.entities(),
        rules,
        sim.interner(),
    )
    .or_else(|| {
        combat_weapon::get_weapon(
            actor.entity,
            actor.object,
            0,
            sim.entities(),
            rules,
            sim.interner(),
        )
    })
}

pub(super) fn expected_salvo_and_effectiveness(
    sim: &Simulation,
    rules: &RuleSet,
    actor: ActorRef<'_>,
    target: &GameEntity,
    target_obj: &ObjectType,
) -> (i64, i32) {
    let Some(weapon) = actor_weapon_against(sim, rules, actor, target.stable_id()) else {
        return (1, 100);
    };
    let base_damage = weapon.damage.max(1);
    let burst = i64::from(weapon.burst.max(1));
    let versus_mult = rules.weapon_warhead(weapon).map_or(1.0, |warhead| {
        let bits = warhead
            .interaction(target_obj.armor_id())
            .multiplier()
            .bits();
        let mult = f64::from_bits(bits);
        if mult.is_finite() {
            mult.clamp(0.0, 4.0)
        } else {
            1.0
        }
    });
    let effectiveness_pct = (versus_mult * 100.0).round() as i32;
    let per_shot = ((f64::from(base_damage) * versus_mult).round() as i64).max(1);
    let shots = if actor.entity.category() == EntityCategory::Aircraft && actor.object.ammo > 0 {
        let ammo_cur = i64::from(
            actor
                .entity
                .ammo()
                .map_or(actor.object.ammo, |ammo| ammo.current())
                .max(1),
        );
        burst * ammo_cur.min(4)
    } else {

        burst * 2
    };
    ((per_shot * shots).max(1), effectiveness_pct)
}

pub(super) fn visible_hostile_in_radius<'a>(
    ctx: TargetScanCtx<'a>,
    candidate: &'a GameEntity,
    center: Cell,
    radius_cells: i64,
) -> Option<(&'a ObjectType, Cell)> {
    if !candidate.is_alive()
        || candidate.death.is_dying()
        || candidate.lifecycle.in_limbo()
        || candidate.passenger_role().is_inside_transport()
        || candidate.is_warped_out()
    {
        return None;
    }
    if combat_weapon::is_ally_by_object(
        Some(ctx.sim.house_alliances()),
        ctx.sim.interner(),
        ctx.owner,
        candidate.owner(),
    ) {
        return None;
    }
    if ctx
        .sim
        .houses()
        .get(&candidate.owner())
        .is_some_and(|house| house.multiplay_passive())
    {
        return None;
    }
    let cell = (candidate.position.rx(), candidate.position.ry());
    if !within(cell, center, radius_cells) {
        return None;
    }
    let obj = ctx
        .sim
        .interner()
        .object_type(candidate.type_ref(), ctx.rules)?;
    if !obj.legal_target
        || (candidate.category() == EntityCategory::Structure && obj.invisible_in_game)
        || (obj.insignificant && !candidate.seldom.mind_control.is_mind_controlled())
    {
        return None;
    }
    if ctx.sim.clicked_cell_is_shrouded(ctx.viewer, cell) == Ok(true)
        || ctx
            .sim
            .fog()
            .is_object_fogged(ctx.viewer, candidate.stable_id())
    {
        return None;
    }
    let fully_cloaked = candidate
        .cloak()
        .is_some_and(|cloak| cloak.is_fully_cloaked());
    let sensed = ctx
        .sim
        .houses()
        .index_of(ctx.viewer)
        .and_then(|idx| u8::try_from(idx).ok())
        .is_some_and(|idx| ctx.sim.fog().is_cloaked_by_house(idx, cell.0, cell.1));
    if cloak_rejects_candidate(fully_cloaked, sensed, false) {
        return None;
    }
    Some((obj, cell))
}

pub(super) fn enemy_valid_in_radius(
    ctx: TargetScanCtx<'_>,
    actor: ActorRef<'_>,
    candidate_id: u64,
    center: Cell,
    radius_cells: i64,
) -> bool {
    if candidate_id == actor.id {
        return false;
    }
    let Some(candidate) = ctx.sim.entities().get(candidate_id) else {
        return false;
    };
    let actor_ctx = TargetScanCtx {
        owner: actor.entity.owner(),
        ..ctx
    };
    if visible_hostile_in_radius(actor_ctx, candidate, center, radius_cells).is_none() {
        return false;
    }
    if !actor.object.detect_disguise
        && candidate.is_disguised_to(
            actor.entity.owner(),
            Some(ctx.sim.fog()),
            Some(ctx.sim.house_alliances()),
            ctx.sim.interner(),
        )
    {
        return false;
    }
    attack_action_with(
        ctx.sim,
        ctx.control,
        ctx.rules,
        actor.id,
        &TargetKind::Entity(candidate_id),
        false,
        Some(ctx.rules.overlay_registry()),
    ) == AttackAction::Attack
}

pub(super) fn has_any_in_range_enemy(
    ctx: TargetScanCtx<'_>,
    actor: ActorRef<'_>,
    center: Cell,
    radius_cells: i64,
    profile: WeaponProfile,
) -> bool {
    let actor_cell = (actor.entity.position.rx(), actor.entity.position.ry());
    let occupancy = ctx.sim.occupancy();
    let range = profile.range_cells;
    let min_range = profile.min_range_cells;
    for dy in -range..=range {
        for dx in -range..=range {
            let Some(cell) = offset_cell(actor_cell, dx, dy) else {
                continue;
            };
            if !within(actor_cell, cell, range) {
                continue;
            }
            if min_range > 0 && within(actor_cell, cell, min_range) {
                continue;
            }
            let Some(occupants) = occupancy.get(cell.0, cell.1) else {
                continue;
            };
            for occupant in &occupants.occupants {
                if enemy_valid_in_radius(ctx, actor, occupant.entity_id, center, radius_cells) {
                    return true;
                }
            }
        }
    }
    false
}

pub(super) fn offset_cell(base: (u16, u16), dx: i64, dy: i64) -> Option<(u16, u16)> {
    let x = i64::from(base.0).checked_add(dx)?;
    let y = i64::from(base.1).checked_add(dy)?;
    Some((u16::try_from(x).ok()?, u16::try_from(y).ok()?))
}

fn threat_priority_tier(
    guard_kind: GuardKind,
    candidate: &GameEntity,
    candidate_obj: &ObjectType,
    can_hit_air: bool,
    can_hit_ground: bool,
    effectiveness_pct: i32,
) -> (u8, i32) {
    let value_weight = candidate_obj
        .cost
        .max(candidate_obj.threat_posed.saturating_mul(20))
        .max(0);
    match guard_kind {
        GuardKind::Air => {
            if can_hit_air {

                let sub_tier = if candidate.category() == EntityCategory::Structure
                    || candidate.category() == EntityCategory::Unit
                {
                    0
                } else {
                    1
                };
                (sub_tier, -(value_weight + effectiveness_pct * 4))
            } else if can_hit_ground && effectiveness_pct >= 35 {

                (2, -(value_weight + effectiveness_pct * 4))
            } else if candidate_obj.cost >= 500
                || candidate_obj.factory_type().is_some()
                || candidate_obj.construction_yard
                || candidate_obj.harvester
                || can_hit_ground
            {

                (3, -(value_weight + effectiveness_pct * 2))
            } else {

                (4, -(value_weight + effectiveness_pct))
            }
        }
        GuardKind::Ground => {
            if can_hit_ground {

                let tier = if effectiveness_pct >= 25 { 0 } else { 1 };
                (tier, -(value_weight / 4 + effectiveness_pct * 3))
            } else if can_hit_air {
                (2, -(value_weight / 4 + effectiveness_pct * 2))
            } else if candidate.category() != EntityCategory::Structure {
                (3, -(value_weight / 4))
            } else {
                (4, -(value_weight / 4))
            }
        }
    }
}

#[derive(Clone, Copy)]
pub(super) struct EnemySearch {
    pub center: Cell,
    pub radius_cells: i64,
    pub guard_kind: GuardKind,
    pub profile: WeaponProfile,
    pub finite_ammo_air: bool,
}

pub(super) fn find_guard_enemy(
    ctx: TargetScanCtx<'_>,
    actor: ActorRef<'_>,
    search: EnemySearch,
    assigned_damage: &BTreeMap<u64, i64>,
) -> Option<u64> {
    let actor_cell = (actor.entity.position.rx(), actor.entity.position.ry());
    let ranged_ground =
        search.guard_kind == GuardKind::Ground && search.profile.is_ranged_standoff();
    let mut best: Option<CandidateRank> = None;
    let occupancy = ctx.sim.occupancy();
    let radius = search.radius_cells;
    let mut seen = BTreeSet::new();

    for dy in -radius..=radius {
        for dx in -radius..=radius {
            let Some(cell) = offset_cell(search.center, dx, dy) else {
                continue;
            };
            if !within(search.center, cell, radius) {
                continue;
            }
            let Some(occupants) = occupancy.get(cell.0, cell.1) else {
                continue;
            };
            for occupant in &occupants.occupants {
                let candidate_id = occupant.entity_id;
                if !seen.insert(candidate_id) {
                    continue;
                }
                if !enemy_valid_in_radius(ctx, actor, candidate_id, search.center, search.radius_cells)
                {
                    continue;
                }
                let Some(candidate) = ctx.sim.entities().get(candidate_id) else {
                    continue;
                };
                let Some(candidate_obj) = ctx
                    .sim
                    .interner()
                    .object_type(candidate.type_ref(), ctx.rules)
                else {
                    continue;
                };

                let hp = candidate.health.current().max(1);
                let (soft_cap, hard_cap) = overkill_caps(hp, search.finite_ammo_air);
                let already = assigned_damage.get(&candidate_id).copied().unwrap_or(0);

                if search.finite_ammo_air && already >= hard_cap {
                    continue;
                }
                let saturated = already >= soft_cap;
                let saturation_pct = if saturated {
                    (already * 100) / i64::from(hp)
                } else {
                    0
                };

                let cell = (candidate.position.rx(), candidate.position.ry());
                let dist_actor_sq = cell_dist_sq(actor_cell, cell);
                let dist_center_sq = cell_dist_sq(search.center, cell);

                let needs_advance = if ranged_ground {
                    !within(actor_cell, cell, search.profile.range_cells)
                        || (search.profile.min_range_cells > 0
                            && within(actor_cell, cell, search.profile.min_range_cells))
                } else {
                    false
                };

                let (can_hit_air, can_hit_ground) =
                    candidate_threat_capabilities(ctx.sim, ctx.rules, candidate, candidate_obj);
                let (_, effectiveness_pct) = expected_salvo_and_effectiveness(
                    ctx.sim,
                    ctx.rules,
                    actor,
                    candidate,
                    candidate_obj,
                );
                let (tier, neg_priority_score) = threat_priority_tier(
                    search.guard_kind,
                    candidate,
                    candidate_obj,
                    can_hit_air,
                    can_hit_ground,
                    effectiveness_pct,
                );

                let rank = CandidateRank {
                    saturated,
                    saturation_pct,
                    needs_advance,
                    tier,
                    neg_priority_score,
                    dist_actor_sq,
                    dist_center_sq,
                    candidate_id,
                };
                if best.is_none_or(|best_rank| rank < best_rank) {
                    best = Some(rank);
                }
            }
        }
    }
    best.map(|rank| rank.candidate_id)
}

pub(super) fn record_assigned_damage(
    sim: &Simulation,
    rules: &RuleSet,
    actor: ActorRef<'_>,
    target_id: u64,
    assigned_damage: &mut BTreeMap<u64, i64>,
) {
    let Some(target_entity) = sim.entities().get(target_id) else {
        return;
    };
    let Some(target_obj) = sim.interner().object_type(target_entity.type_ref(), rules) else {
        return;
    };
    let (salvo, _) = expected_salvo_and_effectiveness(sim, rules, actor, target_entity, target_obj);
    *assigned_damage.entry(target_id).or_insert(0) += salvo;
}

pub(super) fn find_friendly_dock(
    sim: &Simulation,
    rules: &RuleSet,
    aircraft: ActorRef<'_>,
) -> Option<u64> {
    if aircraft.object.dock.is_empty() {
        return None;
    }
    let ac_cell = (aircraft.entity.position.rx(), aircraft.entity.position.ry());
    let mut best: Option<((bool, i64, u64), u64)> = None;
    let owner = aircraft.entity.owner();
    for &id in sim.entities().owned_ids(owner, EntityCategory::Structure) {
        let Some(candidate) = sim.entities().get(id) else {
            continue;
        };
        if !candidate.is_alive()
            || candidate.death.is_dying()
            || candidate.lifecycle.in_limbo()
        {
            continue;
        }
        let type_name = sim.interner().resolve(candidate.type_ref());
        if !aircraft
            .object
            .dock
            .iter()
            .any(|dock| dock.eq_ignore_ascii_case(type_name))
        {
            continue;
        }
        let Some(building_obj) = sim.interner().object_type(candidate.type_ref(), rules) else {
            continue;
        };
        if !building_obj.unit_reload {
            continue;
        }
        let has_slot = candidate.seldom.radio_contacts.has_free_or(aircraft.id);
        let cell = (candidate.position.rx(), candidate.position.ry());
        let key = (
            !has_slot,
            cell_dist_sq(ac_cell, cell),
            candidate.stable_id(),
        );
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate.stable_id()));
        }
    }
    best.map(|(_, id)| id)
}
