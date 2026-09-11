use std::collections::BTreeSet;

use crate::map::cell_index::NativeCellIdentity;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::anim_class::spawn_named_anim;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::building_art::clear_building_anim_slot;
use crate::sim::building_art::install_ares_firewall_anim;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::projectile::{ProjectileCoord, ProjectileTarget};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::StructureNavigationCells;
use crate::sim::world::cell_objects;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::native_cell_content;
use crate::sim::world::next_cell_object;
use crate::sim::world::object_coords_cell;
use crate::sim::world::publish_recalculated_cells;
use crate::sim::world::rebuild_dynamic_navigation;
use crate::sim::world::{FrameEffects, Simulation};

const ACTIVE_ANIM_SLOT: u8 = 10;
const IDLE_ANIM_SLOT: u8 = 11;

const ACTIVE_FRAME_OFFSET: u32 = 32;

const STRAIGHT_PIECES: [u32; 2] = [0b0101, 0b1010];

const STRAIGHT_DIRECTIONS: [usize; 4] = [0, 2, 4, 6];

const ANIM_FLAGS: u32 = 0x600;
const ANIM_Z_ADJUST: i32 = -10;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct FirestormHouses {
    active: BTreeSet<InternedId>,
}

impl FirestormHouses {

    pub(crate) fn any_active(&self) -> bool {
        !self.active.is_empty()
    }

    pub(crate) fn is_active(&self, house: InternedId) -> bool {
        self.active.contains(&house)
    }

    fn switch(&mut self, house: InternedId, active: bool) -> bool {
        if active {
            self.active.insert(house)
        } else {
            self.active.remove(&house)
        }
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if self.any_active() {
            std::hash::Hash::hash(b"ares-firestorm-houses-v1", hasher);
            std::hash::Hash::hash(&self.active, hasher);
        }
    }
}

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
#[serde(transparent)]
pub(crate) struct FirestormWallFrame(u32);

impl FirestormWallFrame {
    pub(crate) fn frame(self) -> u32 {
        self.0
    }

    pub(crate) fn is_zero(self) -> bool {
        self.0 == 0
    }

    fn connections(self) -> u32 {
        self.0 & 0xF
    }

    fn is_straight(self) -> bool {
        STRAIGHT_PIECES.contains(&self.connections())
    }

    fn store(&mut self, frame: u32) -> bool {
        let changed = self.0 != frame;
        self.0 = frame;
        changed
    }
}

fn is_firewall_type(object: &ObjectType) -> bool {
    object.building_type_ext().firestorm_wall
}

pub(crate) fn firewall_body_frame(entity: &GameEntity, object: &ObjectType) -> Option<i32> {
    (is_firewall_type(object)
        && entity.mission.effective().known()
            != Some(crate::sim::mission::MissionType::Construction))
    .then_some(entity.seldom.ares.ares_firestorm_wall.frame() as i32)
}

pub(crate) fn is_active_firestorm_wall(
    houses: &FirestormHouses,
    entities: &EntityStore,
    interner: &StringInterner,
    rules: &RuleSet,
    building: u64,
    ignore: Option<InternedId>,
) -> bool {
    if !houses.any_active() {
        return false;
    }
    let Some(entity) = entities.get(building) else {
        return false;
    };
    Some(entity.owner()) != ignore
        && !entity.in_limbo()
        && entity.is_object_alive()
        && houses.is_active(entity.owner())
        && interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(is_firewall_type)
}

fn ares_cell_building(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    x: i32,
    y: i32,
) -> Option<u64> {
    let terrain = resolved_terrain?;
    let NativeCellIdentity::Real(index) = terrain.native_cell_identity((x as i16, y as i16)) else {
        return None;
    };
    let cell = &terrain.cells()[index];
    occupancy.first_building_on_layer(cell.rx, cell.ry, MovementLayer::Ground)
}

fn ares_is_firewall(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(is_firewall_type)
}

fn ares_is_linkable(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.building_type_ext().is_linkable())
}

pub(crate) fn ares_is_active_firestorm_wall(
    entities: &EntityStore,
    interner: &StringInterner,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    building: u64,
    ignore: Option<InternedId>,
    rules: &RuleSet,
) -> bool {
    is_active_firestorm_wall(ares_firestorm, entities, interner, rules, building, ignore)
}

impl Simulation {

