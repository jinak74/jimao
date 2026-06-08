use crate::app::presentation::frame::Capture;
use std::collections::{HashMap, HashSet};

use crate::sim::game_entity::GameEntity;

#[derive(Clone, Debug, Default)]
pub(crate) struct SceneFacts {

    pub(crate) radar: crate::render::radar::RadarFacts,
}

impl SceneFacts {

    pub(crate) fn capture(
        entity: &GameEntity,
        at: &Capture<'_>,
        location: crate::sim::components::DriveCoord,
    ) -> Self {
        Self {
            radar: crate::render::radar::RadarFacts::capture(
                entity,
                location,
                at.sim,
                at.rules(),
                at.cells.as_ref(),
                at.binary_frame,
                at.observer_id,
            ),
        }
    }
}

#[derive(Clone, Debug, Default)]
pub(crate) struct SceneFrame {

    pub(crate) ui: crate::app::presentation::sidebar_render::UiFrame,

    pub(crate) spotlights: HashMap<u64, crate::sim::world::BuildingSpotlight>,

    pub(crate) psi_warnings_detected: HashSet<u64>,

    pub(crate) planning: Option<PlanningGraph>,
}

#[derive(Clone, Debug)]
pub(crate) struct PlanningGraph {
    pub(crate) viewer: crate::sim::intern::InternedId,
    pub(crate) graph: crate::sim::world::PlanningDrawGraph,
}

impl SceneFrame {
    pub(crate) fn capture(at: &Capture<'_>) -> Self {
        Self {
            ui: crate::app::presentation::sidebar_render::UiFrame::capture(at),
            spotlights: spotlights(at),
            psi_warnings_detected: psi_warnings_detected(at),
            planning: at
                .sim
                .session()
                .current_house()
                .map(|viewer| PlanningGraph {
                    viewer,
                    graph: at.sim.planning_draw_graph(viewer, None, None),
                }),
        }
    }
}

fn spotlights(at: &Capture<'_>) -> HashMap<u64, crate::sim::world::BuildingSpotlight> {
    let sim = at.sim;
    sim.spotlight_ids()
        .filter(|&id| sim.display_layers().layer_of(id).is_some())
        .filter_map(|id| Some((id, sim.building_spotlight(id, at.observer_id, at.rules())?)))
        .collect()
}

fn psi_warnings_detected(at: &Capture<'_>) -> HashSet<u64> {
    let sim = at.sim;
    let rules = at.rules();
    let Some(viewer) = at.observer_id else {
        return HashSet::new();
    };

    let mut psi_warning = crate::util::lookup_hash::LookupMap::default();
    sim.anims()
        .filter(|(_, anim)| {
            *psi_warning.entry(anim.type_id()).or_insert_with(|| {
                rules
                    .art()
                    .anim_runtime_config(sim.interner().resolve(anim.type_id()))
                    .is_some_and(|config| config.psi_warning)
            })
        })
        .filter(|(_, anim)| sim.psi_warning_detected_by(viewer, anim, rules))
        .map(|(&id, _)| id)
        .collect()
}
