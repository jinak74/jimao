use super::world_fire::{object_get_coords, retaliation_reaches};
use super::*;
use crate::rules::ruleset::SoundName;
use crate::sim::movement::{DamageRetaliation, ScatterFlags};
use crate::sim::world::cell_grid;
use crate::sim::world::entity_object_type;
use crate::sim::world::owner_is_human;
use crate::sim::world::techno_ai_cloak::emit_configured_cloak_sound;
use crate::sim::world::{FrameEffects, Simulation};

#[path = "area_rocker.rs"]
mod area_rocker;

#[path = "building_hit_fire.rs"]
mod building_hit_fire;

#[path = "web_burst.rs"]
mod web_burst;

#[path = "receiver_radiation.rs"]
mod receiver_radiation;

#[path = "receiver_death.rs"]
mod receiver_death;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::ares_firestorm::ares_firestorm_absorbs_damage;
use crate::sim::ares_garrison::ares_eval_raid_status;
#[cfg(feature = "phobos")]
use crate::sim::attach_effect::apply_unkillable_clamp;
#[cfg(feature = "phobos")]
use crate::sim::attach_effect::attach_effect_armor_multiplier;
#[cfg(feature = "phobos")]
use crate::sim::attach_effect::record_phobos_attach_damage;
use crate::sim::bomb::ares_ivan_bomb_detonation;
use crate::sim::bomb::bomb_attach;
use crate::sim::building_art::refresh_building_damage_state;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
#[cfg(feature = "debug-tools")]
use crate::sim::cheats::debug_damage_event;
use crate::sim::cloak_disguise::disguise_as;
use crate::sim::combat::destruction_effects::aircraft_death_explosion;
use crate::sim::combat::destruction_effects::emit_debris_anim;
use crate::sim::combat::destruction_effects::unit_dropped_bomb_water_splash;
use crate::sim::combat::destruction_effects::unit_sinks_on_death;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::apply_ares_attach_effect_detonation;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::infantry::infantry_take_web;
use crate::sim::limpet::clear_limpets;
use crate::sim::movement::receive_damage_scatter;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::spawn_particle_in_system;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::passenger::remove_gunner;
use crate::sim::power_system::PowerStates;
use crate::sim::production::unit_war_factory_contact;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::team_script_vm::leave_team;
use crate::sim::team_script_vm::team_took_damage;
use crate::sim::terrain_fire::terrain_catch_fire;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ExpiryListeners;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::building_c4_alarm;
use crate::sim::world::commit_smudge_request_inline;
use crate::sim::world::defer_unit_death;
use crate::sim::world::dispatch_unit_lost_events;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::emit_debris_voxel;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::house_is_human_player;
use crate::sim::world::submit_under_attack_warning;
pub(crate) use receiver_death::handle_death;
#[cfg(feature = "phobos")]
pub(crate) use receiver_radiation::apply_building_radiation;
pub(crate) use receiver_radiation::apply_foot_radiation;
#[cfg(not(feature = "phobos"))]
pub(crate) use receiver_radiation::radiation_reaches_foot;

fn respond_to_base_attack(
    world: &mut Simulation,
    rules: &RuleSet,
    _site: BaseDefenseResponseCallSite,
    victim_id: u64,
    attacker_id: u64,
    effects: &mut FrameEffects<'_>,
) {
    #[cfg(test)]
    if let Some(fixture) = world.receiver_fixture.as_mut() {
        let victim = world
            .substrate
            .entities
            .get(victim_id)
            .expect("response victim represented");
        let last_attacker_house_index = world.houses.get(&victim.owner()).map_or(-1, |house| {
            house.strategy_emergency().last_attacker_house_index()
        });
        fixture
            .trace
            .entries
            .push(super::receiver_fixture::BaseDefenseResponseTraceEntry {
                site: _site,
                victim_id,
                health: victim.health.current(),
                last_attacker_house_index,
            });
        return;
    }
    base_defense_response::respond_to_base_attack(world, rules, victim_id, attacker_id, effects);
}

pub(crate) fn warhead_is_malicious(
    rules: &RuleSet,
    interner: &StringInterner,
    event: &EntityDamageEvent,
) -> bool {
    if rules.ares()
        && let Some(combat) = interner
            .warhead_type(event.warhead_ref, rules)
            .and_then(WarheadType::ares_combat)
    {
        return combat.malicious();
    }
    true
}

fn bridge_absolute_destroyer(
    warhead: &WarheadType,
    is_ion_cannon_warhead: bool,
    ares: bool,
) -> bool {
    if ares && let Some(combat) = warhead.ares_combat() {
        return combat.bridge_absolute_destroyer(is_ion_cannon_warhead);
    }
    is_ion_cannon_warhead
}

pub(crate) fn collect_area(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
    damage: i32,
    warhead: &WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    air_impact: Option<combat_aoe::AoEAirImpact>,
    impact_z: i32,
    effects: &mut FrameEffects<'_>,
) -> combat_aoe::AoEDamageResult {
    #[cfg(not(test))]
    let include_terrain_objects = true;
    #[cfg(test)]
    let include_terrain_objects = world
        .receiver_fixture
        .as_ref()
        .is_none_or(|fixture| fixture.terrain_collection);
    let playfield_bounds = world.playfield_bounds();
    let rule_handles = world.resolved_rule_handles();
    let Some(mut collector) = combat_aoe::AoECollector::begin(
        &world.substrate.entities,
        cell.0,
        cell.1,
        damage,
        warhead,
        rules,
        &world.interner,
        rule_handles,
        origin.into(),
        &combat_aoe::AoELayerContext {
            occupancy: Some(&world.substrate.occupancy),
            terrain: world.resolved_terrain.as_mut(),
            overlay_grid: world.overlay_grid.as_mut(),
            overlay_registry,
            scenario_rng: Some(&mut world.scenario_rng),
            air_impact,
            impact_z,
        },
        world.session.no_damage(),
        world.session.truce_harvester_types(rules, &world.interner),
    ) else {
        return combat_aoe::AoEDamageResult::default();
    };

    if rules.ares() {
        let mut cliff_effects = crate::sim::combat::DeathEffects::default();
        world.roll_cliff_collapse(
            cell.0,
            cell.1,
            rules,
            overlay_registry,
            effects,
            &mut cliff_effects,
        );
        #[cfg(any(test, feature = "test-support"))]
        collector
            .result
            .cell_target_detaches
            .append(&mut cliff_effects.cell_target_detaches);
    }
    for (dx, dy) in cell_spread::area_damage_cells(warhead.cell_spread_f64, rules.ares()) {

        if rules.ares() {
            world.ares_area_damage_chain_reaction(
                cell,
                (dx, dy),
                warhead,
                affects_tiberium,
                rules,
                overlay_registry,
                effects,
            );
        }
        let (spread_cell, detached_cell) = {
            let mut prelude = crate::sim::world::simulation_area_damage_cell_prelude(
                rules,
                warhead,
                damage,
                affects_tiberium,
                world.session.no_damage(),
                &mut world.ore_growth_state,
                world.terrain_objects.spawning_cells(),
                world.terrain_objects.cell_index(),
                world.session.binary_frame(),
                world.ore_growth_config.spreads(),
                &mut world.dirty_cells,
                &mut world.zone_grid,
                &mut world.path_grid,
                world.bridge_state.as_ref(),
                playfield_bounds,
            );
            #[cfg(test)]
            let mut deferred_prelude = world.receiver_fixture.as_mut().map(|fixture| {
                super::receiver_fixture::DeferredCellPrelude {
                    amount: (!world.session.no_damage())
                        .then(|| tiberium_reduction_amount(damage, affects_tiberium, warhead))
                        .flatten(),
                    deferred: &mut fixture.deferred_tiberium,
                }
            });
            #[cfg(test)]
            let prelude: &mut dyn combat_aoe::AoECellPrelude = match deferred_prelude.as_mut() {
                Some(deferred) => deferred,
                None => &mut prelude,
            };
            #[cfg(not(test))]
            let prelude: &mut dyn combat_aoe::AoECellPrelude = &mut prelude;
            let mut context = combat_aoe::AoELayerContext {
                occupancy: Some(&world.substrate.occupancy),
                terrain: world.resolved_terrain.as_mut(),
                overlay_grid: world.overlay_grid.as_mut(),
                overlay_registry,
                scenario_rng: Some(&mut world.scenario_rng),
                air_impact,
                impact_z,
            };
            let spread_cell =
                collector.prepare_cell(dx, dy, warhead, &mut context, &mut Some(prelude));
            let detached_cell = spread_cell.detached_cell(&context);
            (spread_cell, detached_cell)
        };

        if let Some((rx, ry)) = detached_cell {
            let _receipt = world.stop_all_targeting_cell(rx, ry, rules, effects);
            #[cfg(any(test, feature = "test-support"))]
            collector
                .result
                .cell_target_detaches
                .extend(_receipt.cell_detaches);
        }
        collector.capture_cell(
            &spread_cell,
            &world.substrate.entities,
            &combat_aoe::AoELayerContext {
                occupancy: Some(&world.substrate.occupancy),
                terrain: world.resolved_terrain.as_mut(),
                overlay_grid: world.overlay_grid.as_mut(),
                overlay_registry,
                scenario_rng: Some(&mut world.scenario_rng),
                air_impact,
                impact_z,
            },
            include_terrain_objects.then_some(combat_aoe::TerrainCollectionView {
                store: &world.terrain_objects,
            }),
        );
    }
    collector.finish(
        &world.substrate.entities,
        &combat_aoe::AoELayerContext {
            occupancy: Some(&world.substrate.occupancy),
            terrain: world.resolved_terrain.as_mut(),
            overlay_grid: world.overlay_grid.as_mut(),
            overlay_registry,
            scenario_rng: Some(&mut world.scenario_rng),
            air_impact,
            impact_z,
        },
        warhead,
    )
}

pub(crate) fn apply_area_damage(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    effects: &mut FrameEffects<'_>,
) -> AreaDamageApply {
    let mut run = ReceiverRun::default().with_effects(effects);
    let mut pings = Vec::new();
    let (death, crit_active, area_result) = apply_area_damage_in_run(
        world,
        &mut run,
        rules,
        overlay_registry,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
        &mut pings,
    );
    let navigation = run.finish();
    let receipt = world.absorb_noncombat_damage_effects(rules, death, pings, navigation, effects);
    AreaDamageApply {
        bridge_state_changed: receipt.bridge_state_changed,
        crit_active,
        area_result,
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct AreaDamageApply {
    pub(crate) bridge_state_changed: bool,

    pub(crate) crit_active: bool,

    pub(crate) area_result: AreaDamageResult,
}

pub(crate) fn apply_area_damage_in_run(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, bool, AreaDamageResult) {
    apply_area_damage_in_run_with_target(
        world,
        run,
        rules,
        overlay_registry,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
        None,
        pings,
    )
}

pub(crate) fn apply_area_damage_in_run_with_target(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    area_target: Option<u64>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, bool, AreaDamageResult) {
    let area = collect_area_at(
        world,
        rules,
        overlay_registry,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
        run.effects(),
    );
    let mut effects = DeathEffects::default();
    #[cfg(test)]
    append_fixture_tiberium(
        &mut world.receiver_fixture,
        &mut effects.tiberium_reduction_requests,
    );
    #[cfg(any(test, feature = "test-support"))]
    effects.wall_mutations.extend(area.aoe.wall_mutations);
    #[cfg(any(test, feature = "test-support"))]
    effects
        .cell_target_detaches
        .extend(area.aoe.cell_target_detaches);

    #[cfg(feature = "phobos")]
    let crit_active = super::crit::detonate(
        world,
        run,
        rules,
        overlay_registry,
        warhead,
        origin.2,
        origin.0,
        origin.1,
        impact,
        area_target,
        &area.aoe.receivers,
        &mut effects,
    );
    #[cfg(not(feature = "phobos"))]
    let _ = area_target;
    #[cfg(not(feature = "phobos"))]
    let crit_active = false;
    let (nested, area_result) = commit_area_with_dispatch(
        world,
        run,
        &area.aoe.receivers,
        rules,
        overlay_registry,
        pings,
    );
    effects.append(nested);
    let tail = continue_area_damage(
        world,
        run,
        rules,
        overlay_registry,
        area.continuation,
        area_result,
        pings,
    );
    effects.append(tail);
    (effects, crit_active, area_result)
}

#[derive(Clone, Copy)]
struct AreaDamageContinuation<'r> {
    cell: (u16, u16),
    impact: ProjectileCoord,
    damage: i32,
    source_id: u64,
    source_house: Option<InternedId>,
    warhead: &'r WarheadType,
    warhead_ref: InternedId,
    object_list_layer: crate::sim::map::bridge_topology::ListLayer,
    routed_wall: bool,

    entered: bool,
}

struct AreaAtImpact<'r> {
    continuation: AreaDamageContinuation<'r>,
    aoe: combat_aoe::AoEDamageResult,
}

