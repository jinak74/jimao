use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::locomotor_type::LocomotorKind;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::AnimStore;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::force_track;
use crate::sim::movement::locomotor_owner::locomotor_mark_all_occupation_bits;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::production::unit_in_contact_war_factory;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::cell_grid::{live_successor, native_cells_3x3, selected_cell_list};
use crate::sim::superweapon::deck_coords;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::{SimSoundEvent, Simulation};

const CHRONO_ANIM_Z_LIFT: i32 = 5;

pub const CHRONO_WARP_SELECTION_INDEX: usize = 4;

impl Simulation {

    pub fn super_placement_anims(&self) -> Vec<(InternedId, AnimId)> {
        super_placement_anims(&self.substrate.anims, &self.super_weapons)
    }
}

pub fn super_placement_anims(
    anims: &AnimStore,
    super_weapons: &SuperWeapons,
) -> Vec<(InternedId, AnimId)> {
    super_weapons
        .iter()
        .flat_map(|(owner, weapons)| {
            weapons
                .values()
                .filter_map(|instance| instance.placement_anim().map(|anim| (*owner, anim)))
        })
        .filter(|(_, anim)| anims.get(*anim).is_some())
        .collect()
}

impl Simulation {

    pub(crate) fn release_super_anim(
        substrate: &mut ObjectSubstrate,
        super_weapons: &mut SuperWeapons,
        owner: InternedId,
        sw_type: InternedId,
    ) {
        let Some(anim) = super_weapons
            .instance_mut(&owner, &sw_type)
            .and_then(|instance| instance.placement_anim.take())
        else {
            return;
        };
        if let Some(anim) = substrate.anims.get_mut(anim) {
            anim.end_loops();
        }
    }
}

fn create_chrono_anim(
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
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    [x, y, z]: [i32; 3],
) {
    Simulation::release_super_anim(&mut *substrate, &mut *super_weapons, owner, sw_type);
    let coords = [x, y, z.wrapping_add(CHRONO_ANIM_Z_LIFT)];
    let anim = super::spawn_super_anim(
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
        &rules.general.chrono_placement_anim,
        coords,
    );
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.placement_anim = anim;
    }
}

pub(super) fn launch_source(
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
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    cell: (u16, u16),
) {
    let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) else {
        return;
    };
    if !instance.is_ready {
        return;
    }
    instance.chrono_cell = cell;
    let mut coords = deck_coords(resolved_terrain.as_ref(), cell);
    coords[2] = coords[2].wrapping_add(CHRONO_ANIM_Z_LIFT);
    create_chrono_anim(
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
        super_weapons,
        alpha_shapes,
        rules,
        owner,
        sw_type,
        coords,
    );

    let world = crate::sim::components::DriveCoord::cell(cell.0, cell.1, 0).into();
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
}

pub(super) fn launch_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    target: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(source) = sim
        .super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&sw_type))
        .map(super::SuperWeaponInstance::chrono_cell)
    else {
        return;
    };
    for (rx, ry) in [source, target] {
        sim.sound_events.emit(SimSoundEvent::RadarEvent {
            radar: RadarEventRequest::new(RadarEventType::ImpactSilent, rx, ry),
        });
    }
    let [dx, dy, dz] = deck_coords(sim.resolved_terrain.as_ref(), target);
    let [sx, sy, sz] = deck_coords(sim.resolved_terrain.as_ref(), source);
    Simulation::release_super_anim(&mut sim.substrate, &mut sim.super_weapons, owner, sw_type);
    super::spawn_super_anim(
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
        &rules.general.chrono_blast_dest_anim,
        [dx, dy, dz.wrapping_add(CHRONO_ANIM_Z_LIFT)],
    );
    super::spawn_super_anim(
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
        &rules.general.chrono_blast_anim,
        [sx, sy, sz.wrapping_add(CHRONO_ANIM_Z_LIFT)],
    );
    let blocks = native_cells_3x3(source.0, source.1).zip(native_cells_3x3(target.0, target.1));
    for ((x, y), destination_cell) in blocks {
        let Some(((rx, ry), layer)) =
            selected_cell_list(sim.resolved_terrain.as_ref(), &sim.shared_cell_dummy, x, y)
        else {
            continue;
        };
        let mut next = sim
            .substrate
            .occupancy
            .get(rx, ry)
            .and_then(|cell| cell.first_on_layer(layer));
        while let Some(id) = next {
            let warp = ChronoWarpLaunch {
                owner,
                source,
                target,
                destination_cell,
            };
            warp_object(sim, rules, &warp, id, overlay_registry, frame_effects);
            next = live_successor(
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                id,
                (rx, ry),
                layer,
            );
        }
    }

    let world = crate::sim::components::DriveCoord::cell(target.0, target.1, 0).into();
    sim.sound_events.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world,
    });
}

