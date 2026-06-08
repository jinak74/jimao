use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::{ObjectCategory, ObjectType};
use crate::rules::ruleset::RuleSet;
use crate::sim::ai_buildable::owner_allows;
use crate::sim::base_plan::pack_base_plan_cell;
use crate::sim::base_plan_generation::prerequisites_satisfied;
use crate::sim::cell_rect::CellReservationGrid;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_tracking::ForceValues;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
#[cfg(all(test, tests_sim_a_b))]
use crate::sim::world::Simulation;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::gated::DebugTools;
use crate::util::direction_tables::{facing16_from_delta, round_facing16_to_8};
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, MaskedX87Value, NativeF32Bits, NativeF64Bits,
    X87Chop53, sqrt_approx_f32,
};

const THIRD: NativeF32Bits = NativeF32Bits::from_bits(0x3EA8_F5C3);

const PERCENT: NativeF32Bits = NativeF32Bits::from_bits(0x3C23_D70A);

const FORCE_FLOOR: i32 = 3000;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Category {

    Air,

    Armor,

    Infantry,
}

impl Category {
    const ALL: [Self; 3] = [Self::Air, Self::Armor, Self::Infantry];

    fn value(self, ty: &ObjectType) -> i32 {
        match self {
            Self::Air => ty.anti_air_value,
            Self::Armor => ty.anti_armor_value,
            Self::Infantry => ty.anti_infantry_value,
        }
    }
}

pub(crate) struct CoverageGrid {
    left: i32,
    top: i32,
    width: i32,
    height: i32,
    cells: Vec<i32>,
}