fn collect_area_at<'r>(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    impact: ProjectileCoord,
    damage: i32,
    warhead: &'r WarheadType,
    affects_tiberium: bool,
    origin: (u64, Option<InternedId>, InternedId),
    effects: &mut FrameEffects<'_>,
) -> AreaAtImpact<'r> {

    #[cfg(test)]
    super::receiver_fixture::observe_area_visit(
        world,
        impact,
        damage,
        warhead,
        affects_tiberium,
        origin,
    );
    let (rx, ry, sub_x, sub_y, z_leptons) = projectile_impact_cell(impact);
    let entered =
        combat_aoe::area_damage_enters(damage, warhead, world.session.no_damage(), rules.ares());
    let routed_wall = entered
        && area_routes_to_wall(
            world.resolved_terrain.as_ref(),
            world.overlay_grid.as_ref(),
            overlay_registry,
            (rx, ry),
            warhead,
        );
    let aoe = collect_area(
        world,
        rules,
        overlay_registry,
        (rx, ry),
        damage,
        warhead,
        affects_tiberium,
        origin,
        Some(combat_aoe::AoEAirImpact {
            sub_x,
            sub_y,
            z_leptons,
        }),
        z_leptons.div_euclid(LEPTONS_PER_LEVEL as i32),
        effects,
    );
    AreaAtImpact {
        continuation: AreaDamageContinuation {
            cell: (rx, ry),
            impact,
            damage,
            source_id: origin.0,
            source_house: origin.1,
            warhead,
            warhead_ref: origin.2,
            object_list_layer: aoe.object_list_layer,
            routed_wall,
            entered,
        },
        aoe,
    }
}

pub(super) fn commit_smudges(
    world: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    requests: Vec<SmudgeSpawnRequest>,
    _deferred: &mut Vec<SmudgeSpawnRequest>,
) {
    #[cfg(test)]
    if world.receiver_fixture.is_some() {
        _deferred.extend(requests);
        return;
    }
    for request in requests {
        commit_smudge_request_inline(
            world.object_placement_scope_depth(),
            &mut world.substrate.next_stable_object_id,
            &world.substrate.occupancy,
            &world.substrate.raw_cell_occupation,
            &world.substrate.entities,
            &mut world.substrate.call_follow_ups,
            &world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.resolved_terrain,
            &mut world.overlay_grid,
            &mut world.smudge_grid,
            &mut world.dirty_cells,
            world.session.binary_frame(),
            rules,
            overlay_registry,
            request,
        );
        world.apply_call_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
    }
}

#[derive(Default)]
pub(crate) struct ReceiverRun<'a> {
    pub(crate) handled_deaths: Vec<u64>,
    pub(super) finalizing_terrain: BTreeSet<u64>,
    pub(crate) navigation_changed_cells: Vec<(u16, u16)>,

    pub(crate) selected_units: Vec<u64>,

    #[cfg(feature = "phobos")]
    pub(crate) crit_warheads: Vec<InternedId>,
    effects: FrameEffects<'a>,
}

impl<'a> ReceiverRun<'a> {
    pub(crate) fn with_effects(mut self, effects: &'a mut FrameEffects<'_>) -> Self {
        self.effects = effects.reborrow();
        self
    }

    pub(crate) fn effects(&mut self) -> &mut FrameEffects<'a> {
        &mut self.effects
    }

    pub(crate) fn finish(self) -> Vec<(u16, u16)> {
        debug_assert!(self.finalizing_terrain.is_empty());
        self.navigation_changed_cells
    }
}

pub(crate) fn commit_area(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receivers: &[combat_aoe::AreaDamageReceiver],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> DeathEffects {
    commit_area_with_dispatch(world, run, receivers, rules, overlay_registry, pings).0
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) enum AreaDamageResult {
    ReceiverDispatched = 0,
    #[default]
    NoReceiver = 1,
    IronCurtain = 2,
}

pub(crate) fn commit_area_with_dispatch(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receivers: &[combat_aoe::AreaDamageReceiver],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, AreaDamageResult) {
    let current_tick = receiver_tick(&world.receiver_fixture, world.session.binary_frame());

    let isolation_armed =
        area_near_center_ic_isolation_armed(receivers, &world.substrate.entities, current_tick);
    let mut effects = DeathEffects::default();
    let mut dispatched = false;

    for receiver in receivers {
        match *receiver {
            combat_aoe::AreaDamageReceiver::Entity(event) => {
                if !area_record_dispatches(
                    &world.substrate.entities,
                    &world.interner,
                    rules,
                    &event,
                ) || !area_isolation_dispatches(
                    &world.substrate.entities,
                    &event,
                    isolation_armed,
                    current_tick,
                ) {
                    continue;
                }
            }
            combat_aoe::AreaDamageReceiver::Terrain(event) => {
                if (isolation_armed && event.near_center_ic_isolation_eligible)
                    || !world
                        .terrain_objects
                        .get(event.stable_id)
                        .is_some_and(|terrain| terrain.is_live() && terrain.health() > 0)
                {
                    continue;
                }
            }
        }
        dispatched = true;
        let (nested, _) = commit_receiver(world, run, *receiver, rules, overlay_registry, pings);
        effects.append(nested);
    }

    let result = if isolation_armed {
        AreaDamageResult::IronCurtain
    } else if dispatched {
        AreaDamageResult::ReceiverDispatched
    } else {
        AreaDamageResult::NoReceiver
    };
    (effects, result)
}

fn area_isolation_dispatches(
    entities: &EntityStore,
    event: &EntityDamageEvent,
    isolation_armed: bool,
    current_tick: u64,
) -> bool {
    !isolation_armed
        || !event.near_center_ic_isolation_eligible
        || entities
            .get(event.target_id)

            .is_some_and(|target| {
                crate::sim::superweapon::invulnerability::is_invulnerable(
                    target.invulnerability.as_ref(),
                    current_tick as u32,
                )
            })
}

fn area_record_dispatches(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    rules: &RuleSet,
    event: &EntityDamageEvent,
) -> bool {
    entities.get(event.target_id).is_some_and(|target| {
        target.is_live_on_map()
            && !(target.category() == EntityCategory::Structure
                && interner
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|object| object.invisible_in_game))
    })
}

pub(crate) fn commit_receiver(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    receiver: combat_aoe::AreaDamageReceiver,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, i32) {
    match receiver {
        combat_aoe::AreaDamageReceiver::Entity(event) => {
            let frame = ReceiverFrame::capture(&world.session, &world.receiver_fixture);
            let mut death = DeathEffects::default();
            let damage = commit_entity(
                world,
                run,
                &event,
                frame,
                rules,
                overlay_registry,
                &mut death,
                pings,
            );
            (death, damage)
        }
        combat_aoe::AreaDamageReceiver::Terrain(event) => {
            commit_terrain(world, run, event, false, rules, overlay_registry, pings)
        }
    }
}

pub(crate) fn commit_terrain(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    event: TerrainDamageEvent,
    ignore_defenses: bool,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> (DeathEffects, i32) {
    let mut effects = DeathEffects::default();
    let mut caller_damage =
        super::receiver_call::ReceiverDamage::new(event.damage, event.damage_writeback);
    let Some(warhead) = world.interner.warhead_type(event.warhead_ref, rules) else {
        return (effects, caller_damage.read(&world.voxel_type_damage, rules));
    };
    let mut packet = event.damage;
    let receive = world.terrain_objects.receive_damage(
        &mut run.finalizing_terrain,
        event.stable_id,
        (event.rx, event.ry),
        &mut packet,
        event.distance_leptons,
        warhead,
        rules,
        &world.interner,
        world.session.no_damage(),
        ignore_defenses,
    );
    caller_damage.write(&mut world.voxel_type_damage, rules, packet);

    let ignites = rules.ares()
        && !matches!(receive, TerrainAreaReceiveResult::Ignored)
        && packet > 0
        && warhead.sparky
        && world
            .terrain_objects
            .get(event.stable_id)
            .is_some_and(|terrain| !terrain.on_fire());
    let TerrainAreaReceiveResult::Lethal(lethal) = receive else {
        if ignites {
            terrain_catch_fire(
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
                event.stable_id,
                rules,
            );
        }
        return (effects, caller_damage.read(&world.voxel_type_damage, rules));
    };

    world.notify_pointer_expired(
        lethal.stable_id,
        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
    );
    if ignites {
        terrain_catch_fire(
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
            lethal.stable_id,
            rules,
        );
    }

    if rules.ares()
        && !lethal.spawns_tiberium
        && world
            .terrain_objects
            .get(lethal.stable_id)
            .is_some_and(|terrain| terrain.on_fire())
    {
        world
            .substrate
            .anims
            .clear_loops_for_terrain_owner(lethal.stable_id);
    }

    if lethal.spawns_tiberium
        && let Some(c4_warhead) = rules.warhead(&rules.bridge_warheads.c4_name)
    {
        let c4_id = world.interner.intern(&c4_warhead.id);

        let impact = world.terrain_objects.objects()[&lethal.stable_id].world_coord();

        let land = detonation_anim::land_at(
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            impact,
        );
        if let Some(effect) = detonation_anim::explosion_effect(
            &mut world.interner,
            &mut world.scenario_rng,
            world.resolved_terrain.as_ref(),
            &world.shared_cell_dummy,
            &world.lightning_storm,
            rules,
            c4_warhead,
            100,
            land,
            impact,
            impact,
            false,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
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
                &mut world.houses,
                &world.effect_anims,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                effect,
            );
        }
        let (nested, _crit_active, _area_result) = apply_area_damage_in_run(
            world,
            run,
            rules,
            overlay_registry,
            impact,
            100,
            c4_warhead,
            true,
            (RAD_NO_ATTACKER, None, c4_id),
            pings,
        );
        effects.append(nested);

        if rules.ares()
            && let Some(terrain_cell) = world
                .terrain_objects
                .objects()
                .get(&lethal.stable_id)
                .map(|terrain| terrain.cell())
        {
            world.ares_cell_chain_react(terrain_cell, rules, overlay_registry, run.effects());
        }
    }

    world.terrain_lethal_uninit(
        lethal,
        &mut run.finalizing_terrain,
        crate::sim::world::UninitContext::new(rules).with_effects(&mut run.effects),
    );
    (effects, caller_damage.read(&world.voxel_type_damage, rules))
}

pub(crate) fn commit_entities(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    damage_events: &[EntityDamageEvent],
    near_center_ic_isolation_override: Option<bool>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    pings: &mut Vec<UnderAttackEvent>,
) -> DeathEffects {
    let frame = ReceiverFrame::capture(&world.session, &world.receiver_fixture);

    let mut death = DeathEffects::default();

    let near_center_ic_isolation = near_center_ic_isolation_override.unwrap_or_else(|| {
        near_center_ic_isolation_armed(damage_events, &world.substrate.entities, frame.tick)
    });

    for event in damage_events {
        if !area_isolation_dispatches(
            &world.substrate.entities,
            event,
            near_center_ic_isolation,
            frame.tick,
        ) {
            continue;
        }
        commit_entity(
            world,
            run,
            event,
            frame,
            rules,
            overlay_registry,
            &mut death,
            pings,
        );
    }
    death
}

#[derive(Clone, Copy)]
struct ReceiverFrame {
    tick: u64,
    scenario_no_damage: bool,
    sound_enabled: bool,
}

impl ReceiverFrame {
    fn capture(session: &ScenarioSession, receiver_fixture: &ReceiverFixture) -> Self {
        Self {
            tick: receiver_tick(receiver_fixture, session.binary_frame()),
            scenario_no_damage: session.no_damage(),
            sound_enabled: sound_enabled_in(receiver_fixture),
        }
    }
}