    pub(crate) fn ares_set_firestorm_state(
        &mut self,
        house: InternedId,
        active: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.ares_firestorm.switch(house, active) {
            return;
        }

        let Some(buildings) = self
            .houses
            .get(&house)
            .map(|state| state.base_projection().buildings().to_vec())
        else {
            return;
        };
        let mut cells = Vec::with_capacity(buildings.len());
        for id in buildings {
            if ares_is_firewall(&self.substrate.entities, &self.interner, id, rules) {
                self.ares_update_firewall(id, true, rules, registry, effects);
                cells.extend(object_coords_cell(
                    &self.substrate.entities,
                    &self.substrate.voxel_anims,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    id,
                ));
            }
        }
        ares_firestorm_update_pathfinding(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &mut self.zone_grid,
            &mut self.path_grid,
            &mut self.structure_navigation_cells,
            &mut self.resolved_terrain,
            self.bridge_state.as_ref(),
            self.overlay_grid.as_ref(),
            &self.ares_firestorm,
            &cells,
            rules,
        );
    }
}

pub(crate) fn ares_firestorm_update_pathfinding(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    zone_grid_slot: &mut Option<ZoneGrid>,
    path_grid_slot: &mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &mut StructureNavigationCells,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&BridgeRuntimeState>,
    overlays: Option<&OverlayGrid>,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    cells: &[(u16, u16)],
    rules: &RuleSet,
) {
    {
        let (Some(zones), Some(path), Some(terrain)) = (
            zone_grid_slot.as_mut(),
            path_grid_slot.as_deref(),
            resolved_terrain.as_ref(),
        ) else {
            return;
        };
        let records = bridge_state.map_or(&[][..], |bridges| bridges.endpoint_records());
        zones.rebuild_base_connectivity_preserving_hierarchy(path, terrain, records);
    }
    let cells: Vec<(i16, i16)> = cells.iter().map(|&(x, y)| (x as i16, y as i16)).collect();
    let mut batch = FirestormZoneBatch {
        playfield_bounds,
        occupancy,
        entities,
        interner,
        zone_grid_slot: &mut *zone_grid_slot,
        path_grid_slot: &mut *path_grid_slot,
        structure_navigation_cells: &mut *structure_navigation_cells,
        resolved_terrain: &mut *resolved_terrain,
        bridge_state,
        overlays,
        ares_firestorm,
        rules,
    };
    if let Err(error) =
        crate::sim::pathfinding::zone_incremental::recalculate_zone_batch(&mut batch, &cells)
    {
        log::warn!("firestorm zone batch fell back to a rebuild: {error}");
        let _ = rebuild_dynamic_navigation(
            playfield_bounds,
            entities,
            interner,
            &mut *zone_grid_slot,
            &mut *path_grid_slot,
            &mut *structure_navigation_cells,
            resolved_terrain.as_ref(),
            bridge_state,
            overlays,
            rules,
        );
    }
}

fn ares_firestorm_cell_impassable(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    rx: u16,
    ry: u16,
    rules: &RuleSet,
) -> bool {
    ares_cell_building(occupancy, terrain, i32::from(rx), i32::from(ry))
        .and_then(|id| entities.get(id))
        .is_some_and(|section| {
            ares_firestorm.is_active(section.owner())
                && interner
                    .object_type(section.type_ref(), rules)
                    .is_some_and(is_firewall_type)
        })
}

pub(crate) fn ares_firestorm_restore_zone_classes(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    rules: &RuleSet,
) {
    if !ares_firestorm.any_active() {
        return;
    }
    let cells: Vec<(u16, u16)> = entities
        .iter_sorted()
        .filter(|(_, entity)| entity.category() == EntityCategory::Structure)
        .filter_map(|(id, _)| {
            object_coords_cell(
                entities,
                voxel_anims,
                terrain_objects,
                resolved_terrain.as_ref(),
                id,
            )
        })
        .filter(|&(rx, ry)| {
            ares_firestorm_cell_impassable(
                occupancy,
                entities,
                interner,
                resolved_terrain.as_ref(),
                ares_firestorm,
                rx,
                ry,
                rules,
            )
        })
        .collect();
    if let Some(terrain) = resolved_terrain.as_mut() {
        for cell in cells {
            terrain.recalc_zone_type_with_buildings_at(cell, true);
        }
    }
}

