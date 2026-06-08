use super::{FrameEffects, SimFireEvent, SimSoundEvent, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::EffectAnims;
use crate::sim::anim_class::effect_anim_constructor;
use crate::sim::anim_class::spawn_anim_at_world_with_constructor;
use crate::sim::anim_class::spawn_combat_explosion_anim_with_z_adjust;
use crate::sim::combat::destruction_effects::admit_death_anim;
use crate::sim::combat::{DeathEffects, UnderAttackEvent};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::houses::Houses;
#[cfg(all(test, tests_sim_world_c_o))]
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
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::sim_combat_commit::dispatch_unit_lost_events;
use crate::sim::world::sim_navigation_rebuild::finish_terrain_navigation_changes;
use crate::sim::world::sim_object_admission::admit_death_debris;

enum DamageDelivery {
    Immediate,
    Ordinary { fire_events: Vec<SimFireEvent> },
}

#[must_use]
pub(crate) struct DamageConsequences {
    effects: DeathEffects,
    terrain_navigation_changed_cells: Vec<(u16, u16)>,
    delivery: DamageDelivery,
}

#[derive(Default)]
pub struct DamageCommitReceipt {
    pub(crate) area_result: Option<crate::sim::combat::world_receiver::AreaDamageResult>,
    pub(super) structure_destroyed: bool,
    pub(crate) bridge_state_changed: bool,
}

impl DamageCommitReceipt {

    pub(crate) fn retain_frame_notifications(self, effects: &mut DeathEffects) {
        effects.structure_destroyed |= self.structure_destroyed;
        effects.bridge_state_changed |= self.bridge_state_changed;
    }
}

impl DamageConsequences {
    #[cfg(test)]
    pub(super) fn finish_navigation(&mut self, cells: Vec<(u16, u16)>) {
        self.terrain_navigation_changed_cells = cells;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn effects(&self) -> &DeathEffects {
        &self.effects
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn append_tail_for_test(
        &mut self,
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
    ) {
        effects.under_attack_events = under_attack_events;
        self.effects.append(effects);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn prepend_live_fire_events_for_test(&mut self, mut earlier: Vec<SimFireEvent>) {
        if let DamageDelivery::Ordinary { fire_events } = &mut self.delivery {
            earlier.append(fire_events);
            *fire_events = earlier;
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn fire_events(&self) -> &[SimFireEvent] {
        match &self.delivery {
            DamageDelivery::Ordinary { fire_events, .. } => fire_events,
            DamageDelivery::Immediate => &[],
        }
    }

    pub(super) fn immediate(
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
    ) -> Self {

        effects.under_attack_events = under_attack_events;
        Self {
            effects,
            terrain_navigation_changed_cells,
            delivery: DamageDelivery::Immediate,
        }
    }

    #[cfg(test)]
    pub(crate) fn ordinary(
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
        fire_events: Vec<SimFireEvent>,
    ) -> Self {

        effects.rad_detonations.clear();
        effects.death_sounds.clear();
        Self::live_fire(
            effects,
            under_attack_events,
            terrain_navigation_changed_cells,
            fire_events,
        )
    }

    pub(crate) fn live_fire(
        mut effects: DeathEffects,
        under_attack_events: Vec<UnderAttackEvent>,
        terrain_navigation_changed_cells: Vec<(u16, u16)>,
        fire_events: Vec<SimFireEvent>,
    ) -> Self {
        effects.under_attack_events = under_attack_events;
        Self {
            effects,
            terrain_navigation_changed_cells,
            delivery: DamageDelivery::Ordinary { fire_events },
        }
    }

    fn carries_nothing(&self) -> bool {
        let DeathEffects {
            despawned_ids: _,
            immediate_uninit_ids,
            structure_destroyed,
            explosion_effects,
            voxel_debris,
            combat_light_requests,
            bridge_state_changed,
            #[cfg(any(test, feature = "test-support"))]
                wall_mutations: _,
            #[cfg(any(test, feature = "test-support"))]
                cell_target_detaches: _,
            #[cfg(any(test, feature = "test-support"))]
            tiberium_reduction_requests,
            death_sounds,
            smudge_spawn_requests,
            rad_detonations,
            under_attack_events,
            unit_lost_events,
            #[cfg(any(test, feature = "test-support"))]
                receiver_stage_trace: _,
        } = &self.effects;
        #[cfg(any(test, feature = "test-support"))]
        if !tiberium_reduction_requests.is_empty() {
            return false;
        }
        immediate_uninit_ids.is_empty()
            && !structure_destroyed
            && explosion_effects.is_empty()
            && voxel_debris.is_empty()
            && combat_light_requests.is_empty()
            && !bridge_state_changed
            && death_sounds.is_empty()
            && smudge_spawn_requests.is_empty()
            && rad_detonations.is_empty()
            && under_attack_events.is_empty()
            && unit_lost_events.is_empty()
            && self.terrain_navigation_changed_cells.is_empty()
            && match &self.delivery {
                DamageDelivery::Immediate => true,
                DamageDelivery::Ordinary { fire_events } => fire_events.is_empty(),
            }
    }

    pub(super) fn commit(
        self,
        world: &mut Simulation,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) -> DamageCommitReceipt {

        if self.carries_nothing()
            && !commit_work_pending(world.overlay_grid.as_ref(), world.smudge_grid.as_ref())
        {
            return DamageCommitReceipt::default();
        }
        let Self {
            mut effects,
            terrain_navigation_changed_cells,
            delivery,
        } = self;
        let ordinary = matches!(&delivery, DamageDelivery::Ordinary { .. });
        for &dead_id in &effects.immediate_uninit_ids {
            world.uninit_with_context(
                dead_id,
                UninitContext::new(rules).with_effects(frame_effects),
            );
        }

        let bridge_state_changed = effects.bridge_state_changed;
        #[cfg(any(test, feature = "test-support"))]
        debug_assert!(effects.tiberium_reduction_requests.is_empty());
        for detonation in effects.rad_detonations.drain(..) {
            world.radiation.apply_detonation(
                detonation,
                world.session.binary_frame(),
                &world.session.theater(),
                rules,
                world.resolved_terrain.as_ref(),
                &mut world.lighting_sources,
            );
        }

        finish_terrain_navigation_changes(
            world.playfield_bounds(),
            &world.substrate.entities,
            &world.interner,
            *world.object_placement_scope_depth,
            &mut world.zone_grid,
            &mut world.path_grid,
            &mut world.structure_navigation_cells,
            world.resolved_terrain.as_ref(),
            world.bridge_state.as_ref(),
            &mut world.overlay_grid,
            &mut world.dirty_cells,
            rules,
            &terrain_navigation_changed_cells,
        );

        admit_death_debris(
            &mut world.substrate,
            &world.interner,
            &mut world.terrain_objects,
            &mut world.native_unique_ids,
            &mut world.lifecycle_test_events,
            &mut world.projectiles,
            &mut world.waves,
            &world.resolved_terrain,
            world.smudge_grid.as_ref(),
            &mut world.alpha_shapes,
            std::mem::take(&mut effects.voxel_debris),
            rules,
        );

        for fx in std::mem::take(&mut effects.explosion_effects) {
            admit_explosion_effect(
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
                fx,
            );
        }

        if !effects.combat_light_requests.is_empty() {
            world
                .combat_light_requests
                .emit_all(effects.combat_light_requests.drain(..));
        }

        if let DamageDelivery::Ordinary { fire_events, .. } = delivery
            && !fire_events.is_empty()
        {
            world.fire_events.emit_all(fire_events);
        }
        for (die_sound_id, location) in effects.death_sounds.drain(..) {
            world.sound_events.emit(SimSoundEvent::EntityDied {
                die_sound_id,
                world: location,
            });
        }
        Simulation::dispatch_under_attack_events(
            &world.interner,
            &world.session,
            &world.house_alliances,
            &mut world.sound_events,
            &world.houses,
            &effects.under_attack_events,
            rules,
        );
        dispatch_unit_lost_events(
            &mut world.interner,
            &world.session,
            &mut world.sound_events,
            &world.houses,
            &effects.unit_lost_events,
        );
        debug_assert!(effects.smudge_spawn_requests.is_empty());
        if ordinary {
            Simulation::flush_smudge_dirty(&mut world.smudge_grid, &mut world.dirty_cells);
        }

        if effects.structure_destroyed {
            world.navigation_requests.structure_left();
        }
        if bridge_state_changed {
            world.navigation_requests.bridge_changed();
        }
        DamageCommitReceipt {
            area_result: None,
            structure_destroyed: effects.structure_destroyed,
            bridge_state_changed,
        }
    }
}

pub(super) fn commit_work_pending(
    overlays: Option<&OverlayGrid>,
    smudge_grid: Option<&SmudgeGrid>,
) -> bool {
    overlays.is_some_and(|grid| grid.has_synchronous_navigation_cells())
        || smudge_grid.is_some_and(|grid| grid.has_dirty())
}

pub(crate) fn admit_explosion_effect(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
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
    fx: crate::sim::combat::ExplosionEffect,
) {
    match fx.death {
        Some(spawn) => {
            admit_death_anim(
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
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                fx.shp_name,
                spawn,
            );
        }
        None => {
            spawn_combat_explosion_anim_with_z_adjust(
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
                &*houses,
                effect_anims,
                resolved_terrain,
                shared_cell_dummy,
                overlay_grid,
                smudge_grid_slot,
                dirty_cells,
                alpha_shapes,
                rules,
                fx.shp_name,
                fx.rx,
                fx.ry,
                fx.sub_x,
                fx.sub_y,
                fx.z,
                fx.world_z,
                fx.z_adjust,
                fx.owner_house,

                false,
            );
        }
    }
}

const MUZZLE_ANIM_DRAW_FLAGS: u32 = 0x600;

pub(crate) fn admit_muzzle_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut crate::sim::intern::StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    effect_anims: &EffectAnims,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    event: &SimFireEvent,
) {
    let Some(type_name) = event.muzzle_anim else {
        return;
    };
    let coord = crate::sim::anim_class::AnimWorldCoord {
        x: event.fire_coord.x,
        y: event.fire_coord.y,
        z: event.fire_coord.z,
    };
    let is_building = event.firer_category == EntityCategory::Structure;
    let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: MUZZLE_ANIM_DRAW_FLAGS,
        z_adjust: if is_building {
            crate::sim::combat::fire_coord::building_muzzle_z_adjust(
                event.fire_offset_y,
                event.occupied_building,
            )
        } else {
            0
        },
        reverse: false,
        owner: (!is_building).then_some(event.attacker_id),
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_name, rx, ry, sub_x, sub_y, level,
        )
    };
    let constructor = effect_anim_constructor(&*interner, effect_anims, rules, type_name);
    if let Err(error) = spawn_anim_at_world_with_constructor(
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
        constructor,
    ) {
        log::debug!(
            "muzzle anim [{}] did not construct: {error}",
            interner.resolve(type_name)
        );
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod muzzle_anim_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;

    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::projectile::ProjectileCoord;
    use crate::sim::world::display_layers::DisplayLayer;

    fn fixture(category: EntityCategory) -> (Simulation, RuleSet, u64) {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TANK\n[BuildingTypes]\n0=TOWER\n[TANK]\nStrength=100\n[TOWER]\nStrength=100\n",
        ))
        .expect("rules");

        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[GUNFIRE]\nRate=900\nScorch=yes\n[FLASH]\nRate=900\n",
        ));
        art.bind_anim_frame_count_for_test("GUNFIRE", 6);
        art.bind_anim_frame_count_for_test("FLASH", 6);

        rules.install_art_fixture(art);

        let mut sim = Simulation::new();
        let owner = sim.interner.intern("A");
        let type_ref = sim
            .interner
            .intern(if category == EntityCategory::Structure {
                "TOWER"
            } else {
                "TANK"
            });
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(GameEntity::new_at_frame_zero_for_test(
                id,
                10,
                10,
                0,
                0,
                owner,
                Health::new(100),
                type_ref,
                category,
                0,
                5,
                false,
            ));
        (sim, rules, id)
    }

    fn shot(
        interner: &mut StringInterner,
        attacker_id: u64,
        category: EntityCategory,
    ) -> SimFireEvent {
        let mut event = SimFireEvent::for_test(attacker_id);
        event.firer_category = category;
        event.muzzle_anim = Some(interner.intern("GUNFIRE"));
        event.fire_coord = ProjectileCoord::new(10 * 256 + 200, 10 * 256 + 60, 105);
        event
    }

    #[test]
    fn firer_expiry_hides_the_flash_without_converting_its_relative_coordinate() {
        let (mut sim, rules, tank) = fixture(EntityCategory::Unit);
        sim.reveal(tank);
        let event = shot(&mut sim.interner, tank, EntityCategory::Unit);
        admit_muzzle_anim(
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
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            &event,
        );
        let id = *sim.substrate.anims.iter().next().expect("muzzle anim").0;
        let relative = sim.anim(id).unwrap().world_coord();

        sim.uninit_with_rules(tank, &rules);

        let anim = sim.anim(id).expect("the anim is still stored this frame");
        assert_eq!(anim.owner_entity(), None, "the teardown detached it");
        assert!(
            anim.runtime().inactive,
            "native19B requests expiry on its next AI"
        );
        assert!(!sim.substrate.pending_delete.contains_object(&id));
        assert_eq!(
            crate::sim::anim_class::anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.resolved_terrain.as_ref(),
                id
            ),
            Some(relative),
            "expiry preserves the stored delta after clearing the owner"
        );
        assert_eq!(sim.substrate.display.layer_of(id), None);
    }

    #[test]
    fn a_presentation_flash_rides_its_firer_outside_display_and_ends_with_it() {
        let (mut sim, rules, tank) = fixture(EntityCategory::Unit);
        crate::sim::anim_class::present_effect_anims(&mut sim.effect_anims);
        sim.reveal(tank);
        let unique_before =
            crate::sim::native_identity::next_native_runtime_id(&mut sim.native_unique_ids);
        let mut event = shot(&mut sim.interner, tank, EntityCategory::Unit);
        event.muzzle_anim = Some(sim.interner.intern("FLASH"));
        admit_muzzle_anim(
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
            &sim.effect_anims,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            &event,
        );

        assert_eq!(
            sim.substrate.anims.iter().count(),
            0,
            "not in the Anim array"
        );
        let drawn: Vec<_> =
            crate::sim::anim_class::presentation_anims(&sim.substrate.anims).collect();
        assert_eq!(drawn.len(), 1);
        let (id, layer) = drawn[0];
        assert_eq!(
            layer,
            DisplayLayer::GROUND,
            "an attached anim draws in Ground"
        );
        assert_eq!(sim.substrate.display.layer_of(id), None);
        assert_eq!(sim.anim(id).unwrap().owner_entity(), Some(tank));
        assert!(!sim.substrate.entities.get(tank).unwrap().is_parachuted());
        assert_eq!(
            crate::sim::native_identity::next_native_runtime_id(&mut sim.native_unique_ids),
            unique_before + 1
        );
        assert!(!crate::sim::anim_class::presentation_anim_orphaned(
            &sim.substrate.entities,
            &sim.substrate.anims,
            id
        ));

        sim.uninit_with_rules(tank, &rules);
        assert!(crate::sim::anim_class::presentation_anim_orphaned(
            &sim.substrate.entities,
            &sim.substrate.anims,
            id
        ));
    }
}
