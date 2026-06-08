use super::*;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::HouseCostFactors;
use crate::sim::components::{DriveCoord, NavTargetRef};
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::houses::Houses;
use crate::sim::mission::authority::LiveReadyInputProvider;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::production::ProductionState;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::util::native_x87::NativeF32Bits;

type CostFactors = [NativeF32Bits; 5];
const UNIT_FACTORS: CostFactors = [NativeF32Bits::ONE; 5];

#[derive(Debug, Clone, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
struct RegisteredBuilding {
    id: u64,

    plant: Option<CostFactors>,

    secret_lab: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct HouseBaseState {
    registrations: Vec<RegisteredBuilding>,

    buildings: Vec<u64>,

    plants: Vec<u64>,

    secret_labs: Vec<u64>,

    radius: i32,
}

impl std::hash::Hash for RegisteredBuilding {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.id.hash(state);
        self.plant.hash(state);
        if self.secret_lab {
            b"secret-lab-type-v382".hash(state);
        }
    }
}

impl std::hash::Hash for HouseBaseState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.registrations.hash(state);
        self.buildings.hash(state);
        self.plants.hash(state);
        self.radius.hash(state);
        if !self.secret_labs.is_empty() {
            b"house-secret-labs-v382".hash(state);
            self.secret_labs.hash(state);
        }
    }
}

struct ProjectionBuilding {
    cost: i32,
    coord: DriveCoord,
}

fn project_geometry(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    tracked_buildings: i32,
    buildings: &[ProjectionBuilding],
    alternate: (u16, u16),
) -> (Option<(u16, u16)>, i32) {
    if tracked_buildings <= 0 {
        return (None, 0);
    }
    let mut weight_total = 0_i32;
    let mut sum_x = 0_i32;
    let mut sum_y = 0_i32;
    for building in buildings {
        let weight = (building.cost / 1000).wrapping_add(1);
        if weight > 0 {
            weight_total = weight_total.wrapping_add(weight);
            sum_x = sum_x.wrapping_add(building.coord.x.wrapping_mul(weight));
            sum_y = sum_y.wrapping_add(building.coord.y.wrapping_mul(weight));
        }
    }
    let primary = if weight_total > 0 {
        let x = (sum_x / weight_total / 256) as i16;
        let y = (sum_y / weight_total / 256) as i16;
        nearby_passable_cell(
            playfield_bounds,
            playfield_size_height,
            occupancy,
            raw_occupation,
            entities,
            terrain_objects,
            zone_grid,
            path_grid,
            terrain,
            overlays,
            binary_frame,
            (i32::from(x), i32::from(y)),
            NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: SpeedType::Foot,
                    required_zone_id: None,
                    movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                NearbyFootprint::SINGLE,
            ),
        )
        .filter(|&cell| cell != (0, 0))
    } else {
        None
    };
    if weight_total <= 1 {
        return (primary, 512);
    }
    let origin = if alternate != (0, 0) {
        alternate
    } else {
        primary.unwrap_or((0, 0))
    };
    let mut radius_sum = 0_i32;
    for building in buildings {

        let origin_coord = if origin == (0, 0) {
            DriveCoord { x: 0, y: 0, z: 0 }
        } else {
            crate::sim::movement::target_cell_coord(
                origin.0,
                origin.1,
                terrain
                    .map(crate::map::resolved_terrain::NativeCellQuery::canonical)
                    .as_ref(),
            )
        };
        let distance = crate::util::native_x87::object_distance(
            [building.coord.x, building.coord.y, building.coord.z],
            [origin_coord.x, origin_coord.y, origin_coord.z],
            None,
        );
        radius_sum = radius_sum.wrapping_add(distance);
    }
    (primary, (radius_sum / weight_total).max(512))
}

impl RegisteredBuilding {
    fn new(id: u64, object: &ObjectType) -> Self {
        Self {
            id,
            plant: object.factory_plant.then_some(object.cost_bonuses),
            secret_lab: object.secret_lab().enabled(),
        }
    }
}

impl HouseBaseState {

    pub(crate) const fn radius(&self) -> i32 {
        self.radius
    }

    pub(crate) fn retain_radius(&mut self, radius: i32) {
        self.radius = radius;
    }

    pub(crate) fn factory_plant_factors(&self) -> CostFactors {
        let mut factors = UNIT_FACTORS;
        for &id in &self.plants {
            if let Some(bonuses) = self.registration(id).and_then(|entry| entry.plant) {
                for (factor, bonus) in factors.iter_mut().zip(bonuses) {
                    *factor = multiply_factor(*factor, bonus);
                }
            }
        }
        factors
    }

    pub(crate) fn factory_plants(&self) -> &[u64] {
        &self.plants
    }

    pub(crate) fn secret_labs(&self) -> &[u64] {
        &self.secret_labs
    }

    pub(crate) fn buildings(&self) -> &[u64] {
        &self.buildings
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn replace_buildings_for_test(&mut self, buildings: Vec<u64>) {
        self.buildings = buildings;
    }

    fn registration(&self, id: u64) -> Option<&RegisteredBuilding> {
        self.registrations
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()
            .map(|index| &self.registrations[index])
    }

    fn register(&mut self, entry: RegisteredBuilding) {
        match self
            .registrations
            .binary_search_by_key(&entry.id, |entry| entry.id)
        {
            Ok(_) => {}
            Err(index) => self.registrations.insert(index, entry),
        }
    }

    fn unregister(&mut self, id: u64) -> Option<RegisteredBuilding> {
        let index = self
            .registrations
            .binary_search_by_key(&id, |entry| entry.id)
            .ok()?;
        Some(self.registrations.remove(index))
    }

    fn remove_membership(&mut self, id: u64) {

        remove_first(&mut self.secret_labs, id);
        remove_first(&mut self.plants, id);
        remove_first(&mut self.buildings, id);
    }

    fn append_membership(&mut self, id: u64) {
        if self.registration(id).is_some_and(|entry| entry.secret_lab) {
            self.secret_labs.push(id);
        }
        if self
            .registration(id)
            .is_some_and(|entry| entry.plant.is_some())
        {
            self.plants.push(id);
        }
        self.buildings.push(id);
    }
}

fn remove_first(ids: &mut Vec<u64>, id: u64) {
    if let Some(index) = ids.iter().position(|&candidate| candidate == id) {
        ids.remove(index);
    }
}

fn multiply_factor(lhs: NativeF32Bits, rhs: NativeF32Bits) -> NativeF32Bits {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    X87::store_f32_masked_chop(X87::mul(X87::load_f32(lhs), X87::load_f32(rhs)))
}

impl Simulation {