struct ChronoWarpLaunch {

    owner: InternedId,

    source: (u16, u16),

    target: (u16, u16),

    destination_cell: (i16, i16),
}

fn warp_object(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &ChronoWarpLaunch,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let in_air = |sim: &Simulation, id: u64| {
        sim.substrate.entities.get(id).is_some_and(|entity| {
            crate::sim::movement::air_movement::is_high_flying(
                entity,
                sim.resolved_terrain.as_ref(),
                Some((rules, &sim.interner)),
            )
        })
    };
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let category = entity.category();
    if !matches!(
        category,
        EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
    ) || in_air(sim, id)
    {
        return;
    }
    if let Some(eater) = entity.parasite.eater()
        && sim.substrate.entities.get(eater).is_some_and(|eater| {
            eater.parasite.class().is_some()
                && sim
                    .object_type(eater.type_ref(), rules)
                    .is_some_and(|object| object.naval)
        })
    {
        crate::sim::combat::parasite::parasite_force_release(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.session.binary_frame(),
            eater,
            crate::sim::combat::parasite::CHRONO_WARP_SUPPRESSION_FRAMES,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    let on_factory = category == EntityCategory::Unit
        && unit_in_contact_war_factory(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            id,
            rules,
        );
    let Some(object) = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| sim.object_type(entity.type_ref(), rules))
    else {
        return;
    };
    let (organic, teleporter, strength) = (object.organic, object.teleporter, object.strength);
    if organic && !teleporter && !in_air(sim, id) {
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            strength,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(warp.owner),
            sim.interner.intern(&rules.bridge_warheads.c4_name),
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
        return;
    }
    let frame = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if crate::sim::superweapon::invulnerability::is_invulnerable(
        entity.invulnerability.as_ref(),
        frame,
    ) || entity.chrono_warp_latch()
        || entity.is_warped_out()
        || entity.is_warping_in()
        || on_factory
    {
        return;
    }
    arm_chrono_warp(sim, rules, warp, id, overlay_registry, frame_effects);
}

fn arm_chrono_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &ChronoWarpLaunch,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if entity.locomotor.is_none() {
        return;
    }
    let category = entity.category();
    if let Some(bunker) = entity.bunker.link().installed_in()
        && sim
            .substrate
            .entities
            .get(bunker)
            .is_some_and(|building| building.category() == EntityCategory::Structure)
    {
        crate::sim::docking::bunker_link::clear_bunker(sim, bunker, rules);
    }
    let (cx, cy) = warp.destination_cell;
    let [x, y, z] = deck_coords(sim.resolved_terrain.as_ref(), (cx as u16, cy as u16));
    let mut destination = DriveCoord { x, y, z };
    if category == EntityCategory::Unit {
        locomotor_mark_all_occupation_bits(
            &mut sim.substrate,
            &mut sim.lifecycle_test_events,
            &sim.path_grid,
            &sim.resolved_terrain,
            id,
            false,
            rules.ares_form(),
        );
        let _ = force_track(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            id,
            -1,
            destination,
            rules,
            overlay_registry,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        Simulation::object_raw_receiver_at(
            &mut sim.substrate,
            &sim.path_grid,
            &sim.resolved_terrain,
            id,
            destination,
            false,
            rules.ares_form(),
        );
        if let Some(entity) = sim.substrate.entities.get_mut(id) {
            entity.foot_occupation_enabled.resume();
        }
    }
    let frame = sim.session.binary_frame();
    let Some(locomotor) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    else {
        return;
    };

    locomotor.begin_piggyback(LocomotorKind::Teleport, frame);
    if category != EntityCategory::Unit {
        let Some(entity) = sim.substrate.entities.get(id) else {
            return;
        };

        let here = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            sim.resolved_terrain.as_ref(),
        );

        let terrain = sim.resolved_terrain.as_ref();
        let source =
            crate::sim::projectile::cell_ground_coord(terrain, warp.source.0, warp.source.1);
        let target =
            crate::sim::projectile::cell_ground_coord(terrain, warp.target.0, warp.target.1);
        destination = DriveCoord {
            x: target.x.wrapping_add(here.x.wrapping_sub(source.x)),
            y: target.y.wrapping_add(here.y.wrapping_sub(source.y)),
            z: target.z.wrapping_add(here.z.wrapping_sub(source.z)),
        };

        destination.z = super::cell_grid::bridge_adjusted_z(
            sim.resolved_terrain.as_ref(),
            (destination.x / 256) as i16,
            (destination.y / 256) as i16,
            destination.z,
        );
    }
    let Some(runtime) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return;
    };
    runtime.arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
        destination,
        frame,
    ));
    crate::sim::radio::broadcast_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );

    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.seldom.drop_credit.credit_warp(warp.owner);
    }
    if let Err(error) = sim.assign_destination_represented(
        id,
        Some(NavTargetRef::cell(cx as u16, cy as u16)),
        rules,
        frame_effects,
    ) {
        log::debug!("chrono warp {id} destination: {error:?}");
    }
}