impl CoverageGrid {
    pub(crate) fn new((left, top, width, height): (i32, i32, i32, i32)) -> Self {
        let count = usize::try_from(width.wrapping_mul(height)).unwrap_or(0);
        Self {
            left,
            top,
            width,
            height,
            cells: vec![0; count],
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cells(&self) -> &[i32] {
        &self.cells
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn cells_mut(&mut self) -> &mut [i32] {
        &mut self.cells
    }

    pub(crate) fn spread(&mut self, cell: (i16, i16), value: i32) {
        let value = if value > 0 { value } else { 1 };
        let one = X87::load_f64(NativeF64Bits::ONE);
        let six = X87::load_f64(NativeF64Bits::from_bits(0x4018_0000_0000_0000));
        let tenth = X87::load_f64(NativeF64Bits::from_bits(0x3FB9_9999_9999_999A));
        let (x, y) = (i32::from(cell.0), i32::from(cell.1));
        let x_start = (x - 6).max(self.left);
        let x_end = self.left.wrapping_add(self.width).min(x + 6);
        let y_start = (y - 6).max(self.top);
        let y_end = self.top.wrapping_add(self.height).min(y + 6);
        for row in y_start..y_end {
            let dy = row - y;
            for column in x_start..x_end {
                let dx = column - x;
                let squared = dx.wrapping_mul(dx).wrapping_add(dy.wrapping_mul(dy));
                let root = sqrt_approx_f32(X87Chop53::load_i32(squared))
                    .expect("a squared window distance is a small finite value");
                let distance = X87::load_f32(root);
                if X87::compare(distance, six) != MaskedX87Ordering::Less {
                    continue;
                }
                let distance = if X87::compare(distance, one) == MaskedX87Ordering::Less {
                    one
                } else {
                    distance
                };
                let falloff = X87::add(X87::mul(X87::sub(distance, one), tenth), one);
                let index = self
                    .width
                    .wrapping_mul(row - self.top)
                    .wrapping_add(column - self.left) as usize;
                let sum = X87::add(
                    X87::div(X87::load_i32(value), falloff),
                    X87::load_i32(self.cells[index]),
                );
                self.cells[index] = X87::ftol_i32_low_masked(sum);
            }
        }
    }

    pub(crate) fn key(
        &self,
        index: i32,
        cell: (i16, i16),
        center: (i16, i16),
        argument: i32,
    ) -> i32 {
        let coverage = self.value_at(cell);
        let turn = if argument == -1 {
            0
        } else {
            let dx = i32::from(cell.0) - i32::from(center.0);
            let dy = i32::from(cell.1) - i32::from(center.1);
            let direction = i32::from(round_facing16_to_8(facing16_from_delta(dx, dy)));
            let turn = argument
                .wrapping_shl(5)
                .wrapping_sub(direction)
                .wrapping_abs();
            if turn >= 0x80 { 0xFF - turn } else { turn }
        };
        index.wrapping_add(
            coverage
                .wrapping_shl(7)
                .wrapping_add(turn)
                .wrapping_mul(1000),
        )
    }

    fn value_at(&self, cell: (i16, i16)) -> i32 {
        let index = (i32::from(cell.1) - self.top)
            .wrapping_mul(self.width)
            .wrapping_sub(self.left)
            .wrapping_add(i32::from(cell.0));
        usize::try_from(index)
            .ok()
            .and_then(|index| self.cells.get(index))
            .copied()
            .unwrap_or(0)
    }
}

pub(crate) fn quadrant(delta: (i16, i16)) -> usize {
    let facing = u32::from(facing16_from_delta(i32::from(delta.0), i32::from(delta.1)));
    ((((facing >> 13) + 1) >> 1) & 3) as usize
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ThreatRatios {
    pub vehicles: NativeF32Bits,
    pub air: NativeF32Bits,
    pub infantry: NativeF32Bits,
}

pub(crate) fn threat_ratios(
    enemy: Option<ForceValues>,
    fudge: i32,
    mut draw: impl FnMut(i32, i32) -> i32,
) -> ThreatRatios {
    let thirds = ThreatRatios {
        vehicles: THIRD,
        air: THIRD,
        infantry: THIRD,
    };
    let Some(enemy) = enemy else {
        return thirds;
    };
    let mut air = enemy.air.wrapping_add(FORCE_FLOOR);
    let mut vehicles = enemy.vehicles.wrapping_add(FORCE_FLOOR);
    let mut infantry = enemy.infantry.wrapping_add(FORCE_FLOOR);
    for value in [&mut air, &mut vehicles, &mut infantry] {
        let range = X87::ftol_i32_low_masked(X87::mul(
            X87::mul(X87::load_i32(fudge), X87::load_f32(PERCENT)),
            X87::load_i32(*value),
        ));
        *value = value.wrapping_add(draw(range.wrapping_neg(), range));
    }
    let total = air.wrapping_add(vehicles).wrapping_add(infantry);
    if total <= 0 {
        return thirds;
    }
    let share = |value: i32| {
        X87::store_f32_masked_chop(X87::div(X87::load_i32(value), X87::load_i32(total)))
    };
    ThreatRatios {
        vehicles: share(vehicles),
        air: share(air),
        infantry: share(infantry),
    }
}

pub(crate) struct DefenseChoice<'r> {
    pub rules: &'r RuleSet,

    pub center: (i16, i16),

    pub bounds: (i32, i32, i32, i32),

    pub buildings: Vec<((i16, i16), &'r ObjectType)>,

    pub side_index: i32,

    pub country_bit: u32,

    pub tech_level: i32,

    candidate_tech_levels: Vec<Option<i32>>,

    pub enemy: Option<ForceValues>,

    pub fudge: i32,

    pub node_type: i32,
}

pub(crate) struct DefensePick<'r> {

    pub defense: &'r ObjectType,

    pub place: &'r ObjectType,

    pub grid: CoverageGrid,

    pub argument: i32,
}

impl<'r> DefenseChoice<'r> {

    fn of_house(
        entities: &EntityStore,
        interner: &StringInterner,
        type_tech_levels: &TypeTechLevels,
        houses: &Houses,
        rules: &'r RuleSet,
        owner: InternedId,
        index: usize,
    ) -> Option<Self> {
        let house = houses.get(&owner)?;
        let node_type = house.base_plan().nodes().get(index)?.type_or_control;
        let buildings = house
            .base_projection()
            .buildings()
            .iter()
            .filter_map(|&id| {
                let building = entities.get(id)?;
                let ty = interner.object_type(building.type_ref(), rules)?;
                Some((
                    (building.position.rx() as i16, building.position.ry() as i16),
                    ty,
                ))
            })
            .collect();
        let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
        let enemy = house
            .enemy_house()
            .and_then(|enemy| houses.get(&enemy))
            .map(|enemy| enemy.tracking().force_values());
        let fudge = house.difficulty_value(&rules.general.ai_force_prediction_fudge);
        let (x, y) = house.base_plan_center();
        Some(Self {
            rules,
            center: (x as i16, y as i16),
            bounds: house.base_reservation().bounds(),
            buildings,
            side_index: house.side_index(),
            country_bit,
            tech_level: house.tech_level(),
            candidate_tech_levels: rules
                .base_defense_types(house.side_index())
                .iter()
                .map(|id| {
                    rules
                        .object_in_category(ObjectCategory::Building, id)
                        .map(|object| type_tech_levels.get(object))
                })
                .collect(),
            enemy,
            fudge,
            node_type,
        })
    }

    pub(crate) fn pick(&self, mut draw: impl FnMut(i32, i32) -> i32) -> Option<DefensePick<'r>> {
        let mut grids = Category::ALL.map(|_| CoverageGrid::new(self.bounds));
        let mut sums = [[0_i32; 4]; 3];
        for &(cell, ty) in &self.buildings {
            let delta = (
                cell.0.wrapping_sub(self.center.0),
                cell.1.wrapping_sub(self.center.1),
            );
            if delta == (0, 0) {
                continue;
            }
            let quadrant = quadrant(delta);
            let values = Category::ALL.map(|category| category.value(ty));
            if values[2].wrapping_add(values[1]).wrapping_add(values[0]) <= 0 {
                continue;
            }
            for (slot, value) in values.into_iter().enumerate() {
                sums[slot][quadrant] = sums[slot][quadrant].wrapping_add(value);
                grids[slot].spread(cell, value);
            }
        }
        let mut least = 999_999;
        let mut weakest = None;
        #[expect(
            clippy::needless_range_loop,
            reason = "sums three per-category quadrant tables in native order"
        )]
        for quadrant in 0..4 {
            let total = sums[2][quadrant]
                .wrapping_add(sums[1][quadrant])
                .wrapping_add(sums[0][quadrant]);
            if total < least {
                least = total;
                weakest = Some(quadrant);
            }
        }
        let weakest_sums = Category::ALL
            .map(|category| weakest.map_or(0, |quadrant| sums[category as usize][quadrant]));

        let threat = threat_ratios(self.enemy, self.fudge, &mut draw);

        let shares: [MaskedX87Value; 3] = if least != 0 {
            let total = X87::load_f32(X87::store_f32_masked_chop(X87::load_i32(least)));
            weakest_sums.map(|sum| X87::div(X87::load_i32(sum), total))
        } else {
            [X87::load_f32(NativeF32Bits::POSITIVE_ZERO); 3]
        };
        let gap = |threat: NativeF32Bits, share: MaskedX87Value| {
            X87::load_f32(X87::store_f32_masked_chop(X87::sub(
                X87::load_f32(threat),
                share,
            )))
        };
        let air = gap(threat.air, shares[0]);
        let armor = gap(threat.vehicles, shares[1]);
        let infantry = gap(threat.infantry, shares[2]);
        let greater = |lhs, rhs| X87::compare(lhs, rhs) == MaskedX87Ordering::Greater;
        let preferred = if greater(air, armor) && greater(air, infantry) {
            Category::Air
        } else if greater(armor, infantry) {
            Category::Armor
        } else {
            Category::Infantry
        };

        let owned = self.owned_types();
        let lists = Category::ALL.map(|category| self.candidates(category, &owned));
        let category = std::iter::once(preferred)
            .chain([Category::Armor, Category::Infantry, Category::Air])
            .find(|&category| !lists[category as usize].is_empty())?;
        let list = &lists[category as usize];
        let defense = match list.as_slice() {
            [only] => *only,
            _ => weighted_pick(list, category, &mut draw)?,
        };
        let place = if self.node_type >= 0 {
            self.rules.building_type_at(self.node_type)?
        } else {
            defense
        };
        let [air_grid, armor_grid, infantry_grid] = grids;
        let grid = match category {
            Category::Air => air_grid,
            Category::Armor => armor_grid,
            Category::Infantry => infantry_grid,
        };
        Some(DefensePick {
            defense,
            place,
            grid,
            argument: weakest.map_or(-2, |quadrant| 2 * quadrant as i32),
        })
    }