impl Simulation {

    pub(crate) fn ares_update_firewall(
        &mut self,
        id: u64,
        changed_state: bool,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let owner = entity.owner();
        let active = self.ares_firestorm.is_active(owner);
        let globals = rules.ares_firestorm_globals();
        let centre = crate::sim::movement::ground_pose::object_get_coords(
            entity,
            self.resolved_terrain.as_ref(),
        );
        if !changed_state {
            if !active {
                return;
            }
            let frame = self.session.binary_frame();
            if frame & 7 != 0
                && entity.building_art.anim_slots()[usize::from(IDLE_ANIM_SLOT)].is_none()
                && !entity.seldom.ares.ares_firestorm_wall.is_straight()
                && self.scenario_rng.next_u32() & 0xF == 0
                && let Some(name) = globals.idle_anim()
            {
                let coord = crate::sim::anim_class::AnimWorldCoord {
                    x: centre.x.wrapping_sub(740),
                    y: centre.y.wrapping_sub(740),
                    z: centre.z,
                };
                if let Some(anim) = ares_firestorm_anim(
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
                    name,
                    coord,
                    0,
                    1,
                ) {
                    install_ares_firewall_anim(
                        &mut self.substrate.entities,
                        &mut self.substrate.anims,
                        id,
                        IDLE_ANIM_SLOT,
                        anim,
                    );
                }
            }
        } else {
            let flags = ares_firewall_flags(
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.interner,
                self.resolved_terrain.as_ref(),
                id,
                owner,
                rules,
            ) + if active { ACTIVE_FRAME_OFFSET } else { 0 };
            let Some(entity) = self.substrate.entities.get_mut(id) else {
                return;
            };
            entity.seldom.ares.ares_firestorm_wall.store(flags);
            let straight = entity.seldom.ares.ares_firestorm_wall.is_straight();
            let has_anim =
                entity.building_art.anim_slots()[usize::from(ACTIVE_ANIM_SLOT)].is_some();
            if active && !straight && !has_anim {
                if let Some(name) = globals.active_anim() {
                    let coord = crate::sim::anim_class::AnimWorldCoord {
                        x: centre.x.wrapping_sub(128),
                        y: centre.y.wrapping_sub(128),
                        z: centre.z,
                    };
                    if let Some(anim) = ares_firestorm_anim(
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
                        name,
                        coord,
                        1,
                        0,
                    ) {
                        self.fog.inherit_object_fog(id, anim);
                        install_ares_firewall_anim(
                            &mut self.substrate.entities,
                            &mut self.substrate.anims,
                            id,
                            ACTIVE_ANIM_SLOT,
                            anim,
                        );
                    }
                }
            } else if has_anim {
                clear_building_anim_slot(
                    &mut self.substrate,
                    &mut self.terrain_objects,
                    &mut self.fog,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &mut self.expiry_listeners,
                    self.smudge_grid.as_ref(),
                    &mut self.alpha_shapes,
                    id,
                    ACTIVE_ANIM_SLOT,
                );
            }
        }
        if active {
            self.ares_immolate_victims(id, owner, rules, registry, effects);
        }
    }
}

fn ares_firewall_flags(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    owner: InternedId,
    rules: &RuleSet,
) -> u32 {
    let Some(entity) = entities.get(id) else {
        return 0;
    };
    let (x, y) = (
        i32::from(entity.position.rx()),
        i32::from(entity.position.ry()),
    );
    let mut flags = 0;
    for direction in STRAIGHT_DIRECTIONS {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
        let Some(neighbour) = ares_cell_building(occupancy, terrain, x + dx, y + dy) else {
            continue;
        };
        let linked = entities.get(neighbour).is_some_and(|other| {
            other.owner() == owner && !other.in_limbo() && other.is_object_alive()
        }) && ares_is_firewall(entities, interner, neighbour, rules);
        if linked {
            flags |= 1 << (direction >> 1);
        }
    }
    flags
}

impl Simulation {