pub(super) fn ares_launch_source(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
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
    super_weapons: &mut SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    cell: (u16, u16),
) {
    if !super::is_charged(&*super_weapons, owner, sw_type) {
        return;
    }
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.chrono_cell = cell;
    }
    let presentation = &sw.presentation;
    let animation = match &presentation.animation {
        Some(animation) => animation.clone(),
        None => Some(rules.general.chrono_placement_anim.clone()),
    };
    let Some(animation) = animation else {
        return;
    };
    let [x, y, z] = deck_coords(resolved_terrain.as_ref(), cell);
    let coords = [x, y, z.wrapping_add(presentation.height)];
    Simulation::release_super_anim(&mut *substrate, &mut *super_weapons, owner, sw_type);
    let anim = super::spawn_super_anim(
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
        &animation,
        coords,
    );
    if let Some(anim) = anim {
        super::ares_presentation::hide_from_unaffected_viewers(
            &mut *substrate,
            &*interner,
            alliances,
            &mut *houses,
            anim,
            owner,
            presentation.visibility,
        );
    }
    if let Some(instance) = super_weapons.instance_mut(&owner, &sw_type) {
        instance.placement_anim = anim;
    }
}

pub fn ares_chrono_warp_for<'r>(
    rules: &'r RuleSet,
    sphere: &crate::rules::superweapon_type::SuperWeaponType,
) -> Option<&'r str> {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let warp = |name: &&String| {
        rules
            .super_weapon(name)
            .is_some_and(|sw| sw.kind == SuperWeaponKind::ChronoWarp)
    };
    let named = rules
        .super_weapon_metadata(&sphere.id)
        .map(|metadata| metadata.launch().post_dependent())
        .filter(|name| !name.is_empty())
        .and_then(|name| rules.super_weapon_index(name))
        .and_then(|index| rules.super_weapon_order.get(index))
        .filter(warp);
    named
        .or_else(|| rules.super_weapon_order.iter().find(warp))
        .map(String::as_str)
}

