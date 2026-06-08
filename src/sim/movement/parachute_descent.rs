use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::set_anim_owner_object;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_upgrades::BuildingUpgradeArtNames;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::retain_anim_cell_light;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::entity_display_layer;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::mark_entity_put_leaving_discovery;
use crate::sim::world::lifecycle::unmark_entity_remove;

pub fn begin_parachute_descent(entities: &mut EntityStore, entity_id: u64, drop_z: i32) -> bool {
    let Some(entity) = entities.get_mut(entity_id) else {
        return false;
    };

    entity.begin_parachute_fall(drop_z);
    true
}

const PARACHUTE_ANIM_Z_LIFT_LEPTONS: i32 = 0x4B;

const PARACHUTE_ANIM_DRAW_FLAGS: u32 = 0x600;

impl crate::sim::world::Simulation {

    pub(crate) fn object_ai_fall(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<(bool, bool), crate::sim::world::FrameAdvanceError> {
        if self
            .substrate
            .entities
            .get(id)
            .is_none_or(|e| !e.is_falling_down())
        {
            return Ok((false, false));
        }
        let old_layer = entity_display_layer(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            id,
            rules,
        );
        let landed = advance_fall(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            rules.general.parachute_max_fall_rate,
            rules,
            effects,
        );
        let mut changed = false;
        if landed {
            changed =
                self.per_cell_process(id, super::PerCellReason::Arrival, rules, registry, effects)?;
            Self::wind_down_parachute_anim(&mut self.substrate, id);

            if let Some(entity) = self.substrate.entities.get_mut(id)
                && !entity.lifecycle.in_limbo()
            {
                entity.advance_fall_rate(
                    rules.general.parachute_max_fall_rate,
                    rules.general.no_parachute_max_fall_rate,
                    self.interner
                        .try_resolve(entity.type_ref())
                        .and_then(|_| self.interner.object_type(entity.type_ref(), rules)),
                    rules.ares(),
                    rules.ares_form(),
                );
            }
        }
        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|e| e.lifecycle.in_limbo())
        {
            self.substrate.display.remove(id);
            return Ok((landed, changed));
        }
        let new_layer = entity_display_layer(
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            id,
            rules,
        );
        if old_layer != new_layer
            && let Some(layer) = new_layer
        {

            Self::submit_object_display(&mut self.substrate, id, layer);
        }
        if let Some(health) = self
            .substrate
            .entities
            .get(id)
            .filter(|e| {
                !e.lifecycle.in_limbo()
                    && !e.is_falling_down()
                    && e.was_dropped_as_bomb()
                    && e.health.current() > 0
            })
            .map(|e| e.health.current())
        {

            let c4 = self.interner.intern(&rules.bridge_warheads.c4_name);
            let hit = crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                health,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                c4,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            );
            self.commit_direct_damage_receiver(rules, registry, hit, effects);
        }
        Ok((landed, changed))
    }

    #[cfg(test)]
    pub(crate) fn attach_parachute_anim(
        &mut self,
        rules: &crate::rules::ruleset::RuleSet,
        owner_id: u64,
    ) -> Option<crate::sim::anim_class::AnimId> {
        attach_parachute_anim(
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
            &mut self.sound_events,
            &mut self.lighting_sources,
            &mut self.projectiles,
            &mut self.waves,
            &self.houses,
            &mut self.resolved_terrain,
            &self.shared_cell_dummy,
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.alpha_shapes,
            rules,
            owner_id,
        )
    }
}

