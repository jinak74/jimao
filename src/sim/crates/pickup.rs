use super::effects::{self, Multiplier, UnitCrateOutcome};
use super::runtime::remove_pickup_crate;
use super::{ForcedPostPrecheckFailure, place_one_random_crate, read_crate_mark_fields};
use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::powerups::{
    POWERUP_ARMOR, POWERUP_COUNT, POWERUP_FIREPOWER, POWERUP_HEAL_BASE, POWERUP_MONEY,
    POWERUP_REVEAL, POWERUP_SPEED, POWERUP_SQUAD, POWERUP_UNIT, POWERUP_VETERAN,
};
use crate::rules::rule_policy::RulePolicy;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::components::{DriveCoord, Position};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{FrameChannel, SimSoundEvent, Simulation};
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::NativeF64Bits;

const POWERUP_CLOAK: usize = 3;
const POWERUP_DARKNESS: usize = 7;

const POWERUP_EXPLOSION: usize = 4;
const POWERUP_NAPALM: usize = 5;
const POWERUP_ICBM: usize = 12;
const POWERUP_GAS: usize = 16;
const POWERUP_TIBERIUM: usize = 17;

const LAST_DISPATCHED_SLOT: usize = 0x11;

const MCV_PREEMPT_CREDITS: i32 = 0x5DC;

const UNIT_CRATE_MAX_VEHICLES: i32 = 0x32;

const SQUAD_CRATE_MAX_INFANTRY: i32 = 0x64;

const PICKUP_ANIM_HEIGHT: i32 = 0xC8;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct PickupSelection {
    pub powerup: usize,
    pub solo_money: i32,
}

pub(super) fn select_pickup_outcome(
    rng: &mut SimRng,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    overlay_id: Option<u8>,
    stored_selection: u8,
    policy: RulePolicy,
) -> PickupSelection {
    let mut powerup = usize::from(stored_selection);
    if powerup >= POWERUP_COUNT {
        let total = rules
            .powerups
            .weights
            .iter()
            .copied()
            .fold(0_i32, i32::wrapping_add);
        let draw = rng.next_range_i32_inclusive(1, total);
        let mut cumulative = 0_i32;
        powerup = rules
            .powerups
            .weights
            .iter()
            .position(|weight| {
                cumulative = cumulative.wrapping_add(*weight);
                draw <= cumulative
            })
            .unwrap_or(POWERUP_COUNT);
    }
    let mut solo_money = 0;
    if !policy.uses_match_crates() && stored_selection == 0 {
        let crate_rules = &rules.crate_rules;
        solo_money = crate_rules.solo_crate_money;
        for (image, selection) in [
            (&crate_rules.crate_img, crate_rules.silver_crate),
            (&crate_rules.wood_crate_img, crate_rules.wood_crate),
            (&crate_rules.water_crate_img, crate_rules.water_crate),
        ] {
            if overlay_id.is_some()
                && image.as_deref().and_then(|name| registry.id_for_name(name)) == overlay_id
            {
                powerup = selection;
            }
        }
    }
    PickupSelection {
        powerup,
        solo_money,
    }
}

pub(super) fn crate_center(
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cell: (i16, i16),
    receiver: Option<NativeCellIdentity>,
) -> DriveCoord {
    if let Some((terrain, receiver)) = resolved_terrain.zip(receiver) {
        let cells = NativeCellQuery::canonical(terrain);
        if let Some((x, y, z)) = crate::sim::cell_kernel::native_cell_own_coords(receiver, &cells) {
            return DriveCoord {
                x: x as i32,
                y: y as i32,
                z: z as i32,
            };
        }
    }

    let center = crate::sim::cell_kernel::cell_center(
        crate::sim::cell_kernel::CellCoordinate {
            x: i32::from(cell.0),
            y: i32::from(cell.1),
        },
        0,
    );
    DriveCoord {
        x: center.x,
        y: center.y,
        z: center.z,
    }
}

