use super::{NativeStartBounds, NormalizedSkirmishSlot};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::world::{PlacementEvidence, Simulation};
use crate::skirmish_launch::LaunchCountry;
use crate::util::direction::DIRECTION_DELTAS;

pub const STARTING_MCV_FACING: u8 = 0;
pub const STARTING_MCV_FALLBACK_MAX_RADIUS: i32 = 31;
pub const STARTING_EXTRA_UNIT_FALLBACK_START_RADIUS: i32 = 4;

pub(super) fn place_starting_mcv(
    sim: &mut Simulation,
    mcv_type: &str,
    owner: &str,
    base_rx: u16,
    base_ry: u16,
    bounds: NativeStartBounds,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<u64> {
    place_starting_object_near_base(
        sim,
        mcv_type,
        owner,
        base_rx,
        base_ry,
        STARTING_MCV_FACING,
        1,
        bounds,
        rules,
        resolved_terrain,
        overlay_registry,
    )
}

const UNHOLY_BASE_UNIT_FALLBACK_START_RADIUS: i32 = 3;

pub(super) fn place_unholy_base_units(
    sim: &mut Simulation,
    owner: &str,
    base_rx: u16,
    base_ry: u16,
    bounds: NativeStartBounds,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> (u32, bool) {
    let mut placed = 0;
    let mut complete = true;
    for (index, type_id) in rules.general.base_unit_types.iter().enumerate().rev() {
        if rules
            .object_in_category(crate::rules::object_type::ObjectCategory::Vehicle, type_id)
            .is_none()
        {
            continue;
        }
        let stable_id = if index == 0 {
            place_unholy_first_base_unit(
                sim,
                type_id,
                owner,
                base_rx,
                base_ry,
                bounds,
                rules,
                resolved_terrain,
                overlay_registry,
            )
        } else {
            place_starting_object_near_base(
                sim,
                type_id,
                owner,
                base_rx,
                base_ry,
                STARTING_MCV_FACING,
                UNHOLY_BASE_UNIT_FALLBACK_START_RADIUS,
                bounds,
                rules,
                resolved_terrain,
                overlay_registry,
            )
        };
        if stable_id.is_some() {
            placed += 1;
        } else {
            complete = false;
        }
    }
    (placed, complete)
}

fn place_unholy_first_base_unit(
    sim: &mut Simulation,
    type_id: &str,
    owner: &str,
    base_rx: u16,
    base_ry: u16,
    bounds: NativeStartBounds,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<u64> {
    let (stable_id, category) = construct_starting_object(
        sim,
        type_id,
        owner,
        base_rx,
        base_ry,
        STARTING_MCV_FACING,
        rules,
        resolved_terrain,
    )?;

    let (rx, ry) = (base_rx.wrapping_add(3), base_ry.wrapping_add(3));
    if unlimbo_starting_object_at(
        sim,
        stable_id,
        category,
        rx,
        ry,
        STARTING_MCV_FACING,
        rules,
        resolved_terrain,
        overlay_registry,
    ) {
        return Some(stable_id);
    }
    unlimbo_starting_object_near_base(
        sim,
        stable_id,
        category,
        base_rx,
        base_ry,
        STARTING_MCV_FACING,
        UNHOLY_BASE_UNIT_FALLBACK_START_RADIUS,
        bounds,
        rules,
        resolved_terrain,
        overlay_registry,
    )
}

pub(super) fn ares_place_starting_construction_yard(
    sim: &mut Simulation,
    owner: &str,
    bounds: NativeStartBounds,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<bool> {
    let owner_id = sim.interner.get(owner)?;
    let house = sim.houses.get(&owner_id)?;
    let country_name = sim.interner.resolve(house.country()?);
    if !rules.country_start_in_multiplayer_with_const(country_name) {
        return None;
    }
    let Some(yard) = crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        rules.build_const_types(),
        country_name,
        house.side_index(),
        sim.session.game_options().super_weapons,
    ) else {
        log::error!(
            "House of country [{country_name}] cannot build anything from [General]BuildConst=."
        );
        return Some(false);
    };
    let (spawn_rx, spawn_ry) = house.base_center().unwrap_or((0, 0));
    let initial_z = resolved_terrain
        .cell(spawn_rx, spawn_ry)
        .map_or(0, |cell| cell.level);
    let Some(stable_id) = sim.construct_object_limbo_at_height(
        &yard.id,
        owner,
        spawn_rx,
        spawn_ry,
        STARTING_MCV_FACING,
        initial_z,
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    ) else {
        return Some(false);
    };
    let _ = sim.substrate.mission_assign_exact(
        stable_id,
        crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Guard),
        sim.session.binary_frame(),
    );
    let (width, height) = yard.foundation.dimensions();
    let house = sim
        .houses
        .get_mut(&owner_id)
        .expect("launch house remains registered");
    if width > 2 || height > 2 {
        house.set_base_center((spawn_rx.wrapping_sub(1), spawn_ry.wrapping_sub(1)));
    }
    if !house.is_controlled_by_human(sim.session.rule_policy()) {
        let cell = house.base_origin();
        sim.refresh_ai_base_after_deploy(
            owner_id,
            cell,
            rules,
            overlay_registry,
            &mut crate::sim::world::FrameEffects::default(),
        );
    }
    let (rx, ry) = sim.houses[&owner_id].base_origin();
    Some(
        unlimbo_starting_object_near_base(
            sim,
            stable_id,
            crate::rules::object_type::ObjectCategory::Building,
            rx,
            ry,
            STARTING_MCV_FACING,
            1,
            bounds,
            rules,
            resolved_terrain,
            overlay_registry,
        )
        .is_some(),
    )
}

pub(super) fn ares_settle_starting_construction_yards(
    sim: &mut Simulation,
    owner: &str,
    saved_spawn_cell: Option<(u16, u16)>,
    rules: &RuleSet,
) {
    use crate::sim::mission::{MissionId, MissionType};
    let Some(owner_id) = sim.interner.get(owner) else {
        return;
    };
    let Some(house) = sim.houses.get(&owner_id) else {
        return;
    };
    let yards = house.build_const_order().to_vec();
    for id in yards {
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Construction),
            1,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
        sim.with_object_placement_scope(|sim| sim.building_enter_idle_mode(id, false, rules));

        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.initialize_building_idle_body(sim.session.binary_frame() as i32);
        }
    }
    let house = sim
        .houses
        .get_mut(&owner_id)
        .expect("launch house remains registered");
    if house.base_center().is_none_or(|cell| cell == (0, 0))
        && let Some(cell) = saved_spawn_cell
    {
        house.set_base_center(cell);
    }
}