pub(crate) fn attach_parachute_anim(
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
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &crate::rules::ruleset::RuleSet,
    owner_id: u64,
) -> Option<crate::sim::anim_class::AnimId> {
    let owner = substrate.entities.get(owner_id)?;
    let object = interner.try_resolve(owner.type_ref()).and_then(|_| {
        interner.object_type_in_category(owner.type_ref(), owner.category().into(), rules)
    });

    if rules.ares_form()
        && owner.category().is_foot()
        && object.is_some_and(|object| object.techno_combat().roles().is_bomb())
    {
        substrate.entities.get_mut(owner_id)?.mark_parachuted_bomb();
    }
    let owner = substrate.entities.get(owner_id)?;
    let owner_house = owner.owner();
    let side = houses
        .get(&owner_house)
        .map(|house| house.side_index())
        .unwrap_or(-1);
    let country = houses
        .get(&owner_house)
        .and_then(|house| house.country())
        .map(|country| interner.resolve(country));
    let Some(canopy) = parachute_anim_name(rules, owner, object, side, country) else {
        substrate
            .entities
            .get_mut(owner_id)?
            .clear_parachute_animation();
        return None;
    };
    let type_name = interner.intern(canopy);
    let mut coord = anim_owner_coords(
        &substrate.entities,
        &*terrain_objects,
        resolved_terrain.as_ref(),
        owner_id,
    )?;
    coord.z = coord.z.wrapping_add(PARACHUTE_ANIM_Z_LIFT_LEPTONS);
    let (rx, ry, sub_x, sub_y, level) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: PARACHUTE_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        owner: None,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(
            type_name, rx, ry, sub_x, sub_y, level,
        )
    };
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
        Ok(anim_id) => {

            substrate
                .entities
                .hold_parachute_animation(owner_id, anim_id)?;
            set_anim_owner_object(
                &mut *substrate,
                &*interner,
                &mut *terrain_objects,
                resolved_terrain.as_ref(),
                anim_id,
                Some(owner_id),
                rules,
            );

            substrate.anims.set_anim_house_remap(anim_id, owner_house);
            let owner = substrate.entities.get(owner_id)?;
            retain_anim_cell_light(
                &mut *lighting_sources,
                anim_id,
                Some((owner.position.rx(), owner.position.ry())),
            );
            Some(anim_id)
        }
        Err(error) => {
            substrate
                .entities
                .get_mut(owner_id)?
                .clear_parachute_animation();

            log::debug!("parachute anim did not construct: {error}");
            None
        }
    }
}

impl crate::sim::world::Simulation {

    pub(crate) fn wind_down_parachute_anim(substrate: &mut ObjectSubstrate, owner_id: u64) {

        if let Some(anim_id) = substrate
            .entities
            .get(owner_id)
            .and_then(|owner| owner.parachute_animation())
            && let Some(anim) = substrate.anims.get_mut(anim_id)
        {
            anim.end_loops();
        }
    }
}

fn parachute_anim_name<'r>(
    rules: &'r crate::rules::ruleset::RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    object: Option<&'r crate::rules::object_type::ObjectType>,
    side: i32,
    country: Option<&str>,
) -> Option<&'r str> {

    if rules.ares()
        && entity.category().is_foot()
        && let Some(canopy) =
            object.and_then(|object| object.techno_combat().presentation().parachute_anim())
    {
        return Some(canopy);
    }

    if let Some(country) = country
        && let Some(canopy) = rules.country_parachute_anim(country)
    {
        return Some(canopy);
    }

    if let Some(override_) = rules.side_parachute_override(side) {
        return Some(override_.unwrap_or("PARACH"));
    }
    let canopy =
        if !rules.npatch() || entity.category() == crate::map::entities::EntityCategory::Infantry {
            rules.general.parachute_shp.as_deref()
        } else {
            rules
                .general
                .vehicle_parachute
                .as_deref()
                .or(rules.general.parachute_shp.as_deref())
        };

    if rules.ares() && (side < 0 || canopy.is_none()) {
        return Some("PARACH");
    }
    canopy
}

impl crate::sim::world::Simulation {

    #[cfg(test)]
    pub(crate) fn advance_fall(
        &mut self,
        stable_id: u64,
        max_fall_rate: i32,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        advance_fall(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.building_upgrade_art_names,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            &mut self.overlay_grid,
            &mut self.smudge_grid,
            &mut self.dirty_cells,
            &mut self.power_states,
            &self.trigger_runtime,
            stable_id,
            max_fall_rate,
            rules,
            effects,
        )
    }
}