fn crate_land_type(resolved_terrain: Option<&ResolvedTerrainGrid>, cell: (i16, i16)) -> u8 {
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return LandType::Clear.as_index();
    };
    resolved_terrain
        .and_then(|terrain| terrain.cell(rx, ry))
        .map_or(LandType::Clear.as_index(), |terrain_cell| {
            terrain_cell.land_type
        })
}

fn play_crate_sound(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    rules: &RuleSet,
    sound: Option<&str>,
    heard_by: Option<InternedId>,
    cell: (i16, i16),
    center: DriveCoord,
) {
    let Some(sound) = sound else {
        return;
    };
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return;
    };
    let position = Position::new(
        rx,
        ry,
        u8::try_from(center.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS).unwrap_or(0),
        Some(center.z),
        SimFixed::from_num(128),
        SimFixed::from_num(128),
    );
    sound_events.emit(SimSoundEvent::voc_at_for(
        rules.sound_name(sound),
        heard_by.map(|owner| [owner, owner]),
        &position,
    ));
}

fn announce_upgrade(
    sound_events: &mut FrameChannel<SimSoundEvent>,
    owners: &[InternedId],
    event: &'static str,
) {
    for &owner in owners {
        sound_events.emit(SimSoundEvent::HouseEva { owner, event });
    }
}

pub(crate) fn multiplayer_eligible_slot(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    actor_id: u64,
    land: u8,
    powerup: usize,
) -> usize {
    let Some(actor) = entities.get(actor_id) else {
        return powerup;
    };
    let Some(house) = houses.get(&actor.owner()) else {
        return powerup;
    };
    let shore = land == LandType::Water.as_index() || land == LandType::Beach.as_index();
    let object = interner.object_type(actor.type_ref(), rules);
    let eligible = match powerup {

        POWERUP_UNIT => house.tracking().vehicles() <= UNIT_CRATE_MAX_VEHICLES && !shore,

        POWERUP_SQUAD => house.tracking().infantry() <= SQUAD_CRATE_MAX_INFANTRY && !shore,

        POWERUP_CLOAK => {
            if rules.ares_form() {

                let builtin = object.is_some_and(|kind| {
                    kind.cloakable
                        || crate::sim::combat::veterancy::has_weapon_ability(
                            actor.veterancy.rank_kind(),
                            kind,
                            crate::rules::object_type::Ability::Cloak,
                        )
                });
                !builtin
                    && !actor.stealth_ability.granted()
                    && object.is_none_or(|kind| kind.cloak_allowed())
            } else {
                !actor
                    .stealth_ability
                    .active(object.is_some_and(|kind| kind.cloakable))
            }
        }

        POWERUP_ARMOR => actor.seldom.crate_multipliers.crate_armor() == NativeF64Bits::ONE,

        POWERUP_SPEED => {
            actor.foot_speed.crate_multiplier() == NativeF64Bits::ONE

                && (rules.ares() || actor.category() != EntityCategory::Aircraft)
        }

        POWERUP_FIREPOWER => {
            actor.seldom.crate_multipliers.crate_firepower() == NativeF64Bits::ONE

                && (rules.ares() || object.is_some_and(|object| {
                    crate::sim::combat::combat_weapon::is_armed(actor, object, entities, rules, interner)
                }))
        }

        POWERUP_VETERAN => {
            object.is_some_and(|object| object.trainable)
                && !crate::sim::combat::veterancy::raw_is_elite(actor.veterancy.raw())
        }
        _ => true,
    };
    let mut slot = if eligible { powerup } else { POWERUP_MONEY };

    if land == LandType::Water.as_index()
        && !rules
            .powerups
            .over_water
            .get(slot)
            .copied()
            .unwrap_or(false)
    {
        slot = POWERUP_MONEY;
    }
    slot
}

