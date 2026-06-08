use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::CellRef;
use crate::sim::components::NavTargetRef;
use crate::sim::world::FrameEffects;
use crate::sim::world::Simulation;
use crate::sim::world::aircraft_edge_cell;
use crate::sim::world::aircraft_house_waypoint_edge;
use crate::sim::world::edge_cell::Edge;

#[cfg(all(test, tests_sim_a_b))]
#[path = "retreat_mission_tests.rs"]
mod tests;

const RETREAT_FRAMES: i32 = 3;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum RetreatNavCom {
    None,
    OwnCell,
    Elsewhere,
}

trait RetreatHost {

    fn edge_cell(&mut self, edge: Edge) -> Option<(u16, u16)>;

    fn assign_destination(&mut self, cell: Option<(u16, u16)>);
}

fn retreat_visit(
    nav_com: RetreatNavCom,
    house_edge: i32,
    waypoint_edge: u8,
    host: &mut impl RetreatHost,
) -> i32 {
    match nav_com {
        RetreatNavCom::None => {
            let edge = Edge::authored_or_waypoint(house_edge, waypoint_edge);
            if let Some(cell) = host.edge_cell(edge).filter(|&cell| cell != (0, 0)) {
                host.assign_destination(Some(cell));
            }
        }
        RetreatNavCom::OwnCell => host.assign_destination(None),
        RetreatNavCom::Elsewhere => {}
    }
    RETREAT_FRAMES
}

pub(super) fn retreat(
    sim: &mut Simulation,
    id: u64,
    rules: &RuleSet,
    frame_effects: &mut FrameEffects<'_>,
) -> i32 {
    let entity = sim.substrate.entities.get(id).expect("aircraft dispatch");
    let nav_com = match entity.navigation.nav_com() {
        None => RetreatNavCom::None,
        Some(nav_com) => {

            let here = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let own = crate::sim::cell_rect::get_cellclass_fallback_leptons(
                sim.resolved_terrain.as_ref(),
                here.x,
                here.y,
            );
            match (nav_com, own) {
                (NavTargetRef::Cell { rx, ry }, CellRef::Real(cell))
                    if (cell.rx, cell.ry) == (rx, ry) =>
                {
                    RetreatNavCom::OwnCell
                }
                _ => RetreatNavCom::Elsewhere,
            }
        }
    };
    let waypoint_edge = aircraft_house_waypoint_edge(&sim.substrate.entities, &sim.houses, id);
    let house_edge = sim
        .houses
        .get(&entity.owner())
        .map_or(-1, |house| house.authored_edge());
    retreat_visit(
        nav_com,
        house_edge,
        waypoint_edge,
        &mut WorldRetreat {
            sim,
            id,
            rules,
            frame_effects: frame_effects.reborrow(),
        },
    )
}

struct WorldRetreat<'a> {
    sim: &'a mut Simulation,
    id: u64,
    rules: &'a RuleSet,
    frame_effects: FrameEffects<'a>,
}

impl RetreatHost for WorldRetreat<'_> {
    fn edge_cell(&mut self, edge: Edge) -> Option<(u16, u16)> {
        aircraft_edge_cell(
            self.sim.playfield_bounds(),
            &mut self.sim.scenario_rng,
            self.sim.resolved_terrain.as_ref(),
            edge,
        )
    }

    fn assign_destination(&mut self, cell: Option<(u16, u16)>) {
        self.sim.assign_aircraft_destination(
            self.id,
            cell.map(|(rx, ry)| NavTargetRef::cell(rx, ry)),
            self.rules,
            &mut self.frame_effects,
        );
    }
}