pub(crate) fn advance_fall(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    building_upgrade_art_names: &BuildingUpgradeArtNames,
    session: &ScenarioSession,
    fog: &FogState,
    lifecycle_test_events: &mut LifecycleTestEvents,
    houses: &mut Houses,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    triggers: &TriggerRuntime,
    stable_id: u64,
    max_fall_rate: i32,
    rules: &crate::rules::ruleset::RuleSet,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(entity) = substrate.entities.get(stable_id) else {
        return false;
    };
    let Some(rate) = entity.is_falling_down().then(|| entity.fall_rate()) else {
        return false;
    };
    let z = crate::sim::movement::ground_pose::object_world_z_leptons(
        entity,
        resolved_terrain.as_ref(),
    )
    .wrapping_add(rate);
    let marked = entity.lifecycle.cell_marked();
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(effects);
    if marked {
        unmark_entity_remove(
            playfield_bounds,
            &mut *substrate,
            interner,
            session,
            &mut *lifecycle_test_events,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            &mut *structure_navigation_cells,
            &mut *resolved_terrain,
            bridge_state,
            &mut *overlay_grid,
            stable_id,
            context.reborrow(),
        );
    }
    if let Some(entity) = substrate.entities.get_mut(stable_id) {
        entity.position.put_z(z);
    }
    if marked {
        mark_entity_put_leaving_discovery(
            playfield_bounds,
            object_placement_scope_depth,
            substrate,
            interner,
            building_upgrade_art_names,
            session,
            fog,
            lifecycle_test_events,
            houses,
            zone_grid_slot,
            path_grid_slot,
            structure_navigation_cells,
            resolved_terrain,
            bridge_state,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            power_states,
            triggers,
            stable_id,
            context,
        );
    }
    let terrain = resolved_terrain.as_ref();
    let Some(entity) = substrate.entities.get_mut(stable_id) else {
        return false;
    };
    if crate::sim::movement::air_movement::current_fly_height(entity, terrain) > 0 {
        if !entity.lifecycle.in_limbo() {
            entity.advance_fall_rate(
                max_fall_rate,
                rules.general.no_parachute_max_fall_rate,
                interner
                    .try_resolve(entity.type_ref())
                    .and_then(|_| interner.object_type(entity.type_ref(), rules)),
                rules.ares(),
                rules.ares_form(),
            );
        }
        return false;
    }

    set_object_height(
        playfield_bounds,
        object_placement_scope_depth,
        substrate,
        interner,
        building_upgrade_art_names,
        session,
        fog,
        lifecycle_test_events,
        houses,
        zone_grid_slot,
        path_grid_slot,
        structure_navigation_cells,
        resolved_terrain,
        bridge_state,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        power_states,
        triggers,
        stable_id,
        0,
        rules,
        effects,
    );
    let Some(entity) = substrate.entities.get_mut(stable_id) else {
        return true;
    };
    entity.finish_fall();
    true
}

#[cfg(all(test, tests_sim_movement))]
mod canopy_tests {
    use super::*;
    use crate::rules::art_data::ArtRegistry;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::anim_class::AnimWorldCoord;
    use crate::sim::game_entity::GameEntity;
    use crate::sim::world::Simulation;

    fn fixture() -> (Simulation, RuleSet, u64) {
        fixture_of("[InfantryTypes]\n0=E1\n[General]\nParachute=PARACH\n[E1]\nStrength=125\n")
    }

    fn fixture_with_vehicle_parachute() -> (Simulation, RuleSet, u64) {
        fixture_of(
            "[InfantryTypes]\n0=E1\n[General]\nParachute=PARACH\n\
             VehicleParachute=VEHCHUTE\n[E1]\nStrength=125\n",
        )
    }

    fn fixture_of(rules_ini: &str) -> (Simulation, RuleSet, u64) {
        let mut rules = RuleSet::from_ini(&IniFile::from_str(rules_ini)).expect("rules");
        let mut art = ArtRegistry::from_ini(&IniFile::from_str(
            "[PARACH]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n\
             [VEHCHUTE]\nRate=900\nLoopStart=2\nLoopEnd=5\nLoopCount=-1\n",
        ));
        art.bind_anim_frame_count_for_test("PARACH", 6);
        art.bind_anim_frame_count_for_test("VEHCHUTE", 8);

        rules.install_art_fixture(art);

        let mut sim = Simulation::new();
        *sim.interner = crate::sim::intern::test_interner();
        let id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(GameEntity::test_default(id, "E1", "Americans", 10, 11));
        sim.substrate
            .entities
            .get_mut(id)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(false);
        assert!(begin_parachute_descent(
            &mut sim.substrate.entities,
            id,
            600
        ));
        (sim, rules, id)
    }

