use crate::sim::cell_kernel::{self, CellQueryPoint};
use crate::sim::pathfinding::BlockerNeighborCounts;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::sim::components::DriveCoord;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::rng::SimRng;
use crate::sim::world::ObjectSubstrate;

#[cfg(test)]
pub const FUNCTIONAL_SUB_CELLS: [u8; 3] = [2, 3, 4];

pub(crate) fn build_blocker_neighbor_counts_with_overlays(
    entities: &EntityStore,
    width: u16,
    height: u16,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    overlay_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
) -> BlockerNeighborCounts {
    let mut counts = blocker_plane_base(
        width,
        height,
        resolved_terrain,
        terrain_objects,
        overlay_grid,
    );
    let retained_foot = overlay_grid.is_some();
    for entity in entities.values() {
        if let Some(source) =
            blocker_plane_source(entity, resolved_terrain, interner, rules, retained_foot)
        {
            source.add_to(&mut counts);
        }
    }
    counts
}

pub(crate) fn blocker_plane_base(
    width: u16,
    height: u16,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    terrain_objects: &crate::sim::terrain_object::TerrainObjectStore,
    overlay_grid: Option<&crate::sim::overlay_grid::OverlayGrid>,
) -> BlockerNeighborCounts {
    let retained_wall_counts = overlay_grid.map(|grid| {
        assert_eq!(
            (grid.width(), grid.height()),
            (width, height),
            "retained wall-neighbor authority must match pathfinding grid"
        );
        grid.retained_neighbor_counts()
    });
    let mut counts = retained_wall_counts
        .map(|plane| BlockerNeighborCounts::from_retained_wall_plane(width, height, plane))
        .unwrap_or_else(|| BlockerNeighborCounts::new(width, height));

    for object in terrain_objects
        .objects()
        .values()
        .filter(|object| object.is_live())
    {
        if let Some(terrain) = resolved_terrain {

            for (x, y) in object.neighbor_cells() {
                if let Some(index) = terrain.native_fixed_cell_index(x, y) {
                    let (x, y) = terrain
                        .native_cell_coord(crate::map::cell_index::NativeCellIdentity::Real(index));
                    if x >= 0 && y >= 0 && (x as u16) < width && (y as u16) < height {
                        counts.apply_retained_delta(
                            usize::from(y as u16) * usize::from(width) + usize::from(x as u16),
                            1,
                        );
                    }
                }
            }
        } else {
            let (x, y) = object.cell();
            counts.add_single_cell_neighbor_source(x, y);
        }
    }

    counts
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BlockerPlaneSource {
    Cell(u16, u16),

    Building {
        origin: (u16, u16),
        size: (u16, u16),
    },
}

impl BlockerPlaneSource {
    pub(crate) fn add_to(self, counts: &mut BlockerNeighborCounts) {
        match self {
            Self::Cell(x, y) => counts.add_single_cell_neighbor_source(x, y),
            Self::Building { origin, size } => {
                counts.add_building_expanded_foundation(origin.0, origin.1, size.0, size.1)
            }
        }
    }

    pub(crate) fn remove_from(self, counts: &mut BlockerNeighborCounts) {
        match self {
            Self::Cell(x, y) => counts.remove_single_cell_neighbor_source(x, y),
            Self::Building { origin, size } => {
                counts.remove_building_expanded_foundation(origin.0, origin.1, size.0, size.1)
            }
        }
    }
}

pub(crate) fn blocker_plane_source(
    entity: &GameEntity,
    terrain: Option<&ResolvedTerrainGrid>,
    interner: &crate::sim::intern::StringInterner,
    rules: &crate::rules::ruleset::RuleSet,
    retained_foot: bool,
) -> Option<BlockerPlaneSource> {
    if retained_foot && entity.category() != EntityCategory::Structure {
        return None;
    }

    if entity.death.is_dying() || !entity.lifecycle.cell_marked() {
        return None;
    }
    if entity.passenger_role().is_inside_transport()
        || crate::sim::occupancy::cell_list_layer_for_entity(entity, terrain).is_none()
    {
        return None;
    }
    let pos = (entity.position.rx(), entity.position.ry());
    if entity.category() == EntityCategory::Structure {
        let size = interner
            .object_type(entity.type_ref(), rules)
            .map(|obj| obj.foundation.dimensions())
            .unwrap_or((1, 1));
        Some(BlockerPlaneSource::Building { origin: pos, size })
    } else {
        Some(BlockerPlaneSource::Cell(pos.0, pos.1))
    }
}

fn ground_gate_is_open(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    cell: (u16, u16),
) -> bool {
    occupancy
        .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
        .and_then(|id| entities.get(id))
        .is_some_and(|building| {
            interner
                .object_type(building.type_ref(), rules)
                .is_some_and(|object| object.gate)
                && building.is_open_gate()
        })
}

#[derive(Clone, Copy)]
pub(crate) enum GroundGate<'a> {

    Live {
        occupancy: &'a OccupancyGrid,
        entities: &'a EntityStore,
        rules: &'a crate::rules::ruleset::RuleSet,
        interner: &'a crate::sim::intern::StringInterner,
    },

    #[cfg(test)]
    Recorded(bool),
}

