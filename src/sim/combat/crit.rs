use super::combat_aoe::AreaDamageReceiver;
use super::effects::DeathEffects;
use super::receiver_call::EntityDamageEvent;
use super::world_receiver::{
    ReceiverRun, apply_area_damage_in_run_with_target, commit_entities, commit_projectiles,
};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::phobos_crit::{AffectedTarget, PhobosAbilityFlags};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::combat::veterancy::{VeterancyRank, has_weapon_ability};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{
    ProjectileCoord, ProjectileDetonation, ProjectileDetonationReason, ProjectilePayload,
    ProjectileTarget,
};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::gated::LifecycleTestEvents;

pub(crate) struct CritRoll {
    chance: f64,
    buffer: f64,
    per_target: bool,
}

#[cfg(feature = "phobos")]
pub(crate) fn detonate(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    impact: ProjectileCoord,
    intended_target: Option<u64>,
    receivers: &[AreaDamageReceiver],
    effects: &mut DeathEffects,
) -> bool {
    let crit = &warhead.crit;
    let globals = rules.crit_globals();
    let house = source_house.or_else(|| {
        world
            .substrate
            .entities
            .get(source_id)
            .map(|source| source.owner())
    });
    let chance = get_crit_chance(
        &world.substrate.entities,
        &world.interner,
        rules,
        warhead,
        source_id,
    );

    let attach = !warhead.attach_effect.is_empty();
    if !(attach || chance > 0.0) {
        return false;
    }
    let on_detonate = warhead
        .apply_per_target_effects_on_detonate
        .unwrap_or(globals.apply_per_target_effects_on_detonate());
    let mut roll = CritRoll {
        chance,
        buffer: 0.0,
        per_target: true,
    };
    if on_detonate {
        roll.per_target = crit.apply_chance_per_target(globals);
        if !roll.per_target {
            roll.buffer = world.scenario_rng.random_double();
        }

        if !crit.return_warhead_apply_chance_per_target(globals) {
            world.scenario_rng.random_double();
        }

        if !crit.active_chance_anims().is_empty() && chance > 0.0 {
            let index = world.scenario_rng.next_range_i32_inclusive(
                0,
                i32::try_from(crit.active_chance_anims().len() - 1)
                    .expect("native anim count fits i32"),
            );
            let name = &crit.active_chance_anims()[index as usize];
            spawn_anim_at_world_coord(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                name,
                impact,
                house,
            );
        }
    }
    let invoker = (source_id != 0).then_some(source_id);
    let mut active = false;
    for target_id in detonation_targets(
        &world.substrate.entities,
        world.resolved_terrain.as_ref(),
        warhead,
        impact,
        intended_target,
        receivers,
    ) {
        if !can_detonate_on(
            &world.substrate.entities,
            &world.interner,
            &world.session,
            &world.house_alliances,
            &world.houses,
            world.resolved_terrain.as_ref(),
            rules,
            warhead,
            house,
            target_id,
        ) {
            continue;
        }
        if attach {
            world.apply_warhead_attach_effects(
                target_id,
                warhead_ref,
                invoker,
                house,
                rules,
                run.effects(),
                overlay_registry,
            );
        }
        if chance > 0.0
            && apply_one(
                world,
                run,
                rules,
                overlay_registry,
                warhead,
                warhead_ref,
                source_id,
                house,
                &roll,
                target_id,
                effects,
            )
        {
            active = true;
        }
    }
    active
}

#[cfg(feature = "phobos")]
fn can_detonate_on(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    warhead: &WarheadType,
    house: Option<InternedId>,
    target_id: u64,
) -> bool {
    let Some(target) = entities.get(target_id) else {
        return false;
    };
    if target.lifecycle.in_limbo()
        || !target.lifecycle.object_alive()
        || target.health.current() <= 0
        || target.sinking.is_active()
        || target.is_warped_out()
    {
        return false;
    }
    if !crate::sim::shield::can_target_house(
        warhead,
        house,
        target.owner(),
        interner,
        alliances,
        houses,
    ) {
        return false;
    }
    can_affect_target(interner, session, terrain, rules, warhead, target)
}