    fn owned_types(&self) -> Vec<&'r ObjectType> {
        let wall_tower = self.rules.general.building_types.wall_tower.as_deref();
        self.buildings
            .iter()
            .map(|&(_, ty)| ty)
            .filter(|ty| {
                !ty.is_base_defense
                    && !wall_tower.is_some_and(|name| name.eq_ignore_ascii_case(&ty.id))
            })
            .collect()
    }

    fn candidates(&self, category: Category, owned: &[&ObjectType]) -> Vec<&'r ObjectType> {
        self.rules
            .base_defense_types(self.side_index)
            .iter()
            .enumerate()
            .rev()
            .filter_map(|(index, id)| {
                Some((
                    self.rules
                        .object_in_category(ObjectCategory::Building, id)?,
                    self.candidate_tech_levels[index]?,
                ))
            })
            .filter(|(ty, tech_level)| {
                owner_allows(ty, self.country_bit, self.rules)
                    && *tech_level <= self.tech_level
                    && category.value(ty) > 0
                    && prerequisites_satisfied(ty, owned, self.rules)
            })
            .map(|(ty, _)| ty)
            .collect()
    }
}

fn weighted_pick<'r>(
    list: &[&'r ObjectType],
    category: Category,
    draw: &mut impl FnMut(i32, i32) -> i32,
) -> Option<&'r ObjectType> {
    let total = list
        .iter()
        .fold(0_i32, |total, ty| total.wrapping_add(category.value(ty)));
    if total == 0 {
        return None;
    }
    let roll = draw(1, total) as u32;
    let mut running = 0_u32;
    list.iter().copied().find(|ty| {
        running = running.wrapping_add(category.value(ty) as u32);
        running >= roll
    })
}