pub(super) fn ares_launch_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    target: (u16, u16),
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    use crate::rules::superweapon_type::SuperWeaponKind;
    let Some((source_name, source_sw)) = super::ares_post_click_source(&sim.houses, rules, owner)
    else {
        return false;
    };
    if source_sw.kind != SuperWeaponKind::ChronoSphere {
        return false;
    }
    let Some(source_type) = sim.interner.get(source_name) else {
        return false;
    };
    let Some(source) = sim
        .super_weapons
        .get(&owner)
        .and_then(|weapons| weapons.get(&source_type))
        .map(super::SuperWeaponInstance::chrono_cell)
    else {
        return false;
    };
    let Some(metadata) = rules.super_weapon_metadata(&source_sw.id) else {
        return false;
    };
    let launch = metadata.launch();
    let targeting = metadata.targeting();
    let chrono = launch.chronosphere();
    if launch.radar_event() {
        for (rx, ry) in [source, target] {
            sim.sound_events.emit(SimSoundEvent::RadarEvent {
                radar: RadarEventRequest::new(RadarEventType::ImpactSilent, rx, ry),
            });
        }
    }
    Simulation::release_super_anim(&mut sim.substrate, &mut sim.super_weapons, owner, sw_type);
    let height = source_sw.presentation.height;
    let blasts = [
        (
            chrono.blast_src.as_ref(),
            &rules.general.chrono_blast_anim,
            source,
        ),
        (
            chrono.blast_dest.as_ref(),
            &rules.general.chrono_blast_dest_anim,
            target,
        ),
    ];
    for (custom, fallback, cell) in blasts {
        let Some(animation) = custom.map_or(Some(fallback.as_str()), Option::as_deref) else {
            continue;
        };
        let [x, y, z] = deck_coords(sim.resolved_terrain.as_ref(), cell);
        super::spawn_super_anim(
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
            animation,
            [x, y, z.wrapping_add(height)],
        );
    }
    let range = match launch.range() {
        (width, height) if width < 0.0 && height < 0 => (3.0, 3),
        range => range,
    };
    let warp = AresChronoWarp {
        owner,
        source,
        target,
    };
    let mut buildings = Vec::new();
    for id in super::protect::area_technos(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        range,
        source,
    ) {
        ares_chronoport(
            sim,
            rules,
            &warp,
            chrono,
            targeting,
            id,
            overlay_registry,
            frame_effects,
            &mut buildings,
        );
    }

    if !buildings.is_empty() {
        sim.ares_chrono_warps.machines.push(AresChronoWarpMachine {
            start_frame: sim.session.binary_frame(),
            duration: rules.general.chrono_delay.wrapping_add(1),
            owner,
            sw_type: source_type,
            buildings,
        });
    }
    true
}

struct AresChronoWarp {
    owner: InternedId,
    source: (u16, u16),
    target: (u16, u16),
}