fn commit_entity(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    event: &EntityDamageEvent,
    frame: ReceiverFrame,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    death: &mut DeathEffects,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) -> i32 {
    let ReceiverFrame {
        tick: current_tick,
        scenario_no_damage,
        sound_enabled,
    } = frame;
    let mut caller_damage =
        super::receiver_call::ReceiverDamage::new(event.damage, event.damage_writeback);
    'receiver: {
        #[cfg(feature = "debug-tools")]
        let Some(debug_event) = debug_damage_event(
            &world.substrate.entities,
            &world.session,
            &world.debug_tools,
            &world.houses,
            *event,
        ) else {
            break 'receiver;
        };
        #[cfg(feature = "debug-tools")]
        let event = &debug_event;
        let target_id = event.target_id;
        let attacker_id = event.attacker_id;
        run.selected_units.retain(|&id| id != target_id);
        if world
            .substrate
            .entities
            .get(target_id)
            .is_some_and(|target| {
                target.category() == EntityCategory::Unit
                    && target.seldom.selection.is_selected()
                    && world.session.current_house() == Some(target.owner())
            })
        {
            run.selected_units.push(target_id);
        }
        match apply_building_receive_prelude(
            event,
            &world.substrate.entities,
            rules,
            &world.interner,
            &mut world.houses,
            current_tick,
        ) {
            BuildingReceivePrelude::ReturnZero => break 'receiver,
            BuildingReceivePrelude::Respond => {
                if let Some(victim_owner) = world
                    .substrate
                    .entities
                    .get(event.target_id)
                    .map(|victim| victim.owner())
                {
                    let attacker_house_index = world
                        .substrate
                        .entities
                        .get(event.attacker_id)
                        .and_then(|attacker| {
                            world
                                .houses
                                .order()
                                .iter()
                                .position(|owner| *owner == attacker.owner())
                        })
                        .map_or(-1, |index| index as i32);
                    if let Some(owner) = world.houses.get_mut(&victim_owner) {
                        owner
                            .strategy_emergency_mut()
                            .note_building_attacker(attacker_house_index);
                    }
                }
                {
                    respond_to_base_attack(
                        world,
                        rules,
                        BaseDefenseResponseCallSite::BuildingPrelude,
                        event.target_id,
                        event.attacker_id,
                        run.effects(),
                    );
                }
            }
            BuildingReceivePrelude::Continue => {}
        }

        let building_foundation = world
            .substrate
            .entities
            .get(target_id)
            .filter(|target| target.category() == EntityCategory::Structure)
            .and_then(|target| world.interner.object_type(target.type_ref(), rules))
            .map(|kind| kind.foundation.clone());

        if !event.receiver_flags.ignore_defenses
            && unit_war_factory_contact(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.interner,
                target_id,
                rules,
            )
            .is_some_and(|factory| {
                !rules.ares()
                    || !world
                        .substrate
                        .entities
                        .get(factory)
                        .and_then(|building| world.object_type(building.type_ref(), rules))
                        .is_some_and(|object| object.naval)
            })
        {
            break 'receiver;
        }

        if rules.ares()
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    target.category() == EntityCategory::Structure
                        && !super::receiver_call::building_type_gate_returns_zero(
                            world.interner.object_type(target.type_ref(), rules),
                            event.receiver_flags,
                        )
                })
            && ares_firestorm_absorbs_damage(
                &world.substrate.entities,
                &world.interner,
                &mut world.super_weapons,
                &world.ares_firestorm,
                world.session.binary_frame(),
                target_id,
                event.damage,
                rules,
            )
        {
            break 'receiver;
        }

        let building_contacts = if callbacks_enabled(&world.receiver_fixture) {
            world
                .substrate
                .entities
                .get(target_id)
                .filter(|target| target.category() == EntityCategory::Structure)
                .map(|target| target.seldom.radio_contacts.iter_live().collect::<Vec<_>>())
        } else {
            None
        };
        let prepared_event = super::receiver_call::prepare_infantry_receiver(
            event,
            &world.substrate.entities,
            rules,
            &world.interner,
            world.resolved_terrain.as_ref(),
        );

        if let Some(web) = world
            .interner
            .warhead_type(prepared_event.warhead_ref, rules)
            .and_then(|warhead| warhead.webby())
            .copied()
        {
            let webbed = infantry_take_web(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &world.session,
                &world.debug_tools,
                &mut world.scenario_rng,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &world.team_script_vm,
                &world.houses,
                world.zone_grid.as_ref(),
                &world.path_grid,
                &world.resolved_terrain,
                &world.shared_cell_dummy,
                world.overlay_grid.as_ref(),
                &world.ares_firestorm,
                &world.trigger_runtime,
                target_id,
                &web,
                rules,
            );
            world.apply_call_follow_ups(rules, run.effects());
            if webbed {
                caller_damage.write(&mut world.voxel_type_damage, rules, 0);
                break 'receiver;
            }

            if prepared_event.damage == 0 {
                break 'receiver;
            }
        }
        let event = &prepared_event;
        caller_damage.write(&mut world.voxel_type_damage, rules, event.damage);

        world.foot_receive_damage_parasite_prefix(
            target_id,
            (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id),
            event.damage,
            event.warhead_ref,
            rules,
            run.effects(),
        );

        let mut receiver_event = *event;
        receiver_event.damage = caller_damage.read(&world.voxel_type_damage, rules);
        let event = &receiver_event;

        if event.damage < 0 {
            clear_limpets(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.object_placement_scope_depth(),
                &world.substrate.occupancy,
                &mut world.substrate.entities,
                &mut world.substrate.discovery_follow_ups,
                &world.interner,
                &world.session,
                &mut world.fog,
                &world.house_alliances,
                &mut world.houses,
                &world.reveal_viewers,
                &world.path_grid,
                world.resolved_terrain.as_ref(),
                &mut world.dirty_cells,
                &mut world.power_states,
                &world.trigger_runtime,
                target_id,
                rules,
                run.effects(),
            );
        }

        #[cfg(feature = "phobos")]
        let shield_receipt = {
            let warhead = world.interner.warhead_type(event.warhead_ref, rules);
            let target = world.substrate.entities.get(target_id);
            match (target, warhead) {
                (Some(target), Some(_)) => {
                    let target_type = world.interner.object_type(target.type_ref(), rules);
                    let divisors = super::receiver_divisors(
                        target,
                        target_type,
                        rules,
                        &world.interner,
                        &world.houses,
                        target.phobos_armor_multiplier(),
                    );
                    let input = event.damage;
                    crate::sim::shield::pre_receive_damage(
                        &mut world.substrate.entities,
                        &world.interner,
                        &world.session,
                        &world.house_alliances,
                        &world.houses,
                        rules,
                        event,
                        input,
                        &divisors,
                    )
                }
                _ => None,
            }
        };
        #[cfg(feature = "phobos")]
        if let Some(receipt) = &shield_receipt {
            caller_damage.write(&mut world.voxel_type_damage, rules, receipt.remaining);
        }
        #[cfg(feature = "phobos")]
        if shield_receipt
            .as_ref()
            .is_some_and(|receipt| receipt.shield_damage_positive)
            && world
                .interner
                .warhead_type(event.warhead_ref, rules)
                .is_some_and(|warhead| rules.decloak_damaged_targets_for(warhead))
        {

            start_uncloaking_for_damage(
                &mut world.substrate,
                &world.interner,
                &mut world.sound_events,
                target_id,
                rules,
                current_tick,
                sound_enabled,
            );
        }

        #[cfg(feature = "phobos")]
        let ares_initially_positive = shield_receipt
            .as_ref()
            .map_or(event.damage > 0, |receipt| receipt.remaining > 0);
        #[cfg(not(feature = "phobos"))]
        let ares_initially_positive = event.damage > 0;

        #[cfg(feature = "phobos")]
        let post_shield_input = shield_receipt
            .as_ref()
            .map_or(event.damage, |receipt| receipt.remaining);
        #[cfg(feature = "phobos")]
        let unkillable_clamp = apply_unkillable_clamp(
            &mut world.substrate.entities,
            &world.interner,
            &world.session,
            &world.house_alliances,
            &world.houses,
            target_id,
            event,
            post_shield_input,
            rules,
        );
        #[cfg(feature = "phobos")]
        if unkillable_clamp {
            caller_damage.write(&mut world.voxel_type_damage, rules, 0);
        }

        #[cfg(feature = "phobos")]
        let receiver_ae_armor = {
            if !event.receiver_flags.ignore_defenses
                && post_shield_input >= 0
                && world
                    .interner
                    .warhead_type(event.warhead_ref, rules)
                    .is_some()
            {
                let source_house = event.source_house.or_else(|| {
                    world
                        .substrate
                        .entities
                        .get(event.attacker_id)
                        .map(|attacker| attacker.owner())
                });
                Some(attach_effect_armor_multiplier(
                    world.object_placement_scope_depth(),
                    &mut world.substrate,
                    &mut world.interner,
                    &mut world.terrain_objects,
                    &world.ore_growth_config,
                    &mut world.ore_growth_state,
                    &world.session,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &world.house_alliances,
                    &mut world.lifecycle_test_events,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &world.houses,
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    target_id,
                    Some(event.warhead_ref),
                    source_house,
                    rules,
                ))
            } else {
                None
            }
        };
        #[cfg(feature = "phobos")]
        let (receiver_input, skip_low_damage_check) = if unkillable_clamp {
            (0, true)
        } else {
            (
                post_shield_input,
                shield_receipt
                    .as_ref()
                    .is_some_and(|receipt| receipt.remaining == 0),
            )
        };
        #[cfg(feature = "phobos")]
        let receiver_outcome = resolve_receive_damage_with_input(
            event,
            &world.substrate.entities,
            rules,
            &world.interner,
            &world.houses,
            &world.house_alliances,
            scenario_no_damage,
            current_tick,
            world.resolved_terrain.as_ref(),
            receiver_input,
            skip_low_damage_check,
            receiver_ae_armor,
        );

        #[cfg(not(feature = "phobos"))]
        let receiver_outcome = resolve_receive_damage(
            event,
            &world.substrate.entities,
            rules,
            &world.interner,
            &world.houses,
            &world.house_alliances,
            scenario_no_damage,
            current_tick,
            world.resolved_terrain.as_ref(),
            None,
        );

        if let Some(damage) =
            receiver_outcome.and_then(|resolved| resolved.outcome.readiness_damage)
            && let Some(target) = world.substrate.entities.get_mut(target_id)
            && let Some(object) = world.interner.object_type(target.type_ref(), rules)
        {
            target.reduce_ammo_for_damage(object, damage, world.session.binary_frame() as i32);
        }

        if let Some(value) =
            receiver_outcome.and_then(|resolved| resolved.outcome.post_object_damage)
        {
            caller_damage.write(&mut world.voxel_type_damage, rules, value);
        }
        if let Some(effect) = receiver_outcome.and_then(|resolved| resolved.invulnerability_impact)
        {
            death.combat_light_requests.push(effect);
        }

        let starts_berserk = receiver_outcome
            .and_then(|resolved| resolved.outcome.psychedelic_value)
            .is_some()
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| !target.berserk.is_active());
        if starts_berserk {
            leave_team(
                world.object_placement_scope_depth(),
                &mut world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.session,
                &mut world.team_script_vm,
                &world.houses,
                &mut world.trigger_runtime,
                target_id,
                false,
            );
            world.apply_call_follow_ups(rules, run.effects());
        }
        let Some(receiver_health::ReceiverHealthCommit {
            building_entry_frame,
            state: receive_state,
            entered_techno_death,
            #[cfg(any(test, feature = "test-support"))]
                reached_exact_zero: _,
            postmortem_candidate,
            fatal_category,
            positive_postlude,
            synchronous_retaliation,
            smoke_maintenance,
            healing_only,
            latch_hostile_hit,
            uncloak_after_damage,
            house_threat_delta,
            psychedelic,
            #[cfg(feature = "phobos")]
            object_packet,
        }) = receiver_health::commit_receiver_health(
            event,
            &mut caller_damage,
            world,
            rules,
            receiver_outcome,
            run.effects(),
            true,
        )
        else {
            break 'receiver;
        };

        let _ = house_threat_delta;
        #[cfg(any(test, feature = "test-support"))]
        if let Some(delta) = house_threat_delta {
            death
                .receiver_stage_trace
                .push(ReceiverStageTrace::HouseThreat { target_id, delta });
        }

        #[cfg(feature = "phobos")]
        if attacker_id != RAD_NO_ATTACKER
            && let Some(damage) = object_packet
            && damage > 0
        {
            world.apply_attach_effect_reflect_damage(
                target_id,
                attacker_id,
                event.source_house,
                event.warhead_ref,
                damage,
                rules,
                overlay_registry,
                run.effects(),
            );
            let source_house = event.source_house.or_else(|| {
                world
                    .substrate
                    .entities
                    .get(attacker_id)
                    .map(|attacker| attacker.owner())
            });
            record_phobos_attach_damage(
                &mut world.substrate.entities,
                &world.interner,
                &world.house_alliances,
                &world.houses,
                target_id,
                source_house,
                rules,
            );
        }
        if let Some(duration_frames) = postmortem_candidate {
            let current_frame = current_tick as u32 as i32;
            let target = world
                .substrate
                .entities
                .get_mut(target_id)
                .expect("PostMortem exact-zero callbacks retain the represented target");

            target.seldom.kill_record.clear();
            target
                .building
                .pending_c4_detonation
                .arm_post_mortem(current_frame, duration_frames);

            target.lifecycle.restore_alive();
            target.health.set(1);
            target.death.restore();
            #[cfg(any(test, feature = "test-support"))]
            death
                .receiver_stage_trace
                .push(ReceiverStageTrace::PostMortem { target_id });
            break 'receiver;
        }
        if starts_berserk {

            let _ = world.assign_target_represented(target_id, None, rules, run.effects());
            let _ = world.mission_queue_exact(
                target_id,
                MissionId::from_known(MissionType::Hunt),
                0,
                world.session.binary_frame(),
                &crate::sim::mission::authority::LiveReadyInputProvider { rules },
            );
        }

        let result_one_arm =
            receive_state == damage::DamageState::Damaged && !entered_techno_death && !psychedelic;
        if result_one_arm && sound_enabled {
            for _ in 0..2 {
                if let Some(target) = world.substrate.entities.get(target_id)
                    && let Some(sound_id) = world
                        .interner
                        .object_type(target.type_ref(), rules)
                        .and_then(|object| object.damage_sound())
                {
                    let coordinate =
                        crate::sim::movement::ground_pose::position_world_coord(&target.position);
                    world.sound_events.emit(SimSoundEvent::VocAtCoord {
                        sound_id: rules.sound_name(sound_id),
                        coordinate,

                        flags: 0,
                    });
                    run.effects().flush_sound(|| world.client_world(), rules);
                }
            }
        }

        if receive_state == damage::DamageState::Yellow
            && let Some(target) = world.substrate.entities.get(target_id)
            && let Some(object) = world.interner.object_type(target.type_ref(), rules)
            && !object.voice_feedback.is_empty()
            && world.main_rng.next_range_i32_inclusive(0, 99) < 0x1E
            && house_is_human_player(&world.session, &world.houses, target.owner())
        {
            let index = (world.main_rng.next_u32() % object.voice_feedback.len() as u32) as usize;

            let coord = crate::sim::movement::ground_pose::object_get_coords(
                target,
                world.resolved_terrain.as_ref(),
            );
            let mut position = target.position;
            position.put_location(coord);
            if sound_enabled {
                world.sound_events.emit(SimSoundEvent::voc_at(
                    rules.sound_name(&object.voice_feedback[index]),
                    &position,
                ));
            }
        }

        let protected_techno_response = result_one_arm
            && attacker_id != RAD_NO_ATTACKER
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    world
                        .interner
                        .object_type(target.type_ref(), rules)
                        .is_some_and(|object| object.to_protect)
                        && world.houses.contains_key(&target.owner())
                        && !owner_is_human(&world.session, &world.houses, target.owner())
                });
        if protected_techno_response {
            respond_to_base_attack(
                world,
                rules,
                BaseDefenseResponseCallSite::ProtectedTechno,
                target_id,
                attacker_id,
                run.effects(),
            );
        }

        if rules.ares() {
            let current_damage = caller_damage.read(&world.voxel_type_damage, rules);
            world.ares_driver_kill_aftermath(
                event,
                receive_state,
                ares_initially_positive,
                current_damage,
                rules,
                overlay_registry,
                run.effects(),
            );
        }

        let uncloak_after_damage = uncloak_after_damage
            && (!rules.ares() || receive_state != damage::DamageState::Unaffected);

        #[cfg(feature = "phobos")]
        let uncloak_after_damage = uncloak_after_damage
            && world
                .interner
                .warhead_type(event.warhead_ref, rules)
                .is_some_and(|warhead| rules.decloak_damaged_targets_for(warhead));

        if uncloak_after_damage {
            start_uncloaking_for_damage(
                &mut world.substrate,
                &world.interner,
                &mut world.sound_events,
                target_id,
                rules,
                current_tick,
                sound_enabled,
            );
        }

        if latch_hostile_hit && let Some(target) = world.substrate.entities.get_mut(target_id) {
            target.seldom.ai_sell_repair.hit_by_enemy();
        }

        if let Some((category, state)) = smoke_maintenance
            && callbacks_enabled(&world.receiver_fixture)
        {
            world.apply_fatal_lifecycle_stage(
                rules,
                FatalLifecycleStage::MaintainDamageSmoke { state },
                target_id,
                category,
                crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
            );
        };
        if healing_only {
            finish_building_art_receiver(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.type_tech_levels,
                &world.building_upgrade_art_names,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.fog,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.expiry_listeners,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &world.power_states,
                &mut world.alpha_shapes,
                target_id,
                receive_state,
                building_entry_frame,
                rules,
            );
            break 'receiver;
        }

        if synchronous_retaliation {

            let attacker_id = if rules.ares() {
                world
                    .substrate
                    .entities
                    .get(attacker_id)
                    .filter(|source| source.passenger_role().in_open_transport())
                    .and_then(|source| source.passenger_role().transporter())
                    .unwrap_or(attacker_id)
            } else {
                attacker_id
            };
            let retaliates = attacker_id != RAD_NO_ATTACKER && {
                #[cfg(any(test, feature = "test-support"))]
                death
                    .receiver_stage_trace
                    .push(ReceiverStageTrace::ShouldRetaliate { target_id });
                combat_targeting::should_retaliate(
                    &world.substrate.occupancy,
                    &world.substrate.entities,
                    &world.substrate.voxel_anims,
                    &world.interner,
                    &world.terrain_objects,
                    &world.session,
                    &world.fog,
                    &world.house_alliances,
                    &world.active_wave_links,
                    &world.team_script_vm,
                    &world.houses,
                    world.resolved_terrain.as_ref(),
                    world.overlay_grid.as_ref(),
                    &world.power_states,
                    rules,
                    target_id,
                    attacker_id,
                )
            };
            if retaliates
                && retaliation_reaches(
                    &world.substrate.occupancy,
                    &world.substrate.entities,
                    &world.substrate.voxel_anims,
                    &world.interner,
                    &world.terrain_objects,
                    &world.session,
                    &world.fog,
                    &world.house_alliances,
                    &world.active_wave_links,
                    &world.houses,
                    world.resolved_terrain.as_ref(),
                    world.overlay_grid.as_ref(),
                    &world.power_states,
                    rules,
                    target_id,
                    attacker_id,
                )
            {
                world.override_mission_on_damage_response(
                    target_id,
                    attacker_id,
                    rules,
                    run.effects(),
                );
            }
            let retaliation = if retaliates {
                DamageRetaliation::Accepted
            } else {
                DamageRetaliation::Refused
            };

            let prevent_scatter = rules.ares()
                && world
                    .interner
                    .warhead_type(event.warhead_ref, rules)
                    .and_then(WarheadType::ares_combat)
                    .is_some_and(|combat| combat.prevent_scatter());
            if !prevent_scatter {
                if let Err(cause) = receive_damage_scatter(
                    &world.substrate.entities,
                    &mut world.substrate.call_follow_ups,
                    &world.interner,
                    &world.session,
                    &world.houses,
                    target_id,
                    retaliation,
                    rules,
                ) {
                    log::debug!("damaged {target_id} did not scatter: {cause}");
                }
                world.apply_call_follow_ups(rules, run.effects());
            }
        }

        if entered_techno_death
            && rules.npatch_fixes()
            && fatal_category == EntityCategory::Structure
            && event.warhead_ref == world.interner.intern(&rules.bridge_warheads.c4_name)
        {
            building_c4_alarm(
                &world.substrate.entities,
                &mut world.substrate.call_follow_ups,
                &world.interner,
                &world.terrain_objects,
                &world.session,
                &world.fog,
                &world.house_alliances,
                &mut world.sound_events,
                &world.houses,
                world.resolved_terrain.as_ref(),
                &world.super_weapons,
                target_id,
                rules,
                run.effects(),
            );
            world.apply_call_follow_ups(rules, run.effects());
        }
        if entered_techno_death {

            if fatal_category == EntityCategory::Unit
                && let Some(bunker) = world
                    .substrate
                    .entities
                    .get(target_id)
                    .and_then(|entity| entity.bunker.link().installed_in())
                && world
                    .substrate
                    .entities
                    .get(bunker)
                    .is_some_and(|building| building.category() == EntityCategory::Structure)
            {
                crate::sim::docking::bunker_link::clear_bunker(world, bunker, rules);
            }
            let mut nested = handle_death(
                world,
                run,
                &[target_id],
                std::slice::from_ref(event),
                rules,
                overlay_registry,
                building_contacts.as_deref(),
            );
            under_attack_events.append(&mut nested.under_attack_events);
            if matches!(
                fatal_category,
                EntityCategory::Unit | EntityCategory::Structure
            ) {

                let frame = world.session.binary_frame() as i32;
                let outlives = fatal_category == EntityCategory::Structure
                    && world
                        .substrate
                        .entities
                        .get(target_id)
                        .is_some_and(|building| {
                            !building.building.pending_c4_detonation.has_time_left(frame)
                        });
                if callbacks_enabled(&world.receiver_fixture) && !outlives {
                    world.apply_fatal_lifecycle_stage(
                        rules,
                        FatalLifecycleStage::AfterDeathEffects,
                        target_id,
                        fatal_category,
                        crate::sim::world::UninitContext::new(rules).with_effects(run.effects()),
                    );
                }
                if callbacks_enabled(&world.receiver_fixture) {
                    nested
                        .immediate_uninit_ids
                        .retain(|&dead_id| dead_id != target_id);
                }
            }
            death.append(nested);
        }

        if receive_state == damage::DamageState::Yellow
            && let Some(system) = world
                .substrate
                .entities
                .get(target_id)
                .filter(|target| {
                    target.category() == EntityCategory::Structure
                        && target.lifecycle.object_alive()
                })
                .and_then(|target| target.building.natural_particle_system.system())
            && let Some(sys) = world.substrate.particle_systems.get_mut(system)
        {
            sys.slow_spawning_at_yellow();
        }
        if matches!(
            receive_state,
            damage::DamageState::Yellow | damage::DamageState::Red
        ) && let Some(target) = world.substrate.entities.get(target_id)
            && target.category() == EntityCategory::Structure
            && target.lifecycle.object_alive()
        {
            if sound_enabled
                && world
                    .interner
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|object| object.damage_sound().is_none())
                && let Some(sound_id) = rules.general.building_damage_sound()
            {
                let coordinate =
                    crate::sim::movement::ground_pose::position_world_coord(&target.position);
                world.sound_events.emit(SimSoundEvent::VocAtCoord {
                    sound_id: rules.sound_name(sound_id),
                    coordinate,

                    flags: 0,
                });
                run.effects().flush_sound(|| world.client_world(), rules);
            }
            if let Some(foundation) = building_foundation.as_ref() {
                building_hit_fire::spawn(
                    world.playfield_bounds(),
                    world.playfield_size_height(),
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
                    world.path_grid.as_deref(),
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    target_id,
                    event.warhead_ref,
                    foundation,
                );
            }
        }

        if !matches!(
            receive_state,
            damage::DamageState::Unaffected | damage::DamageState::AlreadyDead
        ) && world
            .substrate
            .entities
            .get(target_id)
            .is_some_and(|target| target.category() != EntityCategory::Structure)
        {
            team_took_damage(
                &world.substrate.occupancy,
                &world.substrate.entities,
                &world.substrate.voxel_anims,
                &world.interner,
                &world.terrain_objects,
                &world.house_alliances,
                &mut world.team_script_vm,
                world.resolved_terrain.as_ref(),
                world.overlay_grid.as_ref(),
                world.session.binary_frame(),
                target_id,
                (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id),
                rules,
                overlay_registry,
            );
        }

        if let Some((damage, survivor_tail, _hostile_source)) = positive_postlude
            && survivor_tail
            && matches!(
                receive_state,
                damage::DamageState::Damaged
                    | damage::DamageState::Yellow
                    | damage::DamageState::Red
            )
        {

            let attacker_coord = (attacker_id != RAD_NO_ATTACKER)
                .then(|| world.substrate.entities.get(attacker_id))
                .flatten()
                .map(|attacker| {
                    let [x, y] =
                        crate::sim::movement::ground_pose::position_world_xy(&attacker.position);
                    (x, y)
                });

            if attacker_coord.is_some()
                && world
                    .substrate
                    .entities
                    .get(target_id)
                    .is_some_and(|target| {
                        matches!(
                            target.category(),
                            EntityCategory::Infantry
                                | EntityCategory::Unit
                                | EntityCategory::Aircraft
                        ) && crate::sim::mission::control::current_control(rules, &target.mission)
                            .is_some_and(|entry| entry.no_threat && !entry.zombie)
                    })
                && world.team_script_vm.team_of(target_id).is_none()
            {
                crate::sim::world::enter_idle_mode(
                    world,
                    target_id,
                    rules,
                    overlay_registry,
                    run.effects(),
                );
            }
            let (is_infantry, has_locomotor) =
                world
                    .substrate
                    .entities
                    .get(target_id)
                    .map_or((false, false), |target| {
                        (
                            target.category() == EntityCategory::Infantry,
                            target.locomotor.is_some(),
                        )
                    });

            let engineer_hunts = is_infantry
                && world
                    .substrate
                    .entities
                    .get(target_id)
                    .is_some_and(|target| {
                        !owner_is_human(&world.session, &world.houses, target.owner())
                            && world
                                .interner
                                .object_type(target.type_ref(), rules)
                                .is_some_and(|obj| obj.engineer)
                            && matches!(
                                target.mission.effective().known(),
                                Some(MissionType::Guard | MissionType::AreaGuard)
                            )
                    });
            if engineer_hunts && let Some(target) = world.substrate.entities.get_mut(target_id) {
                queue_entity_mission_deferred(target, MissionId::from_known(MissionType::Hunt));
            }

            if is_infantry
                && has_locomotor
                && let Some(source) = attacker_coord
                && let Err(cause) = world.infantry_scatter_from(
                    target_id,
                    source,
                    ScatterFlags::new(false, false),
                    rules,
                    overlay_registry,
                    run.effects(),
                )
            {
                log::debug!(
                    "damaged infantry {target_id} did not scatter from its source: {cause}"
                );
            }
            if let Some(target) = world.substrate.entities.get_mut(target_id)
                && let Some(obj) = world.interner.object_type(target.type_ref(), rules)
            {
                infantry::apply_fear_from_damage(
                    obj,
                    target,
                    damage,
                    attacker_coord.is_some(),
                    rules.general.condition_red,
                    rules.general.condition_yellow,
                );
            }

            if warhead_is_malicious(rules, &world.interner, event)
                && let Some(target) = world.substrate.entities.get(target_id)
                && target.category() == EntityCategory::Unit
                && world
                    .interner
                    .object_type(target.type_ref(), rules)
                    .is_some_and(|obj| obj.harvester)
            {
                let event = UnderAttackEvent {
                    rx: target.position.rx(),
                    ry: target.position.ry(),
                    owner: target.owner(),
                    victim_type: target.type_ref(),
                    own_alert: true,
                    line: crate::sim::combat::UnderAttackLine::OreMiner,
                };
                submit_under_attack_warning(
                    &world.substrate.entities,
                    &world.interner,
                    &world.session,
                    &world.fog,
                    &world.house_alliances,
                    &mut world.sound_events,
                    &world.houses,
                    world.resolved_terrain.as_ref(),
                    &world.super_weapons,
                    event,
                    rules,
                    run.effects(),
                );
            }
        }

        if !entered_techno_death
            && matches!(
                receive_state,
                damage::DamageState::Unaffected
                    | damage::DamageState::Damaged
                    | damage::DamageState::Yellow
                    | damage::DamageState::Red
            )
        {
            crate::sim::combat::unit_damage_response::unit_damage_response(
                world.playfield_bounds(),
                world.playfield_size_height(),
                &mut world.substrate,
                &world.interner,
                &world.production,
                &world.terrain_objects,
                &world.session,
                &world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &world.team_script_vm,
                &world.houses,
                world.zone_grid.as_ref(),
                world.resolved_terrain.as_ref(),
                &world.ares_tunnels,
                target_id,
                (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id),
                rules,
            );
            world.apply_call_follow_ups(rules, run.effects());
        }
        if receive_state != damage::DamageState::AlreadyDead
            && world
                .substrate
                .entities
                .get(target_id)
                .is_some_and(|target| {
                    target.category() == EntityCategory::Structure
                        && target.lifecycle.object_alive()
                })
        {

            let _ = world.building_hit_response(
                target_id,
                (attacker_id != RAD_NO_ATTACKER).then_some(attacker_id),
                receive_state,
                warhead_is_malicious(rules, &world.interner, event),
                rules,
                run.effects(),
            );
            world.apply_call_follow_ups(rules, run.effects());
        }
        finish_building_art_receiver(
            world.object_placement_scope_depth(),
            &mut world.substrate,
            &mut world.interner,
            &world.type_tech_levels,
            &world.building_upgrade_art_names,
            &mut world.terrain_objects,
            &world.ore_growth_config,
            &mut world.ore_growth_state,
            &world.session,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            &mut world.fog,
            &mut world.lifecycle_test_events,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.expiry_listeners,
            &mut world.resolved_terrain,
            &world.shared_cell_dummy,
            &mut world.overlay_grid,
            &mut world.smudge_grid,
            &mut world.dirty_cells,
            &world.power_states,
            &mut world.alpha_shapes,
            target_id,
            receive_state,
            building_entry_frame,
            rules,
        );
    }

    caller_damage.read(&world.voxel_type_damage, rules)
}