#[cfg(feature = "phobos")]
fn can_affect_target(
    interner: &StringInterner,
    session: &ScenarioSession,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    warhead: &WarheadType,
    target: &crate::sim::game_entity::GameEntity,
) -> bool {
    if !warhead.effects_require_verses {
        return true;
    }
    let in_air = crate::sim::movement::air_movement::is_high_flying(
        target,
        terrain,
        Some((rules, interner)),
    );
    if (in_air && !warhead.affects_air) || (!in_air && !warhead.affects_ground) {
        return false;
    }
    let Some(target_type) = interner.object_type(target.type_ref(), rules) else {
        return false;
    };
    let armor = crate::sim::shield::warhead_versus_armor(target, rules, warhead, target_type);
    let verses = warhead.interaction(armor).multiplier();
    if rules.ares() {
        f64::from_bits(verses.bits()) != 0.0
    } else {
        super::damage::kernel::apply_warhead_damage(
            100,
            warhead.cell_spread_f64,
            warhead.percent_at_max_f64,
            verses,
            0,
            session.no_damage(),
            rules.combat_damage.max_damage,
        ) != 0
    }
}

#[cfg(feature = "phobos")]
fn get_crit_chance(
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    warhead: &WarheadType,
    owner_id: u64,
) -> f64 {
    if !warhead.crit.can_crit() {
        return 0.0;
    }
    let mut chance = warhead.crit.chance();
    if owner_id == 0 {
        return chance;
    }
    let Some(owner) = entities.get(owner_id) else {
        return chance;
    };
    let Some(object) = interner.object_type(owner.type_ref(), rules) else {
        return chance;
    };
    let rank = owner.veterancy.rank_kind();
    if has_phobos_ability(rank, object, PhobosAbilityFlags::CRIT_CHANCE) {
        let veteran = object
            .veteran_crit_chance()
            .unwrap_or(rules.crit_globals().veteran_crit_chance());
        chance *= veteran.max(0.0);
    }

    if !owner.phobos_stat_multipliers().has_crit_modifiers {
        return chance;
    }
    let effects = rules.attach_effect_types().types();
    let mut extra_chance = 0.0;
    for (_, effect) in owner.phobos_attach_effects().active_effects(effects) {
        if !effect.has_crit_modifiers() {
            continue;
        }
        if !effect.crit_allow_warheads.is_empty()
            && !effect
                .crit_allow_warheads
                .iter()
                .any(|name| name.eq_ignore_ascii_case(&warhead.id))
        {
            continue;
        }
        if effect
            .crit_disallow_warheads
            .iter()
            .any(|name| name.eq_ignore_ascii_case(&warhead.id))
        {
            continue;
        }
        chance *= effect.crit_multiplier.max(0.0);
        extra_chance += effect.crit_extra_chance;
    }
    chance + extra_chance
}

#[cfg(feature = "phobos")]
fn has_phobos_ability(rank: VeterancyRank, object: &ObjectType, slot: usize) -> bool {
    match rank {
        VeterancyRank::Rookie => false,
        VeterancyRank::Veteran => object.phobos_abilities().has(slot, false),
        VeterancyRank::Elite => object.phobos_abilities().has(slot, true),
    }
}

#[cfg(feature = "phobos")]
fn apply_one(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    roll: &CritRoll,
    target_id: u64,
    effects: &mut DeathEffects,
) -> bool {

    if run.crit_warheads.contains(&warhead_ref) {
        return false;
    }
    let crit = &warhead.crit;

    let dice = if roll.per_target {
        world.scenario_rng.random_double()
    } else {
        roll.buffer
    };
    if roll.chance < dice {
        return false;
    }
    let Some(target) = world.substrate.entities.get(target_id) else {
        return false;
    };
    let target_object = world.interner.object_type(target.type_ref(), rules);
    if target_object.is_some_and(|object| object.immune_to_crit()) {
        return false;
    }
    if target_object.is_some_and(|object| {
        has_phobos_ability(
            target.veterancy.rank_kind(),
            object,
            PhobosAbilityFlags::CRIT_IMMUNE,
        )
    }) {
        return false;
    }
    if target.seldom.shield.as_ref().is_some_and(|state| {
        state.is_active()
            && rules
                .shield_type(state.type_name())
                .is_some_and(|ty| ty.immune_to_crit())
    }) {
        return false;
    }
    let strength = target_object.map_or(0, |object| object.strength);
    if !super::health_in_threshold(
        target.health.current(),
        strength,
        crit.affects_above_percent(),
        crit.affects_below_percent(),
    ) {
        return false;
    }
    if let Some(source) = source_house {
        let target_owner = target.owner();
        if !super::can_target_house(
            crit.affects_house(),
            source,
            target_owner,
            &world.houses,
            &world.house_alliances,
            &world.interner,
        ) {
            return false;
        }
    }
    let land = world.resolved_terrain.as_ref().and_then(|terrain| {
        terrain
            .cell(target.position.rx(), target.position.ry())
            .and_then(|cell| LandType::from_index(cell.land_type))
    });

    if !cell_eligible(land, crit.affects_target(), None, false) {
        return false;
    }
    if !techno_eligible(target.category(), crit.affects_target()) {
        return false;
    }

    run.crit_warheads.push(warhead_ref);
    let applied = crit_effects(
        world,
        run,
        rules,
        overlay_registry,
        warhead,
        warhead_ref,
        source_id,
        source_house,
        target_id,
        effects,
    );
    run.crit_warheads.pop();
    applied
}