fn ares_chronoport(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &AresChronoWarp,
    chrono: &crate::rules::superweapon_type::AresChronosphereRules,
    targeting: crate::rules::superweapon_targeting::AresSuperWeaponTargetingState,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
    buildings: &mut Vec<AresChronoWarpBuilding>,
) {
    use crate::rules::superweapon_targeting::TargetMask;
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    let relation = ares_house_relation(
        &sim.interner,
        &sim.house_alliances,
        warp.owner,
        entity.owner(),
    );
    if !targeting.affects_house().intersects(relation)
        || !super::protect::techno_affected(
            sim.resolved_terrain.as_ref(),
            entity,
            targeting.affects_target(),
        )
    {
        return;
    }
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };
    let chronoshift = object.ares_chronoshift();
    if !chronoshift.allow {
        return;
    }
    let category = entity.category();
    let mut is_vehicle = false;
    if category == EntityCategory::Structure {
        if object.bridge_repair_hut {
            return;
        }
        let undeployer = chrono.affect_undeployable && object.undeploys_into.is_some();
        is_vehicle = undeployer || (chrono.reconsider_buildings && chronoshift.is_vehicle);
        if !undeployer
            && (!is_vehicle && !targeting.chrono_affect_buildings()
                || is_vehicle && !targeting.affects_target().intersects(TargetMask::UNIT))
        {
            return;
        }
    }
    let (organic, teleporter, strength, warpable, naval) = (
        object.organic,
        object.teleporter,
        object.strength,

        !!object.warpable,
        object.naval,
    );
    let frame = sim.session.binary_frame();
    let in_air = crate::sim::movement::air_movement::is_high_flying(
        entity,
        sim.resolved_terrain.as_ref(),
        Some((rules, &sim.interner)),
    );
    if entity.chrono_warp_latch()
        || in_air
        || entity.is_warped_out()
        || entity.is_warping_in()
        || !warpable && !chrono.affect_unwarpable
        || crate::sim::superweapon::invulnerability::is_invulnerable(
            entity.invulnerability.as_ref(),
            frame,
        ) && !chrono.affect_iron_curtain
    {
        return;
    }
    let naval_factory = |sim: &Simulation| {
        sim.substrate
            .entities
            .get(id)
            .and_then(|unit| unit.seldom.radio_contacts.slot(0))
            .and_then(|contact| sim.substrate.entities.get(contact))
            .and_then(|building| sim.object_type(building.type_ref(), rules))
            .is_some_and(|building| building.naval)
    };
    if category == EntityCategory::Unit
        && unit_in_contact_war_factory(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            &sim.interner,
            id,
            rules,
        )
        && !naval_factory(sim)
    {
        return;
    }
    if organic && chrono.kill_organic && (!teleporter || chrono.kill_teleporters) {
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            strength,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(warp.owner),
            sim.interner.intern(&rules.bridge_warheads.c4_name),
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
        return;
    }
    if naval
        && let Some(eater) = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.parasite.eater())
        && sim
            .substrate
            .entities
            .get(eater)
            .is_some_and(|eater| eater.parasite.class().is_some())
    {
        crate::sim::combat::parasite::parasite_force_release(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            sim.session.binary_frame(),
            eater,
            crate::sim::combat::parasite::CHRONO_WARP_SUPPRESSION_FRAMES,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
    }
    if let Some(bunker) = sim
        .substrate
        .entities
        .get(id)
        .and_then(|entity| entity.bunker.link().installed_in())
        && sim
            .substrate
            .entities
            .get(bunker)
            .is_some_and(|building| building.category() == EntityCategory::Structure)
    {
        crate::sim::docking::bunker_link::clear_bunker(sim, bunker, rules);
    } else if category == EntityCategory::Structure
        && sim
            .substrate
            .entities
            .get(id)
            .is_some_and(|building| building.bunker.occupant().is_some())
    {

        crate::sim::docking::bunker_link::release_sell_destroy(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &mut sim.substrate,
            &sim.interner,
            &sim.terrain_objects,
            &sim.house_alliances,
            &mut sim.lifecycle_test_events,
            &sim.houses,
            &sim.path_grid,
            &sim.resolved_terrain,
            &sim.shared_cell_dummy,
            sim.overlay_grid.as_ref(),
            &sim.ares_tunnels,
            sim.session.binary_frame(),
            id,
            rules,
        );
        sim.apply_call_follow_ups(rules, frame_effects);
        crate::sim::docking::bunker_link::release_normal(sim, id, rules, frame_effects);
    }
    if category == EntityCategory::Structure {

        crate::sim::radio::broadcast_object_message(
            &mut sim.substrate,
            &sim.interner,
            &sim.house_alliances,
            &sim.houses,
            &sim.ares_tunnels,
            &sim.terrain_objects,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            &mut sim.lifecycle_test_events,
            id,
            crate::sim::radio::RadioMessage::Break,
            rules,
        );
    }
    if chrono.kill_cargo {
        let context = crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
        sim.ares_kill_cargo(id, context);
    }
    if category == EntityCategory::Structure {
        if let Some(building) =
            ares_begin_building_chronoshift(sim, rules, warp, id, is_vehicle, frame_effects)
        {
            buildings.push(building);
        }
        return;
    }
    ares_arm_chrono_warp(sim, rules, warp, id, overlay_registry, frame_effects);
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresChronoWarpBuilding {
    building: u64,
    target: (i16, i16),
    origin: [i32; 3],
    is_vehicle: bool,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresChronoWarpMachine {
    start_frame: u32,
    duration: i32,
    owner: InternedId,
    sw_type: InternedId,
    buildings: Vec<AresChronoWarpBuilding>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresChronoWarps {
    machines: Vec<AresChronoWarpMachine>,
}

impl AresChronoWarps {

    pub(crate) fn about_to_chronoshift(&self, building: u64) -> bool {
        self.machines.iter().any(|machine| {
            machine
                .buildings
                .iter()
                .any(|entry| entry.building == building)
        })
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        use std::hash::Hash;
        if !self.machines.is_empty() {
            b"ares-chrono-warp-machines-v1".hash(hasher);
            self.machines.hash(hasher);
        }
    }
}

fn ares_begin_building_chronoshift(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &AresChronoWarp,
    id: u64,
    is_vehicle: bool,
    frame_effects: &mut FrameEffects<'_>,
) -> Option<AresChronoWarpBuilding> {
    sim.stop_all_targeting_on_detach(id, rules, frame_effects);
    sim.lose_projectile_targets(id, rules);
    let entity = sim.substrate.entities.get_mut(id)?;
    entity.begin_ares_chronoshift();
    let owner = entity.owner();
    let (rx, ry) = (entity.position.rx() as i16, entity.position.ry() as i16);
    sim.houses.request_house_tech_tree_recheck(owner);
    Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, owner, false);
    sim.substrate
        .set_building_online_for_temporal(id, false, rules.ares_form());
    let entity = sim.substrate.entities.get(id)?;
    let origin =
        crate::sim::movement::ground_pose::object_location(entity, sim.resolved_terrain.as_ref());
    let target = (
        rx.wrapping_sub(warp.source.0 as i16)
            .wrapping_add(warp.target.0 as i16),
        ry.wrapping_sub(warp.source.1 as i16)
            .wrapping_add(warp.target.1 as i16),
    );
    Some(AresChronoWarpBuilding {
        building: id,
        target,
        origin: [origin.x, origin.y, origin.z],
        is_vehicle,
    })
}

pub(super) fn ares_tick_chrono_warps(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let machines = std::mem::take(&mut sim.ares_chrono_warps.machines);
    let mut kept = Vec::with_capacity(machines.len());
    for mut machine in machines {
        ares_chrono_warp_update(sim, rules, &mut machine, overlay_registry, frame_effects);
        let passed = sim.session.binary_frame().wrapping_sub(machine.start_frame) as i32;
        if passed < machine.duration {
            kept.push(machine);
        }
    }
    kept.append(&mut sim.ares_chrono_warps.machines);
    sim.ares_chrono_warps.machines = kept;
}

fn ares_chrono_warp_update(
    sim: &mut Simulation,
    rules: &RuleSet,
    machine: &mut AresChronoWarpMachine,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let passed = sim.session.binary_frame().wrapping_sub(machine.start_frame) as i32;
    if passed == 1 {
        return;
    }
    if passed == machine.duration {
        sim.houses.request_house_tech_tree_recheck(machine.owner);
        Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, machine.owner, true);
        return;
    }
    if passed != machine.duration.wrapping_sub(1) {
        return;
    }

    let buildings: Vec<_> = std::mem::take(&mut machine.buildings)
        .into_iter()
        .filter(|item| {
            sim.substrate
                .entities
                .get(item.building)
                .is_some_and(|entity| entity.lifecycle.object_alive())
        })
        .collect();
    let mut context = crate::sim::world::UninitContext::new(rules).with_effects(frame_effects);
    for item in &buildings {
        sim.techno_limbo_with_context(item.building, context.reborrow());
        if let Some(entity) = sim.substrate.entities.get_mut(item.building) {
            entity.building_art.clear_actually_placed();
        }
    }
    let blow_unplaceable = rules
        .super_weapon(sim.interner.resolve(machine.sw_type))
        .and_then(|sw| rules.super_weapon_metadata(&sw.id))
        .is_some_and(|metadata| metadata.launch().chronosphere().blow_unplaceable);
    for item in &buildings {
        ares_chrono_warp_put_back(
            sim,
            rules,
            machine.owner,
            item,
            blow_unplaceable,
            overlay_registry,
            frame_effects,
        );
    }
}

fn ares_chrono_warp_put_back(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    item: &AresChronoWarpBuilding,
    blow_unplaceable: bool,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    use crate::sim::world::PlacementEvidence;
    let id = item.building;
    let frame = sim.session.binary_frame();
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };

    if entity.temporal.is_warped() {
        return;
    }
    let dir = crate::util::direction_tables::quantize::round_facing16_to_8(
        entity.body_facing_current(frame),
    );
    let Some(object) = sim.object_type(entity.type_ref(), rules) else {
        return;
    };
    let mut success = false;
    let spread = if item.is_vehicle { 10 } else { 0 };
    for (dx, dy) in crate::sim::cell_rect::cell_spread_offsets(spread) {
        let cell = (
            item.target.0.wrapping_add(dx),
            item.target.1.wrapping_add(dy),
        );
        if cell.0 < 0
            || cell.1 < 0
            || !crate::sim::build_site::can_place_building_at(
                sim.playfield_bounds(),
                sim.object_placement_scope_depth(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.debug_tools,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                rules,
                overlay_registry,
                object,
                cell,
                None,
                None,
                None,
            )
        {
            continue;
        }
        let [x, y, z] = deck_coords(
            sim.resolved_terrain.as_ref(),
            (cell.0 as u16, cell.1 as u16),
        );
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                DriveCoord { x, y, z },
                dir,
                PlacementEvidence::EvaluateMark,
                rules,
                overlay_registry,
                frame_effects,
            )
            .is_some()
        {
            success = true;
            break;
        }
    }
    if !success {
        let [x, y, z] = item.origin;
        sim.with_object_placement_scope(|sim| {
            let _ = sim.reveal_constructed_object_at_coord_with_overlay_context(
                id,
                DriveCoord { x, y, z },
                dir,
                PlacementEvidence::EvaluateMark,
                rules,
                overlay_registry,
                frame_effects,
            );
            let scenario_initialization = sim.object_placement_scope_active();
            sim.grand_opening(
                id,
                false,
                scenario_initialization,
                rules,
                overlay_registry,
                frame_effects,
            );
        });
    }
    let Some(entity) = sim.substrate.entities.get_mut(id) else {
        return;
    };
    entity.end_ares_chronoshift();
    let building_owner = entity.owner();
    Simulation::invalidate_house_power(&sim.houses, &mut sim.power_states, building_owner, false);
    sim.houses.request_house_tech_tree_recheck(building_owner);
    sim.substrate
        .set_building_online_for_temporal(id, true, rules.ares_form());
    if !success && (item.is_vehicle || blow_unplaceable) {
        let Some(strength) = sim
            .substrate
            .entities
            .get(id)
            .and_then(|entity| sim.object_type(entity.type_ref(), rules))
            .map(|object| object.strength)
        else {
            return;
        };
        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            id,
            strength,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            Some(owner),
            sim.interner.intern(&rules.bridge_warheads.c4_name),
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        );
        sim.commit_direct_damage_receiver(rules, overlay_registry, event, frame_effects);
    }
}

