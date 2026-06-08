use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::ares_firestorm::FirestormHouses;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{
    NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
};
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::foot_mark::foot_mark_put;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::set_object_height;
use crate::sim::movement::infantry_entry::{EntryQueryMode, InfantryEntryArgs};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::world::cell_grid;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::mover_can_enter;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, SimSoundEvent, Simulation, UninitContext,
};
use crate::util::native_x87::{NativeF32Bits, X87Chop53 as X, X87Value};

#[derive(
    Debug, Default, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct DropPodFlight {
    destination: Option<[i32; 3]>,
    out_of_map: bool,
}

impl DropPodFlight {

    pub(crate) fn destination(&self) -> Option<DriveCoord> {
        self.destination.map(|[x, y, z]| DriveCoord { x, y, z })
    }
}

pub(super) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(config) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch().drop_pod())
    else {
        return false;
    };
    let globals = rules.ares_drop_pod();
    let types = if config.types.is_empty() {
        &globals.types
    } else {
        &config.types
    };
    let minimum = config.minimum.unwrap_or(globals.minimum);
    let maximum = config.maximum.unwrap_or(globals.maximum);

    let wanted = f64::from_bits(config.veterancy.bits());
    let capped = if wanted <= rules.general.veteran_cap {
        wanted
    } else {
        rules.general.veteran_cap
    };
    let veterancy = capped as f32;
    if types.is_empty() {
        log::warn!(
            "DropPod super weapon \"{}\" could not be launched: no types to drop",
            sw.id
        );
        return false;
    }
    let last = i32::try_from(types.len()).map_or(i32::MAX, |count| count - 1);
    let mut target = (cell.0 as i16, cell.1 as i16);
    let mut count = sim.scenario_rng.next_range_i32_inclusive(minimum, maximum);
    for _ in 0..count.wrapping_mul(3).max(0) {
        let index = sim.scenario_rng.next_range_i32_inclusive(0, last);
        let Some(ty) = usize::try_from(index)
            .ok()
            .and_then(|index| types.get(index))
        else {
            break;
        };
        if ty.category == ObjectCategory::Building {
            log::warn!(
                "DropPod super weapon \"{}\" contains building types; aborting",
                sw.id
            );
            break;
        }

        let Some(object) = rules.object_in_category(ty.category, &ty.id) else {
            continue;
        };
        let Some(id) = sim
            .construct_resolved_object_limbo_at_height(object, owner, 0, 0, 0, 0, rules, effects)
        else {
            continue;
        };

        if let Some(entity) = sim.substrate.entities.get_mut(id)
            && f32::from_bits(entity.veterancy.raw().bits()) < veterancy
        {
            entity
                .veterancy
                .inherit_raw(NativeF32Bits::from_bits(veterancy.to_bits()));
        }
        let found = nearby_passable_cell(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.terrain_objects,
            sim.zone_grid.as_ref(),
            sim.path_grid.as_deref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            (i32::from(target.0), i32::from(target.1)),
            NearbyArgs {
                passability: PassabilityArgs {
                    speed_type: SpeedType::Wheel,
                    required_zone_id: None,
                    movement_zone: MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                footprint: NearbyFootprint::SINGLE,
                allow_bridge_cells: false,
                check_height: false,
                require_burrowable: false,
                check_occupancy: false,
                target_cell: None,
                options: NearbySearchOptions {
                    reject_any_overlay: false,
                },
            },
        )

        .map_or((0, 0), |(x, y)| (x as i16, y as i16));
        let landing = DriveCoord {
            x: i32::from(found.0) * 256 + 128,
            y: i32::from(found.1) * 256 + 128,
            z: 0,
        };
        if create_with_drop_pod(sim, rules, id, landing, registry, effects) {
            count -= 1;
            if count == 0 {
                return true;
            }
        }
        let rnd = sim.scenario_rng.next_range_i32_inclusive(0, 7);
        for step in 0..8 {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[((step + rnd) & 7) as usize];
            let neighbour = (
                found.0.wrapping_add(dx as i16),
                found.1.wrapping_add(dy as i16),
            );
            if can_enter(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.fog,
                &sim.house_alliances,
                &sim.team_script_vm,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &sim.ares_firestorm,
                rules,
                id,
                neighbour,
                EntryQueryMode::CheckLocomotor,
            ) {
                target = neighbour;
                break;
            }
        }

        if sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.lifecycle.in_limbo())
        {
            sim.discard_constructed_limbo(id, rules, effects);
        }
    }
    true
}

