use super::Simulation;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::NativeCellQuery;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::object_get_coords;
use crate::sim::production::ProductionState;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::house_base::house_base_coordinate;
use crate::sim::world::world_orders::house_is_human_player;

const NO_COORD: [i32; 3] = [0, 0, 0];

pub(crate) fn opening_view_on_player_technos(
    entity_store: &EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    cells: Option<&NativeCellQuery<'_>>,
) -> Option<([i32; 3], (u16, u16))> {
    let owner = session.current_house()?;
    let entities = entity_store;
    let (mut sum_x, mut sum_y, mut count) = (0i32, 0i32, 0i32);
    for ordinal in 0..entities.techno_registry_len() {
        let Some(entity) = entities
            .techno_registry_at(ordinal)
            .and_then(|id| entities.get(id))
        else {
            continue;
        };
        if entity.lifecycle.in_limbo() || !entity.seldom.discovery.owned_by_current_house() {
            continue;
        }
        let [x, y] = crate::sim::movement::ground_pose::position_world_xy(&entity.position);
        sum_x = sum_x.wrapping_add(x);
        sum_y = sum_y.wrapping_add(y);
        count += 1;
    }
    let coord = if count == 0 {
        let [x, y, _] = house_base_coordinate(houses, owner, cells);
        if (x, y) == (0, 0) {
            return None;
        }
        [x, y, 0]
    } else {
        [sum_x.wrapping_div(count), sum_y.wrapping_div(count), 0]
    };
    let cell = (
        u16::try_from(coord[0] / 256).ok()?,
        u16::try_from(coord[1] / 256).ok()?,
    );
    Some((coord, cell))
}

impl Simulation {

    pub fn home_camera_coordinate(
        &self,
        rules: &RuleSet,
        cells: Option<&NativeCellQuery<'_>>,
    ) -> Option<[i32; 3]> {
        home_camera_coordinate(
            &self.substrate.entities,
            &self.interner,
            &self.production,
            &self.session,
            &self.houses,
            self.resolved_terrain.as_ref(),
            rules,
            cells,
        )
    }
}

pub fn home_camera_coordinate(
    entities: &EntityStore,
    interner: &StringInterner,
    production: &ProductionState,
    session: &ScenarioSession,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    cells: Option<&NativeCellQuery<'_>>,
) -> Option<[i32; 3]> {
    let owner = session.current_house()?;
    let house = houses.get(&owner)?;
    let mut preferred = NO_COORD;
    let mut fallback = NO_COORD;
    for &id in house.base_projection().buildings().iter().rev() {
        let Some(entity) = entities.get(id) else {
            continue;
        };
        if entity.lifecycle.in_limbo() {
            continue;
        }
        let Some(kind) = interner.object_type(entity.type_ref(), rules) else {
            continue;
        };
        if kind.construction_yard {
            let point = object_get_coords(entity, terrain);
            preferred = [point.x, point.y, point.z];
            if production.is_primary_factory(id) {
                break;
            }
        } else if fallback == NO_COORD {
            let point = object_get_coords(entity, terrain);
            fallback = [point.x, point.y, point.z];
        }
    }
    if preferred == NO_COORD && fallback == NO_COORD && house.tracking().vehicles() != 0 {

        for (_, entity) in entities.iter_sorted().rev() {
            if entity.category() != EntityCategory::Unit
                || entity.lifecycle.in_limbo()
                || !house_is_human_player(session, houses, entity.owner())
                || !rules.general.base_unit_types.iter().any(|name| {
                    interner
                        .resolve(entity.type_ref())
                        .eq_ignore_ascii_case(name)
                })
            {
                continue;
            }
            let point = object_get_coords(entity, terrain);
            preferred = [point.x, point.y, point.z];
            break;
        }
    }

    let base = house_base_coordinate(houses, owner, cells);
    if base != NO_COORD && base != [128, 128, 0] {
        fallback = base;
    }
    if preferred != NO_COORD {
        Some(preferred)
    } else {
        (fallback != NO_COORD).then_some(fallback)
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
#[path = "camera_home_tests.rs"]
mod tests;