fn finish_building_art_receiver(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    type_tech_levels: &TypeTechLevels,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    fog: &mut FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    expiry_listeners: &mut ExpiryListeners,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &PowerStates,
    alpha_shapes: &mut AlphaShapes,
    target_id: u64,
    state: damage::DamageState,
    entry_frame: Option<i32>,
    rules: &RuleSet,
) {
    let Some(entry_frame) = entry_frame else {
        return;
    };
    if state == damage::DamageState::AlreadyDead {
        return;
    }
    let Some(target) = substrate.entities.get(target_id) else {
        return;
    };
    if !target.lifecycle.object_alive() {
        return;
    }
    let Some(object) = interner.object_type(target.type_ref(), rules) else {
        return;
    };
    if state != damage::DamageState::Unaffected
        || crate::sim::building_art::receiver_body_frame(
            target,
            object,
            rules,
            type_tech_levels.get(object),
        ) != entry_frame
    {
        refresh_building_damage_state(
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            fog,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            expiry_listeners,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            alpha_shapes,
            target_id,
            rules,
        );
    }
}

pub(super) fn killing_attacker(
    entities: &EntityStore,
    damage_events: &[EntityDamageEvent],
    dead_id: u64,
) -> Option<u64> {
    damage_events
        .iter()
        .rfind(|event| event.target_id == dead_id)
        .map(|event| event.attacker_id)
        .filter(|&attacker| {
            attacker != crate::sim::combat::RAD_NO_ATTACKER && entities.contains(attacker)
        })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum SpecialArmTarget {
    Object(u64),
    Cell,
    None,
}

fn run_special_detonation_arm(
    world: &mut Simulation,
    rules: &RuleSet,
    action: SpecialDetonationAction,
    detonation: &ProjectileDetonation,
    overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let owner = detonation.source_id;
    let target = match detonation.target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            SpecialArmTarget::Object(id)
        }
        ProjectileTarget::Cell { .. } | ProjectileTarget::DummyCell => SpecialArmTarget::Cell,
        ProjectileTarget::None => SpecialArmTarget::None,
    };
    let object = match target {
        SpecialArmTarget::Object(id) => Some(id),
        SpecialArmTarget::Cell | SpecialArmTarget::None => None,
    };
    match action {
        SpecialDetonationAction::OrdinaryDamage => {
            debug_assert!(false, "the ordinary arm is its caller's");
        }
        SpecialDetonationAction::Parasite => {

            if world.substrate.entities.contains(owner) {
                let victim = object.filter(|&id| {
                    world.substrate.entities.get(id).is_some_and(|target| {
                        matches!(
                            target.category(),
                            EntityCategory::Unit
                                | EntityCategory::Infantry
                                | EntityCategory::Aircraft
                        )
                    })
                });
                world.parasite_attach(owner, victim, rules, effects);
            }
        }
        SpecialDetonationAction::MindControl => {
            world.mind_control_detonation(*detonation, rules, overlay_registry, effects);
        }
        SpecialDetonationAction::Temporal => {
            let target = match target {
                SpecialArmTarget::Object(id) => {
                    crate::sim::temporal::TemporalShotTarget::Object(id)
                }
                SpecialArmTarget::Cell => crate::sim::temporal::TemporalShotTarget::Cell,
                SpecialArmTarget::None => crate::sim::temporal::TemporalShotTarget::None,
            };
            world.temporal_detonation(owner, target, rules, overlay_registry, effects);
        }
        SpecialDetonationAction::IvanBomb => {

            if rules.ares() {
                ares_ivan_bomb_detonation(
                    &mut world.substrate,
                    &world.interner,
                    &world.terrain_objects,
                    &world.house_alliances,
                    &mut world.sound_events,
                    world.resolved_terrain.as_ref(),
                    &mut world.bombs,
                    world.session.binary_frame(),
                    detonation,
                    rules,
                );
            } else {

                bomb_attach(
                    &mut world.substrate,
                    &world.interner,
                    &world.house_alliances,
                    &mut world.sound_events,
                    world.resolved_terrain.as_ref(),
                    &mut world.bombs,
                    world.session.binary_frame(),
                    owner,
                    object,
                    None,
                    rules,
                );
            }
        }
        SpecialDetonationAction::BombDisarm => {

            if let Some(id) = object {
                Simulation::bomb_defuse(
                    &mut world.substrate,
                    &mut world.bombs,
                    &mut world.sound_events,
                    id,
                );
            }
        }
        SpecialDetonationAction::NukeMaker => {
            nuke_maker(
                &mut world.substrate,
                &mut world.interner,
                &world.terrain_objects,
                &mut world.native_unique_ids,
                &world.projectiles,
                world.resolved_terrain.as_ref(),
                &world.shared_cell_dummy,
                rules,
                detonation,
            );
            world.apply_call_follow_ups(rules, effects);
        }
        SpecialDetonationAction::MakesDisguise => {

            if world.substrate.entities.contains(owner) {
                disguise_as(
                    &mut world.substrate.entities,
                    &world.interner,
                    &world.session,
                    &world.houses,
                    owner,
                    object,
                    !matches!(target, SpecialArmTarget::None),
                    rules,
                );
            }
        }
        SpecialDetonationAction::Locomotor => {

            let Some(warhead) = world
                .interner
                .warhead_type(detonation.payload.warhead, rules)
            else {
                return;
            };
            let target = match target {
                SpecialArmTarget::Object(id) => {
                    crate::sim::locomotor_lift::LocomotorShotTarget::Object(id)
                }
                SpecialArmTarget::Cell => crate::sim::locomotor_lift::LocomotorShotTarget::Cell,
                SpecialArmTarget::None => crate::sim::locomotor_lift::LocomotorShotTarget::None,
            };
            #[cfg(feature = "phobos")]
            let jumpjet_override = warhead.jumpjet_override;
            #[cfg(not(feature = "phobos"))]
            let jumpjet_override = crate::rules::jumpjet_params::JumpjetOverride::default();
            world.locomotor_detonation(
                owner,
                target,
                detonation.payload.base_damage,
                warhead.locomotor,
                &jumpjet_override,
                rules,
                overlay_registry,
                effects,
            );
        }
        SpecialDetonationAction::ElectricAssault => {
            world
                .substrate
                .electric_assault_detonation(owner, object, rules.ares());
        }
        SpecialDetonationAction::Airstrike => {
            world.airstrike_detonation(owner, object, rules, effects);
        }
        SpecialDetonationAction::DirectRocker => {
            log::debug!(
                "special detonation {action:?} from {owner} claimed with its body unported; \
                 shrapnel and area damage suppressed, the shared tail still runs"
            );
        }
    }
}