impl GroundGate<'_> {

    fn is_open(self, cell: crate::sim::occupancy::RawCellKey) -> bool {
        match self {
            Self::Live {
                occupancy,
                entities,
                rules,
                interner,
            } => match cell {
                crate::sim::occupancy::RawCellKey::Real(x, y) => {
                    ground_gate_is_open(occupancy, entities, rules, interner, (x, y))
                }
                crate::sim::occupancy::RawCellKey::Dummy => false,
            },
            #[cfg(test)]
            Self::Recorded(open) => open,
        }
    }
}

pub(crate) fn place_infantry_in_native_cell(
    raw: &crate::sim::occupancy::RawCellOccupationGrid,
    cell: crate::sim::occupancy::RawCellKey,
    layer: MovementLayer,
    input: DriveCoord,
    priority: bool,
    gate: GroundGate<'_>,
    rng: &mut SimRng,
) -> Option<u8> {
    let preferred = cell_kernel::infantry_preferred_spot(CellQueryPoint {
        x: input.x,
        y: input.y,
    });
    if priority {
        return Some(preferred);
    }
    let ground = raw.bits_at(cell, MovementLayer::Ground);
    let mask = if layer == MovementLayer::Bridge {
        raw.bits_at(cell, MovementLayer::Bridge)
    } else {
        ground
    };
    let refusal_bits = (mask & cell_kernel::INFANTRY_OCCUPATION_VEHICLE_BIT)
        | (ground & cell_kernel::INFANTRY_OCCUPATION_OBJECT_BIT);

    let gate_open =
        refusal_bits == cell_kernel::INFANTRY_OCCUPATION_OBJECT_BIT && gate.is_open(cell);
    if !cell_kernel::infantry_occupation_allows(refusal_bits, true, gate_open) {
        return None;
    }
    let random_row = (preferred == 0).then(|| rng.next_range_u32(4) as u8);
    cell_kernel::select_infantry_subcell(preferred, mask, false, random_row)
}

pub(crate) fn pick_infantry_sublocation(
    terrain: Option<&ResolvedTerrainGrid>,
    raw: &crate::sim::occupancy::RawCellOccupationGrid,
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &crate::sim::intern::StringInterner,
    rng: &mut SimRng,
    coords: DriveCoord,
) -> Option<(u8, bool)> {
    use crate::sim::occupancy::RawCellKey;
    let (key, deck) = match terrain {
        Some(terrain) => {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let cell = cells.lookup_world(coords.x, coords.y);
            let (level, _) = cells.ground_fields(cell);
            let deck = cell_kernel::selects_infantry_bridge_layer(
                cells.flags(cell) & 0x100 != 0,
                level,
                coords.z,
            );
            (RawCellKey::from_native(terrain, cell), deck)
        }
        None => (
            RawCellKey::Real((coords.x / 256) as u16, (coords.y / 256) as u16),
            false,
        ),
    };
    let layer = if deck {
        MovementLayer::Bridge
    } else {
        MovementLayer::Ground
    };
    let gate = GroundGate::Live {
        occupancy,
        entities,
        rules,
        interner,
    };
    place_infantry_in_native_cell(raw, key, layer, coords, false, gate, rng)
        .map(|spot| (spot, deck))
}

impl crate::sim::world::Simulation {

    pub(crate) fn place_infantry_in_ground_cell(
        interner: &StringInterner,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        point: DriveCoord,
    ) -> Option<u8> {
        use crate::sim::occupancy::RawCellKey;
        let key = match resolved_terrain.as_ref() {
            Some(terrain) => RawCellKey::from_native(
                terrain,
                crate::map::resolved_terrain::NativeCellQuery::canonical(terrain)
                    .lookup_world(point.x, point.y),
            ),
            None => RawCellKey::Real((point.x / 256) as u16, (point.y / 256) as u16),
        };
        Self::place_infantry_in_ground_key(interner, scenario_rng, substrate, rules, key, point)
    }

    pub(crate) fn place_infantry_spot_in_cell(
        interner: &StringInterner,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        resolved_terrain: &Option<ResolvedTerrainGrid>,
        rules: &crate::rules::ruleset::RuleSet,
        cell: crate::map::cell_index::NativeCellIdentity,
        request: DriveCoord,
    ) -> Result<Option<DriveCoord>, String> {
        let terrain = resolved_terrain
            .as_ref()
            .ok_or("PlaceInfantryInCell requires map cells")?;
        let key = crate::sim::occupancy::RawCellKey::from_native(terrain, cell);
        let Some(slot) = Self::place_infantry_in_ground_key(
            interner,
            scenario_rng,
            substrate,
            rules,
            key,
            request,
        ) else {
            return Ok(None);
        };
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(
            resolved_terrain.as_ref().unwrap(),
        );
        let [x, y] = cell_kernel::native_cell_own_xy(cell, &cells);
        let z = super::ground_pose::query_ground_height(&cells, request)?;
        Ok(Some(super::walk_head::selected_head(
            DriveCoord { x, y, z },
            slot,
            z,
            false,
        )))
    }