    pub(crate) fn ares_update_firewall_links(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !ares_is_firewall(&self.substrate.entities, &self.interner, id, rules) {
            return;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let placed = !entity.in_limbo() && entity.is_object_alive();
        let (x, y) = (
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        );
        if placed {
            self.ares_update_firewall(id, true, rules, registry, effects);
        }
        for direction in STRAIGHT_DIRECTIONS {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
            if let Some(neighbour) = ares_cell_building(
                &self.substrate.occupancy,
                self.resolved_terrain.as_ref(),
                x + dx,
                y + dy,
            ) && ares_is_firewall(&self.substrate.entities, &self.interner, neighbour, rules)
            {
                self.ares_update_firewall(neighbour, true, rules, registry, effects);
            }
        }
    }

    fn ares_immolate_victims(
        &mut self,
        id: u64,
        owner: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let cell = (entity.position.rx(), entity.position.ry());
        let mut bridge_changed = false;
        let mut next = cell_objects(
            &self.substrate.occupancy,
            &self.terrain_objects,
            cell,
            MovementLayer::Ground,
        )
        .next();
        while let Some(member) = next {
            next = next_cell_object(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &self.substrate.occupancy,
                &self.substrate.entities,
                &self.terrain_objects,
                self.resolved_terrain.as_ref(),
                member,
            );
            let CellObjectMember::Entity(victim) = member else {
                continue;
            };
            if ares_firestorm_burns(&self.substrate.entities, &self.interner, victim, rules) {
                bridge_changed |=
                    self.ares_immolate_victim(owner, victim, rules, registry, effects);
            }
        }
        bridge_changed
    }
}

fn ares_firestorm_burns(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) -> bool {
    entities.get(id).is_some_and(|entity| {
        matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
        ) && !entity.passenger_role().in_open_transport()
            && !interner
                .object_type(entity.type_ref(), rules)
                .is_some_and(|object| object.ignores_firestorm)
    })
}

impl Simulation {

    fn ares_immolate_victim(
        &mut self,
        owner: InternedId,
        victim: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(victim) else {
            return false;
        };
        let health = entity.health.current();
        if health <= 0 {
            return false;
        }
        let terrain = self.resolved_terrain.as_ref();
        let coords = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
        let height = crate::sim::movement::air_movement::current_fly_height(entity, terrain);
        let globals = rules.ares_firestorm_globals();
        let mut bridge_changed = false;
        if let Some(warhead) = globals.warhead(&rules.bridge_warheads.c4_name) {
            let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
                victim,
                health,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                Some(owner),
                self.interner.intern(warhead),
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            );
            bridge_changed = self
                .commit_direct_damage_receiver(rules, registry, event, effects)
                .bridge_state_changed;
        }
        if let Some(name) = rules.ares_firestorm_globals().victim_anim(height) {
            spawn_named_anim(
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
                name,
                coords.into(),
                0,
                ANIM_FLAGS,
                ANIM_Z_ADJUST,
            );
        }
        bridge_changed
    }
}

fn ares_immolate_bullet(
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
    bullet: u64,
    at: ProjectileCoord,
    rules: &RuleSet,
) {
    let Some(projectile) = projectiles.get(bullet) else {
        return;
    };
    if projectile.payload().base_damage <= 0 {
        return;
    }
    let on_bridge = projectile.on_bridge();
    let coord = crate::sim::components::DriveCoord {
        x: at.x,
        y: at.y,
        z: at.z,
    };
    let cells = resolved_terrain
        .as_ref()
        .map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let height = crate::sim::movement::air_movement::object_height_in_query(
        coord,
        on_bridge,
        cells.as_ref(),
    );
    if let Some(name) = rules.ares_firestorm_globals().victim_anim(height) {
        spawn_named_anim(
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
            coord.into(),
            0,
            ANIM_FLAGS,
            ANIM_Z_ADJUST,
        );
    }
}

impl Simulation {