fn nuke_maker(
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    projectiles: &ProjectileStore,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
) {

    const FALL_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0xbff0_0000_0000_0000);
    let terrain = resolved_terrain;
    let target_coords = match detonation.target {
        ProjectileTarget::Entity(id) => object_get_coords(
            &substrate.entities,
            &substrate.voxel_anims,
            &*terrain_objects,
            resolved_terrain,
            id,
        ),
        ProjectileTarget::Terrain(id) => terrain_objects
            .objects()
            .get(&id)
            .map(|tree| tree.world_coord()),
        ProjectileTarget::Cell { rx, ry } => {
            Some(crate::sim::projectile::cell_ground_coord(terrain, rx, ry))
        }
        ProjectileTarget::DummyCell => Some(crate::sim::projectile::dummy_cell_ground_coord(
            &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
        )),
        ProjectileTarget::None => None,
    };
    let altitude = detonation
        .payload
        .installed_weapon()
        .and_then(|weapon| interner.weapon_type(weapon, rules))
        .and_then(|weapon| rules.weapon_projectile(weapon))
        .map_or(0, |projectile| projectile.detonation_altitude);
    let weapon = rules.weapon(NUKE_PAYLOAD_WEAPON);
    let warhead = weapon.and_then(|weapon| rules.weapon_warhead(weapon));
    let damage = weapon.map_or(0, |weapon| weapon.damage);

    let nuke_sw = rules.ares().then(|| {
        projectiles
            .get(detonation.projectile_id)
            .and_then(|bullet| bullet.ares_nuke_sw())
    });
    let (weapon, warhead, damage) = match nuke_sw
        .flatten()
        .and_then(|sw| rules.super_weapon(interner.resolve(sw)))
        .and_then(|sw| crate::sim::superweapon::nuke::ares_payload_hit(rules, sw))
    {
        Some((payload, payload_warhead, payload_damage)) => {
            (Some(payload), payload_warhead, payload_damage)
        }
        None => (weapon, warhead, damage),
    };
    let (Some(target_coords), Some(weapon), Some(warhead)) = (target_coords, weapon, warhead)
    else {
        return;
    };
    let (rx, ry) = (
        (target_coords.x / 256) as u16,
        (target_coords.y / 256) as u16,
    );
    let ground = crate::sim::projectile::cell_ground_coord(terrain, rx, ry);
    let origin = ProjectileCoord::new(ground.x, ground.y, ground.z.wrapping_add(altitude));
    let bullet_id = substrate.allocate_stable_id();
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);
    let velocity = crate::sim::projectile::launch::missile_launch_velocity(FALL_SCALE);
    let payload = ProjectilePayload::new(
        damage,
        interner.intern(&warhead.id),
        weapon
            .projectile
            .as_deref()
            .map(|name| interner.intern(name)),
        true,
    )
    .with_installed_weapon(Some(interner.intern(&weapon.id)));
    if let Some(bullet) = super::FiredBullet::launched(
        &substrate.entities,
        &*interner,
        &*terrain_objects,
        resolved_terrain,
        shared_cell_dummy,
        rules,
        native_unique_id,
        detonation.source_id,
        detonation.target,
        payload,
        weapon.speed,
        origin,
        velocity,
    ) {

        let bullet = bullet.with_ares_nuke_sw(nuke_sw.flatten());
        substrate
            .call_follow_ups
            .admit_bullet(&mut *interner, weapon, bullet_id, bullet);
    }
}

const NUKE_PAYLOAD_WEAPON: &str = "NukePayload";

pub(crate) fn area_routes_to_wall(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    overlay_registry: Option<&OverlayTypeRegistry>,
    cell: (u16, u16),
    warhead: &WarheadType,
) -> bool {
    let (Some(grid), Some(registry)) = (overlays, overlay_registry) else {
        return false;
    };
    let overlay_id = if let Some(terrain) = resolved_terrain {

        let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let identity = query.lookup((cell.0 as i16, cell.1 as i16));
        match identity {
            crate::map::cell_index::NativeCellIdentity::Real(_) => {
                let (rx, ry) = query.coord(identity);
                grid.cell(rx as u16, ry as u16).overlay_id
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => {
                u8::try_from(query.dummy_overlay_identity()).ok()
            }
        }
    } else {

        grid.cell(cell.0, cell.1).overlay_id
    };
    overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.wall && warhead_damages_wall(warhead, flags))
}