    pub(crate) fn place_infantry_in_ground_key(
        world_interner: &StringInterner,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        rules: &crate::rules::ruleset::RuleSet,
        key: crate::sim::occupancy::RawCellKey,
        request: DriveCoord,
    ) -> Option<u8> {
        place_infantry_in_native_cell(
            &substrate.raw_cell_occupation,
            key,
            MovementLayer::Ground,
            request,
            false,
            GroundGate::Live {
                occupancy: &substrate.occupancy,
                entities: &substrate.entities,
                rules,
                interner: world_interner,
            },
            scenario_rng,
        )
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CrushCapability {
    pub regular_crusher: bool,
    pub omni_crusher: bool,
}

impl CrushCapability {
    pub const fn new(regular_crusher: bool, omni_crusher: bool) -> Self {
        Self {
            regular_crusher,
            omni_crusher,
        }
    }

    pub const fn can_crush_units(self) -> bool {
        self.regular_crusher || self.omni_crusher
    }
}

pub const CRUSH_DISTANCE_SQ_LIMIT: i64 = 0x3fff;

pub fn within_crush_distance_sq(crusher: (i32, i32), victim: (i32, i32)) -> bool {
    let dx = i64::from(victim.0 - crusher.0);
    let dy = i64::from(victim.1 - crusher.1);
    dx * dx + dy * dy <= CRUSH_DISTANCE_SQ_LIMIT
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct CrushTarget {
    pub category: EntityCategory,

    pub crushable: bool,

    pub deploy_crush_immune: bool,

    pub omni_crush_resistant: bool,

    pub iron_curtained: bool,

    pub owner: crate::sim::intern::InternedId,
}

impl CrushTarget {

    pub fn from_entity(entity: &GameEntity, current_frame: u32) -> Self {
        Self {
            category: entity.category(),
            crushable: entity.seldom.crushable_facts.crushable(),
            deploy_crush_immune: deploy_crush_immune(entity),
            omni_crush_resistant: entity.mover_facts.omni_crush_resistant(),
            iron_curtained: crate::sim::superweapon::invulnerability::is_invulnerable(
                entity.invulnerability.as_ref(),
                current_frame,
            ),
            owner: entity.owner(),
        }
    }
}

pub fn can_crush(
    capability: CrushCapability,
    target: CrushTarget,
    allied: impl FnOnce(crate::sim::intern::InternedId) -> bool,
) -> bool {
    capability.can_crush_units() && object_is_crushable_by(capability.omni_crusher, target, allied)
}

pub(crate) fn object_is_crushable_by(
    omni_crusher: bool,
    target: CrushTarget,
    allied: impl FnOnce(crate::sim::intern::InternedId) -> bool,
) -> bool {
    ((omni_crusher && target.category != EntityCategory::Structure && !target.omni_crush_resistant)
        || (target.crushable && !target.deploy_crush_immune))
        && !allied(target.owner)
        && !target.iron_curtained
}

fn deploy_crush_immune(entity: &GameEntity) -> bool {

    entity.native_crush_immunity() != 0
}

pub(crate) fn emit_crush_kill_sounds_at(
    victim: &crate::sim::game_entity::GameEntity,
    crusher_location: DriveCoord,
    rules: &crate::rules::ruleset::RuleSet,
    interner: &mut crate::sim::intern::StringInterner,
    sound_events: &mut crate::sim::world::FrameChannel<crate::sim::world::SimSoundEvent>,
) {

    let Some(obj) =
        interner.object_type_in_category(victim.type_ref(), victim.category().into(), rules)
    else {
        return;
    };
    if let Some(ref crush_sound) = obj.crush_sound {
        let id = interner.intern(crush_sound);
        sound_events.emit(crate::sim::world::SimSoundEvent::EntityCrushed {
            crush_sound_id: id,
            world: crusher_location.into(),
        });
    }
}

pub fn crushes(
    victim_id: u64,
    entities: &EntityStore,
    crusher_id: u64,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    interner: &crate::sim::intern::StringInterner,
    crusher_coord: (i32, i32),
    capability: CrushCapability,
    current_frame: u32,
) -> bool {
    if !capability.can_crush_units() || victim_id == crusher_id {
        return false;
    }
    let Some(crusher) = entities.get(crusher_id) else {
        return false;
    };
    let crusher_owner = crusher.owner();
    entities.get(victim_id).is_some_and(|victim| {

        let [x, y] = super::ground_pose::position_world_xy(&victim.position);
        within_crush_distance_sq(crusher_coord, (x, y))
            && can_crush(
                capability,
                CrushTarget::from_entity(victim, current_frame),
                |owner| {
                    crate::sim::combat::combat_weapon::is_ally_by_object(
                        Some(alliances),
                        interner,
                        crusher_owner,
                        owner,
                    )
                },
            )

            && !victim.is_falling_down()
    })
}