    pub(crate) fn ares_foot_firestorm(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if !self.ares_firestorm.any_active()
            || !ares_firestorm_burns(&self.substrate.entities, &self.interner, id, rules)
        {
            return false;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if !entity.is_object_alive() {
            return false;
        }
        let Some(wall) = ares_cell_building(
            &self.substrate.occupancy,
            self.resolved_terrain.as_ref(),
            i32::from(entity.position.rx()),
            i32::from(entity.position.ry()),
        ) else {
            return false;
        };
        if !ares_is_active_firestorm_wall(
            &self.substrate.entities,
            &self.interner,
            &self.ares_firestorm,
            wall,
            None,
            rules,
        ) {
            return false;
        }
        let Some(owner) = self.substrate.entities.get(wall).map(GameEntity::owner) else {
            return false;
        };
        self.ares_immolate_victim(owner, id, rules, registry, effects)
    }
}

pub(crate) fn ares_firestorm_absorbs_damage(
    entities: &EntityStore,
    interner: &StringInterner,
    super_weapons: &mut SuperWeapons,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    binary_frame: u32,
    target: u64,
    damage: i32,
    rules: &RuleSet,
) -> bool {
    if !ares_is_active_firestorm_wall(entities, interner, ares_firestorm, target, None, rules) {
        return false;
    }
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    let coefficient = rules.ares_firestorm_globals().damage_coefficient();
    let amount = X87::fistp_i32_masked(X87::mul(X87::load_i32(damage), X87::load_f64(coefficient)));
    if amount > 0
        && let Some(owner) = entities.get(target).map(GameEntity::owner)
    {
        crate::sim::superweapon::shorten_ares_firestorm_drain(
            interner,
            super_weapons,
            binary_frame,
            rules,
            owner,
            amount,
        );
    }
    true
}

pub(crate) fn ares_find_first_firestorm(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    start: ProjectileCoord,
    end: ProjectileCoord,
    ignore: Option<InternedId>,
    rules: &RuleSet,
) -> Option<(i32, i32)> {
    if !ares_firestorm.any_active() || start == end {
        return None;
    }

    let cell = |coord: ProjectileCoord| ((coord.x / 256) as i16, (coord.y / 256) as i16);
    let (mut x, mut y) = cell(start);
    let (end_x, end_y) = cell(end);
    let (dx, dy) = (end_x.wrapping_sub(x), end_y.wrapping_sub(y));
    let (step_x, step_y) = (dx.signum(), dy.signum());
    let distance_x = dx.wrapping_mul(step_x).wrapping_mul(2);
    let distance_y = dy.wrapping_mul(step_y).wrapping_mul(2);
    let mut value = if distance_x > distance_y {
        i32::from(distance_y) - i32::from(distance_x) / 2
    } else {
        i32::from(distance_x) - i32::from(distance_y) / 2
    };
    loop {
        if let Some(building) = ares_cell_building(occupancy, terrain, i32::from(x), i32::from(y))
            && ares_is_active_firestorm_wall(
                entities,
                interner,
                ares_firestorm,
                building,
                ignore,
                rules,
            )
        {
            return Some((i32::from(x), i32::from(y)));
        }
        if (x, y) == (end_x, end_y) {
            return None;
        }
        if step_x == 0 || step_y == 0 {
            x = x.wrapping_add(step_x);
            y = y.wrapping_add(step_y);
        } else if distance_x > distance_y {
            if value < 0 {
                value += i32::from(distance_y);
                x = x.wrapping_add(step_x);
            } else {
                value -= i32::from(distance_x);
                y = y.wrapping_add(step_y);
            }
        } else if value < 0 {
            value += i32::from(distance_x);
            y = y.wrapping_add(step_y);
        } else {
            value -= i32::from(distance_y);
            x = x.wrapping_add(step_x);
        }
    }
}

fn ares_bullet_house(
    entities: &EntityStore,
    projectiles: &ProjectileStore,
    bullet: u64,
) -> Option<InternedId> {
    let projectile = projectiles.get(bullet)?;
    entities.get(projectile.source_id()).map(GameEntity::owner)
}

pub(crate) fn ares_fire_at_firestorm(
    occupancy: &OccupancyGrid,
    entities: &mut EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    projectiles: &mut ProjectileStore,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_firestorm: &crate::sim::ares_firestorm::FirestormHouses,
    bullet: u64,
    origin: ProjectileCoord,
    target: ProjectileCoord,
    rules: &RuleSet,
) {
    if !ares_firestorm.any_active() {
        return;
    }
    let Some(projectile) = projectiles.get(bullet) else {
        return;
    };
    let firer = projectile.source_id();
    if projectile
        .payload()
        .projectile_type()
        .and_then(|id| interner.projectile_type(id, rules))
        .is_some_and(|kind| kind.bullet_type_ext.ignores_firestorm)
    {
        return;
    }
    let house = ares_bullet_house(&*entities, &*projectiles, bullet);
    let Some((x, y)) = ares_find_first_firestorm(
        occupancy,
        &*entities,
        interner,
        terrain,
        ares_firestorm,
        origin,
        target,
        house,
        rules,
    ) else {
        return;
    };
    let content = native_cell_content(occupancy, terrain_objects, terrain, (x as u16, y as u16))
        .next()
        .and_then(|member| match member {
            CellObjectMember::Entity(id) => Some(ProjectileTarget::Entity(id)),
            CellObjectMember::Terrain(_) => None,
        })
        .unwrap_or(ProjectileTarget::None);
    projectiles.ares_firestorm_retarget(bullet, content);
    if let Some(entity) = entities.get_mut(firer) {
        entity.passive_scan.ares_lose_target_now();
    }
}

impl Simulation {