fn ares_arm_chrono_warp(
    sim: &mut Simulation,
    rules: &RuleSet,
    warp: &AresChronoWarp,
    id: u64,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = sim.substrate.entities.get(id) else {
        return;
    };
    if entity.locomotor.is_none() {
        return;
    }
    let here =
        crate::sim::movement::ground_pose::object_get_coords(entity, sim.resolved_terrain.as_ref());
    let (dx, dy) = (
        i32::from(warp.target.0 as i16) - i32::from(warp.source.0 as i16),
        i32::from(warp.target.1 as i16) - i32::from(warp.source.1 as i16),
    );
    let (cx, cy) = (
        (i32::from(entity.position.rx() as i16) + dx) as i16,
        (i32::from(entity.position.ry() as i16) + dy) as i16,
    );
    let mut destination = DriveCoord {
        x: here.x.wrapping_add(dx.wrapping_mul(256)),
        y: here.y.wrapping_add(dy.wrapping_mul(256)),
        z: here.z,
    };
    destination.z =
        super::cell_grid::bridge_adjusted_z(sim.resolved_terrain.as_ref(), cx, cy, destination.z);
    locomotor_mark_all_occupation_bits(
        &mut sim.substrate,
        &mut sim.lifecycle_test_events,
        &sim.path_grid,
        &sim.resolved_terrain,
        id,
        false,
        rules.ares_form(),
    );
    let _ = force_track(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        &sim.shared_cell_dummy,
        sim.overlay_grid.as_ref(),
        id,
        -1,
        here,
        rules,
        overlay_registry,
    );
    sim.apply_call_follow_ups(rules, frame_effects);
    Simulation::object_raw_receiver_at(
        &mut sim.substrate,
        &sim.path_grid,
        &sim.resolved_terrain,
        id,
        here,
        false,
        rules.ares_form(),
    );
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.foot_occupation_enabled.resume();
    }
    let frame = sim.session.binary_frame();
    let Some(locomotor) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
    else {
        return;
    };
    locomotor.begin_piggyback(LocomotorKind::Teleport, frame);
    let Some(runtime) = sim
        .substrate
        .entities
        .get_mut(id)
        .and_then(|entity| entity.locomotor.as_mut())
        .and_then(|locomotor| locomotor.teleport_runtime_mut())
    else {
        return;
    };
    runtime.arm_chrono(crate::sim::movement::teleport_movement::ChronoWarp::new(
        destination,
        frame,
    ));
    crate::sim::radio::broadcast_object_message(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &sim.houses,
        &sim.ares_tunnels,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        sim.session.binary_frame(),
        &mut sim.lifecycle_test_events,
        id,
        crate::sim::radio::RadioMessage::Break,
        rules,
    );
    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.seldom.drop_credit.credit_warp(warp.owner);
    }
    if let Err(error) = sim.assign_destination_represented(
        id,
        Some(NavTargetRef::cell(cx as u16, cy as u16)),
        rules,
        frame_effects,
    ) {
        log::debug!("ares chrono warp {id} destination: {error:?}");
    }
}