#[cfg(feature = "phobos")]
fn crit_effects(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    warhead: &WarheadType,
    warhead_ref: InternedId,
    source_id: u64,
    source_house: Option<InternedId>,
    target_id: u64,
    effects: &mut DeathEffects,
) -> bool {
    let crit = &warhead.crit;
    let globals = rules.crit_globals();
    let Some(target) = world.substrate.entities.get(target_id) else {
        return false;
    };
    let coord = crate::sim::movement::ground_pose::object_get_coords(
        target,
        world.resolved_terrain.as_ref(),
    );
    let anim_coord = crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    let owner_house = source_house.or_else(|| {
        world
            .substrate
            .entities
            .get(source_id)
            .map(|source| source.owner())
    });

    if crit.anim_on_affected_targets(globals) && !crit.anim_list().is_empty() {
        if crit.anim_list_create_all() {
            for name in crit.anim_list() {
                spawn_anim_at_coord(
                    world.object_placement_scope_depth(),
                    &mut world.substrate,
                    &mut world.interner,
                    &mut world.terrain_objects,
                    &world.ore_growth_config,
                    &mut world.ore_growth_state,
                    &world.session,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    name,
                    anim_coord,
                    owner_house,
                );
            }
        } else {

            let index = if warhead.em_effect || crit.anim_list_pick_random() {
                world.scenario_rng.next_range_i32_inclusive(
                    0,
                    i32::try_from(crit.anim_list().len() - 1).expect("native anim count fits i32"),
                )
            } else {
                0
            };
            let name = &crit.anim_list()[index as usize];
            spawn_anim_at_coord(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                name,
                anim_coord,
                owner_house,
            );
        }
    }

    let mut damage = crit.extra_damage();
    if crit.extra_damage_apply_firepower_mult(globals)
        && let Some(owner) = world.substrate.entities.get(source_id)
    {
        let firepower = current_firepower_multiplier(&world.interner, &world.houses, rules, owner);
        damage = crate::sim::attach_effect::scale_i32(damage, firepower);
    }

    match crit
        .warhead()
        .map(|name| (name, crit.warhead_full_detonation()))
    {
        Some((name, true)) => {
            let Some(crit_warhead) = rules.warhead(name) else {
                return true;
            };
            let warhead_ref = world.interner.intern(name);
            let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);
            let detonation = ProjectileDetonation {
                projectile_id: target_id,
                source_id,
                target: ProjectileTarget::Entity(target_id),
                impact,
                payload: ProjectilePayload::new(damage, warhead_ref, None, crit_warhead.bright),
                reason: ProjectileDetonationReason::CritWarhead,
            };
            let commit = commit_projectiles(world, run, &[detonation], rules, overlay_registry);
            effects.append(commit.effects);
            effects
                .under_attack_events
                .extend(commit.under_attack_events);
        }
        Some((name, false)) => {
            let Some(crit_warhead) = rules.warhead(name) else {
                return true;
            };

            let crit_ref = world.interner.intern(name);
            let impact = ProjectileCoord::new(coord.x, coord.y, coord.z);

            let mut pings = Vec::new();
            let (nested, _crit_active, _area_result) = apply_area_damage_in_run_with_target(
                world,
                run,
                rules,
                overlay_registry,
                impact,
                damage,
                crit_warhead,
                true,
                (source_id, source_house, crit_ref),
                Some(target_id),
                &mut pings,
            );
            effects.append(nested);
            effects.under_attack_events.append(&mut pings);
        }
        None => {

            let event =
                EntityDamageEvent::area(target_id, damage, 0, source_id, source_house, warhead_ref);
            let mut pings = Vec::new();
            let nested = commit_entities(
                world,
                run,
                &[event],
                None,
                rules,
                overlay_registry,
                &mut pings,
            );
            effects.append(nested);
            effects.under_attack_events.append(&mut pings);
        }
    }
    true
}