fn mcv_preempt(
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
) -> bool {
    use crate::sim::ai_buildable::first_owner_compatible;
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if house.tracking().buildings() != 0 {
        return false;
    }
    if house.economy().available_money() <= MCV_PREEMPT_CREDITS {
        return false;
    }
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    let mcv_tracked = first_owner_compatible(
        rules,
        &rules.general.base_unit_types,
        crate::rules::object_type::ObjectCategory::Vehicle,
        country_bit,
    )
    .and_then(|mcv| interner.get(&mcv.id))
    .map_or(0, |type_id| {
        house.tracking().owned_count(EntityCategory::Unit, type_id)
    });
    mcv_tracked == 0 && session.game_options().bases
}

pub(crate) fn crate_pickup_due(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
) -> bool {
    let (overlay_id, _) = read_crate_mark_fields(
        playfield_bounds,
        playfield_size_height,
        terrain,
        shared_cell_dummy,
        overlays,
        cell,
    );
    overlay_id
        .and_then(|id| registry.flags(id))
        .is_some_and(|flags| flags.crate_type)
}

pub(crate) fn pickup_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &OverlayTypeRegistry,
    cell: (i16, i16),
    actor_id: u64,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(actor) = sim.substrate.entities.get(actor_id) else {
        return true;
    };
    let owner = actor.owner();

    let receiver = sim
        .resolved_terrain
        .as_ref()
        .map(|terrain| NativeCellQuery::canonical(terrain).lookup(cell));
    let (overlay_id, _) = read_crate_mark_fields(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        cell,
    );
    let Some(overlay_id) = overlay_id else {
        return true;
    };
    let Some(flags) = registry.flags(overlay_id) else {
        return true;
    };
    if !flags.crate_type {
        return true;
    }
    let policy = sim.session.rule_policy();
    if policy.uses_match_crates()
        && sim
            .houses
            .get(&owner)
            .is_some_and(|house| house.multiplay_passive())
    {
        return true;
    }

    if flags.crate_trigger {
        let had_tag = sim.dispatch_object_tag_event(
            actor_id,
            49,
            Some(actor_id),
            None,
            crate::sim::world::UninitContext::new(rules).with_effects(frame_effects),
        );
        if had_tag
            && sim
                .substrate
                .entities
                .get(actor_id)
                .is_none_or(|actor| !actor.lifecycle.object_alive())
        {
            return false;
        }
        sim.trigger_runtime.mark_crate_pickup_event();

    }

    let Some(actor) = sim.substrate.entities.get(actor_id) else {
        return false;
    };
    let owner = actor.owner();
    let (overlay_id, stored_selection) = read_crate_mark_fields(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        cell,
    );

    let selection = select_pickup_outcome(
        &mut sim.scenario_rng,
        rules,
        registry,
        overlay_id,
        stored_selection,
        policy,
    );
    let mut powerup = selection.powerup;
    let mut preempted = false;
    if policy.uses_match_crates() {
        if mcv_preempt(&sim.interner, &sim.session, &sim.houses, rules, owner) {
            powerup = POWERUP_UNIT;
            preempted = true;
        }
        let land = crate_land_type(sim.resolved_terrain.as_ref(), cell);
        powerup = multiplayer_eligible_slot(
            &sim.substrate.entities,
            &sim.interner,
            &sim.houses,
            rules,
            actor_id,
            land,
            powerup,
        );

    }

    let _ = remove_pickup_crate(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &sim.session,
        &mut sim.scenario_rng,
        sim.resolved_terrain.as_ref(),
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.crate_authority,
        rules,
        registry,
        cell,
    );
    if policy.uses_match_crates() && sim.session.game_options().crates {
        if let Err(error) =
            place_one_random_crate(sim, rules, registry, ForcedPostPrecheckFailure::None)
        {

            log::error!("crate pickup replacement at {cell:?} stopped: {error}");
            return false;
        }
    }
    if powerup == POWERUP_SQUAD {
        powerup = POWERUP_MONEY;
    }

    if powerup >= POWERUP_COUNT {
        return true;
    }
    let magnitude = rules.powerups.magnitudes[powerup];
    let center = crate_center(sim.resolved_terrain.as_ref(), cell, receiver);
    let radius = rules.crate_rules.radius;
    let general = &rules.general;

    let mut anim_slot = powerup;
    if powerup <= LAST_DISPATCHED_SLOT {
        let mut arm = powerup;
        if arm == POWERUP_UNIT {
            let chosen = effects::choose_unit_crate_type(
                &sim.interner,
                &sim.session,
                &mut sim.scenario_rng,
                &sim.houses,
                rules,
                owner,
                preempted,
            )
            .map(|object| object.id.clone());
            let Some(type_id) = chosen else {
                return spawn_pickup_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    anim_slot,
                    cell,
                    receiver,
                );
            };
            match effects::place_unit_crate(
                sim,
                rules,
                registry,
                owner,
                &type_id,
                cell,
                center,
                frame_effects,
            ) {
                UnitCrateOutcome::Placed => {
                    play_crate_sound(
                        &mut sim.sound_events,
                        rules,
                        general.crate_unit_sound.as_deref(),
                        Some(owner),
                        cell,
                        center,
                    );
                    return false;
                }
                UnitCrateOutcome::NoObject => {
                    return spawn_pickup_anim(
                        sim.object_placement_scope_depth(),
                        &mut sim.substrate,
                        &mut sim.interner,
                        &mut sim.terrain_objects,
                        &sim.ore_growth_config,
                        &mut sim.ore_growth_state,
                        &sim.session,
                        &mut sim.scenario_rng,
                        &mut sim.native_unique_ids,
                        &mut sim.lifecycle_test_events,
                        &mut sim.sound_events,
                        &mut sim.projectiles,
                        &mut sim.waves,
                        &mut sim.resolved_terrain,
                        &sim.shared_cell_dummy,
                        &mut sim.overlay_grid,
                        &mut sim.smudge_grid,
                        &mut sim.dirty_cells,
                        &mut sim.alpha_shapes,
                        rules,
                        anim_slot,
                        cell,
                        receiver,
                    );
                }
                UnitCrateOutcome::FellBackToMoney => {

                    arm = POWERUP_MONEY;
                    anim_slot = POWERUP_MONEY;
                }
            }
        }
        match arm {
            POWERUP_MONEY => {
                let amount = effects::money_crate_amount(
                    &mut sim.scenario_rng,
                    rules,
                    selection.solo_money,
                    magnitude,
                );

                let recipient = if !policy.uses_match_crates()
                    && !sim.session.execution_topology().is_lockstep()
                    && house_is_human_player(&sim.session, &sim.houses, owner)
                {
                    sim.session.current_house()
                } else {
                    Some(owner)
                };
                if let Some(recipient) = recipient {
                    crate::sim::credit_income::add_credits(&mut sim.houses, recipient, amount);
                }

                let center = crate_center(sim.resolved_terrain.as_ref(), cell, receiver);
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_money_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_HEAL_BASE => {
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    rules.crate_rules.heal_crate_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );

                frame_effects.flush_sound(|| sim.client_world(), rules);
                effects::apply_heal_base_crate(sim, rules, Some(registry), actor_id, frame_effects);
            }
            POWERUP_DARKNESS => {
                sim.reset_shroud_for_owner(owner, rules);
            }
            POWERUP_REVEAL => {

                sim.reveal_map_for_owner(owner, rules);
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_reveal_sound.as_deref(),
                    None,
                    cell,
                    center,
                );
            }
            POWERUP_CLOAK => {
                effects::apply_cloak_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                );
            }
            POWERUP_ARMOR => {
                let owners = effects::apply_multiplier_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    magnitude,
                    Multiplier::Armor,
                );
                announce_upgrade(&mut sim.sound_events, &owners, "EVA_UnitArmorUpgraded");
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_armour_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_SPEED => {
                if super::speed::apply_speed_crate(
                    &mut sim.substrate,
                    &sim.houses,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    magnitude,
                ) {

                    let owners: Vec<InternedId> = sim
                        .houses
                        .iter()
                        .filter(|(_, house)| house.player_control())
                        .map(|(&id, _)| id)
                        .collect();
                    announce_upgrade(&mut sim.sound_events, &owners, "EVA_UnitSpeedUpgraded");
                }
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_speed_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_FIREPOWER => {
                let owners = effects::apply_multiplier_crate(
                    &mut sim.substrate,
                    rules,
                    &sim.interner,
                    center,
                    radius,
                    magnitude,
                    Multiplier::Firepower,
                );
                announce_upgrade(&mut sim.sound_events, &owners, "EVA_UnitFirePowerUpgraded");
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_fire_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }
            POWERUP_VETERAN => {
                effects::apply_veteran_crate(
                    &sim.interner,
                    &mut sim.substrate,
                    rules,
                    center,
                    radius,
                    magnitude,
                );
                play_crate_sound(
                    &mut sim.sound_events,
                    rules,
                    general.crate_promote_sound.as_deref(),
                    Some(owner),
                    cell,
                    center,
                );
            }

            POWERUP_EXPLOSION => {
                effects::apply_explosion_crate(
                    sim,
                    rules,
                    Some(registry),
                    actor_id,
                    center,
                    magnitude,
                    frame_effects,
                );
            }
            POWERUP_NAPALM => {
                effects::apply_napalm_crate(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    actor_id,
                    center,
                    magnitude,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
            }
            POWERUP_ICBM => {
                effects::apply_icbm_crate(
                    &mut sim.substrate,
                    &sim.interner,
                    &sim.session,
                    &sim.houses,
                    &mut sim.super_weapons,
                    rules,
                    owner,
                );
            }
            POWERUP_GAS => {
                effects::apply_gas_crate(
                    &mut sim.substrate.call_follow_ups,
                    &mut sim.interner,
                    sim.resolved_terrain.as_ref(),
                    rules,
                    cell,
                    magnitude,
                );
                sim.apply_call_follow_ups(rules, frame_effects);
            }
            POWERUP_TIBERIUM => {
                if let Err(error) =
                    effects::apply_tiberium_crate(sim, rules, registry, cell, center)
                {

                    log::error!("Tiberium crate failed: {error}");
                    return false;
                }
            }
            _ => {}
        }
    }
    spawn_pickup_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        anim_slot,
        cell,
        receiver,
    )
}