    pub(crate) fn trigger_auto_base_building(
        &mut self,
        owner: InternedId,
        value: i32,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(house) = self.houses.get_mut(&owner) else {
            return false;
        };
        if !house.set_auto_base_building_from_trigger(value) {
            return true;
        }
        let first = house.build_const_order().first().copied();
        if let Some(cell) =
            first.and_then(|id| raw_building_base_cell(&self.substrate.entities, id))
        {
            let house = self.houses.get_mut(&owner).expect("retained owner");
            house.set_base_center(cell);
            house.anchor_base_plan(cell);
        }
        if self.houses[&owner].base_plan().nodes().is_empty() {
            return self.initialize_house_base_from_build_const(owner, rules, registry, effects);
        }
        true
    }

    fn initialize_house_base_from_build_const(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let candidate = self.houses[&owner]
            .base_projection()
            .buildings()
            .iter()
            .rev()
            .find_map(|&id| {
                let building = self.substrate.entities.get(id)?;
                (!building.lifecycle.in_limbo()
                    && building.seldom.type_facts.build_const_eligible())
                .then_some(id)
            });
        let Some(cell) =
            candidate.and_then(|id| raw_building_base_cell(&self.substrate.entities, id))
        else {
            return true;
        };
        self.houses
            .get_mut(&owner)
            .expect("retained owner")
            .set_base_center(cell);

        if self.session.rule_policy().permits_paranoid_reactions()
            && !self.houses[&owner].is_human()
        {
            self.computer_paranoid(rules, registry, effects);
        }

        if self.houses[&owner].base_plan().nodes().is_empty() {
            let house = &self.houses[&owner];
            let Some(country) = house
                .country()
                .map(|id| self.interner.resolve(id).to_owned())
            else {
                return false;
            };
            let (side, difficulty, tech_level) =
                (house.side_index(), house.difficulty(), house.tech_level());
            if crate::sim::base_plan_generation::preflight_recalc(
                rules,
                &country,
                side,
                difficulty,
                self.session.game_options().super_weapons,
            )
            .is_err()
            {
                return false;
            }
            self.without_object_placement_scope(|sim| {
                let house = sim.houses.get_mut(&owner).expect("retained owner");
                crate::sim::base_plan_generation::recalc_base_plan(
                    house.base_plan_mut(),
                    rules,
                    &sim.type_tech_levels,
                    &country,
                    side,
                    difficulty,
                    tech_level,
                    sim.session.game_options().super_weapons,
                    &mut sim.scenario_rng,
                );
            });
        }
        let house = self.houses.get_mut(&owner).expect("retained owner");
        house
            .base_plan_mut()
            .anchor_first_node(crate::sim::base_plan::pack_base_plan_cell(
                i32::from(cell.0 as i16),
                i32::from(cell.1 as i16),
            ));
        house.anchor_base_plan(cell);
        true
    }
}

fn raw_building_base_cell(entities: &EntityStore, id: u64) -> Option<(u16, u16)> {
    let building = entities.get(id)?;
    let coord = crate::sim::movement::ground_pose::position_world_coord(&building.position);
    let (x, y) = crate::sim::movement::coord_cell(coord);
    Some((x as u16, y as u16))
}

impl Simulation {