fn continue_area_damage(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    context: AreaDamageContinuation<'_>,
    area_result: AreaDamageResult,
    pings: &mut Vec<UnderAttackEvent>,
) -> DeathEffects {
    let mut death = DeathEffects::default();
    if !context.entered || area_result == AreaDamageResult::IronCurtain {
        return death;
    }
    area_rocker::apply(
        &world.substrate.occupancy,
        &mut world.substrate.entities,
        &world.interner,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        world.session.binary_frame(),
        rules,
        context.warhead,
        area_rocker::AreaRockerInput {
            impact: context.impact,
            cell: context.cell,
            damage: context.damage,
            source_id: context.source_id,
            list_layer: context.object_list_layer,
        },
    );

    let cell = world.resolved_terrain.as_ref().map(|terrain| {
        terrain.native_cell_identity((context.cell.0 as i16, context.cell.1 as i16))
    });
    if !context.routed_wall && context.warhead.wall {
        let event = BridgeDamageEvent {
            rx: context.cell.0,
            ry: context.cell.1,
            damage: context.damage,
            warhead_ref: context.warhead_ref,
            is_ion_cannon: bridge_absolute_destroyer(
                context.warhead,
                context.warhead_ref == world.rule_handles().ion_cannon,
                rules.ares(),
            ),
            impact_z_leptons: context.impact.z,
        };
        death.bridge_state_changed |= crate::sim::world::bridge_orchestrator::apply_bridge_damage_events_with_overlay_registry(
            world,
            rules,
            std::slice::from_ref(&event),
            run.effects(),
        );
    }
    let coord = crate::sim::anim_class::AnimWorldCoord {
        x: context.impact.x,
        y: context.impact.y,
        z: context.impact.z,
    };
    let position = glam::IVec3::new(coord.x, coord.y, coord.z);

    let threshold_met = !rules.ares()
        || rules
            .ares_tiberium_globals()
            .overlay_explodes(context.damage);
    if let (Some(cell), Some(registry)) = (cell, overlay_registry)
        && threshold_met
        && world.remove_exploding_overlay(cell, rules, registry, run.effects())
    {

        if let Err(error) = emit_debris_anim(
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
            &world.receiver_fixture,
            &mut world.sound_events,
            &mut world.projectiles,
            &mut world.waves,
            &mut world.houses,
            &world.effect_anims,
            &mut world.resolved_terrain,
            &world.shared_cell_dummy,
            &mut world.overlay_grid,
            &mut world.smudge_grid,
            &mut world.dirty_cells,
            &mut world.alpha_shapes,
            rules,
            rules.general.barrel_explode.as_deref(),
            coord,
            &mut death.explosion_effects,
        ) {
            log::warn!("barrel explosion animation did not construct: {error}");
        }

        if let Some(c4) = rules.warhead(&rules.bridge_warheads.c4_name) {
            let reference = world.interner.intern(&c4.id);
            let (nested, _crit_active, _area_result) = apply_area_damage_in_run(
                world,
                run,
                rules,
                overlay_registry,
                context.impact,
                rules.combat_damage.ammo_crate_damage,
                c4,
                true,
                (RAD_NO_ATTACKER, context.source_house, reference),
                pings,
            );
            death.append(nested);
        }

        for name in &rules.general.barrel_debris {
            if world.scenario_rng.next_range_u32_inclusive(0, 99) >= 15 {
                continue;
            }
            if let Some(type_id) = rules.voxel_anim_type_id_by_name(name) {
                let voxel_type = rules.voxel_anim_type(type_id);
                let inline = callbacks_enabled(&world.receiver_fixture);
                if let Err(error) = emit_debris_voxel(
                    &mut world.substrate,
                    &world.interner,
                    &mut world.terrain_objects,
                    &mut world.scenario_rng,
                    &mut world.native_unique_ids,
                    &mut world.lifecycle_test_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &world.resolved_terrain,
                    world.smudge_grid.as_ref(),
                    &mut world.alpha_shapes,
                    type_id,
                    voxel_type,
                    None,
                    position,
                    inline,
                    &mut death.voxel_debris,
                    rules,
                ) {
                    log::warn!("barrel debris did not construct: {error}");
                }
            }
            break;
        }

        if world.scenario_rng.next_range_u32_inclusive(0, 99) < 25
            && let Some(type_id) = rules
                .general
                .barrel_particle
                .as_deref()
                .and_then(|name| rules.ps_type_id_by_name(name))
            && let Some(system) = spawn_particle_system(
                &mut world.substrate,
                &world.interner,
                &mut world.terrain_objects,
                &mut world.native_unique_ids,
                &mut world.lifecycle_test_events,
                &mut world.projectiles,
                &mut world.waves,
                world.resolved_terrain.as_ref(),
                world.smudge_grid.as_ref(),
                &mut world.alpha_shapes,
                type_id,
                position,
                None,
                None,
                glam::IVec3::ZERO,
                None,
                rules,
            )
        {
            spawn_particle_in_system(
                &mut world.substrate,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                world.resolved_terrain.as_ref(),
                &mut world.alpha_shapes,
                system,
                position,
                position,
                rules,
            );
        }
    }

    world.roll_terrain_deformation(
        rules,
        context.warhead,
        context.impact,
        context.cell,
        context.damage,
        run.effects(),
    );

    if let Some(type_id) = context
        .warhead
        .particle_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name))
        && let Some(system) = spawn_particle_system(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            world.resolved_terrain.as_ref(),
            world.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            type_id,
            position,
            None,
            None,
            glam::IVec3::ZERO,
            context.source_house,
            rules,
        )
    {
        spawn_particle_in_system(
            &mut world.substrate,
            &mut world.scenario_rng,
            &mut world.native_unique_ids,
            world.resolved_terrain.as_ref(),
            &mut world.alpha_shapes,
            system,
            position,
            position,
            rules,
        );
    }

    world.explosion_ice(
        rules,
        overlay_registry,
        run.effects(),
        context.warhead,
        context.impact,
        context.cell,
    );
    death
}

pub(crate) fn ares_warhead_effect_coordinate(
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    detonation: &ProjectileDetonation,
) -> ProjectileCoord {

    ares_snapped_target(entities, terrain_objects, projectiles, terrain, detonation)
        .and_then(|target| {
            let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
            crate::sim::movement::ground_pose::target_get_coords(
                target,
                entities,
                voxel_anims,
                terrain_objects,
                cells.as_ref(),
            )
        })
        .map_or(detonation.impact, |coord| {
            ProjectileCoord::new(coord.x, coord.y, coord.z)
        })
}

fn ares_snapped_target(
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    projectiles: &ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    detonation: &ProjectileDetonation,
) -> Option<TargetKind> {
    let target = match detonation.target {
        ProjectileTarget::Entity(id) | ProjectileTarget::Terrain(id) => {
            Some(TargetKind::Entity(id))
        }
        ProjectileTarget::Cell { rx, ry } => Some(TargetKind::Cell(rx, ry)),
        ProjectileTarget::None | ProjectileTarget::DummyCell => None,
    };
    target.filter(|target| {
        object_distance_to(
            detonation.projectile_id,
            target,
            entities,
            terrain_objects,
            projectiles,
            terrain,
        )
        .is_some_and(|distance| distance < 64)
    })
}

fn ares_damage_occupants(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    detonation: &ProjectileDetonation,
    effects: &mut DeathEffects,
) -> bool {
    let current = world.projectiles.current_detonation(*detonation);
    let ProjectileTarget::Entity(building_id) = current.target else {
        return false;
    };
    let Some(building) = world
        .substrate
        .entities
        .get(building_id)
        .filter(|building| building.category() == EntityCategory::Structure)
    else {
        return false;
    };
    let Some(object) = world.object_type(building.type_ref(), rules) else {
        return false;
    };
    let ext = object.building_type_ext();
    let occupant_count = building.passenger_role().occupants().ids().len();
    let pass_through = f64::from_bits(ext.uc_pass_through.bits());
    if occupant_count == 0 || pass_through <= 0.0 {
        return false;
    }
    let subject_to_trenches = current
        .payload
        .projectile_type()
        .and_then(|id| world.interner.projectile_type(id, rules))
        .is_none_or(|projectile| projectile.bullet_type_ext.subject_to_trenches);
    if subject_to_trenches && world.scenario_rng.random_double() >= pass_through {
        return false;
    }
    let last = occupant_count as i32 - 1;
    let pick = world.scenario_rng.next_range_i32_inclusive(0, last) as usize;

    let Some(victim) = world
        .substrate
        .entities
        .get(building_id)
        .and_then(|building| {
            building
                .passenger_role()
                .occupants()
                .ids()
                .get(pick)
                .copied()
        })
    else {
        return false;
    };
    let fatal_rate = f64::from_bits(ext.uc_fatal_rate.bits());
    let multiplier = f64::from_bits(ext.uc_damage_multiplier.bits());
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(run.effects());
    if fatal_rate > 0.0 && world.scenario_rng.random_double() < fatal_rate {
        if let Some(building) = world.substrate.entities.get_mut(building_id) {
            building
                .passenger_role_mut()
                .occupants_mut()
                .remove_expired(victim);
        }
        if let Some(event) = world.substrate.entities.get(victim).and_then(|entity| {
            death_announcement_event(
                world.object_type(entity.type_ref(), rules)?,
                entity.type_ref(),
                entity.category(),
                entity.position.rx(),
                entity.position.ry(),
                entity.owner(),
                rules.ares_form(),
            )
        }) {
            dispatch_unit_lost_events(
                &mut world.interner,
                &world.session,
                &mut world.sound_events,
                &world.houses,
                &[event],
            );
        }

        crate::sim::passenger::garrison_eject::uninit_garrison_passenger_without_exit(
            &mut world.substrate.entities,
            &mut world.substrate.call_follow_ups,
            victim,
        );
        world.apply_call_follow_ups(rules, context.effects());
        refresh_spatial_threat(
            &mut world.substrate,
            &world.interner,
            &world.house_alliances,
            &mut world.houses,
            world.resolved_terrain.as_ref(),
            building_id,
            rules,
            None,
        );
    } else {

        let damage = (f64::from(current.payload.base_damage) * multiplier).ceil() as i32;
        let event = EntityDamageEvent::direct_receiver(
            victim,
            damage,
            0,
            current.source_id,
            detonation_source_house(&world.substrate.entities, &world.projectiles, &current),
            current.payload.warhead,
            ReceiverCallFlags {
                ignore_defenses: false,
                arg6: true,
            },
        );

        let mut pings = Vec::new();
        let death = commit_entities(
            world,
            run,
            &[event],
            None,
            rules,
            overlay_registry,
            &mut pings,
        );
        effects.append(death);
        effects.under_attack_events.append(&mut pings);
    }
    if let Some(building) = world.substrate.entities.get_mut(building_id) {
        building
            .passenger_role_mut()
            .occupants_mut()
            .repair_fire_index();
    }
    ares_eval_raid_status(
        &world.substrate.entities,
        &mut world.substrate.call_follow_ups,
        &world.houses,
        building_id,
    );
    world.apply_call_follow_ups(rules, run.effects());
    true
}