fn spawn_pickup_anim(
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
    slot: usize,
    cell: (i16, i16),
    receiver: Option<NativeCellIdentity>,
) -> bool {

    let Some(anim) = rules.anim_type_runtime_key_by_index(rules.powerups.animation_index(slot))
    else {
        return true;
    };
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return true;
    };

    let center = crate_center(resolved_terrain.as_ref(), cell, receiver);
    let type_name = interner.intern(&anim);
    let mut descriptor = crate::sim::components::AnimClassSpawnDescriptor::new(
        type_name,
        rx,
        ry,
        SimFixed::from_num(0),
        SimFixed::from_num(0),
        0,
    );
    descriptor.delay = 0;
    descriptor.loop_count = 1;
    descriptor.draw_flags = 0x600;
    descriptor.z_adjust = 0;
    descriptor.reverse = false;

    if let Err(error) = spawn_anim_at_world(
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
        crate::sim::anim_class::AnimWorldCoord {
            x: center.x,
            y: center.y,
            z: center.z.wrapping_add(PICKUP_ANIM_HEIGHT),
        },
    ) && !matches!(
        error,
        crate::sim::anim_class::AnimSpawnError::MissingType(_)
    ) {
        log::warn!("crate pickup anim [{anim}] did not spawn: {error}");
    }
    true
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "pickup_tests.rs"]
mod pickup_tests;

#[cfg(all(test, tests_sim_c_g))]
mod tests {
    use super::super::tests::crate_ruleset;
    use super::*;

}