    pub(super) fn move_ground_forces_to_base(
        &mut self,
        owner: InternedId,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {

        let count = self.substrate.entities.techno_registry_len();
        let Some(origin) = self.houses.get(&owner).map(HouseState::base_origin) else {
            return;
        };

        let Some((x, y)) = nearby_passable_cell(
            self.playfield_bounds(),
            self.playfield_size_height(),
            &self.substrate.occupancy,
            &self.substrate.raw_cell_occupation,
            &self.substrate.entities,
            &self.terrain_objects,
            self.zone_grid.as_ref(),
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            (i32::from(origin.0), i32::from(origin.1)),
            NearbyArgs::plain(
                PassabilityArgs {
                    speed_type: SpeedType::Foot,
                    required_zone_id: None,
                    movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                    bridge_aware_zone: false,
                },
                NearbyFootprint::new(4, 4),
            ),
        )
        .filter(|&cell| cell != (0, 0)) else {
            return;
        };
        let destination = NavTargetRef::cell(x.wrapping_add(1), y.wrapping_add(1));
        let move_mission = MissionId::from_known(MissionType::Move);
        for index in 0..count {
            let Some(id) = self.substrate.entities.techno_registry_at(index) else {
                continue;
            };
            let Some(entity) = self.substrate.entities.get(id) else {
                continue;
            };

            if entity.owner() != owner
                || matches!(
                    entity.category(),
                    EntityCategory::Structure | EntityCategory::Aircraft
                )
                || crate::sim::mcv_deploy::deploys_into(&self.interner, entity, rules)
                    .is_some_and(|target| target.construction_yard)
            {
                continue;
            }

            if self
                .houses
                .get(&owner)
                .is_none_or(|house| house.base_origin() == (0, 0))
            {
                continue;
            }

            let _ =
                self.assign_destination_represented(id, Some(destination), rules, frame_effects);
            if let Some(entity) = self.substrate.entities.get_mut(id) {
                entity.set_archive_target(None);
            }
            let _ = self.mission_queue_exact(
                id,
                move_mission,
                0,
                self.session.binary_frame(),
                &LiveReadyInputProvider { rules },
            );
        }
    }
}

pub(crate) fn house_base_coordinate(
    houses: &Houses,
    owner: InternedId,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> [i32; 3] {
    let origin = houses.get(&owner).map_or((0, 0), HouseState::base_origin);
    if origin == (0, 0) {
        return [0, 0, 0];
    }

    let coord = crate::sim::movement::navcom::target_cell_coord(origin.0, origin.1, cells);
    [coord.x, coord.y, coord.z]
}

pub(crate) fn house_outside_zones(
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    owner: InternedId,
    coord: [i32; 3],
) -> bool {
    if coord == [0, 0, 0] {
        return true;
    }
    let Some(house) = houses.get(&owner) else {
        return true;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let base = house_base_coordinate(houses, owner, cells.as_ref());
    let distance = crate::util::native_x87::distance_3d_leptons(base, coord);
    let radius = house.base_radius();
    distance > radius && radius.wrapping_shl(2) < distance
}

pub(crate) fn house_random_cell_in_zone(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    owner: InternedId,
    zone: i32,
) -> Option<(i32, i32)> {

    const ZONE_FACING_START: [u16; 4] = [0xE000, 0x2000, 0x6000, 0xA000];
    let house = houses.get(&owner)?;
    let radius = house.base_radius().clamp(768, 2048);
    let origin = house.base_origin();
    let bounds = (playfield_bounds)?;
    let terrain = resolved_terrain?;
    let native_cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let coord = match zone {
        0 => {
            let magnitude = rng.next_range_i32_inclusive(0, radius);
            let base = house_base_coordinate(houses, owner, Some(&native_cells));
            let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
                cell_grid(playfield_bounds, playfield_size_height, resolved_terrain),
                &mut *rng,
                base[0],
                base[1],
                magnitude,
                crate::sim::combat::inviso_scatter::RandomDirectionSnap::CellCenter,
            );
            [x, y, base[2]]
        }
        1..=4 => {
            let magnitude = rng.next_range_i32_inclusive(radius, radius.wrapping_mul(2));
            let draw = rng.next_u32() as u16;
            let facing = (draw & 0x3FFF).wrapping_add(ZONE_FACING_START[(zone - 1) as usize]);
            let base = house_base_coordinate(houses, owner, Some(&native_cells));
            let [x, y] = crate::util::native_trig::facing_step_world_xy(
                [base[0], base[1]],
                facing,
                magnitude,
            );
            [x, y, base[2]]
        }
        _ => [0, 0, 0],
    };
    let cell = if coord != [0, 0, 0] {
        (
            i32::from(crate::util::lepton::lepton_to_cell_packed(coord[0])),
            i32::from(crate::util::lepton::lepton_to_cell_packed(coord[1])),
        )
    } else if zone == 0 {
        (i32::from(origin.0), i32::from(origin.1))
    } else {
        house_random_cell_in_zone(
            playfield_bounds,
            playfield_size_height,
            rng,
            houses,
            resolved_terrain,
            owner,
            0,
        )?
    };
    let terrain = resolved_terrain?;
    let native_cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    if crate::sim::cell_rect::cell_is_in_playfield_height_aware_in_query(
        cell,
        Some(bounds),
        Some(terrain),
        Some(&native_cells),
    ) {
        return Some(cell);
    }
    Some(crate::sim::cell_rect::clamp_cell_to_playfield(
        cell,
        bounds,
        Some(terrain),
        Some(&native_cells),
    ))
}

pub(crate) fn house_return_cell(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    rng: &mut crate::sim::rng::SimRng,
    houses: &Houses,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    house: InternedId,
    actor_id: u64,
) -> Option<(u16, u16)> {
    let actor = entities.get(actor_id)?;
    if !matches!(
        actor.category(),
        EntityCategory::Unit | EntityCategory::Infantry
    ) {
        return None;
    }

    let current = crate::sim::movement::ground_pose::position_world_coord(&actor.position);

    if !houses.contains_key(&house)
        || resolved_terrain.is_none()
        || playfield_bounds.is_none()
        || zone_grid.is_none()
    {
        return None;
    }
    map_size_diamond(playfield_bounds, playfield_size_height)?;

    let seed = house_random_cell_in_zone(
        playfield_bounds,
        playfield_size_height,
        rng,
        houses,
        resolved_terrain,
        house,
        0,
    )?;
    let terrain = resolved_terrain?;
    let zones = zone_grid?;
    let native_cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
    let current_cell = (
        i32::from(crate::util::lepton::lepton_to_cell_packed(current.x)),
        i32::from(crate::util::lepton::lepton_to_cell_packed(current.y)),
    );
    let zone = zones.get_zone_id_native_in_query(
        terrain,
        (current_cell.0 as u16, current_cell.1 as u16),
        crate::rules::locomotor_type::MovementZone::Normal,
        false,
        Some(&native_cells),
    )?;

    nearby_passable_cell(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        resolved_terrain,
        overlays,
        binary_frame,
        seed,
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Track,
                required_zone_id: Some(zone),
                movement_zone: crate::rules::locomotor_type::MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::SINGLE,
        ),
    )
    .filter(|&cell| cell != (0, 0))
}

pub(crate) fn recalculate_house_base_geometry(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &mut Houses,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    owner: InternedId,
    rules: &RuleSet,
) -> bool {
    let Some(house) = houses.get(&owner) else {
        return false;
    };
    if terrain.is_none()
        || playfield_bounds.is_none()
        || map_size_diamond(playfield_bounds, playfield_size_height).is_none()
    {
        return false;
    }
    let mut buildings = Vec::with_capacity(house.base_projection().buildings.len());
    if house.tracking().buildings() > 0 {
        for &id in house.base_projection().buildings() {
            let Some(entity) = entities.get(id) else {
                continue;
            };
            if entity.lifecycle.in_limbo() || entity.health.current() <= 0 {
                continue;
            }
            let Some(object) = interner.object_type(entity.type_ref(), rules) else {
                continue;
            };
            buildings.push(ProjectionBuilding {
                cost: cost_of(interner, &*houses, owner, object, rules),
                coord: crate::sim::movement::ground_pose::object_get_coords(entity, terrain),
            });
        }
    }
    let (primary, radius) = project_geometry(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        terrain_objects,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        house.tracking().buildings(),
        &buildings,
        house.alternate_base_center(),
    );
    houses
        .get_mut(&owner)
        .expect("projection House remains registered")
        .retain_base_geometry(primary, radius);
    true
}

pub(crate) fn determine_house_edge(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    production: &ProductionState,
    houses: &mut Houses,
    owner: InternedId,
    building: u64,
    rules: &RuleSet,
) {
    let Some(bounds) = playfield_bounds else {
        return;
    };
    let primary_yard_factory = production.is_primary_factory(building)
        && entities
            .get(building)
            .and_then(|entity| interner.object_type(entity.type_ref(), rules))
            .is_some_and(|object| {
                object.factory_type() == Some(crate::rules::object_type::FactoryType::BuildingType)
            });
    let anchor = if primary_yard_factory {
        Some(building)
    } else {
        let Some(house) = houses.get(&owner) else {
            return;
        };
        let mut yard = None;
        let mut other = None;
        if house.tracking().buildings() != 0 {
            for &id in house.base_projection().buildings() {
                let Some(entity) = entities.get(id) else {
                    continue;
                };
                if entity.lifecycle.in_limbo() {
                    continue;
                }
                if interner
                    .object_type(entity.type_ref(), rules)
                    .is_some_and(|object| object.construction_yard)
                {
                    yard = Some(id);
                    if production.is_primary_factory(id) {
                        break;
                    }
                } else if other.is_none() {
                    other = Some(id);
                }
            }
        }
        yard.or(other)
    };
    let Some(cell) = anchor
        .and_then(|id| entities.get(id))
        .and_then(super::lifecycle::object_get_coords_cell)
    else {
        return;
    };
    let edge = crate::sim::house_state::determine_waypoint_edge(cell, bounds);
    if let Some(house) = houses.get_mut(&owner) {
        house.assign_waypoint_edge(edge);
    }
}

impl Simulation {