    pub(crate) fn ares_inviso_firestorm(
        &mut self,
        bullet: u64,
        placement: ProjectileCoord,
        rules: &RuleSet,
    ) -> bool {
        let Some(origin) = self.projectiles.get(bullet).map(|bullet| bullet.position()) else {
            return false;
        };
        let house = ares_bullet_house(&self.substrate.entities, &self.projectiles, bullet);
        let Some((x, y)) = ares_find_first_firestorm(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            self.resolved_terrain.as_ref(),
            &self.ares_firestorm,
            origin,
            placement,
            house,
            rules,
        ) else {
            return false;
        };

        let centre = ProjectileCoord::new(x * 256 + 128, y * 256 + 128, 0);
        let floor = crate::sim::projectile::projectile_ground_z(
            self.resolved_terrain.as_ref(),
            &effective_shared_cell_dummy(self.resolved_terrain.as_ref(), &self.shared_cell_dummy),
            centre,
        );
        let at = ProjectileCoord::new(centre.x, centre.y, floor);
        ares_immolate_bullet(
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
            bullet,
            at,
            rules,
        );
        let retired =
            self.retire_non_entity_object(bullet, crate::sim::world::UninitContext::new(rules));
        debug_assert!(retired);
        true
    }
}

pub(crate) fn ares_burn_flying_bullet(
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
    bullet: u64,
    rules: &RuleSet,
) {
    if let Some(at) = projectiles.get(bullet).map(|bullet| bullet.position()) {
        ares_immolate_bullet(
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
            bullet,
            at,
            rules,
        );
    }
}

impl Simulation {