fn can_enter(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    fog: &FogState,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &FirestormHouses,
    rules: &RuleSet,
    id: u64,
    cell: (i16, i16),
    mode: EntryQueryMode,
) -> bool {
    mover_can_enter(
        playfield_bounds,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        fog,
        alliances,
        teams,
        houses,
        terrain,
        overlays,
        ares_firestorm,
        id,
        cell,
        InfantryEntryArgs::REPAIR,
        mode,
        rules,
    )
    .is_ok_and(|code| code == 0)
}

pub(crate) fn create_with_drop_pod(
    sim: &mut Simulation,
    rules: &RuleSet,
    id: u64,
    coord: DriveCoord,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {

    let cell = ((coord.x / 256) as i16, (coord.y / 256) as i16);
    if !can_enter(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &sim.substrate.occupancy,
        &sim.substrate.raw_cell_occupation,
        &sim.substrate.entities,
        &sim.interner,
        &sim.terrain_objects,
        &sim.session,
        &sim.debug_tools,
        &sim.fog,
        &sim.house_alliances,
        &sim.team_script_vm,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.overlay_grid.as_ref(),
        &sim.ares_firestorm,
        rules,
        id,
        cell,
        EntryQueryMode::SkipLocomotor,
    ) {
        return false;
    }
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return false;
    };
    entity.begin_ares_drop_pod();
    foot_set_location_marked(
        sim.playfield_bounds(),
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &sim.interner,
        &sim.session,
        &sim.fog,
        &mut sim.lifecycle_test_events,
        &mut sim.houses,
        &mut sim.zone_grid,
        &mut sim.path_grid,
        &sim.structure_navigation_cells,
        &mut sim.resolved_terrain,
        &mut sim.overlay_grid,
        &mut sim.power_states,
        &sim.trigger_runtime,
        id,
        DriveCoord {
            x: coord.x,
            y: coord.y,
            z: 0,
        },
        rules,
        registry,
    );

    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        crate::sim::movement::navcom::publish_nav_com(
            entity,
            NavTargetRef::cell(cell.0 as u16, cell.1 as u16),
        );
    }
    sim.drop_pod_move_to(id, coord, rules, registry, effects);

    sim.drop_pod_move_to(id, coord, rules, registry, effects);

    let frame = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return false;
    };
    entity.body_facing.snap(0, frame);
    if entity.lifecycle.in_limbo() {
        return false;
    }
    crate::sim::world::queue_and_commence(
        &mut sim.substrate,
        &sim.interner,
        &sim.houses,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        id,
        MissionType::Guard,
        rules,
    );
    true
}

fn entry_run(height: i32, angle: crate::util::native_x87::NativeF64Bits) -> Option<X87Value> {
    let tangent = crate::util::native_trig::native_tan_from_table(X::load_f64(angle).ok()?);
    X::div(X::load_i32(height), tangent).ok()
}

fn anim_type_exists(rules: &RuleSet, name: &str) -> bool {
    (0..)
        .map_while(|index| rules.anim_type_name_by_index(index))
        .any(|anim| anim.eq_ignore_ascii_case(name))
}

impl Simulation {