    pub(crate) fn house_cost_factors(
        houses: &Houses,
        owner: InternedId,
    ) -> Option<HouseCostFactors> {
        Some(houses.get(&owner)?.cost_factors())
    }

    pub fn cost_of(&self, owner: InternedId, object: &ObjectType, rules: &RuleSet) -> i32 {
        cost_of(&self.interner, &self.houses, owner, object, rules)
    }
}

pub fn cost_of(
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    object: &ObjectType,
    rules: &RuleSet,
) -> i32 {
    debug_assert!(
        houses.get(&owner).is_none_or(|house| {
            house.country_cost_mults().0
                == rules.country_cost_mults(interner.resolve(house.house_type_id()))
        }),
        "a House's `Cost*Mult=` copy differs from its type's: project it at creation"
    );
    rules.cost_of(
        object,
        crate::sim::world::Simulation::house_cost_factors(houses, owner).as_ref(),
    )
}

pub(crate) fn house_grinders(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> Vec<u64> {
    house_buildings_where(entities, interner, houses, owner, rules, |object| {
        object.grinding
    })
}

impl Simulation {

    pub fn theoretical_power_for_owner(&self, rules: &RuleSet, owner: &str) -> i32 {
        theoretical_power_for_owner(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            rules,
            owner,
        )
    }
}

pub fn theoretical_power_for_owner(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: &str,
) -> i32 {
    let Some(house) = interner.get(owner).and_then(|id| houses.get(&id)) else {
        return 0;
    };
    house
        .base_projection()
        .buildings()
        .iter()
        .filter_map(|&id| {
            entities
                .get(id)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        })
        .fold(0_i32, |total, object| {
            total.wrapping_add(object.power.wrapping_abs())
        })
}

pub(crate) fn house_unit_repair_stations(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> Vec<u64> {
    house_buildings_where(entities, interner, houses, owner, rules, |object| {
        object.unit_repair
    })
}

pub(crate) fn house_absorbers(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> Vec<u64> {
    house_buildings_where(entities, interner, houses, owner, rules, |object| {
        object.absorbs_passengers()
    })
}

pub(crate) fn house_bunkers(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> Vec<u64> {
    house_buildings_where(entities, interner, houses, owner, rules, |object| {
        object.bunker
    })
}

pub(crate) fn house_occupiables(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
) -> Vec<u64> {

    house_buildings_where(entities, interner, houses, owner, rules, |object| {
        object.can_be_occupied && object.tech_level > -1
    })
}

fn house_buildings_where(
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    houses: &Houses,
    owner: InternedId,
    rules: &RuleSet,
    gate: impl Fn(&ObjectType) -> bool,
) -> Vec<u64> {
    let Some(house) = houses.get(&owner) else {
        return Vec::new();
    };
    house
        .base_projection()
        .buildings()
        .iter()
        .copied()
        .filter(|&id| {
            entities
                .get(id)
                .and_then(|entity| interner.object_type(entity.type_ref(), rules))
                .is_some_and(&gate)
        })
        .collect()
}

impl Simulation {
    pub(super) fn register_house_base_building(
        interner: &StringInterner,
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.category() != EntityCategory::Structure {
            return;
        }
        let Some(object) =
            interner.object_type_in_category(entity.type_ref(), entity.category().into(), rules)
        else {
            return;
        };
        let entry = RegisteredBuilding::new(id, object);
        let owner = entity.owner();
        if let Some(house) = houses.get_mut(&owner) {
            house.base_projection_mut().register(entry);
        }
    }

    pub(super) fn append_house_base_building(
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
    ) {
        let Some(owner) = substrate
            .entities
            .get(id)
            .filter(|entity| entity.category() == EntityCategory::Structure)
            .map(|entity| entity.owner())
        else {
            return;
        };
        if let Some(house) = houses.get_mut(&owner) {
            house.base_projection_mut().append_membership(id);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn append_house_base_building_for_test(&mut self, id: u64) {
        append_house_base_building_for_test(&self.substrate, &mut self.houses, id)
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn append_house_base_building_for_test(
    substrate: &crate::sim::world::ObjectSubstrate,
    houses: &mut Houses,
    id: u64,
) {
    crate::sim::world::Simulation::append_house_base_building(substrate, &mut *houses, id);
}

pub(super) fn join_house_base_lists(
    playfield_bounds: Option<crate::sim::cell_rect::PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &crate::sim::intern::StringInterner,
    terrain_objects: &TerrainObjectStore,
    houses: &mut Houses,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    path_grid: Option<&crate::sim::pathfinding::PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&crate::sim::overlay_grid::OverlayGrid>,
    binary_frame: u32,
    id: u64,
    old_owner: InternedId,
    owner: InternedId,
    rules: &RuleSet,
) {

    recalculate_house_base_geometry(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        old_owner,
        rules,
    );
    recalculate_house_base_geometry(
        playfield_bounds,
        playfield_size_height,
        occupancy,
        raw_occupation,
        entities,
        interner,
        terrain_objects,
        houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        binary_frame,
        owner,
        rules,
    );
    if let Some(house) = houses.get_mut(&owner) {
        house.base_projection_mut().append_membership(id);
    }
}

impl Simulation {
    pub(super) fn remove_house_base_membership(
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
    ) {
        if !substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        {
            return;
        }

        for house in houses.values_mut() {
            house.base_projection_mut().remove_membership(id);
        }
    }

    pub(super) fn release_house_base_tracking(
        substrate: &ObjectSubstrate,
        houses: &mut Houses,
        id: u64,
    ) {
        if let Some(owner) = substrate.entities.get(id).map(|entity| entity.owner())
            && let Some(house) = houses.get_mut(&owner)
        {

            house.base_projection_mut().unregister(id);
        }
    }
}

impl crate::sim::houses::Houses {

    pub(super) fn leave_house_base_lists(&mut self, id: u64, owner: InternedId) {
        if let Some(house) = self.get_mut(&owner) {
            house.base_projection_mut().remove_membership(id);
        }
    }

    pub(super) fn move_house_base_tracking(
        &mut self,
        id: u64,
        old_owner: InternedId,
        new_owner: InternedId,
    ) {
        let Some(entry) = self
            .get_mut(&old_owner)
            .and_then(|house| house.base_projection_mut().unregister(id))
        else {
            return;
        };
        if let Some(house) = self.get_mut(&new_owner) {
            house.base_projection_mut().register(entry);
        }
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;
    use crate::sim::combat::Health;
    use crate::sim::game_entity::GameEntity;

    fn native_map_fixture() -> Simulation {
        let mut sim = Simulation::new();
        crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.resolved_terrain,
            &mut sim.shared_cell_dummy,
            &mut sim.real_cell_bridge_flags_0x1180,
            &mut sim.dynamic_terrain_cells,
            &mut sim.ice_cracks,
            crate::map::resolved_terrain::test_flat_ground_grid(17),
        );
        *sim.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
            base: 8,
            off_fc: 0,
            off_100: 0,
            off_104: 8,
            off_108: 8,
        });
        *sim.playfield_size_height = Some(8);
        sim.session.set_map_width_for_test(17);
        sim.session.set_map_height_for_test(17);
        sim.session.set_binary_frame_for_test(100);
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        sim
    }

    fn add_house(
        interner: &mut crate::sim::intern::StringInterner,
        houses: &mut Houses,
        name: &str,
        rules: &RuleSet,
    ) -> InternedId {
        let owner = interner.intern(name);
        let mut house = crate::sim::house_state::HouseState::new(owner, 0, None, false, 0, 10);
        house.project_country_mults(rules, &*interner);
        houses.register(house);
        owner
    }

    fn geometry(houses: &Houses, owner: InternedId) -> (Option<(u16, u16)>, i32) {
        let house = &houses[&owner];
        (house.base_center(), house.base_radius())
    }

    fn ordinary_rules() -> RuleSet {
        RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [BuildingTypes]\n0=FIRST\n1=SECOND\n\
             [FIRST]\nCost=2000\nStrength=1000\nFoundation=1x1\n\
             [SECOND]\nCost=1000\nStrength=1000\nFoundation=1x1\n",
        ))
        .unwrap()
    }

    fn native_home_fixture(input: &serde_json::Value) -> (Simulation, u64, InternedId) {
        let mut sim = native_map_fixture();
        if let Some(bounds) = input["bounds"].as_array() {
            *sim.playfield_bounds = Some(crate::sim::cell_rect::PlayfieldBounds {
                base: bounds[0].as_i64().unwrap() as i32,
                off_fc: bounds[2].as_i64().unwrap() as i32,
                off_100: bounds[3].as_i64().unwrap() as i32,
                off_104: bounds[4].as_i64().unwrap() as i32,
                off_108: bounds[5].as_i64().unwrap() as i32,
            });
            *sim.playfield_size_height = Some(bounds[1].as_i64().unwrap() as i32);
        }
        let mut terrain = sim.resolved_terrain.take().unwrap();
        if let Some(cells) = input["cells"].as_array() {
            for cell in cells {
                let x = cell["xy"][0].as_u64().unwrap() as u16;
                let y = cell["xy"][1].as_u64().unwrap() as u16;
                let target = terrain.cell_mut_for_test(x, y).unwrap();
                if let Some(level) = cell["level"].as_i64() {
                    target.level = level as u8;
                }
                if let Some(slope) = cell["slope"].as_u64() {
                    target.slope_type = slope as u8;
                }
                if let Some(flags) = cell["flags"].as_u64() {
                    target.bridge_facts.raw_flags = flags as u32;
                }
                if let Some(land) = cell["land"].as_i64() {
                    target.land_type = land as u8;
                }
            }
        }
        crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.resolved_terrain,
            &mut sim.shared_cell_dummy,
            &mut sim.real_cell_bridge_flags_0x1180,
            &mut sim.dynamic_terrain_cells,
            &mut sim.ice_cracks,
            terrain,
        );
        let terrain = sim.resolved_terrain.as_ref().unwrap();
        let path_grid = PathGrid::from_resolved_terrain(terrain);
        let mut zones = ZoneGrid::build_with_native_map_context(
            &path_grid,
            terrain,
            &[],
            map_size_diamond(sim.playfield_bounds(), sim.playfield_size_height()),
            *sim.playfield_bounds,
        );
        let overrides = input["zone_overrides"].as_array();
        let base = zones.base_topology_mut_for_test();
        base.zone_ids_mut_for_test().fill(0);
        base.movement_classes_mut_for_test().fill(0);
        let row = crate::rules::locomotor_type::MovementZone::Normal
            .matrix_row()
            .unwrap();

        let labels = overrides.map_or(0, Vec::len) + 1;
        for raw_row in base.raw_zone_ids_by_row_mut_for_test() {
            raw_row.resize(labels, 1);
        }
        base.raw_zone_ids_by_row_mut_for_test()[row].fill(1);
        if let Some(overrides) = overrides {
            for (index, zone) in overrides.iter().enumerate() {
                let x = zone["xy"][0].as_u64().unwrap() as usize;
                let y = zone["xy"][1].as_u64().unwrap() as usize;
                base.zone_ids_mut_for_test()[y * 17 + x] =
                    index as crate::sim::pathfinding::zone_map::ZoneId + 1;
                base.raw_zone_ids_by_row_mut_for_test()[row][index + 1] =
                    zone["group"].as_u64().unwrap() as crate::sim::pathfinding::zone_map::ZoneId;
            }
        }
        *sim.zone_grid = Some(zones.into());

        terrain.stamp_dummy_cell_requested_coord(-7, 1);
        terrain.test_set_dummy_cell_level_slope(0, 0);

        let owner = add_house(
            &mut sim.interner,
            &mut sim.houses,
            "Americans",
            &ordinary_rules(),
        );
        let cell = |key: &str, default| {
            input[key].as_array().map_or(default, |cell| {
                (
                    cell[0].as_i64().unwrap() as u16,
                    cell[1].as_i64().unwrap() as u16,
                )
            })
        };
        let primary = cell("primary", (8, 8));
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_base_geometry_for_test(
            (primary != (0, 0)).then_some(primary),
            input["radius"].as_i64().unwrap() as i32,
        );
        house.set_alternate_base_center_for_test(cell("alternate", (0, 0)));
        let current = input["current"]
            .as_array()
            .map_or([2688, 2688, 0], |coord| {
                std::array::from_fn(|axis| coord[axis].as_i64().unwrap() as i32)
            });
        let family = input["family"].as_str().unwrap();
        let category = match family {
            "MTNK" => EntityCategory::Unit,
            "E1" => EntityCategory::Infantry,
            _ => panic!("uncovered native concrete class {family}"),
        };
        let type_ref = sim.interner.intern(family);
        let id = 1;
        let rx = (current[0] / 256).max(0) as u16;
        let ry = (current[1] / 256).max(0) as u16;
        let mut actor = GameEntity::new_at_frame_zero_for_test(
            id,
            rx,
            ry,
            0,
            0,
            owner,
            Health::new(100),
            type_ref,
            category,
            0,
            0,
            false,
        );

        actor
            .position
            .set_sub_x_for_test(SimFixed::from_num(current[0] - i32::from(rx) * 256));
        actor
            .position
            .set_sub_y_for_test(SimFixed::from_num(current[1] - i32::from(ry) * 256));
        actor
            .position
            .set_exact_z_leptons_for_test(Some(current[2]));
        actor.set_on_bridge(input["on_bridge"].as_bool().unwrap_or(false));
        sim.substrate.entities.insert(actor);
        *sim.scenario_rng = crate::sim::rng::SimRng::new(input["seed"].as_u64().unwrap());
        (sim, id, owner)
    }

    #[test]
    fn unlimbo_preappend_limbo_and_uninit_retain_native_historical_geometry() {
        let rules = ordinary_rules();
        let mut sim = native_map_fixture();
        let owner = add_house(&mut sim.interner, &mut sim.houses, "Americans", &rules);
        let first = sim
            .spawn_object("FIRST", "Americans", 5, 5, 0, &rules)
            .unwrap();

        assert_eq!(geometry(&sim.houses, owner), (None, 512));
        assert_eq!(sim.houses[&owner].base_projection().buildings(), [first]);
        let second = sim
            .spawn_object("SECOND", "Americans", 13, 9, 0, &rules)
            .unwrap();
        assert_eq!(
            sim.houses[&owner].base_projection().buildings(),
            [first, second]
        );
        let (primary, radius) = geometry(&sim.houses, owner);
        let primary = primary.expect("first building has a nearby Foot cell");
        assert!(
            primary.0.abs_diff(5) <= 1 && primary.1.abs_diff(5) <= 1,
            "preappend query sees first building, including its occupied cell: {primary:?}"
        );
        assert_eq!(radius, 512);

        assert_eq!(
            sim.techno_limbo_with_rules(second, &rules),
            lifecycle::ConcealOutcome::Concealed
        );

        assert_eq!(geometry(&sim.houses, owner), (Some((8, 7)), 512));
        assert_eq!(sim.houses[&owner].base_projection().buildings(), [first]);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_base_center((14, 14));
        assert_eq!(
            sim.techno_limbo_with_rules(second, &rules),
            lifecycle::ConcealOutcome::AlreadyConcealed
        );
        assert_eq!(geometry(&sim.houses, owner), (Some((14, 14)), 512));

        sim.uninit_with_rules(first, &rules);
        assert_eq!(geometry(&sim.houses, owner), (None, 512));
        sim.uninit_with_rules(second, &rules);
        sim.process_pending_delete();
        assert_eq!(sim.houses[&owner].tracking().buildings(), 0);
        assert_eq!(
            geometry(&sim.houses, owner),
            (None, 512),
            "destructor does not recalculate"
        );
    }

    #[test]
    fn failed_mark_and_dead_unlimbo_do_not_publish_geometry() {
        use crate::sim::world::lifecycle::{
            PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, UninitContext,
        };
        let rules = ordinary_rules();
        let mut sim = native_map_fixture();
        let owner = add_house(&mut sim.interner, &mut sim.houses, "Americans", &rules);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_base_geometry_for_test(Some((14, 14)), 9999);
        for (index, placement) in [
            PlacementEvidence::MarkFailed,
            PlacementEvidence::MarkSucceeded,
        ]
        .into_iter()
        .enumerate()
        {
            let cell = (5 + index as u16, 5);
            let id = sim
                .spawn_object_limbo_at_height("FIRST", "Americans", cell.0, cell.1, 0, 0, &rules)
                .unwrap();
            let entity = sim.substrate.entities.get_mut(id).unwrap();
            if index == 1 {
                entity.lifecycle.set_object_alive_for_test(false);
            }
            let result = sim.try_reveal_entity_with_context(
                id,
                RevealRequest {
                    position: RevealPosition::new(
                        cell.0,
                        cell.1,
                        0,
                        None,
                        SimFixed::from_num(128),
                        SimFixed::from_num(128),
                    ),
                    placement,
                    logic_eligible: true,
                },
                UninitContext::new(&rules),
            );
            if index == 0 {
                assert!(matches!(result, RevealOutcome::Failed(_)));
            } else {
                assert!(matches!(result, RevealOutcome::Revealed { .. }));
            }
            assert_eq!(geometry(&sim.houses, owner), (Some((14, 14)), 9999));
            assert!(sim.houses[&owner].base_projection().buildings().is_empty());
        }
    }

    #[test]
    fn retained_radius_and_list_order_survive_restore_without_recalculation() {
        let rules = ordinary_rules();
        let mut sim = native_map_fixture();
        let owner = add_house(&mut sim.interner, &mut sim.houses, "Americans", &rules);
        let first = sim
            .spawn_object("FIRST", "Americans", 5, 5, 0, &rules)
            .unwrap();
        let second = sim
            .spawn_object("SECOND", "Americans", 13, 9, 0, &rules)
            .unwrap();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .set_alternate_base_center_for_test((1, 1));
        assert!(recalculate_house_base_geometry(
            sim.playfield_bounds(),
            sim.playfield_size_height(),
            &sim.substrate.occupancy,
            &sim.substrate.raw_cell_occupation,
            &sim.substrate.entities,
            &sim.interner,
            &sim.terrain_objects,
            &mut sim.houses,
            sim.zone_grid.as_ref(),
            sim.path_grid.as_deref(),
            sim.resolved_terrain.as_ref(),
            sim.overlay_grid.as_ref(),
            sim.session.binary_frame(),
            owner,
            &rules
        ));

        assert_eq!(geometry(&sim.houses, owner), (Some((8, 7)), 1028));
        let native_hash = sim.state_hash();
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_projection_mut()
            .radius = 1029;
        assert_ne!(sim.state_hash(), native_hash);
        sim.houses
            .get_mut(&owner)
            .unwrap()
            .base_projection_mut()
            .radius = 1028;
        assert_eq!(sim.state_hash(), native_hash);

        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_base_center((14, 14));
        house.set_base_plan_center_for_test((3, 4));

        let terrain = sim.resolved_terrain.as_ref().unwrap().clone();
        *sim.overlay_grid = Some(crate::sim::overlay_grid::OverlayGrid::new(
            terrain.width(),
            terrain.height(),
        ));
        let overlays = crate::rules::overlay_types::OverlayTypeRegistry::empty();
        sim.restore_map_authority_after_snapshot_load(&rules, &overlays, None)
            .expect("publish fixture map authority");
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);

        crate::sim::world::planning::reset_planning_after_player_load(&mut sim.planning);
        let before = sim.state_hash();
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "house-base-geometry", 0);
        let mut restored = crate::sim::snapshot::GameSnapshot::load(&bytes)
            .unwrap()
            .sim;
        retain_process_state_for_load(
            &mut restored.substrate.raw_cell_occupation,
            &mut restored.session,
            &mut restored.main_rng,
            &mut restored.mapgen_rng,
            &mut restored.resolved_terrain,
            &mut restored.shared_cell_dummy,
            crate::sim::world::SnapshotProcessState::Live(&sim),
        );
        restored.restore_after_snapshot_load().unwrap();
        crate::sim::world::sim_navigation_rebuild::rebuild_caches_after_load(
            &mut restored.interner,
            &restored.terrain_objects,
            &mut restored.resolved_terrain,
            &restored.shared_cell_dummy,
            &mut restored.bridge_explosions,
            &mut restored.metallic_debris,
            &mut restored.terrain_speed_config,
            terrain,
            crate::sim::pathfinding::terrain_speed::TerrainSpeedConfig::default(),
            &rules,
        );
        restored
            .restore_map_authority_after_snapshot_load(&rules, &overlays, None)
            .expect("restore fixture map authority and navigation");
        assert_eq!(
            restored.state_hash(),
            before,
            "saved owners {:?}; restored owners {:?}",
            sim.hash_owner_diagnostics_for_test(),
            restored.hash_owner_diagnostics_for_test(),
        );
        assert_eq!(geometry(&restored.houses, owner), (Some((14, 14)), 1028));
        assert_eq!(restored.houses[&owner].alternate_base_center(), (1, 1));
        assert_eq!(restored.houses[&owner].base_plan_center(), (3, 4));
        assert_eq!(
            restored.houses[&owner].base_projection().buildings(),
            [first, second]
        );

        sim.techno_limbo_with_rules(second, &rules);
        restored.techno_limbo_with_rules(second, &rules);
        assert_eq!(
            geometry(&restored.houses, owner),
            geometry(&sim.houses, owner)
        );
        assert_eq!(restored.state_hash(), sim.state_hash());
    }

    #[test]
    fn factory_plant_discount_follows_unlimbo_capture_and_expiry() {
        use crate::map::resolved_terrain::test_flat_ground_grid;
        use crate::sim::house_state::HouseState;

        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [Russians]\nCostUnitsMult=.5\n\
             [BuildingTypes]\n0=NAINDP\n[VehicleTypes]\n0=HTNK\n\
             [NAINDP]\nStrength=1000\nFoundation=1x1\nFactoryPlant=yes\n\
             UnitsCostBonus=0.75\n\
             [HTNK]\nCost=900\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::world::sim_state_access::install_resolved_terrain_for_new_map(
            &mut sim.terrain_objects,
            &mut sim.houses,
            &mut sim.movement_pass_cache,
            &mut sim.resolved_terrain,
            &mut sim.shared_cell_dummy,
            &mut sim.real_cell_bridge_flags_0x1180,
            &mut sim.dynamic_terrain_cells,
            &mut sim.ice_cracks,
            test_flat_ground_grid(32),
        );
        crate::sim::arena_fixture::supply_native_map(&mut sim);
        let [allies, soviets] = ["Americans", "Russians"].map(|name| sim.interner.intern(name));
        for house in [allies, soviets] {
            let mut state = HouseState::new(house, 0, None, false, 0, 10);
            state.project_country_mults(&rules, &sim.interner);
            sim.houses.register(state);
        }
        let tank = rules.object("HTNK").unwrap();
        let costs = |sim: &Simulation| {
            (
                cost_of(&sim.interner, &sim.houses, allies, tank, &rules),
                cost_of(&sim.interner, &sim.houses, soviets, tank, &rules),
            )
        };

        let plant_fold = |sim: &Simulation| {
            sim.houses
                .values()
                .any(|house| !house.base_projection().factory_plants().is_empty())
        };
        assert_eq!(costs(&sim), (900, 450));
        assert!(!plant_fold(&sim));
        let plant = sim
            .spawn_object("NAINDP", "Russians", 5, 5, 0, &rules)
            .unwrap();

        assert_eq!(costs(&sim), (900, 337));
        assert_eq!(
            sim.houses[&soviets].base_projection().factory_plants(),
            [plant]
        );
        assert!(plant_fold(&sim));
        sim.change_owner_with_rules(
            plant,
            allies,
            &rules,
            None,
            &mut crate::sim::world::FrameEffects::default(),
        );
        assert_eq!(costs(&sim), (675, 450));
        assert!(
            sim.houses[&soviets]
                .base_projection()
                .factory_plants()
                .is_empty()
        );
        assert_eq!(
            sim.houses[&allies].base_projection().factory_plants(),
            [plant]
        );
        sim.uninit_with_rules(plant, &rules);
        assert_eq!(costs(&sim), (900, 450));
        assert!(!plant_fold(&sim));
    }

    #[test]
    fn moving_ground_forces_to_base_queues_one_shared_move() {
        use crate::rules::locomotor_type::{MovementZone, SpeedType};
        use crate::sim::combat::TargetKind;

        let rules = RuleSet::from_ini(&crate::sim::arena_fixture::clear_ground_ini(
            "[Countries]\n0=Americans\n1=Russians\n\
             [InfantryTypes]\n0=E1\n[VehicleTypes]\n0=MTNK\n1=AMCV\n\
             [AircraftTypes]\n0=ORCA\n[BuildingTypes]\n0=YARD\n\
             [MTNK]\nStrength=400\nSpeed=6\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [AMCV]\nStrength=1000\nSpeed=5\nDeploysInto=YARD\n\
             Locomotor={4A582741-9839-11d1-B709-00A024DDAFD1}\n\
             [E1]\nStrength=125\nSpeed=4\n\
             Locomotor={4A582744-9839-11d1-B709-00A024DDAFD1}\n\
             [ORCA]\nStrength=150\nSpeed=8\n\
             Locomotor={4A582746-9839-11d1-B709-00A024DDAFD1}\n\
             [YARD]\nStrength=1000\nConstructionYard=yes\nFoundation=1x1\n\
             [Water]\nFoot=0%\nTrack=0%\nWheel=0%\nFloat=100%\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        crate::sim::arena_fixture::flat_ground(&mut sim, &rules);
        crate::sim::arena_fixture::flood(&mut sim, &rules, 32, [(13, 13)]);
        let owner = add_house(&mut sim.interner, &mut sim.houses, "Americans", &rules);
        add_house(&mut sim.interner, &mut sim.houses, "Russians", &rules);
        let spawn = |sim: &mut Simulation, kind, house, x, y| {
            let id = sim.spawn_object(kind, house, x, y, 0, &rules).unwrap();
            sim.substrate
                .entities
                .get_mut(id)
                .unwrap()
                .set_archive_target(Some(TargetKind::Cell(x, y)));
            id
        };
        let tank = spawn(&mut sim, "MTNK", "Americans", 4, 20);
        let infantry = spawn(&mut sim, "E1", "Americans", 6, 22);
        let kept = [
            spawn(&mut sim, "AMCV", "Americans", 8, 24),
            spawn(&mut sim, "ORCA", "Americans", 10, 26),
            spawn(&mut sim, "YARD", "Americans", 22, 4),
            spawn(&mut sim, "MTNK", "Russians", 26, 20),
        ];
        let all = [tank, infantry, kept[0], kept[1], kept[2], kept[3]];
        let snapshot = |sim: &Simulation| {
            all.map(|id| {
                let entity = sim.substrate.entities.get(id).unwrap();
                (
                    entity.archive_target(),
                    entity.navigation.nav_com(),
                    entity.mission.current(),
                    entity.mission.queued(),
                )
            })
        };
        let before = snapshot(&sim);

        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_base_center_for_test(None);
        house.set_alternate_base_center_for_test((0, 0));
        sim.move_ground_forces_to_base(owner, &rules, &mut FrameEffects::default());
        assert_eq!(snapshot(&sim), before);

        let origin = (12, 12);
        sim.houses.get_mut(&owner).unwrap().set_base_center(origin);
        let search = |seed: (u16, u16), (width, height)| {
            crate::sim::find_nearby_cell::nearby_passable_cell(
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
                (i32::from(seed.0), i32::from(seed.1)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: SpeedType::Foot,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::new(width, height),
                ),
            )
        };
        let found = search(origin, (4, 4)).unwrap();
        assert_eq!(search(origin, (1, 1)), Some(origin), "1x1 differs");
        assert_ne!(found, origin, "the water blocks the origin's 4x4 block");
        let destination = Some(NavTargetRef::cell(found.0 + 1, found.1 + 1));
        sim.move_ground_forces_to_base(owner, &rules, &mut FrameEffects::default());

        let after = snapshot(&sim);
        let move_mission = MissionId::from_known(MissionType::Move);
        for index in 0..2 {
            let current = before[index].2;
            assert_eq!(after[index], (None, destination, current, move_mission));
            assert_ne!(current, move_mission, "Move is queued, not commenced");
        }
        assert_eq!(after[2..], before[2..]);
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "house_edge_tests.rs"]
mod edge_tests;
