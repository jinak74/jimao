use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::vision::FogState;
use crate::sim::world::ObjectSubstrate;

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Flashing {
    frames: i32,
}

impl Flashing {

    pub fn frames(&self) -> i32 {
        self.frames
    }

    pub fn flashed(&self) -> bool {
        self.frames & 2 != 0
    }

    pub fn start(&mut self, frames: i32) {
        self.frames = frames;
    }

    pub(crate) fn counting(&self) -> bool {
        self.frames != 0
    }

    pub(crate) fn tick(&mut self) -> bool {
        if !self.counting() {
            return false;
        }
        self.frames = self.frames.wrapping_sub(1);
        true
    }
}

impl crate::sim::world::Simulation {

    pub(crate) fn flash_object(
        interner: &StringInterner,
        session: &ScenarioSession,
        fog: &FogState,
        house_alliances: &HouseAlliances,
        substrate: &mut ObjectSubstrate,
        id: u64,
        frames: i32,
    ) {
        use crate::map::entities::EntityCategory;
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        match entity.category() {
            EntityCategory::Structure => {
                substrate.flash_building(id, frames, session.binary_frame());
                return;
            }
            EntityCategory::Aircraft => {}
            EntityCategory::Infantry | EntityCategory::Unit => {
                let hidden = session.current_house().is_some_and(|player| {
                    entity.disguise_hides_house_from(
                        player,
                        Some(fog),
                        Some(house_alliances),
                        interner,
                    )
                });
                if !hidden {
                    substrate
                        .entities
                        .get_mut(id)
                        .unwrap()
                        .flashing
                        .start(frames);
                }
                return;
            }
        }
        substrate.entities.get_mut(id).unwrap().flash_base(frames);
    }

    #[cfg(feature = "phobos")]
    pub fn flash_selected_for_current_player(
        &mut self,
        stable_ids: &[u64],
        rules: &crate::rules::ruleset::RuleSet,
    ) {
        flash_selected_for_current_player(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            &self.houses,
            stable_ids,
            rules,
        )
    }
}

#[cfg(feature = "phobos")]
pub fn flash_selected_for_current_player(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    houses: &crate::sim::houses::Houses,
    stable_ids: &[u64],
    rules: &crate::rules::ruleset::RuleSet,
) {
    let frames = rules.selection_flash.duration_frames;
    if frames <= 0 {
        return;
    }
    let flashing: Vec<u64> = stable_ids
        .iter()
        .copied()
        .filter(|id| {
            substrate.entities.get(*id).is_some_and(|entity| {
                crate::sim::world::house_is_human_player(session, houses, entity.owner())
            })
        })
        .collect();
    for id in flashing {
        crate::sim::world::Simulation::flash_object(
            interner,
            session,
            fog,
            alliances,
            &mut *substrate,
            id,
            frames,
        );
    }
}

impl crate::sim::world::Simulation {

    pub fn flash_object_locally(&mut self, id: u64, frames: i32) {
        flash_object_locally(
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &self.house_alliances,
            id,
            frames,
        )
    }
}

pub fn flash_object_locally(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    id: u64,
    frames: i32,
) {
    crate::sim::world::Simulation::flash_object(
        interner,
        session,
        fog,
        alliances,
        &mut *substrate,
        id,
        frames,
    );
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "flashing_tests.rs"]
mod tests;
