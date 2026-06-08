use crate::map::entities::EntityCategory;
use crate::rules::locomotor_type::{MovementZone, SpeedType};
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
use crate::sim::house_state::HouseState;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::occupancy::RawCellOccupationGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::pathfinding::zone_map::ZoneGrid;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;

pub(crate) fn find_naval_base_placement(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    occupancy: &OccupancyGrid,
    raw_occupation: &RawCellOccupationGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    houses: &Houses,
    zone_grid: Option<&ZoneGrid>,
    path_grid: Option<&PathGrid>,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    rules: &RuleSet,
    owner: crate::sim::intern::InternedId,
) -> Option<(u16, u16)> {
    let house = houses.get(&owner)?;

    let width_type = first_buildable_shipyard(rules, interner, session, house)?;
    let width = width_type.foundation.dimensions().0;
    let height_type = first_buildable_shipyard(rules, interner, session, house)?;
    let height = height_type.foundation.dimensions().1;

    let origin = house.base_origin();

    let resolved_terrain = terrain?;
    let candidate = nearby_passable_cell(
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
        session.binary_frame(),
        (i32::from(origin.0 as i16), i32::from(origin.1 as i16)),
        NearbyArgs::plain(
            PassabilityArgs {
                speed_type: SpeedType::Float,
                required_zone_id: None,
                movement_zone: MovementZone::Normal,
                bridge_aware_zone: false,
            },
            NearbyFootprint::new(
                i32::from(width).wrapping_add(2),
                i32::from(height).wrapping_add(2),
            ),
        ),
    )?;
    if candidate == (0, 0) {
        return None;
    }

    first_yard_distance_accepts(entities, rules, house, candidate, resolved_terrain)
        .then_some(candidate)
}

fn first_buildable_shipyard<'a>(
    rules: &'a RuleSet,
    interner: &StringInterner,
    session: &ScenarioSession,
    house: &HouseState,
) -> Option<&'a ObjectType> {

    let country = house.country()?;
    let country_name = interner.resolve(country);
    crate::sim::ai_buildable::first_buildable_from_array(
        rules,
        &rules.shipyard_types,
        country_name,
        house.side_index(),
        session.game_options().super_weapons,
    )
}

fn first_yard_distance_accepts(
    entities: &EntityStore,
    rules: &RuleSet,
    house: &HouseState,
    candidate: (u16, u16),
    terrain: &crate::map::resolved_terrain::ResolvedTerrainGrid,
) -> bool {
    let Some(&yard_id) = house.build_const_order().first() else {
        return true;
    };
    let Some(yard) = entities.get(yard_id) else {
        return false;
    };
    if yard.category() != EntityCategory::Structure
        || !yard.seldom.type_facts.build_const_eligible()
        || !yard.lifecycle.object_alive()
        || yard.lifecycle.in_limbo()
        || !yard.lifecycle.cell_marked()
    {
        return false;
    }

    let Some(cell) = terrain.cell(candidate.0, candidate.1) else {
        return false;
    };
    let Some(center) = crate::sim::cell_rect::CellRef::Real(cell).center_coordinate() else {
        return false;
    };

    let yard_coord = crate::sim::movement::ground_pose::object_get_coords(yard, Some(terrain));
    let distance = crate::util::native_x87::distance_3d_leptons(
        [center.x, center.y, center.z],
        [yard_coord.x, yard_coord.y, yard_coord.z],
    );
    let cap = rules.ai_naval_yard_adjacency.wrapping_shl(8);
    distance <= cap
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::find_naval_base_placement;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    #[test]
    fn raw_ground_occupation_in_the_yard_rect_moves_the_site() {
        let ini = IniFile::from_str(
            "[Countries]\n0=Americans\n1=Russians\n[Russians]\nParentCountry=Russians\n\
             [General]\nShipyard=GAYARD\n\
             [BuildingTypes]\n0=GAYARD\n[GAYARD]\nOwner=Russians\nNaval=yes\n\
             [Water]\nFloat=100%\n",
        );
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &ini,
            &IniFile::from_str("[GAYARD]\nFoundation=2x1\n"),
        )
        .unwrap();
        let mut sim = crate::sim::arena_fixture::rival_water_arena(&rules, 0, 32);
        let owner = sim.interner.intern("Russians");
        let house = sim.houses.get_mut(&owner).unwrap();
        house.set_country_for_test(Some(owner));
        house.set_base_center_for_test(Some((16, 16)));
        assert_eq!(
            find_naval_base_placement(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &rules,
                owner
            ),
            Some((16, 16))
        );

        sim.substrate.raw_cell_occupation.mark_ground(19, 18, 0x40);

        assert_eq!(sim.session.binary_frame(), 0);
        assert_eq!(
            find_naval_base_placement(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.interner,
                &sim.terrain_objects,
                &sim.session,
                &sim.houses,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &rules,
                owner
            ),
            Some((15, 15))
        );
    }
}