    #[test]
    fn landing_targets_the_held_canopy_and_old_expiry_keeps_its_replacement() {
        let (mut sim, rules, id) = fixture();
        let first = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .unwrap();
        let current = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .unwrap();
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            Some(current)
        );
        Simulation::wind_down_parachute_anim(&mut sim.substrate, id);
        assert_eq!(sim.anim(current).unwrap().runtime().loop_remaining, 0);
        assert_eq!(
            sim.anim(first).unwrap().runtime().loop_remaining,
            u8::MAX,
            "same owner and type do not make the old Anim the held canopy"
        );
        sim.notify_anim_pointer_expired(first);
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            Some(current)
        );
        sim.notify_anim_pointer_expired(current);
        assert_eq!(sim.entities().get(id).unwrap().parachute_animation(), None);
        assert!(
            sim.entities().get(id).unwrap().is_parachuted(),
            "the physical +84 flag is independent of the +88 reference"
        );
    }

    #[test]
    fn canopy_identity_roundtrips_and_reenters_the_expiry_index() {
        let (mut sim, rules, id) = fixture();
        let canopy = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .unwrap();

        let bytes = serde_json::to_vec(sim.entities().get(id).unwrap()).unwrap();
        let expected = sim.state_hash();
        sim.notify_anim_pointer_expired(canopy);
        assert_ne!(sim.state_hash(), expected);
        let restored: GameEntity = serde_json::from_slice(&bytes).unwrap();
        sim.substrate.entities.insert(restored);
        assert_eq!(sim.state_hash(), expected);
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            Some(canopy)
        );
        sim.notify_anim_pointer_expired(canopy);
        assert_eq!(
            sim.entities().get(id).unwrap().parachute_animation(),
            None,
            "the anim-holder index notes a restored entity's held canopy"
        );
    }

    #[test]
    fn the_canopy_is_built_75_leptons_above_the_falling_object_and_rides_it() {
        let (mut sim, rules, id) = fixture();
        let anim_id = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .expect("canopy");
        let anim = sim.anim(anim_id).unwrap();
        assert_eq!(sim.interner.resolve(anim.type_id()), "PARACH");
        assert_eq!((anim.draw_flags(), anim.z_adjust()), (0x600, 0));
        assert_eq!(anim.owner_entity(), Some(id));
        assert_eq!(
            anim.remap(),
            Some(crate::sim::anim_class::AnimRemap::House(
                sim.entities().get(id).unwrap().owner()
            )),
            "Paradrop copies the owner's ConvertClass to Anim+0xD4"
        );
        assert_eq!(
            anim.world_coord(),
            AnimWorldCoord { x: 0, y: 0, z: 75 },
            "stored owner-relative: only the lift"
        );
        let body = crate::sim::anim_class::anim_owner_coords(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            id,
        )
        .unwrap();
        assert_eq!(body.z, 600, "the object hangs at its drop Z");
        assert_eq!(
            crate::sim::anim_class::anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.resolved_terrain.as_ref(),
                anim_id
            ),
            Some(AnimWorldCoord {
                z: body.z + 75,
                ..body
            })
        );

        for _ in 0..6 {
            sim.advance_fall(
                id,
                -3,
                crate::rules::ruleset::RuleSet::empty_for_test(),
                &mut crate::sim::world::FrameEffects::default(),
            );
        }
        let lower = crate::sim::anim_class::anim_owner_coords(
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            id,
        )
        .unwrap()
        .z;
        assert!(lower < 600);
        assert_eq!(
            crate::sim::anim_class::anim_absolute_coord(
                &sim.substrate.entities,
                &sim.substrate.anims,
                sim.resolved_terrain.as_ref(),
                anim_id
            )
            .unwrap()
            .z,
            lower + 75
        );
        let cell = sim.entities().get(id).unwrap().position;
        assert!(
            matches!(sim.lighting_sources.pending().as_ref(),
            [crate::sim::light_sources::LightingEvent::RetainAnimIntensity {
                anim, cell: Some(sampled),
            }] if *anim == anim_id && *sampled == (cell.rx(), cell.ry())),
            "Paradrop samples once at attachment; descent never resamples"
        );
    }

    #[test]
    fn landing_winds_the_canopy_down_instead_of_removing_it() {
        let (mut sim, rules, id) = fixture();
        let anim_id = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .expect("canopy");
        assert_eq!(sim.anim(anim_id).unwrap().runtime().loop_remaining, u8::MAX);

        crate::sim::world::Simulation::wind_down_parachute_anim(&mut sim.substrate, id);

        let anim = sim.anim(anim_id).expect("still in the store");
        assert_eq!(anim.runtime().loop_remaining, 0);
        assert!(!anim.runtime().inactive);
        assert_eq!(anim.owner_entity(), Some(id));
    }

    #[test]
    fn ares_side_parachute_none_falls_back_to_parach() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let processed = crate::rules::native_processing::RulesLayerStack::new(IniFile::from_str(
            "[General]\nParachute=OTHER\n[Sides]\nGDI=x\nNod=x\nThirdSide=x\nFourth=x\n\
             [Fourth]\nParachute.Anim=none\n",
        ))
        .process()
        .expect("side rules");
        let rules = RuleSet::from_processed_rules(&processed).expect("side projection");
        let entity = GameEntity::test_default(1, "E1", "Americans", 10, 11);
        assert_eq!(
            parachute_anim_name(&rules, &entity, None, 3, None),
            Some("PARACH")
        );

        assert_eq!(
            parachute_anim_name(&rules, &entity, None, -1, None),
            Some("PARACH")
        );
        assert_eq!(
            parachute_anim_name(&rules, &entity, None, 0, None),
            Some("OTHER")
        );
        let mut empty = rules.clone();
        empty.general.parachute_shp = None;
        assert_eq!(
            parachute_anim_name(&empty, &entity, None, 0, None),
            Some("PARACH")
        );
    }

    #[test]
    fn no_parachute_type_no_canopy() {
        let (mut sim, mut rules, id) = fixture();
        rules.general.parachute_shp = None;
        assert_eq!(
            attach_parachute_anim(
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
                &mut sim.lighting_sources,
                &mut sim.projectiles,
                &mut sim.waves,
                &sim.houses,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                &rules,
                id
            ),
            None
        );
        crate::sim::world::Simulation::wind_down_parachute_anim(&mut sim.substrate, id);
        assert_eq!(sim.substrate.anims.iter().count(), 0);
    }

    #[test]
    fn vehicle_parachute_selection_and_landing_respect_the_switch() {
        let (mut sim, mut rules, id) = fixture_with_vehicle_parachute();
        assert!(rules.npatch(), "the fixture's key turns NPatch on");
        rules.general.vehicle_parachute = Some("VEHCHUTE".to_string());
        let anim_id = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            id,
        )
        .expect("canopy");
        assert_eq!(
            sim.interner.resolve(sim.anim(anim_id).unwrap().type_id()),
            "VEHCHUTE"
        );
        crate::sim::world::Simulation::wind_down_parachute_anim(&mut sim.substrate, id);
        assert_eq!(sim.anim(anim_id).unwrap().runtime().loop_remaining, 0);

        let infantry = sim.substrate.allocate_stable_id();
        sim.substrate.entities.insert(
            crate::sim::game_entity::GameEntity::test_default_of_category(
                infantry,
                "E1",
                "Americans",
                12,
                10,
                crate::map::entities::EntityCategory::Infantry,
            ),
        );
        sim.substrate
            .entities
            .get_mut(infantry)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(false);
        let anim_id = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            infantry,
        )
        .expect("canopy");
        assert_eq!(
            sim.interner.resolve(sim.anim(anim_id).unwrap().type_id()),
            "PARACH"
        );

        rules.general.vehicle_parachute = None;
        let vehicle_id = sim.substrate.allocate_stable_id();
        sim.substrate
            .entities
            .insert(crate::sim::game_entity::GameEntity::test_default(
                vehicle_id,
                "E1",
                "Americans",
                14,
                10,
            ));
        sim.substrate
            .entities
            .get_mut(vehicle_id)
            .unwrap()
            .lifecycle
            .set_in_limbo_for_test(false);
        let fallback = attach_parachute_anim(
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
            &mut sim.lighting_sources,
            &mut sim.projectiles,
            &mut sim.waves,
            &sim.houses,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            &rules,
            vehicle_id,
        )
        .expect("canopy");
        assert_eq!(
            sim.interner.resolve(sim.anim(fallback).unwrap().type_id()),
            "PARACH"
        );
    }

    #[test]
    fn vehicle_parachute_reader_admits_the_asset_and_retains_layered_values() {
        use crate::rules::native_processing::{RulesLayerKind, RulesLayerStack};

        let mut layers =
            RulesLayerStack::new(IniFile::from_str("[General]\nVehicleParachute=vehchute\n"));
        let art = IniFile::from_str("[vehchute]\nRate=900\nLoopCount=-1\n");
        let rules =
            RuleSet::from_processed_rules(&layers.process_with_fixed_art(&art).unwrap()).unwrap();
        assert_eq!(rules.general.vehicle_parachute.as_deref(), Some("VEHCHUTE"));
        assert!(
            rules
                .anim_type_names
                .iter()
                .any(|name| name.eq_ignore_ascii_case("vehchute")),
            "a canopy referenced only by this key must be allocated and read"
        );
        assert!(
            crate::rules::effect_asset_catalog::anim_class_roots(&rules)
                .iter()
                .any(|name| name.eq_ignore_ascii_case("vehchute")),
            "the production loader must bind the custom canopy"
        );
        layers.push(
            RulesLayerKind::GameMode,
            IniFile::from_str("[General]\nVehicleParachute=\n"),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(rules.general.vehicle_parachute.as_deref(), Some("VEHCHUTE"));
        layers.push(
            RulesLayerKind::Scenario,
            IniFile::from_str("[General]\nVehicleParachute=<none>\n"),
        );
        let rules = RuleSet::from_rules_layers(&layers).unwrap();
        assert_eq!(rules.general.vehicle_parachute, None);
    }
}