#[cfg(feature = "phobos")]
fn current_firepower_multiplier(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
) -> f64 {
    use crate::rules::object_type::Ability;
    use crate::util::native_x87::NativeF64Bits;
    let f64_bits = |bits: NativeF64Bits| f64::from_bits(bits.bits());
    let mut multiplier = f64_bits(entity.firepower_multiplier());
    multiplier *= houses
        .get(&entity.owner())
        .map_or(1.0, |house| f64_bits(house.firepower_bias()));
    if let Some(object) = interner.object_type(entity.type_ref(), rules) {
        if has_weapon_ability(entity.veterancy.rank_kind(), object, Ability::Firepower) {
            multiplier *= rules.general.veteran_combat;
        }
        if entity.category() == EntityCategory::Structure
            && object.can_be_occupied
            && object.can_occupy_fire
            && object.max_number_occupants > 0
        {
            multiplier *= f64::from(rules.garrison_rules.occupy_damage_multiplier);
        }
    }
    multiplier
}

#[cfg(feature = "phobos")]
pub(crate) fn cell_eligible(
    land: Option<LandType>,
    allowed: AffectedTarget,
    techno_content: Option<bool>,
    bridge_land: bool,
) -> bool {
    if allowed == AffectedTarget::ALL {
        return true;
    }
    if techno_content == Some(false) && !allowed.contains(AffectedTarget::NO_CONTENT) {
        return false;
    }
    if allowed.contains(AffectedTarget::ALL_CELLS) {
        if land == Some(LandType::Water) && !bridge_land {
            allowed.contains(AffectedTarget::WATER)
        } else {
            allowed.contains(AffectedTarget::LAND)
        }
    } else {
        allowed != AffectedTarget::NONE
    }
}

#[cfg(feature = "phobos")]
pub(crate) fn techno_eligible(category: EntityCategory, allowed: AffectedTarget) -> bool {
    if allowed == AffectedTarget::ALL {
        return true;
    }
    if allowed.contains(AffectedTarget::ALL_CONTENTS) {
        return match category {
            EntityCategory::Infantry => allowed.contains(AffectedTarget::INFANTRY),
            EntityCategory::Unit | EntityCategory::Aircraft => {
                allowed.contains(AffectedTarget::UNIT)
            }
            EntityCategory::Structure => allowed.contains(AffectedTarget::BUILDING),
        };
    }
    allowed != AffectedTarget::NONE
}

#[cfg(feature = "phobos")]
fn spawn_anim_at_world_coord(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    name: &str,
    coord: ProjectileCoord,
    owner_house: Option<InternedId>,
) {
    let world_coord = crate::sim::anim_class::AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    };
    spawn_anim_at_coord(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        name,
        world_coord,
        owner_house,
    );
}

#[cfg(feature = "phobos")]
fn spawn_anim_at_coord(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    name: &str,
    coord: crate::sim::anim_class::AnimWorldCoord,
    owner_house: Option<InternedId>,
) {
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let type_name = interner.intern(name);
    let descriptor =
        crate::sim::components::AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z);
    match spawn_anim_at_world(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        session,
        rng,
        native_unique_ids_slot,
        lifecycle_test_events,
        sounds,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        descriptor,
        coord,
    ) {
        Ok(anim) => {
            if let Some(house) = owner_house {
                substrate.set_anim_owner_house(anim, house);
            }
        }
        Err(error) => log::debug!("crit animation [{name}] did not construct: {error}"),
    }
}

#[cfg(feature = "phobos")]
fn detonation_targets(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    warhead: &WarheadType,
    impact: ProjectileCoord,
    intended_target: Option<u64>,
    receivers: &[AreaDamageReceiver],
) -> Vec<u64> {
    if warhead.cell_spread_f64 > 0.0 {
        return receivers
            .iter()
            .filter_map(|receiver| match receiver {
                AreaDamageReceiver::Entity(event) => Some(event.target_id),
                AreaDamageReceiver::Terrain(_) => None,
            })
            .collect();
    }
    intended_target
        .filter(|&id| {
            entities.get(id).is_some_and(|target| {
                let coords = crate::sim::movement::ground_pose::object_get_coords(target, terrain);
                let dx = i64::from(impact.x) - i64::from(coords.x);
                let dy = i64::from(impact.y) - i64::from(coords.y);
                let dz = i64::from(impact.z) - i64::from(coords.z);
                dx * dx + dy * dy + dz * dz <= 4096
            })
        })
        .into_iter()
        .collect()
}