#[allow(clippy::too_many_arguments)]
fn emit_detonation_receivers<'r>(
    world: &mut Simulation,
    run: &mut ReceiverRun<'_>,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    detonation: &ProjectileDetonation,
    warhead: &'r WarheadType,
    out: &mut CombatEmit,
    pings: &mut Vec<UnderAttackEvent>,
) -> (Option<AreaDamageContinuation<'r>>, bool) {
    let (impact_rx, impact_ry, ..) = projectile_impact_cell(detonation.impact);

    if let Some(weapon) = detonation
        .payload
        .installed_weapon()
        .and_then(|weapon| world.interner.weapon_type(weapon, rules))
        && weapon.rad_level > 0
        && let Some(rad_warhead) = rules.weapon_warhead(weapon)
    {
        out.effects
            .rad_detonations
            .push(crate::sim::radiation::RadDetonation {
                rx: impact_rx,
                ry: impact_ry,
                rad_level: weapon.rad_level,

                spread: super::cell_spread::whole_cells(rad_warhead.cell_spread_f64),

                rad_type: weapon.rad_type.clone(),

                firing_house: world
                    .substrate
                    .entities
                    .get(detonation.source_id)
                    .map(|entity| entity.owner()),
                invoker: (detonation.source_id != 0).then_some(detonation.source_id),
            });
    }

    if rules.ares() {
        let coordinate = ares_warhead_effect_coordinate(
            &world.substrate.entities,
            &world.substrate.voxel_anims,
            &world.terrain_objects,
            &world.projectiles,
            world.resolved_terrain.as_ref(),
            detonation,
        );

        world.ares_apply_ripples([coordinate.x, coordinate.y, coordinate.z], warhead);

        let source_house = world
            .substrate
            .entities
            .get(detonation.source_id)
            .map(|source| source.owner());
        let weapon = detonation
            .payload
            .installed_weapon()
            .and_then(|weapon| world.interner.weapon_type(weapon, rules));

        let abducted = match (
            ares_snapped_target(
                &world.substrate.entities,
                &world.terrain_objects,
                &world.projectiles,
                world.resolved_terrain.as_ref(),
                detonation,
            ),
            weapon,
        ) {
            (Some(TargetKind::Entity(target)), Some(weapon)) if !weapon.ares_abductor.temporal => {
                world.ares_conduct_abduction(
                    detonation.source_id,
                    target,
                    weapon,
                    rules,
                    overlay_registry,
                    run.effects(),
                )
            }
            _ => false,
        };
        if abducted {
            world.projectiles.neuter(detonation.projectile_id);
        } else {

            let weapon_damage = weapon.map_or(0, |weapon| weapon.damage);
            world.apply_ares_iron_curtain_detonation(
                run,
                coordinate,
                source_house,
                warhead,
                weapon_damage,
                rules,
                overlay_registry,
                &mut out.effects,
            );
            world.apply_ares_emp_detonation(
                coordinate,
                Some(detonation.source_id),
                warhead,
                rules,
                run.effects(),
            );
            apply_ares_attach_effect_detonation(
                world.object_placement_scope_depth(),
                &mut world.substrate,
                &mut world.interner,
                &world.building_upgrade_art_names,
                &mut world.terrain_objects,
                &world.ore_growth_config,
                &mut world.ore_growth_state,
                &world.session,
                &mut world.scenario_rng,
                &mut world.native_unique_ids,
                &mut world.fog,
                &world.house_alliances,
                &mut world.lifecycle_test_events,
                &mut world.sound_events,
                &mut world.projectiles,
                &mut world.waves,
                &mut world.expiry_listeners,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &world.power_states,
                &mut world.alpha_shapes,
                coordinate,
                source_house,
                warhead,
                rules,
            );

            if ares_snapped_target(
                &world.substrate.entities,
                &world.terrain_objects,
                &world.projectiles,
                world.resolved_terrain.as_ref(),
                detonation,
            )
            .is_some()
                && ares_damage_occupants(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    detonation,
                    &mut out.effects,
                )
            {
                world.projectiles.neuter(detonation.projectile_id);
            }
        }

        let target = match world.projectiles.current_detonation(*detonation).target {
            ProjectileTarget::Entity(id) => Some(id),
            _ => None,
        };
        if world.apply_ares_perma_mc_detonation(
            target,
            source_house,
            warhead,
            rules,
            overlay_registry,
            run.effects(),
        ) {
            return (None, false);
        }
    }

    let special_target = SpecialDetonationTarget {
        is_unit: match detonation.target {
            ProjectileTarget::Entity(id) => world
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Unit),
            ProjectileTarget::Cell { .. }
            | ProjectileTarget::Terrain(_)
            | ProjectileTarget::None
            | ProjectileTarget::DummyCell => false,
        },
    };
    let special_action =
        projectile_special_detonation_action(SpecialDetonationFlags::of(warhead), special_target);

    match special_action {
        SpecialDetonationAction::OrdinaryDamage => {
            emit_projectile_shrapnel(
                world,
                rules,
                detonation,
                bullet_location(&world.projectiles, detonation).0,
            );

            let current = world.projectiles.current_detonation(*detonation);
            let detonation = &current;

            if let Some(web) = warhead.webby() {
                web_burst::commit_web_burst(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    detonation,
                    warhead,
                    web,
                    out,
                    pings,
                );
                return (None, false);
            }

            let source_house =
                detonation_source_house(&world.substrate.entities, &world.projectiles, detonation);
            let area = collect_area_at(
                world,
                rules,
                overlay_registry,
                detonation.impact,
                detonation.payload.area_damage(),
                warhead,
                true,
                (
                    detonation.source_id,
                    source_house,
                    detonation.payload.warhead,
                ),
                run.effects(),
            );
            #[cfg(test)]
            append_fixture_tiberium(
                &mut world.receiver_fixture,
                &mut out.effects.tiberium_reduction_requests,
            );
            #[cfg(any(test, feature = "test-support"))]
            out.effects.wall_mutations.extend(area.aoe.wall_mutations);

            #[cfg(any(test, feature = "test-support"))]
            out.effects
                .cell_target_detaches
                .extend(area.aoe.cell_target_detaches);

            #[cfg(feature = "phobos")]
            let crit_active = super::crit::detonate(
                world,
                run,
                rules,
                overlay_registry,
                warhead,
                detonation.payload.warhead,
                detonation.source_id,
                source_house,
                detonation.impact,
                match detonation.target {
                    ProjectileTarget::Entity(id) => Some(id),
                    _ => None,
                },
                &area.aoe.receivers,
                &mut out.effects,
            );
            #[cfg(not(feature = "phobos"))]
            let crit_active = false;
            out.damage_events.extend(area.aoe.receivers);

            (Some(area.continuation), crit_active)
        }
        claimed => {
            run_special_detonation_arm(
                world,
                rules,
                claimed,
                detonation,
                overlay_registry,
                run.effects(),
            );
            (None, false)
        }
    }
}

fn bullet_location(
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
) -> (ProjectileCoord, bool) {
    match projectiles.get(detonation.projectile_id) {
        Some(bullet) => (bullet.position(), bullet.on_bridge()),
        None if detonation.reason
            == crate::sim::projectile::ProjectileDetonationReason::DeathWeapon =>
        {
            (ProjectileCoord::new(0, 0, 0), false)
        }
        None => (detonation.impact, false),
    }
}

fn emit_warhead_debris(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
    out: &mut CombatEmit,
) {
    use crate::sim::voxel_anim::{
        ShpDebrisSource, debris_budget, throw_shp_debris, throw_typed_debris,
    };

    let budget = debris_budget(warhead.min_debris, warhead.max_debris, &mut *rng);
    if budget <= 0 {
        return;
    }
    let mut host = WarheadDebrisHost {
        object_placement_scope_depth,
        substrate: &mut *substrate,
        interner: &mut *interner,
        terrain_objects: &mut *terrain_objects,
        ore_growth_config,
        ore_growth_state: &mut *ore_growth_state,
        session,
        rng: &mut *rng,
        native_unique_ids_slot: &mut *native_unique_ids_slot,
        lifecycle_test_events: &mut *lifecycle_test_events,
        receiver_fixture,
        sounds: &mut *sounds,
        projectiles: &mut *projectiles,
        waves: &mut *waves,
        houses: &mut *houses,
        effect_anims,
        resolved_terrain: &mut *resolved_terrain,
        shared_cell_dummy,
        overlay_grid: &mut *overlay_grid,
        smudge_grid_slot: &mut *smudge_grid_slot,
        dirty_cells: &mut *dirty_cells,
        alpha_shapes: &mut *alpha_shapes,
        rules,
        detonation: *detonation,
        anims: &mut out.effects.explosion_effects,
        voxels: &mut out.effects.voxel_debris,
    };
    let result = if warhead.debris_types.is_empty() {
        throw_shp_debris(
            budget,
            ShpDebrisSource::RulesMetallicDebris,
            rules.general.metallic_debris.len(),
            &mut host,
        )
    } else {
        let types = rules.warhead_debris_types(warhead);
        throw_typed_debris(budget, &types, &warhead.debris_maximums, None, &mut host).map(|_| ())
    };
    if let Err(error) = result {

        log::debug!("warhead debris stopped outside verified numeric domain: {error}");
    }
}

struct WarheadDebrisHost<'w, 'r> {
    object_placement_scope_depth: u32,
    substrate: &'w mut ObjectSubstrate,
    interner: &'w mut crate::sim::intern::StringInterner,
    terrain_objects: &'w mut TerrainObjectStore,
    ore_growth_config: &'w OreGrowthConfig,
    ore_growth_state: &'w mut OreGrowthState,
    session: &'w ScenarioSession,
    rng: &'w mut crate::sim::rng::SimRng,
    native_unique_ids_slot: &'w mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &'w mut LifecycleTestEvents,
    receiver_fixture: &'w ReceiverFixture,
    sounds: &'w mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &'w mut ProjectileStore,
    waves: &'w mut WaveStore,
    houses: &'w mut Houses,
    effect_anims: &'w EffectAnims,
    resolved_terrain: &'w mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &'w SharedCellDummy,
    overlay_grid: &'w mut Option<OverlayGrid>,
    smudge_grid_slot: &'w mut Option<SmudgeGrid>,
    dirty_cells: &'w mut DirtyCells,
    alpha_shapes: &'w mut AlphaShapes,
    rules: &'r RuleSet,
    detonation: ProjectileDetonation,
    anims: &'w mut Vec<ExplosionEffect>,
    voxels: &'w mut Vec<crate::sim::voxel_anim::VoxelDebrisSpawn>,
}

impl crate::sim::voxel_anim::ShpDebrisHost for WarheadDebrisHost<'_, '_> {
    fn rng(&mut self) -> &mut SimRng {
        &mut *self.rng
    }

    fn construct_anim(
        &mut self,
        source: crate::sim::voxel_anim::ShpDebrisSource,
        index: usize,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        debug_assert_eq!(
            source,
            crate::sim::voxel_anim::ShpDebrisSource::RulesMetallicDebris
        );

        let location = bullet_location(&*self.projectiles, &self.detonation).0;
        let coord = crate::sim::anim_class::AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z.wrapping_add(20),
        };
        emit_debris_anim(
            self.object_placement_scope_depth,
            &mut *self.substrate,
            &mut *self.interner,
            &mut *self.terrain_objects,
            self.ore_growth_config,
            &mut *self.ore_growth_state,
            self.session,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            self.receiver_fixture,
            &mut *self.sounds,
            &mut *self.projectiles,
            &mut *self.waves,
            &mut *self.houses,
            self.effect_anims,
            &mut *self.resolved_terrain,
            self.shared_cell_dummy,
            &mut *self.overlay_grid,
            &mut *self.smudge_grid_slot,
            &mut *self.dirty_cells,
            &mut *self.alpha_shapes,
            self.rules,
            self.rules
                .general
                .metallic_debris
                .get(index)
                .map(String::as_str),
            coord,
            self.anims,
        )
    }
}

impl crate::sim::voxel_anim::VoxelDebrisHost for WarheadDebrisHost<'_, '_> {
    fn voxel_origin(&self) -> glam::IVec3 {

        let coord = bullet_location(&*self.projectiles, &self.detonation).0;
        glam::IVec3::new(coord.x, coord.y, coord.z)
    }

    fn construct_voxel(
        &mut self,
        type_id: crate::rules::voxel_anim_type::VoxelAnimTypeId,
        owner_house: Option<InternedId>,
        origin: glam::IVec3,
    ) -> Result<(), crate::util::native_x87::NativeX87Error> {
        let admit_inline = callbacks_enabled(self.receiver_fixture);
        emit_debris_voxel(
            &mut *self.substrate,
            &*self.interner,
            &mut *self.terrain_objects,
            &mut *self.rng,
            &mut *self.native_unique_ids_slot,
            &mut *self.lifecycle_test_events,
            &mut *self.projectiles,
            &mut *self.waves,
            &*self.resolved_terrain,
            self.smudge_grid_slot.as_ref(),
            &mut *self.alpha_shapes,
            type_id,
            self.rules.voxel_anim_type(type_id),
            owner_house,
            origin,
            admit_inline,
            self.voxels,
            self.rules,
        )
    }
}