    pub(crate) fn drop_pod_move_to(
        &mut self,
        id: u64,
        to: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(pod) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.ares_drop_pod())
        else {
            return;
        };
        if pod.destination.is_some() {
            return;
        }
        let locomotor = &rules.ares_drop_pod().locomotor;
        let ground = self.resolved_terrain.as_ref().map_or(0, |terrain| {
            crate::sim::movement::ground_pose::query_ground_height(
                &NativeCellQuery::canonical(terrain),
                to,
            )
            .unwrap_or(0)
        });
        let destination = DriveCoord { z: ground, ..to };
        let Some(run) = entry_run(locomotor.height, locomotor.angle) else {
            return;
        };
        let mut start = DriveCoord {
            x: X::ftol_i32_low_masked(X::add(run, X::load_i32(destination.x))),
            y: destination.y,
            z: destination.z.wrapping_add(locomotor.height),
        };
        let out_of_map = !crate::sim::cell_rect::cell_is_in_playfield_leptons(
            (start.x, start.y, start.z),
            self.playfield_bounds(),
            self.resolved_terrain.as_ref(),
        );
        if out_of_map {
            start.x = X::ftol_i32_low_masked(X::sub(X::load_i32(destination.x), run));
        }
        if let Some(pod) = self
            .substrate
            .entities
            .get_mut(id)
            .and_then(|entity| entity.ares_drop_pod_mut())
        {
            pod.destination = Some([destination.x, destination.y, destination.z]);
            pod.out_of_map = out_of_map;
        }
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            start,
            rules,
            registry,
        );
        let placed = self
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                start,
                0x80,
                PlacementEvidence::EvaluateMark,
                rules,
                registry,
                effects,
            )
            .is_some();
        if !placed {

            let _ = self.reveal_constructed_object_at_coord_with_overlay_context(
                id,
                start,
                0x80,
                PlacementEvidence::EvaluateMark,
                rules,
                registry,
                effects,
            );
            return;
        }
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            start,
            rules,
            registry,
        );
        let frame = self.session.binary_frame();
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.body_facing.snap(0x8000, frame);
        }
        if let Some(anim) = locomotor.atmosphere_entry.as_deref() {
            super::spawn_super_anim(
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
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anim,
                [start.x, start.y, start.z],
            );
        }
    }

    pub(crate) fn process_drop_pod_locomotor(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(pod) = entity.ares_drop_pod() else {
            return;
        };
        let terrain = self.resolved_terrain.as_ref();
        let location = crate::sim::movement::ground_pose::object_location(entity, terrain);
        let height = crate::sim::movement::air_movement::current_fly_height(entity, terrain);
        let locomotor = &rules.ares_drop_pod().locomotor;
        if height <= 0 {
            self.land_drop_pod(id, pod, rules, registry, effects);
            return;
        }
        let Ok(angle) = X::load_f64(locomotor.angle) else {
            return;
        };
        let speed = X::load_i32((height / 10 + 2).max(locomotor.speed));
        let trig = crate::util::retail_trig::TrigTable::embedded();
        let run = X::mul(trig.cos_from_table(angle), speed);
        let x = if pod.out_of_map {
            X::add(run, X::load_i32(location.x))
        } else {
            X::sub(X::load_i32(location.x), run)
        };
        let drop = X::mul(trig.sin_from_table(angle), speed);
        let moved = DriveCoord {
            x: X::ftol_i32_low_masked(x),
            y: location.y,
            z: X::ftol_i32_low_masked(X::sub(X::load_i32(location.z), drop)),
        };
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            moved,
            rules,
            registry,
        );
        let frame = self.session.binary_frame();
        if frame % 6 == 0 {

            let trailer = match &rules.ares_drop_pod().trailer {
                Some(trailer) => trailer.as_deref(),
                None => anim_type_exists(rules, "SMOKEY").then_some("SMOKEY"),
            };
            if let Some(trailer) = trailer {
                super::spawn_super_anim(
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
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &mut self.alpha_shapes,
                    rules,
                    trailer,
                    [location.x, location.y, location.z],
                );
            }
        }
        let (Some(weapon), Some(destination)) = (locomotor.weapon.as_deref(), pod.destination())
        else {
            return;
        };
        if frame % 3 == 0 {
            self.drop_pod_strafe(id, weapon, destination, moved, rules, registry, effects);
        }
    }

    fn drop_pod_strafe(
        &mut self,
        id: u64,
        weapon_name: &str,
        destination: DriveCoord,
        location: DriveCoord,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(owner) = self.substrate.entities.get(id).map(|entity| entity.owner()) else {
            return;
        };
        let nearest_owner =
            Self::map_coord_cell(&self.resolved_terrain, destination.x, destination.y)
                .and_then(|cell| {
                    nearest_cell_object(
                        &self.substrate.occupancy,
                        &self.substrate.entities,
                        cell,
                        crate::sim::movement::locomotor::MovementLayer::Ground,
                        None,
                    )
                })
                .and_then(|object| self.substrate.entities.get(object))
                .map(|object| object.owner());
        if nearest_owner.is_some_and(|other| {
            crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(&self.house_alliances),
                &self.interner,
                owner,
                other,
            )
        }) {
            return;
        }
        let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
            cell_grid(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.resolved_terrain.as_ref(),
            ),
            &mut self.scenario_rng,
            destination.x,
            destination.y,
            0x55,
            crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
        );
        let hit = ProjectileCoord::new(x, y, destination.z);
        let weapon = rules.weapon(weapon_name);
        let draw = self.main_rng.next_u32();
        if let Some(sound) = weapon.and_then(|weapon| {
            let count = weapon.report.len();
            (count != 0).then(|| weapon.report[draw as usize % count].as_str())
        }) {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                rules.sound_name(sound),
                crate::sim::anim_class::AnimWorldCoord {
                    x: location.x,
                    y: location.y,
                    z: location.z,
                },
            ));
        }
        let damage = weapon.map_or(0, |weapon| weapon.damage) << 1;

        let Some(warhead) = weapon
            .and_then(|weapon| weapon.warhead.as_deref())
            .and_then(|name| rules.warhead(name))
        else {
            return;
        };
        self.drop_pod_blast(id, hit, damage, warhead, rules, registry, effects);
    }

    fn drop_pod_blast(
        &mut self,
        id: u64,
        coord: ProjectileCoord,
        damage: i32,
        warhead: &crate::rules::warhead_type::WarheadType,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let warhead_ref = self.interner.intern(&warhead.id);
        let receipt = crate::sim::combat::world_receiver::apply_area_damage(
            self,
            rules,
            registry,
            coord,
            damage,
            warhead,
            true,
            (id, None, warhead_ref),
            effects,
        );
        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut self.interner,
            &mut self.scenario_rng,
            self.resolved_terrain.as_ref(),
            &self.shared_cell_dummy,
            &self.lightning_storm,
            rules,
            warhead,
            damage,
            0,
            coord,
            coord,
            receipt.crit_active,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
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
                effect,
            );
        }
    }

    fn land_drop_pod(
        &mut self,
        id: u64,
        pod: DropPodFlight,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        set_object_height(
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
            0,
            rules,
            effects,
        );
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let location = crate::sim::movement::ground_pose::object_location(
            entity,
            self.resolved_terrain.as_ref(),
        );
        let _ = self.techno_limbo_with_context(id, UninitContext::new(rules).with_effects(effects));
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            entity.end_ares_drop_pod();
        }
        let placed = self
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                location,
                0,
                PlacementEvidence::EvaluateMark,
                rules,
                registry,
                effects,
            )
            .is_some();
        let at = [location.x, location.y, location.z];
        if !placed {
            if let Some(c4) = rules.warhead(&rules.bridge_warheads.c4_name) {
                let coord = ProjectileCoord::new(at[0], at[1], at[2]);
                self.drop_pod_blast(id, coord, 100, c4, rules, registry, effects);
            }
            return;
        }
        let locomotor = &rules.ares_drop_pod().locomotor;
        if let Some(puff) = locomotor.puff.as_deref() {
            super::spawn_super_anim(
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
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                puff,
                at,
            );
        }
        if let Some(anim) = locomotor.anims.get(usize::from(pod.out_of_map)) {
            super::spawn_super_anim(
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
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                anim,
                at,
            );
        }

        let _ = foot_mark_put(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            rules,
            registry,
        );
        set_object_height(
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
            0,
            rules,
            effects,
        );
        crate::sim::world::enter_idle_mode(self, id, rules, registry, effects);
        let now = self.session.binary_frame();
        let _ = self.substrate.mission_commence_exact(id, now);
        if let Err(error) = self.scatter(
            id,
            None,
            crate::sim::movement::ScatterFlags::new(false, false),
            rules,
            registry,
            effects,
        ) {
            log::debug!("landed drop pod {id} Scatter failed: {error}");
        }
    }
}
