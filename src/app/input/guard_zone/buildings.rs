use super::targeting::{TargetScanCtx, offset_cell, visible_hostile_in_radius};
use std::collections::BTreeSet;
use super::{
    Cell, FACTORY_EXIT_RADIUS_CELLS, GUARD_RADIUS_CELLS, GuardKind,
    SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS, cell_dist_sq, within,
};
use crate::map::entities::EntityCategory;
use crate::rules::object_type::{FactoryType, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponKind;
use crate::sim::combat::combat_weapon;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::InternedId;
use crate::sim::world::{ControlProjection, Simulation};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum SupportMode {

    Reinforcement,

    OffensiveStrike,

    Recon,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SupportPowerSpec {
    pub name: String,
    pub kind: SuperWeaponKind,
    pub mode: SupportMode,
}

pub(super) struct SupportBuilding<'a> {
    pub object: &'a ObjectType,
    pub powers: Vec<SupportPowerSpec>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct SupportGuard {
    pub building_id: u64,
    pub sw_name: String,
    pub sw_kind: SuperWeaponKind,
    pub mode: SupportMode,
    pub per_building: bool,
    pub center: Cell,
    pub last_fired_at: Option<u64>,

    pub enroll_until: Option<u64>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct FactoryGuard {
    pub building_id: u64,
    pub center: Cell,
    pub kind: GuardKind,
}

pub(super) fn guard_factory_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<(&'a GameEntity, &'a ObjectType, GuardKind)> {
    let entity = sim.entities().get(id)?;
    if entity.category() != EntityCategory::Structure
        || !entity.is_alive()
        || entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let kind = factory_guard_kind(object)?;
    Some((entity, object, kind))
}

fn factory_guard_kind(object: &ObjectType) -> Option<GuardKind> {
    match object.factory_type() {
        Some(FactoryType::AircraftType) => Some(GuardKind::Air),
        Some(FactoryType::InfantryType | FactoryType::UnitType) => Some(GuardKind::Ground),
        _ if object.unit_reload => Some(GuardKind::Air),
        _ => None,
    }
}

fn factory_produces_category(building_obj: &ObjectType, category: EntityCategory) -> bool {
    match category {
        EntityCategory::Infantry => building_obj.factory_type() == Some(FactoryType::InfantryType),
        EntityCategory::Unit => building_obj.factory_type() == Some(FactoryType::UnitType),
        EntityCategory::Aircraft => {
            building_obj.factory_type() == Some(FactoryType::AircraftType)
                || building_obj.unit_reload
        }
        _ => false,
    }
}

pub(super) fn find_nearest_compatible_factory(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    unit_id: u64,
    unit: &GameEntity,
) -> Option<u64> {
    let unit_cell = (unit.position.rx(), unit.position.ry());
    let category = unit.category();
    let mut best: Option<((bool, i64, u64), u64)> = None;
    for &candidate_id in sim.entities().owned_ids(owner, EntityCategory::Structure) {
        let Some((building, building_obj, _)) =
            guard_factory_alive(sim, control, rules, candidate_id, owner)
        else {
            continue;
        };
        if !factory_produces_category(building_obj, category) {
            continue;
        }
        let radio_linked = building.seldom.radio_contacts.contains(unit_id)
            || unit.seldom.radio_contacts.contains(candidate_id);
        let bcell = (building.position.rx(), building.position.ry());
        let dist_sq = cell_dist_sq(unit_cell, bcell);
        if !radio_linked && dist_sq > FACTORY_EXIT_RADIUS_CELLS * FACTORY_EXIT_RADIUS_CELLS {
            continue;
        }
        let key = (!radio_linked, dist_sq, candidate_id);
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, candidate_id));
        }
    }
    best.map(|(_, id)| id)
}

fn support_mode_for_kind(kind: SuperWeaponKind) -> Option<SupportMode> {
    match kind {
        SuperWeaponKind::ParaDrop
        | SuperWeaponKind::AmerParaDrop
        | SuperWeaponKind::UnitDelivery
        | SuperWeaponKind::DropPod => Some(SupportMode::Reinforcement),
        SuperWeaponKind::MultiMissile
        | SuperWeaponKind::LightningStorm
        | SuperWeaponKind::PsychicDominator
        | SuperWeaponKind::GeneticConverter
        | SuperWeaponKind::GenericWarhead
        | SuperWeaponKind::IonCannon
        | SuperWeaponKind::EMPulse
        | SuperWeaponKind::HunterSeeker => Some(SupportMode::OffensiveStrike),
        SuperWeaponKind::SpyPlane
        | SuperWeaponKind::PsychicReveal
        | SuperWeaponKind::SonarPulse => Some(SupportMode::Recon),
        _ => None,
    }
}

fn support_needs_friendly_clearance(kind: SuperWeaponKind) -> bool {
    matches!(
        kind,
        SuperWeaponKind::MultiMissile
            | SuperWeaponKind::LightningStorm
            | SuperWeaponKind::PsychicDominator
            | SuperWeaponKind::GeneticConverter
            | SuperWeaponKind::GenericWarhead
            | SuperWeaponKind::IonCannon
    )
}