pub(super) fn place_starting_object_near_base(
    sim: &mut Simulation,
    type_id: &str,
    owner: &str,
    base_rx: u16,
    base_ry: u16,
    facing: u8,
    start_radius: i32,
    bounds: NativeStartBounds,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<u64> {
    let (stable_id, category) = construct_starting_object(
        sim,
        type_id,
        owner,
        base_rx,
        base_ry,
        facing,
        rules,
        resolved_terrain,
    )?;
    unlimbo_starting_object_near_base(
        sim,
        stable_id,
        category,
        base_rx,
        base_ry,
        facing,
        start_radius,
        bounds,
        rules,
        resolved_terrain,
        overlay_registry,
    )
}

fn construct_starting_object(
    sim: &mut Simulation,
    type_id: &str,
    owner: &str,
    base_rx: u16,
    base_ry: u16,
    facing: u8,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
) -> Option<(u64, crate::rules::object_type::ObjectCategory)> {
    let category = rules.object(type_id)?.category;
    let initial_z = resolved_terrain
        .cell(base_rx, base_ry)
        .map_or(0, |cell| cell.level);
    let stable_id = sim.construct_object_limbo_at_height(
        type_id,
        owner,
        base_rx,
        base_ry,
        facing,
        initial_z,
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    )?;
    Some((stable_id, category))
}

fn unlimbo_starting_object_near_base(
    sim: &mut Simulation,
    stable_id: u64,
    category: crate::rules::object_type::ObjectCategory,
    base_rx: u16,
    base_ry: u16,
    facing: u8,
    start_radius: i32,
    bounds: NativeStartBounds,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> Option<u64> {
    if unlimbo_starting_object_at(
        sim,
        stable_id,
        category,
        base_rx,
        base_ry,
        facing,
        rules,
        resolved_terrain,
        overlay_registry,
    ) {
        return Some(stable_id);
    }

    for radius in start_radius..=STARTING_MCV_FALLBACK_MAX_RADIUS {
        let start_direction = sim.scenario_rng.next_range_u32_inclusive(0, 7) as usize;
        for jitter_pass in 0..2 {
            for offset in 0..8 {
                let direction = (start_direction + offset) & 7;
                let (dx, dy) = DIRECTION_DELTAS[direction];
                let (mut rx, mut ry) = bounds.clamp(
                    i32::from(base_rx) + dx * radius,
                    i32::from(base_ry) + dy * radius,
                );

                if jitter_pass != 0 {
                    let x_amount = sim.scenario_rng.next_range_u32_inclusive(0, 1) as i32;
                    let x_sign = sim.scenario_rng.next_range_u32_inclusive(0, 99);
                    let y_amount = sim.scenario_rng.next_range_u32_inclusive(0, 1) as i32;
                    let y_sign = sim.scenario_rng.next_range_u32_inclusive(0, 99);
                    let jittered = bounds.clamp(
                        i32::from(rx) + if x_sign < 50 { x_amount } else { -x_amount },
                        i32::from(ry) + if y_sign < 50 { y_amount } else { -y_amount },
                    );
                    rx = jittered.0;
                    ry = jittered.1;
                }

                if (rx, ry) != (base_rx, base_ry)
                    && unlimbo_starting_object_at(
                        sim,
                        stable_id,
                        category,
                        rx,
                        ry,
                        facing,
                        rules,
                        resolved_terrain,
                        overlay_registry,
                    )
                {
                    return Some(stable_id);
                }
            }
        }
    }

    sim.discard_constructed_limbo(
        stable_id,
        rules,
        &mut crate::sim::world::FrameEffects::default(),
    );
    None
}

fn unlimbo_starting_object_at(
    sim: &mut Simulation,
    stable_id: u64,
    category: crate::rules::object_type::ObjectCategory,
    rx: u16,
    ry: u16,
    facing: u8,
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> bool {
    if !starting_object_cell_placeable(
        sim.playfield_bounds(),
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        resolved_terrain,
        rx,
        ry,
        category,
    ) {
        return false;
    }
    let z = resolved_terrain.cell(rx, ry).map_or(0, |cell| cell.level);
    sim.reveal_constructed_object_at_height_with_overlay_context(
        stable_id,
        rx,
        ry,
        facing,
        z,
        PlacementEvidence::EvaluateMark,
        rules,
        overlay_registry,
        &mut crate::sim::world::FrameEffects::default(),
    )
    .is_some()
}

#[derive(Debug, Clone)]
pub struct StartingUnitCandidate {
    pub type_id: String,
    pub(crate) cost: i32,
}

pub const STARTING_EXTRA_UNIT_MAX_PLACEMENT_FAILURES: u8 = 20;

pub fn starting_unit_prefers_vehicle(spent: i32, budget: i32) -> bool {

    spent < budget.wrapping_sub(budget / 3)
}

#[cfg(any(test, feature = "test-support"))]
pub fn seed_starting_extra_units(
    sim: &mut Simulation,
    slots: &[NormalizedSkirmishSlot],
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    bounds: NativeStartBounds,
    unit_count: i32,
    initial_veteran: bool,
) -> u32 {
    seed_starting_extra_units_with_overlay_registry(
        sim,
        slots,
        rules,
        resolved_terrain,
        bounds,
        unit_count,
        initial_veteran,
        None,
    )
}

pub(super) fn seed_starting_extra_units_with_overlay_registry(
    sim: &mut Simulation,
    slots: &[NormalizedSkirmishSlot],
    rules: &RuleSet,
    resolved_terrain: &ResolvedTerrainGrid,
    bounds: NativeStartBounds,
    unit_count: i32,
    initial_veteran: bool,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> u32 {
    if unit_count <= 0 {
        return 0;
    }
    let ares = rules.ares_form();
    let budget = starting_unit_budget(
        rules,
        sim.houses.values().filter_map(|house| {
            house
                .country()
                .and_then(|name| rules.country_index(sim.interner.resolve(name)))
        }),
        sim.session.game_options().tech_level,
        unit_count,
    );
    if budget <= 0 {
        return 0;
    }
    let mut spawned = 0;

    for slot in slots {

        if slot.observer {
            continue;
        }
        let Some((base_center, tech_level, country_name)) =
            crate::sim::house_state::house_state_for_owner(
                &sim.houses,
                &slot.owner_name,
                &sim.interner,
            )
            .and_then(|house| {
                Some((
                    house.base_center()?,
                    house.tech_level(),
                    sim.interner.resolve(house.country()?),
                ))
            })
        else {
            continue;
        };
        if rules.country_multiplay_passive(country_name) {
            continue;
        }
        let Some(country) = rules.country_index(country_name) else {
            continue;
        };

        let candidates = starting_unit_candidates_for_country(
            rules,
            LaunchCountry::from_country_index(u32::from(country.0)),
            tech_level,
        );

        let has_candidates = !(candidates.vehicles.is_empty() && candidates.infantry.is_empty());
        let refused = if ares {
            !has_candidates && !candidates.listed_empty
        } else {
            !has_candidates
        };
        if refused {
            continue;
        }
        let mut spent = 0i32;
        let mut placement_failures_left = STARTING_EXTRA_UNIT_MAX_PLACEMENT_FAILURES;
        while has_candidates && spent < budget && placement_failures_left != 0 {
            let prefer_vehicle = starting_unit_prefers_vehicle(spent, budget);

            let prefer_vehicle = prefer_vehicle || (ares && candidates.infantry.is_empty());
            let preferred = if prefer_vehicle {
                &candidates.vehicles
            } else {
                &candidates.infantry
            };
            let pool = if preferred.is_empty() {
                if prefer_vehicle {
                    &candidates.infantry
                } else {
                    break;
                }
            } else {
                preferred
            };
            let candidate_index =
                sim.scenario_rng
                    .next_range_u32_inclusive(0, pool.len() as u32 - 1) as usize;
            let candidate = &pool[candidate_index];
            let Some(stable_id) = place_starting_object_near_base(
                sim,
                &candidate.type_id,
                &slot.owner_name,
                base_center.0,
                base_center.1,
                STARTING_MCV_FACING,
                STARTING_EXTRA_UNIT_FALLBACK_START_RADIUS,
                bounds,
                rules,
                resolved_terrain,
                overlay_registry,
            ) else {
                placement_failures_left -= 1;
                continue;
            };

            if initial_veteran && let Some(entity) = sim.substrate.entities.get_mut(stable_id) {
                entity.veterancy.set_elite();
            }
            let mission = if slot.is_human {
                MissionType::Guard
            } else {
                MissionType::AreaGuard
            };
            let _ = sim.substrate.mission_assign_exact(
                stable_id,
                MissionId::from_known(mission),
                sim.session.binary_frame(),
            );
            spawned += 1;
            spent = spent.wrapping_add(candidate.cost);
        }

        let remaining = budget.wrapping_sub(spent);
        if remaining > 0
            && let Some(house) = crate::sim::house_state::house_state_for_owner_mut(
                &mut sim.houses,
                &slot.owner_name,
                &sim.interner,
            )
            && !house.multiplay_passive()
        {
            house.economy_mut().add_credits(remaining);
        }
    }

    spawned
}

pub fn starting_unit_budget(
    rules: &RuleSet,
    countries: impl IntoIterator<Item = crate::rules::ruleset::CountryIdx>,
    tech_level: i32,
    unit_count: i32,
) -> i32 {
    if unit_count <= 0 {
        return 0;
    }
    if rules.ares_form() {
        ares_starting_unit_budget(rules, countries, tech_level, unit_count)
    } else {
        native_starting_unit_budget(rules, countries, tech_level, unit_count)
    }
}

fn ares_starting_unit_budget(
    rules: &RuleSet,
    countries: impl IntoIterator<Item = crate::rules::ruleset::CountryIdx>,
    tech_level: i32,
    unit_count: i32,
) -> i32 {
    use crate::rules::object_type::{ObjectCategory, ObjectType};

    fn insert<'a>(types: &mut Vec<&'a ObjectType>, object: &'a ObjectType) {
        if !types.iter().any(|known| std::ptr::eq(*known, object)) {
            types.push(object);
        }
    }
    if let Some(cost) = rules.ares_general().start_in_multiplayer_unit_cost() {
        return (unit_count as u32).wrapping_mul(cost as u32) as i32;
    }
    let mut owners = 0u32;
    let countries: Vec<_> = countries.into_iter().collect();
    let mut types = Vec::with_capacity(countries.len());
    for country in countries {
        let Some(name) = rules.country_name(country) else {
            continue;
        };
        if rules.country_multiplay_passive(name) {
            continue;
        }
        let Some(listed) = rules.country_start_in_multiplayer_types(name) else {
            owners |= crate::sim::ai_buildable::country_bit(country);
            continue;
        };
        for reference in listed {
            if matches!(
                reference.category,
                ObjectCategory::Vehicle | ObjectCategory::Infantry
            ) && let Some(object) = rules.object_in_category(reference.category, &reference.id)
            {
                insert(&mut types, object);
            }
        }
    }
    for id in rules.vehicle_ids.iter().chain(&rules.infantry_ids) {
        let Some(object) = rules.object(id) else {
            continue;
        };
        if object.allowed_to_start_in_multiplayer
            && crate::sim::ai_buildable::owner_allows(object, owners, rules)
            && object.tech_level <= tech_level
        {
            insert(&mut types, object);
        }
    }
    types.retain(|object| {
        !rules
            .general
            .base_unit_types
            .iter()
            .any(|base_unit| base_unit.eq_ignore_ascii_case(&object.id))
    });
    let total = types
        .iter()
        .fold(0i32, |total, object| total.wrapping_add(object.cost));
    let count = (types.len() as u32).max(1);
    let cost = (count >> 1).wrapping_add(total as u32) / count;
    (unit_count as u32).wrapping_mul(cost) as i32
}

fn native_starting_unit_budget(
    rules: &RuleSet,
    countries: impl IntoIterator<Item = crate::rules::ruleset::CountryIdx>,
    tech_level: i32,
    unit_count: i32,
) -> i32 {

    let country_mask = countries.into_iter().fold(0u32, |mask, country| {
        let Some(name) = rules.country_name(country) else {
            return mask;
        };
        if rules.country_multiplay_passive(name) {
            mask
        } else {
            mask | crate::sim::ai_buildable::country_bit(country)
        }
    });
    let mut total_cost: i32 = 0;
    let mut eligible_count: i32 = 0;
    for id in &rules.vehicle_ids {
        let Some(object) = rules.object(id) else {
            continue;
        };
        if !starting_unit_vehicle_allowed(rules, object, tech_level)
            || !crate::sim::ai_buildable::owner_allows(object, country_mask, rules)
        {
            continue;
        }
        eligible_count += 1i32;
        total_cost = total_cost.wrapping_add(object.cost);
    }
    for id in &rules.infantry_ids {
        let Some(object) = rules.object(id) else {
            continue;
        };
        if !starting_unit_infantry_allowed(object, tech_level)
            || !crate::sim::ai_buildable::owner_allows(object, country_mask, rules)
        {
            continue;
        }
        eligible_count += 1i32;
        total_cost = total_cost.wrapping_add(object.cost);
    }
    eligible_count = eligible_count.max(1);
    (eligible_count / 2)
        .wrapping_add(total_cost)
        .wrapping_div(eligible_count)
        .wrapping_mul(unit_count)
}

#[derive(Debug, Default)]
pub struct StartingUnitCandidates {
    pub vehicles: Vec<StartingUnitCandidate>,
    pub infantry: Vec<StartingUnitCandidate>,

    pub listed_empty: bool,
}

pub fn starting_unit_candidates_for_country(
    rules: &RuleSet,
    country: LaunchCountry,
    tech_level: i32,
) -> StartingUnitCandidates {
    let Some(country_name) = rules.country_name(country.index()) else {
        return StartingUnitCandidates::default();
    };

    if rules.ares_form()
        && let Some(listed) = rules.country_start_in_multiplayer_types(country_name)
    {
        use crate::rules::object_type::ObjectCategory;
        let mut candidates = StartingUnitCandidates {
            listed_empty: listed.is_empty(),
            ..Default::default()
        };
        for reference in listed {
            let pool = match reference.category {
                ObjectCategory::Vehicle => &mut candidates.vehicles,
                ObjectCategory::Infantry => &mut candidates.infantry,
                _ => continue,
            };
            if let Some(object) = rules.object_in_category(reference.category, &reference.id) {
                pool.push(StartingUnitCandidate {
                    type_id: object.id.clone(),
                    cost: object.cost,
                });
            }
        }
        return candidates;
    }

    let country_mask = crate::sim::ai_buildable::country_bit(country.index());
    let vehicles = rules
        .vehicle_ids
        .iter()
        .filter_map(|id| {
            let object = rules.object(id)?;
            if !starting_unit_vehicle_allowed(rules, object, tech_level)
                || !crate::sim::ai_buildable::owner_allows(object, country_mask, rules)
            {
                return None;
            }
            Some(StartingUnitCandidate {
                type_id: id.clone(),
                cost: object.cost,
            })
        })
        .collect();
    let infantry = rules
        .infantry_ids
        .iter()
        .filter_map(|id| {
            let object = rules.object(id)?;
            if !starting_unit_infantry_allowed(object, tech_level)
                || !crate::sim::ai_buildable::owner_allows(object, country_mask, rules)
            {
                return None;
            }
            Some(StartingUnitCandidate {
                type_id: id.clone(),
                cost: object.cost,
            })
        })
        .collect();
    StartingUnitCandidates {
        vehicles,
        infantry,
        ..Default::default()
    }
}

fn starting_unit_vehicle_allowed(
    rules: &RuleSet,
    object: &crate::rules::object_type::ObjectType,
    tech_level: i32,
) -> bool {
    object.allowed_to_start_in_multiplayer
        && object.tech_level <= tech_level
        && !rules
            .general
            .base_unit_types
            .iter()
            .any(|base_unit| base_unit.eq_ignore_ascii_case(&object.id))
}

fn starting_unit_infantry_allowed(
    object: &crate::rules::object_type::ObjectType,
    tech_level: i32,
) -> bool {
    object.allowed_to_start_in_multiplayer && object.tech_level <= tech_level
}

fn starting_object_cell_placeable(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy_grid: &OccupancyGrid,
    entities: &EntityStore,
    resolved_terrain: &ResolvedTerrainGrid,
    rx: u16,
    ry: u16,
    category: crate::rules::object_type::ObjectCategory,
) -> bool {

    if !crate::sim::cell_rect::cell_is_in_playfield_height_aware(
        (i32::from(rx), i32::from(ry)),
        playfield_bounds,
        Some(resolved_terrain),
    ) {
        return false;
    }
    if let Some(occupancy) = occupancy_grid.get(rx, ry) {
        let compatible_infantry = category == crate::rules::object_type::ObjectCategory::Infantry
            && occupancy
                .occupants
                .first()
                .and_then(|occupant| entities.get(occupant.entity_id))
                .is_some_and(|entity| entity.category() == EntityCategory::Infantry)
            && occupancy
                .occupants
                .iter()
                .filter(|occupant| occupant.sub_cell.is_some())
                .count()
                < 5;
        if !compatible_infantry {
            return false;
        }
    }
    let Some(cell) = resolved_terrain.cell(rx, ry) else {
        return false;
    };
    if cell.overlay_blocks || cell.terrain_object_blocks {
        return false;
    }
    if cell.has_bridge_deck && cell.bridge_walkable {
        return true;
    }
    cell.zone_type == crate::map::resolved_terrain::zone_class::GROUND
}

pub fn launch_mcv_type_for_country(country: LaunchCountry, rules: &RuleSet) -> Option<&str> {
    let name = rules.country_name(country.index())?;
    crate::sim::ai_buildable::first_owner_compatible(
        rules,
        &rules.general.base_unit_types,
        crate::rules::object_type::ObjectCategory::Vehicle,
        rules.country_owner_mask(name),
    )
    .map(|object| object.id.as_str())
}