    pub(crate) fn ares_build_lines(
        &mut self,
        id: u64,
        cell: (u16, u16),
        owner: InternedId,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some((object, building_owner)) =
            self.substrate.entities.get(id).and_then(|entity| {
                Some((self.object_type(entity.type_ref(), rules)?, entity.owner()))
            })
        else {
            return;
        };
        if !object.building_type_ext().is_linkable() {
            return;
        }
        let max_distance = object.guard_range.map_or(0, |range| range.to_num::<i32>());
        for direction in STRAIGHT_DIRECTIONS {
            let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
            let length = ares_link_length(
                self.playfield_bounds(),
                self.object_placement_scope_depth(),
                &self.substrate.occupancy,
                &self.substrate.raw_cell_occupation,
                &self.substrate.entities,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &self.house_alliances,
                &self.houses,
                self.resolved_terrain.as_ref(),
                self.overlay_grid.as_ref(),
                object,
                building_owner,
                owner,
                cell,
                (dx, dy),
                max_distance,
                rules,
                registry,
            );
            for distance in 1..=length {
                let rx = (i32::from(cell.0) + dx * distance) as u16;
                let ry = (i32::from(cell.1) + dy * distance) as u16;
                let Some(section) = self.construct_object_limbo_at_height(
                    &object.id, owner, rx, ry, 0, 0, rules, effects,
                ) else {
                    continue;
                };
                let _ = self.with_object_placement_scope(|sim| {
                    sim.reveal_constructed_object_at_coord_with_overlay_context(
                        section,
                        crate::sim::components::DriveCoord {
                            x: i32::from(rx).wrapping_mul(256).wrapping_add(128),
                            y: i32::from(ry).wrapping_mul(256).wrapping_add(128),
                            z: 0,
                        },
                        0,
                        crate::sim::world::PlacementEvidence::EvaluateMark,
                        rules,
                        registry,
                        effects,
                    )
                });
                if let Some(entity) = self.substrate.entities.get_mut(section) {
                    crate::sim::mission::authority::queue_entity_mission_deferred(
                        entity,
                        crate::sim::mission::MissionId::from_known(
                            crate::sim::mission::MissionType::Construction,
                        ),
                    );
                }
                self.discover_techno(
                    section,
                    owner,
                    crate::sim::world::UninitContext::new(rules).with_effects(effects),
                );
                if let Some(entity) = self.substrate.entities.get_mut(section) {
                    entity.mission_leaf.set_building_ready_latch(1);
                }
            }
        }
    }
}

fn ares_link_length(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    object: &ObjectType,
    building_owner: InternedId,
    owner: InternedId,
    cell: (u16, u16),
    (dx, dy): (i32, i32),
    max_distance: i32,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
) -> i32 {
    let Some(terrain) = resolved_terrain else {
        return 0;
    };
    let query = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    for distance in 1..=max_distance {
        let x = i32::from(cell.0) + dx * distance;
        let y = i32::from(cell.1) + dy * distance;
        let Some(index) = terrain.native_fixed_cell_index(x as i16, y as i16) else {
            return 0;
        };
        let found = &terrain.cells()[index];
        if let Some(other) =
            occupancy.first_building_on_layer(found.rx, found.ry, MovementLayer::Ground)
        {

            let linked = entities.get(other).is_some_and(|other| {
                (other.owner() == building_owner
                    || alliances.is_allied(interner, building_owner, other.owner()))
                    && interner
                        .object_type(other.type_ref(), rules)
                        .is_some_and(|other| {
                            let (this, other) =
                                (object.building_type_ext(), other.building_type_ext());
                            (this.firestorm_wall && other.firestorm_wall) || this.same_trench(other)
                        })
            });
            return if linked { distance - 1 } else { 0 };
        }
        if !crate::sim::build_site::is_clear_to_build(
            playfield_bounds,
            object_placement_scope_depth,
            occupancy,
            raw_occupation,
            entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            resolved_terrain,
            overlays,
            rules,
            registry,
            NativeCellIdentity::Real(index),
            crate::sim::build_site::building_speed_type(object),
            Some(object),
            Some(owner),
            Some(&query),
            None,
        ) {
            return 0;
        }
    }
    0
}

pub(crate) fn ares_firestorm_placement_shadow(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    object: &ObjectType,
    origin: (u16, u16),
    owner: InternedId,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    query: &crate::map::resolved_terrain::NativeCellQuery<'_>,
) -> Vec<(u16, u16)> {
    let range = object.guard_range.map_or(0, |range| range.to_num::<i32>());
    let mut cells = Vec::with_capacity(STRAIGHT_DIRECTIONS.len());
    for direction in STRAIGHT_DIRECTIONS {
        let (dx, dy) = crate::util::direction::DIRECTION_DELTAS[direction];
        let mut count = 0;
        if range <= 0 {
            continue;
        }
        let ended = loop {
            let x = i32::from(origin.0) + dx * (count + 1);
            let y = i32::from(origin.1) + dy * (count + 1);
            let identity = query.lookup((x as i16, y as i16));
            let building = match identity {
                NativeCellIdentity::Real(index) => {
                    let found = &query.terrain().cells()[index];
                    occupancy.first_building_on_layer(found.rx, found.ry, MovementLayer::Ground)
                }
                NativeCellIdentity::Dummy => None,
            };
            if let Some(building) = building
                && ares_is_linkable(entities, interner, building, rules)
                && entities
                    .get(building)
                    .and_then(|entity| houses.get(&entity.owner()))
                    .is_some_and(|house| house.is_human())
            {
                break true;
            }
            if !crate::sim::build_site::is_clear_to_build(
                playfield_bounds,
                object_placement_scope_depth,
                occupancy,
                raw_occupation,
                entities,
                interner,
                terrain_objects,
                session,
                debug_tools,
                houses,
                terrain,
                overlays,
                rules,
                registry,
                identity,
                crate::sim::build_site::building_speed_type(object),
                Some(object),
                Some(owner),
                Some(query),
                None,
            ) {
                break false;
            }
            count += 1;
            if range <= count {
                break false;
            }
        };
        if ended {
            cells.extend((1..=count).map(|distance| {
                (
                    (i32::from(origin.0) + dx * distance) as u16,
                    (i32::from(origin.1) + dy * distance) as u16,
                )
            }));
        }
    }
    cells
}

fn ares_firestorm_anim(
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
    delay: u16,
    loop_count: i32,
) -> Option<crate::sim::anim_class::AnimId> {
    let type_name = interner.intern(name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay,
        loop_count,
        draw_flags: ANIM_FLAGS,
        z_adjust: ANIM_Z_ADJUST,
        reverse: false,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(type_name, rx, ry, sub_x, sub_y, z)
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
        Ok(anim) => Some(anim),
        Err(error) => {
            log::debug!("firestorm anim [{name}] did not construct: {error}");
            None
        }
    }
}

struct FirestormZoneBatch<'a> {
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &'a OccupancyGrid,
    entities: &'a EntityStore,
    interner: &'a StringInterner,
    zone_grid_slot: &'a mut Option<ZoneGrid>,
    path_grid_slot: &'a mut Option<std::sync::Arc<PathGrid>>,
    structure_navigation_cells: &'a mut StructureNavigationCells,
    resolved_terrain: &'a mut Option<ResolvedTerrainGrid>,
    bridge_state: Option<&'a BridgeRuntimeState>,
    overlays: Option<&'a OverlayGrid>,
    ares_firestorm: &'a crate::sim::ares_firestorm::FirestormHouses,
    rules: &'a RuleSet,
}

