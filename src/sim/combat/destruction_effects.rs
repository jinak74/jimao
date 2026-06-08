use crate::map::entities::EntityCategory;
use crate::rules::object_type::Ability;
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::intern::InternedId;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::rng::SimRng;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

use super::{ExplosionEffect, SmudgeSpawnRequest};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::clear_building_damage_fire_slots;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::native_identity::next_native_runtime_id;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::particles::spawn::construct_destroy_smoke;
use crate::sim::projectile::ProjectileStore;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::sensor_lifecycle::ares_sensor_array_dispatch;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::cell_grid;
use crate::sim::world::cell_overlay;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::gated::ReceiverFixture;
use crate::sim::world::house_is_human_player;
use crate::sim::world::house_kind;
use crate::sim::world::rereveal_sight_to_current_house;

const DEATH_ANIM_DRAW_FLAGS: u32 = 0x600;

const CELL_EXPLOSION_SCATTER_LEPTONS: i32 = 0x40;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeathAnimSpawn {
    pub coord: AnimWorldCoord,
    pub delay: u16,

    pub draws: Option<crate::sim::anim_class::AnimConstructorDraws>,

    pub follow_up: Option<DeathAnimFollowUp>,
}

impl DeathAnimSpawn {

    pub const fn at(coord: AnimWorldCoord, delay: u16) -> Self {
        Self {
            coord,
            delay,
            draws: None,
            follow_up: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DeathAnimFollowUp {

    Owner(InternedId),

    Mutate(Option<InternedId>),

    AresMakeInfOwner {
        invoker: Option<InternedId>,
        victim: InternedId,
        killer: Option<InternedId>,
        tail: AresMakeInfTail,
    },

    Remap(crate::sim::anim_class::AnimRemap),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AresMakeInfTail {
    None,

    ClearInvokerRemap,

    MarkCellOccupancy,
}

pub(crate) fn emit_debris_anim(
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
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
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
    name: Option<&str>,
    coord: AnimWorldCoord,
    anims: &mut Vec<ExplosionEffect>,
) -> Result<(), crate::util::native_x87::NativeX87Error> {
    let native_unique_id = next_native_runtime_id(&mut *native_unique_ids_slot);

    let config = name.and_then(|name| rules.art().anim_runtime_config(name));
    let mut draws = if let Some(config) = config {
        crate::sim::anim_class::anim_constructor_draws(config, coord, &mut *rng)?
    } else {
        crate::sim::anim_class::AnimConstructorDraws {
            native_unique_id: None,
            random_rate: None,
            bounce: None,
        }
    };
    draws.native_unique_id = Some(native_unique_id);
    if let Some(name) = name {
        emit_death_anim(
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
            receiver_fixture,
            sounds,
            projectiles,
            waves,
            houses,
            effect_anims,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            anims,
            name,
            DeathAnimSpawn {
                draws: Some(draws),
                ..DeathAnimSpawn::at(coord, 0)
            },
        );
    }
    Ok(())
}

pub(crate) fn emit_death_anim(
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
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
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
    anims: &mut Vec<ExplosionEffect>,
    type_name: &str,
    spawn: DeathAnimSpawn,
) {
    let shp_name = interner.intern(type_name);
    let (rx, ry, sub_x, sub_y, z) = spawn.coord.to_cell_sub_z();
    let effect = ExplosionEffect {
        shp_name,
        rx,
        ry,
        sub_x,
        sub_y,
        z,
        world_z: spawn.coord.z,
        z_adjust: crate::sim::anim_class::COMBAT_EXPLOSION_Z_ADJUST,
        owner_house: None,
        death: Some(spawn),
    };
    if super::world_receiver::callbacks_enabled(receiver_fixture) {
        crate::sim::world::damage_consequences::admit_explosion_effect(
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
            houses,
            effect_anims,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            effect,
        );
    } else {
        anims.push(effect);
    }
}

pub(crate) fn admit_death_anim(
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
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    type_id: InternedId,
    spawn: DeathAnimSpawn,
) -> Option<crate::sim::anim_class::AnimId> {
    let (rx, ry, sub_x, sub_y, z) = spawn.coord.to_cell_sub_z();
    let descriptor = AnimClassSpawnDescriptor {
        delay: spawn.delay,
        loop_count: 1,
        draw_flags: DEATH_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    let anim = match spawn_anim_at_world_with_constructor(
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
        spawn.coord,
        spawn.draws.map_or(
            crate::sim::anim_class::AnimConstructorInput::Runtime,
            crate::sim::anim_class::AnimConstructorInput::Preconsumed,
        ),
    ) {
        Ok(anim) => anim,
        Err(error) => {
            log::debug!(
                "death anim [{}] did not construct: {error}",
                interner.resolve(type_id)
            );
            return None;
        }
    };
    match spawn.follow_up {
        None => {}
        Some(DeathAnimFollowUp::Owner(house)) => {
            substrate.set_anim_owner_house(anim, house);
        }
        Some(DeathAnimFollowUp::Mutate(house)) => {
            if let Some(house) = house {
                substrate.set_anim_owner_house(anim, house);
                substrate.anims.set_anim_house_remap(anim, house);
            }
            Simulation::anim_mark_cell_occupancy(&mut *substrate, &*resolved_terrain, anim);
        }
        Some(DeathAnimFollowUp::Remap(remap)) => {
            substrate.anims.set_anim_remap(anim, remap);
        }
        Some(DeathAnimFollowUp::AresMakeInfOwner {
            invoker,
            victim,
            killer,
            tail,
        }) => {
            let kind = ares_set_make_inf_owner(
                &mut *substrate,
                &*interner,
                &mut *rng,
                &mut *houses,
                anim,
                type_id,
                invoker,
                Some(victim),
                killer,
                rules,
            );
            match tail {
                AresMakeInfTail::None => {}
                AresMakeInfTail::ClearInvokerRemap => {
                    if kind == crate::rules::ares_warhead::HouseSelector::Invoker {
                        substrate.anims.clear_anim_remap(anim);
                    }
                }
                AresMakeInfTail::MarkCellOccupancy => {
                    Simulation::anim_mark_cell_occupancy(&mut *substrate, &*resolved_terrain, anim);
                }
            }
        }
    }
    Some(anim)
}

pub(crate) fn ares_set_make_inf_owner(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    rng: &mut SimRng,
    houses: &mut Houses,
    anim: crate::sim::anim_class::AnimId,
    type_id: InternedId,
    invoker: Option<InternedId>,
    victim: Option<InternedId>,
    killer: Option<InternedId>,
    rules: &RuleSet,
) -> crate::rules::ares_warhead::HouseSelector {
    use crate::rules::ares_warhead::HouseSelector;
    let (selector, make_infantry) = interner
        .anim_type_config(type_id, rules)
        .map_or((HouseSelector::Invoker, -1), |config| {
            (config.ares_make_infantry_owner, config.make_infantry)
        });
    let order = houses.order();
    let random_house = (selector == HouseSelector::Random && !order.is_empty()).then(|| {
        let last = order.len() as i32 - 1;
        let index = rng.next_range_i32_inclusive(0, last);
        order.get(index as usize).copied()
    });
    let Some(house) = house_kind(
        interner,
        &*houses,
        selector,
        None,
        invoker,
        killer,
        victim,
        rules,
        random_house.flatten(),
    ) else {
        return selector;
    };
    substrate.set_anim_owner_house(anim, house);
    if make_infantry > -1 {
        substrate.anims.set_anim_house_remap(anim, house);
    }
    selector
}

pub(crate) fn dropped_bomb_water_death_location(
    entities: &EntityStore,
    terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    id: u64,
) -> Option<AnimWorldCoord> {
    let entity = entities.get(id)?;
    if crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 10
        || !entity.was_dropped_as_bomb()
    {
        return None;
    }
    let location = position_world_coord(&entity.position);
    (super::detonation_anim::land_at(
        terrain,
        shared_cell_dummy,
        super::ProjectileCoord::new(location.x, location.y, location.z),
    ) == i32::from(LandType::Water.as_index()))
    .then_some(AnimWorldCoord {
        x: location.x,
        y: location.y,
        z: location.z,
    })
}

pub(crate) fn unit_dropped_bomb_water_splash(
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
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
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
    id: u64,
    anims: &mut Vec<ExplosionEffect>,
) -> bool {
    let Some(coord) = dropped_bomb_water_death_location(
        &substrate.entities,
        resolved_terrain.as_ref(),
        shared_cell_dummy,
        id,
    ) else {
        return false;
    };
    emit_death_anim(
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
        receiver_fixture,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anims,
        &rules.general.wake.name,
        DeathAnimSpawn::at(coord, 0),
    );
    if let Some(splash) = rules.combat_damage.splash_list.last() {
        emit_death_anim(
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
            receiver_fixture,
            sounds,
            projectiles,
            waves,
            houses,
            effect_anims,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            anims,
            splash,
            DeathAnimSpawn::at(
                AnimWorldCoord {
                    z: coord.z.wrapping_add(5),
                    ..coord
                },
                0,
            ),
        );
    }
    true
}

pub(crate) fn unit_sinks_on_death(
    entities: &EntityStore,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    unit_id: u64,
) -> bool {
    let Some(entity) = entities.get(unit_id) else {
        return false;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    object.naval
        && !object.underwater
        && !object.organic
        && object.weight >= rules.general.ship_sinking_weight
        && resolved_terrain.is_some_and(|terrain| {
            terrain
                .cell(entity.position.rx(), entity.position.ry())
                .is_some_and(|cell| cell.land_type == LandType::Water.as_index())
        })
        && !entity.is_warping_in()
}

impl Simulation {

    pub(crate) fn unit_death_explosion(
        &mut self,
        rules: &RuleSet,
        unit_id: u64,
        anims: &mut Vec<ExplosionEffect>,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let location = position_world_coord(&entity.position);
        let coord = AnimWorldCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        };

        let explodes = object.explodes
            || super::veterancy::has_weapon_ability(
                entity.veterancy.rank_kind(),
                object,
                Ability::Explodes,
            );
        let armed =
            object.ammo == -1 || entity.ammo().map_or(object.ammo, |ammo| ammo.current()) > 0;
        if !object.explosion_anims.is_empty() {
            let picked = pick_death_anim(&mut self.scenario_rng, &object.explosion_anims);
            let anim = if explodes && armed {
                object.explosion_anims.last().map_or(picked, String::as_str)
            } else {
                picked
            };
            emit_death_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anims,
                anim,
                DeathAnimSpawn::at(coord, 0),
            );

            if rules.ares() {
                self.ares_unit_tiberium_explosive(unit_id, rules, registry, effects);
            }
        }
        if !object.destroy_anims.is_empty() {
            let anim = pick_death_anim(&mut self.scenario_rng, &object.destroy_anims);
            emit_death_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anims,
                anim,
                DeathAnimSpawn::at(coord, 0),
            );
        }
    }
}

pub(crate) fn aircraft_death_explosion(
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
    receiver_fixture: &ReceiverFixture,
    sounds: &mut FrameChannel<SimSoundEvent>,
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
    aircraft_id: u64,
    anims: &mut Vec<ExplosionEffect>,
) {
    let Some(entity) = substrate.entities.get(aircraft_id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    if object.explosion_anims.is_empty() {
        return;
    }
    let location = position_world_coord(&entity.position);
    let anim = pick_death_anim(&mut *rng, &object.explosion_anims);
    emit_death_anim(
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
        receiver_fixture,
        sounds,
        projectiles,
        waves,
        houses,
        effect_anims,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        alpha_shapes,
        rules,
        anims,
        anim,
        DeathAnimSpawn::at(
            AnimWorldCoord {
                x: location.x,
                y: location.y,
                z: location.z,
            },
            0,
        ),
    );
}

impl Simulation {

    pub(crate) fn building_destruction_effects(
        &mut self,
        rules: &RuleSet,
        building_id: u64,
        ignore_defenses: bool,
        anims: &mut Vec<ExplosionEffect>,
        mut commit_smudge: impl FnMut(&mut Simulation, SmudgeSpawnRequest),
        effects: &mut FrameEffects<'_>,
    ) {

        clear_building_damage_fire_slots(
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &mut self.interner,
            &self.building_upgrade_art_names,
            &mut self.terrain_objects,
            &self.ore_growth_config,
            &mut self.ore_growth_state,
            &self.session,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.fog,
            &mut self.lifecycle_test_events,
            &mut self.sound_events,
            &mut self.projectiles,
            &mut self.waves,
            &mut self.expiry_listeners,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &self.power_states,
            &mut self.alpha_shapes,
            building_id,
            rules,
        );

        if rules.ares()
            && let Some(building) = self.substrate.entities.get_mut(building_id)
        {
            building.seldom.ares.display_production_to.clear();
        }

        if rules.ares() {
            ares_sensor_array_dispatch(
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &mut self.lifecycle_outputs,
                &self.houses,
                &self.power_states,
                building_id,
                false,
                rules,
                Some(rules.overlay_registry()),
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let Some(entity) = self.substrate.entities.get(building_id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let (rx, ry, z) = (
            entity.position.rx(),
            entity.position.ry(),
            entity.position.z(),
        );
        let location = position_world_coord(&entity.position);
        let owner = entity.owner();
        let selling =
            entity.mission.effective().known() == Some(crate::sim::mission::MissionType::Selling);

        if object.reveal_to_all
            && (self.session.execution_topology().is_lockstep()
                || !house_is_human_player(&self.session, &self.houses, owner))
        {

            rereveal_sight_to_current_house(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &mut self.substrate.entities,
                &mut self.substrate.discovery_follow_ups,
                &self.interner,
                &self.session,
                &mut self.fog,
                &self.house_alliances,
                &mut self.houses,
                &self.reveal_viewers,
                &self.path_grid,
                self.resolved_terrain.as_ref(),
                &mut self.dirty_cells,
                &mut self.power_states,
                &self.trigger_runtime,
                building_id,
                rules,
                true,
            );
        }

        if super::world_receiver::callbacks_enabled(&self.receiver_fixture)
            && super::world_receiver::sound_enabled_in(&self.receiver_fixture)
            && object.die_sounds.is_empty()
            && let Some(sound_id) = rules
                .general
                .building_die_sound
                .as_deref()
                .filter(|name| !name.is_empty())
        {
            self.sound_events.emit(SimSoundEvent::VocAtCoord {
                sound_id: rules.sound_name(sound_id),
                coordinate: location,
                flags: 0,
            });
            effects.flush_sound(|| self.client_world(), rules);
        }

        commit_smudge(
            self,
            building_center_smudge_request(rx, ry, i32::from(z), &object.foundation),
        );

        if !object.explosion_anims.is_empty() {
            for (cell_rx, cell_ry) in
                crate::sim::crew_survival::foundation_cells(rx, ry, &object.foundation)
            {
                let (x, y) = super::inviso_scatter::random_direction_coord(
                    cell_grid(
                        self.playfield_bounds(),
                        self.playfield_size_height(),
                        self.resolved_terrain.as_ref(),
                    ),
                    &mut self.scenario_rng,
                    i32::from(cell_rx) * 256 + 0x80,
                    i32::from(cell_ry) * 256 + 0x80,
                    CELL_EXPLOSION_SCATTER_LEPTONS,
                    super::inviso_scatter::RandomDirectionSnap::Preserve,
                );
                let delay = self.scenario_rng.next_range_u32_inclusive(0, 3) as u16;
                let anim = pick_death_anim(&mut self.scenario_rng, &object.explosion_anims);
                emit_death_anim(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.lifecycle_test_events,
                    &self.receiver_fixture,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.houses,
                    &self.effect_anims,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    anims,
                    anim,
                    DeathAnimSpawn::at(
                        AnimWorldCoord {
                            x,
                            y,
                            z: location.z,
                        },
                        delay,
                    ),
                );
            }
        }

        if object.explodes {
            for direction in [0, 2, 4, 6] {
                let (dx, dy) = crate::util::direction_tables::LEPTON_DELTAS[direction];
                let (x, y) = (location.x.wrapping_add(dx), location.y.wrapping_add(dy));

                let z = self
                    .resolved_terrain
                    .as_ref()
                    .and_then(|terrain| {
                        let cells =
                            crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
                        let ground = |x, y| {
                            crate::sim::movement::ground_pose::query_ground_height(
                                &cells,
                                crate::sim::components::DriveCoord {
                                    x,
                                    y,
                                    z: location.z,
                                },
                            )
                            .ok()
                        };
                        let source = ground(location.x, location.y)?;
                        Some(ground(x, y)?.wrapping_add(location.z.wrapping_sub(source)))
                    })
                    .unwrap_or(location.z);
                let coord = AnimWorldCoord { x, y, z };
                let explosive = self.resolved_terrain.as_ref().is_some_and(|terrain| {
                    let cell = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                        .lookup_world(coord.x, coord.y);
                    cell_overlay(
                        self.resolved_terrain.as_ref(),
                        self.overlay_grid.as_ref(),
                        cell,
                    )
                    .overlay_id
                    .and_then(|id| rules.overlay_registry().flags(id))
                    .is_some_and(|flags| flags.explodes)
                });
                if !explosive {
                    continue;
                }
                let delay = self.scenario_rng.next_range_u32_inclusive(1, 3) as u16 + 3;

                if rules.anim_type_names.contains("FIRE3") {
                    emit_death_anim(
                        self.object_placement_scope_depth(),
                        &mut self.substrate,
                        &mut self.interner,
                        &mut self.terrain_objects,
                        &self.ore_growth_config,
                        &mut self.ore_growth_state,
                        &self.session,
                        &mut self.scenario_rng,
                        &mut self.native_unique_ids,
                        &mut self.lifecycle_test_events,
                        &self.receiver_fixture,
                        &mut self.sound_events,
                        &mut self.projectiles,
                        &mut self.waves,
                        &mut self.houses,
                        &self.effect_anims,
                        &mut self.resolved_terrain,
                        &self.shared_cell_dummy,
                        &mut self.overlay_grid,
                        &mut self.smudge_grid,
                        &mut self.dirty_cells,
                        &mut self.alpha_shapes,
                        rules,
                        anims,
                        "FIRE3",
                        DeathAnimSpawn::at(coord, delay),
                    );
                }
            }
        }

        if rules.ares_form() {
            self.ares_destroy_refinery_storage(building_id, rules);
        }

        let outlives = object.explodes || selling;
        let frame = self.session.binary_frame() as i32;
        if let Some(building) = self.substrate.entities.get_mut(building_id) {
            building
                .building
                .pending_c4_detonation
                .arm_destruction(frame, if outlives { 0 } else { 8 });
            if outlives {
                let value = building.native_stage().value();
                building.restart_native_stage(value, frame, 0);
            }
        }

        if !object.destroy_anims.is_empty() {
            let anim = pick_death_anim(&mut self.scenario_rng, &object.destroy_anims);
            let (base, _) = crate::sim::movement::ground_pose::building_render_order_parts(
                crate::sim::components::DriveCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                },
                false,
                false,
            );
            let spawn = DeathAnimSpawn::at(
                AnimWorldCoord {
                    x: base.x,
                    y: base.y,
                    z: base.z,
                },
                0,
            );

            let remap = if let Some(name) = rules.loaded_custom_palette_name(object) {
                Some(crate::sim::anim_class::AnimRemap::ExtraBuildingScheme {
                    house: owner,
                    palette: self.interner.intern(name),
                })
            } else if rules.ares() {
                Some(crate::sim::anim_class::AnimRemap::House(owner))
            } else {
                None
            };
            let follow_up = remap.map(DeathAnimFollowUp::Remap);
            emit_death_anim(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &self.receiver_fixture,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.houses,
                &self.effect_anims,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anims,
                anim,
                DeathAnimSpawn { follow_up, ..spawn },
            );
        }

        construct_destroy_smoke(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.scenario_rng,
            &mut self.native_unique_ids,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            &self.resolved_terrain,
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            building_id,
            rules,
        );

        if ignore_defenses && let Some(building) = self.substrate.entities.get_mut(building_id) {
            building.building.no_survivor.mark();
        }
    }
}

pub(crate) fn pick_death_anim<'r>(rng: &mut SimRng, list: &'r [String]) -> &'r str {
    let index = (rng.next_u32() % list.len() as u32) as usize;
    &list[index]
}

#[cfg(all(test, tests_sim_combat_d_z))]
#[path = "destruction_effects_tests.rs"]
mod tests;

pub(super) fn building_center_smudge_request(
    rx: u16,
    ry: u16,
    building_z: i32,
    foundation: &crate::rules::foundation::Foundation,
) -> SmudgeSpawnRequest {
    let (foundation_w, foundation_h) = foundation.dimensions();
    SmudgeSpawnRequest::BuildingCenter {
        rx,
        ry,
        building_z,
        foundation_w,
        foundation_h,
    }
}