fn emit_detonation_anim(
    world: &mut Simulation,
    rules: &RuleSet,
    detonation: &ProjectileDetonation,
    warhead: &WarheadType,
    inviso: bool,
    bright: bool,
    area_result: Option<AreaDamageResult>,
    crit_active: bool,
    out: &mut CombatEmit,
) {

    let (x, y) = if inviso && !cfg!(feature = "phobos") {
        inviso_scatter::random_direction_coord(
            cell_grid(
                world.playfield_bounds(),
                world.playfield_size_height(),
                world.resolved_terrain.as_ref(),
            ),
            &mut world.scenario_rng,
            detonation.impact.x,
            detonation.impact.y,
            0x20,
            inviso_scatter::RandomDirectionSnap::Preserve,
        )
    } else {
        (detonation.impact.x, detonation.impact.y)
    };
    let placement = ProjectileCoord::new(x, y, detonation.impact.z);

    let (selection_coordinate, on_bridge) = bullet_location(&world.projectiles, detonation);
    #[cfg(feature = "phobos")]
    let ignore_water_units = warhead
        .phobos_anim
        .conventional_ignore_units(&rules.phobos_warhead_anim);
    #[cfg(not(feature = "phobos"))]
    let ignore_water_units = false;
    let land = detonation_anim::bullet_land(
        &world.substrate.occupancy,
        &world.substrate.entities,
        &world.interner,
        &world.terrain_objects,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        rules,
        selection_coordinate,
        on_bridge,
        area_result == Some(AreaDamageResult::ReceiverDispatched),
        ignore_water_units,
    );

    #[cfg(feature = "phobos")]
    let selection = detonation_anim::select_with_context(
        &mut world.interner,
        &mut world.scenario_rng,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        &world.lightning_storm,
        rules,
        warhead,
        detonation.payload.base_damage,
        land,
        selection_coordinate,
        crit_active,
    );
    #[cfg(not(feature = "phobos"))]
    let selected = detonation_anim::explosion_effect(
        &mut world.interner,
        &mut world.scenario_rng,
        world.resolved_terrain.as_ref(),
        &world.shared_cell_dummy,
        &world.lightning_storm,
        rules,
        warhead,
        detonation.payload.base_damage,
        land,
        selection_coordinate,
        placement,
        crit_active,
    );

    if bright && area_result != Some(AreaDamageResult::IronCurtain) {
        let flags = (u32::from(warhead.cl_disable_red) << 1)
            | (u32::from(warhead.cl_disable_green) << 2)
            | (u32::from(warhead.cl_disable_blue) << 3);
        out.effects
            .combat_light_requests
            .push(CombatLightRequest::Impact {
                target_id: None,
                damage: detonation.payload.base_damage,
                warhead_ref: detonation.payload.warhead,
                coord: placement,
                force_create: true,
                flags,
            });
    }
    #[cfg(feature = "phobos")]
    {
        if area_result == Some(AreaDamageResult::IronCurtain) {
            if !rules.general.weapon_nullify_anim.is_empty() {
                let type_id = world.interner.intern(&rules.general.weapon_nullify_anim);

                let effect = detonation_anim::placed_effect(type_id, placement);
                crate::sim::world::damage_consequences::admit_explosion_effect(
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
                    &mut world.houses,
                    &world.effect_anims,
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    effect,
                );
            }
        } else if let Some(selection) = selection {
            let invoker_house =
                detonation_source_house(&world.substrate.entities, &world.projectiles, detonation);
            for effect in detonation_anim::bullet_effects(
                world.playfield_bounds(),
                world.playfield_size_height(),
                &mut world.substrate.entities,
                &mut world.interner,
                &mut world.scenario_rng,
                &mut world.warhead_anim_runtime,
                &mut world.houses,
                world.resolved_terrain.as_ref(),
                &world.shared_cell_dummy,
                rules,
                warhead,
                detonation.payload.warhead,
                selection,
                inviso,
                placement,
                detonation.source_id,
                crit_active,
                invoker_house,
            ) {
                crate::sim::world::damage_consequences::admit_explosion_effect(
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
                    &mut world.houses,
                    &world.effect_anims,
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    effect,
                );
            }
        }
    }
    #[cfg(not(feature = "phobos"))]
    {
        let effect = if area_result == Some(AreaDamageResult::IronCurtain) {
            (!rules.general.weapon_nullify_anim.is_empty()).then(|| {
                let type_id = world.interner.intern(&rules.general.weapon_nullify_anim);

                detonation_anim::placed_effect(type_id, placement)
            })
        } else {
            selected
        };
        if let Some(effect) = effect {
            crate::sim::world::damage_consequences::admit_explosion_effect(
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
                &mut world.houses,
                &world.effect_anims,
                &mut world.resolved_terrain,
                &world.shared_cell_dummy,
                &mut world.overlay_grid,
                &mut world.smudge_grid,
                &mut world.dirty_cells,
                &mut world.alpha_shapes,
                rules,
                effect,
            );
        }
    }
}

pub(crate) fn commit_projectile_detonations_inline(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    projectile_detonations: &[ProjectileDetonation],
    emit: &mut CombatEmit,
    under_attack_events: &mut Vec<UnderAttackEvent>,
) {
    for request in projectile_detonations {
        let current = world.projectiles.current_detonation(*request);
        let detonation = &current;
        let Some(warhead) = world
            .interner
            .warhead_type(detonation.payload.warhead, rules)
        else {
            log::warn!(
                "Projectile {} dropped: missing serialized warhead {}",
                detonation.projectile_id,
                detonation.payload.warhead
            );
            continue;
        };
        let projectile_type = detonation
            .payload
            .projectile_type()
            .and_then(|projectile| world.interner.projectile_type(projectile, rules));

        let single_detonation = matches!(
            detonation.reason,
            crate::sim::projectile::ProjectileDetonationReason::DeathWeapon
                | crate::sim::projectile::ProjectileDetonationReason::AttachEffectShot
        );

        let (clusters, cluster_draws) = match projectile_type {
            Some(projectile) if !projectile.airburst_arm() && !single_detonation => {
                (projectile.cluster.max(0), true)
            }
            _ => (1, false),
        };
        let mut coordinate = detonation.impact;

        let represented_bullet = world.projectiles.get(detonation.projectile_id).is_some();
        for _ in 0..clusters {

            let shake_x = (warhead.shake_x_lo != 0 || warhead.shake_x_hi != 0).then(|| {
                world
                    .main_rng
                    .next_range_i32_inclusive(warhead.shake_x_lo, warhead.shake_x_hi)
            });
            let shake_y = (warhead.shake_y_lo != 0 || warhead.shake_y_hi != 0).then(|| {
                world
                    .main_rng
                    .next_range_i32_inclusive(warhead.shake_y_lo, warhead.shake_y_hi)
            });
            if shake_x.is_some() || shake_y.is_some() {
                world
                    .screen_shake_updates
                    .emit(crate::sim::combat::ScreenShakeUpdate {
                        x: shake_x,
                        y: shake_y,
                    });
            }
            let clustered = world.projectiles.current_detonation(ProjectileDetonation {
                impact: coordinate,
                ..*detonation
            });
            let damage_start = emit.damage_events.len();
            let explosion_start = emit.effects.explosion_effects.len();
            let smudge_start = emit.effects.smudge_spawn_requests.len();
            let (area_continuation, crit_active) = emit_detonation_receivers(
                world,
                run,
                rules,
                overlay_registry,
                &clustered,
                warhead,
                emit,
                under_attack_events,
            );
            let outer_explosion_effects = emit.effects.explosion_effects.split_off(explosion_start);
            let outer_anim_requests = emit.effects.smudge_spawn_requests.split_off(smudge_start);
            let (inline_death, area_result) = commit_area_with_dispatch(
                world,
                run,
                &emit.damage_events[damage_start..],
                rules,
                overlay_registry,
                under_attack_events,
            );
            emit.effects.append(inline_death);
            if let Some(context) = area_continuation {
                let tail = continue_area_damage(
                    world,
                    run,
                    rules,
                    overlay_registry,
                    context,
                    area_result,
                    under_attack_events,
                );
                emit.effects.append(tail);
            }
            emit.effects
                .explosion_effects
                .extend(outer_explosion_effects);

            if area_continuation.is_some()
                && represented_bullet
                && (world.projectiles.get(detonation.projectile_id).is_none()
                    || world
                        .substrate
                        .pending_delete
                        .contains_object(&detonation.projectile_id))
            {
                commit_smudges(
                    world,
                    rules,
                    overlay_registry,
                    outer_anim_requests,
                    &mut emit.effects.smudge_spawn_requests,
                );
                break;
            }
            let anim_start = emit.effects.smudge_spawn_requests.len();
            let live_tail = world.projectiles.current_detonation(clustered);
            let inviso = live_tail
                .payload
                .projectile_type()
                .and_then(|id| world.interner.projectile_type(id, rules))
                .is_some_and(|kind| kind.inviso);
            emit_detonation_anim(
                world,
                rules,
                &live_tail,
                warhead,
                inviso,
                live_tail.payload.bright(),
                area_continuation.map(|_| area_result),
                crit_active,
                emit,
            );
            let mut anim_requests = outer_anim_requests;
            anim_requests.extend(emit.effects.smudge_spawn_requests.split_off(anim_start));
            commit_smudges(
                world,
                rules,
                overlay_registry,
                anim_requests,
                &mut emit.effects.smudge_spawn_requests,
            );

            if area_continuation.is_none() || area_result != AreaDamageResult::IronCurtain {
                emit_warhead_debris(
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
                    &world.receiver_fixture,
                    &mut world.sound_events,
                    &mut world.projectiles,
                    &mut world.waves,
                    &mut world.houses,
                    &world.effect_anims,
                    &mut world.resolved_terrain,
                    &world.shared_cell_dummy,
                    &mut world.overlay_grid,
                    &mut world.smudge_grid,
                    &mut world.dirty_cells,
                    &mut world.alpha_shapes,
                    rules,
                    &live_tail,
                    warhead,
                    emit,
                );
                #[cfg(feature = "phobos")]
                super::phobos_airburst::emit(world, rules, &live_tail);
                #[cfg(not(feature = "phobos"))]
                super::airburst::emit(world, rules, &live_tail);
            }
            if cluster_draws {
                coordinate = projectile_next_cluster_coord(
                    cell_grid(
                        world.playfield_bounds(),
                        world.playfield_size_height(),
                        world.resolved_terrain.as_ref(),
                    ),
                    detonation.impact,
                    &mut world.scenario_rng,
                );
            }
        }

    }
}

pub(crate) fn commit_projectiles(
    world: &mut Simulation,
    run: &mut ReceiverRun,
    detonations: &[ProjectileDetonation],
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
) -> LogicProjectileCommit {
    let mut emit = CombatEmit::default();
    let mut under_attack_events = Vec::new();
    commit_projectile_detonations_inline(
        world,
        run,
        rules,
        overlay_registry,
        detonations,
        &mut emit,
        &mut under_attack_events,
    );

    debug_assert!(emit.remove_attack.is_empty());
    debug_assert!(emit.fire_events.is_empty());
    debug_assert!(emit.spawn_target_updates.is_empty());

    LogicProjectileCommit {
        effects: emit.effects,
        under_attack_events,
    }
}

#[inline]
pub(super) fn callbacks_enabled(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(test))]
    let _ = receiver_fixture;
    #[cfg(test)]
    if receiver_fixture.is_some() {
        return false;
    }
    true
}

#[inline]
fn receiver_tick(receiver_fixture: &ReceiverFixture, binary_frame: u32) -> u64 {
    #[cfg(not(test))]
    let _ = receiver_fixture;
    #[cfg(test)]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.current_tick;
    }
    u64::from(binary_frame)
}

fn start_uncloaking_for_damage(
    substrate: &mut ObjectSubstrate,
    interner: &crate::sim::intern::StringInterner,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    target_id: u64,
    rules: &RuleSet,
    current_tick: u64,
    sound_enabled: bool,
) {
    let now = current_tick as i32;
    let object = substrate
        .entities
        .get(target_id)
        .and_then(|target| interner.object_type(target.type_ref(), rules));
    let cloaking_speed = object.map_or(1, |object| object.cloaking_speed);
    let cloaking_stages = object.map_or(rules.general.cloaking_stages, |object| {
        object.cloaking_stages(rules.general.cloaking_stages)
    });
    let surfaced = substrate.update_cloak(target_id, |cloak| {
        cloak.start_uncloaking(now, cloaking_speed, cloaking_stages, false)
    });
    if surfaced.is_some_and(|result| result.play_sound) && sound_enabled {
        emit_configured_cloak_sound(&*substrate, &mut *sounds, target_id, rules, object, true);
    }
}

#[inline]
pub(super) fn sound_enabled_in(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(test))]
    let _ = receiver_fixture;
    #[cfg(test)]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.sound_enabled;
    }
    true
}

#[inline]
pub(super) fn fog_enabled_in(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(test))]
    let _ = receiver_fixture;
    #[cfg(test)]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.fog_enabled;
    }
    true
}

#[inline]
pub(super) fn radiation_enabled(receiver_fixture: &ReceiverFixture) -> bool {
    #[cfg(not(test))]
    let _ = receiver_fixture;
    #[cfg(test)]
    if let Some(fixture) = receiver_fixture.as_ref() {
        return fixture.radiation_enabled;
    }
    true
}

fn detonation_source_house(
    entities: &EntityStore,
    projectiles: &ProjectileStore,
    detonation: &ProjectileDetonation,
) -> Option<InternedId> {
    #[cfg(not(feature = "phobos"))]
    let _ = projectiles;
    entities
        .get(detonation.source_id)
        .map(|source| source.owner())
        .or_else(|| {
            #[cfg(feature = "phobos")]
            {
                detonation.payload.source_house().or_else(|| {
                    projectiles
                        .get(detonation.projectile_id)
                        .filter(|projectile| projectile.source_id() == detonation.source_id)
                        .and_then(|projectile| projectile.phobos_firer_house())
                })
            }
            #[cfg(not(feature = "phobos"))]
            {
                None
            }
        })
}

#[cfg(test)]
fn append_fixture_tiberium(
    receiver_fixture: &mut ReceiverFixture,
    out: &mut Vec<TiberiumReductionRequest>,
) {
    if let Some(fixture) = receiver_fixture.as_mut() {
        out.append(&mut fixture.deferred_tiberium);
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "ifv_area_receipt_tests.rs"]
mod ifv_area_receipt_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "nuke_maker_tests.rs"]
mod nuke_maker_tests;

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "building_hit_fire_tests.rs"]
mod building_hit_fire_tests;

#[cfg(all(test, tests_sim_combat_d_z, feature = "phobos"))]
#[path = "phobos_bullet_init_tests.rs"]
mod phobos_bullet_init_tests;

fn warhead_damages_wall(
    warhead: &WarheadType,
    wall_flags: &crate::rules::overlay_types::OverlayTypeFlags,
) -> bool {
    warhead.wall || warhead.wall_absolute_destroyer || (warhead.wood && wall_flags.armor_is_wood)
}
