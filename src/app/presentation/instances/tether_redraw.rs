use crate::app::presentation::frame::PresentationFrame;
use crate::app::presentation::render::draw_plan_lowering::PlannedObjects;
use crate::map::entities::EntityCategory;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::mission::MissionType;

pub(crate) fn assign_tether_redraws(frame: &PresentationFrame, planned: &mut PlannedObjects) {
    for object in planned.iter_mut() {
        let Some(record) = frame.object(object.parent.id) else {
            continue;
        };
        object.tether_redraws = record.tether_draw.redraws.to_vec();
        object.drawn_by_tether = record.tether_draw.drawn_by_tether;
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct TetherDraw {

    pub(crate) redraws: Box<[u64]>,

    pub(crate) drawn_by_tether: bool,
}

pub(crate) fn tether_draw(entity: &GameEntity, entities: &EntityStore) -> TetherDraw {
    if entity.seldom.tether.partner().is_none() {
        return TetherDraw::default();
    }
    match entity.category() {
        EntityCategory::Structure if gets_unload(entity) => TetherDraw {
            redraws: entity
                .seldom
                .radio_contacts
                .iter_live()
                .filter(|&contact| {
                    entities.get(contact).is_some_and(|contact| {
                        !contact.lifecycle.in_limbo()
                            && contact.category() != EntityCategory::Structure
                    })
                })
                .collect(),
            drawn_by_tether: false,
        },
        EntityCategory::Unit => TetherDraw {
            redraws: Box::default(),
            drawn_by_tether: entity
                .seldom
                .radio_contacts
                .slot(0)
                .and_then(|contact| entities.get(contact))
                .is_some_and(|building| {
                    building.category() == EntityCategory::Structure
                        && (gets_unload(building)
                            || building.mission.queued().known() == Some(MissionType::Unload))
                }),
        },
        _ => TetherDraw::default(),
    }
}

fn gets_unload(entity: &GameEntity) -> bool {
    entity.mission.effective().known() == Some(MissionType::Unload)
}