pub(super) fn guard_support_building_alive<'a>(
    sim: &'a Simulation,
    control: &ControlProjection<'_>,
    rules: &'a RuleSet,
    id: u64,
    owner: InternedId,
) -> Option<SupportBuilding<'a>> {
    let entity = sim.entities().get(id)?;
    if entity.category() != EntityCategory::Structure
        || !entity.is_alive()
        || entity.death.is_dying()
        || entity.lifecycle.in_limbo()
        || !control.can_order_from(entity.owner(), owner)
    {
        return None;
    }
    let object = sim.interner().object_type(entity.type_ref(), rules)?;
    let mut powers = Vec::new();
    for sw_name in [
        object.super_weapon.as_deref(),
        object.super_weapon2.as_deref(),
    ]
    .into_iter()
    .flatten()
    {
        let Some(sw_type) = rules.super_weapon(sw_name) else {
            continue;
        };
        let Some(mode) = support_mode_for_kind(sw_type.kind) else {
            continue;
        };
        if !powers
            .iter()
            .any(|spec: &SupportPowerSpec| spec.name.eq_ignore_ascii_case(sw_name))
        {
            powers.push(SupportPowerSpec {
                name: sw_name.to_string(),
                kind: sw_type.kind,
                mode,
            });
        }
    }
    if powers.is_empty() {
        return None;
    }
    Some(SupportBuilding { object, powers })
}

pub(super) fn find_support_strike_cell(
    ctx: TargetScanCtx<'_>,
    center: Cell,
    kind: SuperWeaponKind,
) -> Option<Cell> {
    let infantry_only = kind == SuperWeaponKind::GeneticConverter;
    let check_friendly_fire = support_needs_friendly_clearance(kind);

    let mut enemies: Vec<(u64, Cell, i64)> = Vec::new();
    let mut friendlies: Vec<Cell> = Vec::new();
    let scan_radius = if check_friendly_fire {
        GUARD_RADIUS_CELLS + SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS
    } else {
        GUARD_RADIUS_CELLS
    };
    let occupancy = ctx.sim.occupancy();
    let mut seen = BTreeSet::new();

    for dy in -scan_radius..=scan_radius {
        for dx in -scan_radius..=scan_radius {
            let Some(cell) = offset_cell(center, dx, dy) else {
                continue;
            };
            if !within(center, cell, scan_radius) {
                continue;
            }
            let Some(occupants) = occupancy.get(cell.0, cell.1) else {
                continue;
            };
            for occupant in &occupants.occupants {
                let entity_id = occupant.entity_id;
                if !seen.insert(entity_id) {
                    continue;
                }
                let Some(entity) = ctx.sim.entities().get(entity_id) else {
                    continue;
                };
                if !entity.is_alive()
                    || entity.death.is_dying()
                    || entity.lifecycle.in_limbo()
                    || entity.passenger_role().is_inside_transport()
                    || entity.is_warped_out()
                {
                    continue;
                }
                let cell = (entity.position.rx(), entity.position.ry());
                if combat_weapon::is_ally_by_object(
                    Some(ctx.sim.house_alliances()),
                    ctx.sim.interner(),
                    ctx.owner,
                    entity.owner(),
                ) {
                    if check_friendly_fire
                        && within(
                            cell,
                            center,
                            GUARD_RADIUS_CELLS + SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS,
                        )
                    {
                        friendlies.push(cell);
                    }
                    continue;
                }
                if infantry_only && entity.category() != EntityCategory::Infantry {
                    continue;
                }
                let Some((obj, cell)) =
                    visible_hostile_in_radius(ctx, entity, center, GUARD_RADIUS_CELLS)
                else {
                    continue;
                };
                let weight = i64::from(obj.cost.max(obj.strength).max(100));
                enemies.push((entity.stable_id(), cell, weight));
            }
        }
    }

    if enemies.is_empty() {
        return None;
    }

    let mut best: Option<((i64, i64, u64), Cell)> = None;
    for &(id, cell, _) in &enemies {
        if check_friendly_fire
            && friendlies
                .iter()
                .any(|&fcell| within(cell, fcell, SUPPORT_FRIENDLY_SAFE_RADIUS_CELLS))
        {
            continue;
        }
        let cluster_score: i64 = enemies
            .iter()
            .filter(|&&(_, other_cell, _)| within(cell, other_cell, 3))
            .map(|&(_, _, weight)| weight)
            .sum();
        let key = (-cluster_score, cell_dist_sq(center, cell), id);
        if best.is_none_or(|(best_key, _)| key < best_key) {
            best = Some((key, cell));
        }
    }
    best.map(|(_, cell)| cell)
}

pub(super) fn factory_guard_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    building_id: u64,
    clicked: Cell,
) -> Option<FactoryGuard> {
    let (_, _, kind) = guard_factory_alive(sim, control, rules, building_id, owner)?;
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    Some(FactoryGuard {
        building_id,
        center,
        kind,
    })
}

pub(super) fn support_guards_for(
    sim: &Simulation,
    control: &ControlProjection<'_>,
    rules: &RuleSet,
    owner: InternedId,
    building_id: u64,
    clicked: Cell,
) -> Vec<SupportGuard> {
    let Some(building) = guard_support_building_alive(sim, control, rules, building_id, owner)
    else {
        return Vec::new();
    };
    let center = if sim.playfield_bounds().is_some() {
        sim.clamped_click_cell(clicked)
    } else {
        clicked
    };
    let per_building = building.object.super_weapon_per_building;
    building
        .powers
        .into_iter()
        .map(|power| SupportGuard {
            building_id,
            sw_name: power.name,
            sw_kind: power.kind,
            mode: power.mode,
            per_building,
            center,
            last_fired_at: None,
            enroll_until: None,
        })
        .collect()
}