pub(crate) fn choose_next_production(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    base_reservations: &CellReservationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    rng: &mut SimRng,
    houses: &mut Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: InternedId,
    index: usize,
) -> bool {
    let Some(choice) = DefenseChoice::of_house(
        entities,
        interner,
        type_tech_levels,
        &*houses,
        rules,
        owner,
        index,
    ) else {
        return false;
    };
    let Some(pick) = choice.pick(|low, high| rng.next_range_i32_inclusive(low, high)) else {
        return false;
    };
    let site = crate::sim::ai_base_site::find_base_building_site(
        playfield_bounds,
        playfield_size_height,
        object_placement_scope_depth,
        occupancy,
        raw_occupation,
        base_reservations,
        entities,
        interner,
        terrain_objects,
        session,
        debug_tools,
        &*houses,
        zone_grid,
        path_grid,
        terrain,
        overlays,
        rules,
        owner,
        pick.place,
        crate::sim::ai_base_site::SiteKey::Defense {
            grid: &pick.grid,
            argument: pick.argument,
        },
    );
    if site == (0, 0) {
        return false;
    }
    if let Some(house) = houses.get_mut(&owner) {
        house.base_plan_mut().place_defense(
            index,
            pick.defense.base_plan_type_index,
            pack_base_plan_cell(i32::from(site.0), i32::from(site.1)),
        );
    }
    true
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ai_base_defense_tests.rs"]
mod tests;