impl crate::sim::pathfinding::zone_incremental::ZoneBatchHost for FirestormZoneBatch<'_> {
    type Error = String;

    fn admitted(&mut self, coord: (i16, i16)) -> Result<bool, String> {
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("firestorm zone batch has no terrain")?;
        Ok(crate::sim::cell_rect::cell_is_in_playfield_height_aware(
            (i32::from(coord.0), i32::from(coord.1)),
            self.playfield_bounds,
            Some(terrain),
        ))
    }

    fn clear_fine_zone(&mut self, coord: (i16, i16)) -> Result<(), String> {
        let zones = self
            .zone_grid_slot
            .as_mut()
            .ok_or("firestorm zone batch has no zones")?;
        let (base, hierarchy) = zones.base_and_hierarchy_mut();
        hierarchy.levels_mut()[0]
            .set_native_zone_at(coord, base.native_bridge_source_size(), 0)
            .ok_or_else(|| "firestorm zone batch coordinate has no native zone storage".into())
    }

    fn recalc_at(&mut self, (x, y): (i16, i16)) -> Result<(), String> {
        let (Ok(rx), Ok(ry)) = (u16::try_from(x), u16::try_from(y)) else {
            return Ok(());
        };
        let impassable = ares_firestorm_cell_impassable(
            self.occupancy,
            self.entities,
            self.interner,
            self.resolved_terrain.as_ref(),
            self.ares_firestorm,
            rx,
            ry,
            self.rules,
        );
        if let Some(terrain) = self.resolved_terrain.as_mut() {
            terrain.recalc_zone_type_with_buildings_at((rx, ry), impassable);
        }
        publish_recalculated_cells(
            self.playfield_bounds,
            self.entities,
            self.interner,
            &mut *self.zone_grid_slot,
            &mut *self.path_grid_slot,
            &mut *self.structure_navigation_cells,
            self.resolved_terrain.as_ref(),
            self.bridge_state,
            self.overlays,
            self.rules,
            &[(rx, ry)],
        );
        Ok(())
    }

    fn fine_zone(
        &self,
        coord: (i16, i16),
    ) -> Result<crate::sim::pathfinding::zone_map::ZoneId, String> {
        self.zone_grid_slot
            .as_ref()
            .and_then(|zones| zones.hierarchy_zone_at_native(0, (coord.0 as u16, coord.1 as u16)))
            .ok_or_else(|| "firestorm zone batch has no native fine-zone storage".into())
    }

    fn patch_hierarchy(&mut self, coord: (i16, i16)) -> Result<(), String> {
        let bounds = self.playfield_bounds;
        let terrain = self
            .resolved_terrain
            .as_ref()
            .ok_or("firestorm zone batch has no terrain")?;
        let records = self
            .bridge_state
            .map_or(&[][..], |bridges| bridges.endpoint_records());
        let zones = self
            .zone_grid_slot
            .as_mut()
            .ok_or("firestorm zone batch has no zones")?;
        crate::sim::pathfinding::zone_incremental::repair_zone_hierarchy_around_cell(
            zones, coord, bounds, terrain, records,
        );
        Ok(())
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_firestorm_tests.rs"]
mod tests;
