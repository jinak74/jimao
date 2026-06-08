use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::assets::csf_file::{CsfArg, format_csf};
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::sim::world::Simulation;
use crate::ui::sidebar::ObserverEntry;

const OBSERVER_HOUSES: usize = 8;

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct ObserverHouse {
    pub(crate) house: InternedId,

    pub(crate) kills: i32,

    pub(crate) units: i32,

    pub(crate) credits: i32,

    pub(crate) defeated: bool,
}

pub(crate) fn shows_observer_sidebar(sim: &Simulation, local: InternedId) -> bool {
    let session = sim.session();
    session.is_observer_house(local) || session.watcher_observes()
}

pub(crate) fn observer_houses(sim: &Simulation, local: InternedId) -> Option<Vec<ObserverHouse>> {
    let session = sim.session();
    if !shows_observer_sidebar(sim, local) {
        return None;
    }
    if !matches!(
        session.game_mode(),
        ScenarioGameMode::Lan | ScenarioGameMode::Jol
    ) {
        return Some(Vec::new());
    }
    Some(
        sim.houses()
            .order()
            .iter()
            .filter_map(|&id| {
                let house = sim.houses().get(&id)?;
                (house.is_human() && !house.multiplay_passive() && !session.is_observer_house(id))
                    .then(|| ObserverHouse {
                        house: id,
                        kills: house.stats().kills() as i32,
                        units: house.tracking().observer_units(),
                        credits: crate::sim::production::credits_for_owner(
                            sim,
                            sim.interner().resolve(id),
                        )
                        .max(0),
                        defeated: house.is_defeated(),
                    })
            })
            .take(OBSERVER_HOUSES)
            .collect(),
    )
}

pub(crate) fn observer_entries(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sim: &Simulation,
    houses: &[ObserverHouse],
) -> Vec<ObserverEntry> {
    let Some(rules) = crate::app::state::active_rules(frontend, match_state) else {
        return Vec::new();
    };
    let computer = process_assets.csf_text("TXT_COMPUTER");
    let sources = crate::app::presentation::house_ui::HouseUiSources::from_state(
        frontend,
        match_state,
        &process_assets.csf,
        &computer,
    );
    let text = |key| process_assets.csf_text(key);
    let online = sim.session().game_mode() == ScenarioGameMode::Jol;
    houses
        .iter()
        .filter_map(|listed| {
            let house = sim.houses().get(&listed.house)?;
            let country = house.country();
            let country_name = country.map_or("", |id| sim.interner().resolve(id));
            let mut lines = Vec::with_capacity(4);
            if online {
                lines.push(text("TXT_UNRANKED"));
            }
            for (key, value) in [
                ("GUI:ObsKills", listed.kills),
                ("GUI:ObsUnits", listed.units),
                ("GUI:ObsCredits", listed.credits),
            ] {
                lines.push(format_csf(&text(key), &[CsfArg::Str(&value.to_string())]));
            }
            Some(ObserverEntry {
                origin: [0.0, 0.0],
                side: rules.country_side_index_raw(country_name).unwrap_or(-1),
                country: rules
                    .country_index(country_name)
                    .map_or(-1, |index| i32::from(index.0)),
                name: sources.ui_name(sim, listed.house, country, |country| {
                    crate::app::presentation::house_ui::country_display_name(
                        frontend,
                        match_state,
                        &process_assets.csf,
                        sim,
                        country,
                    )
                }),
                rgb: if listed.defeated {
                    sources.named_scheme_rgb("Grey").unwrap_or([0xFF; 3])
                } else {
                    sources.text_rgb(sim, listed.house)
                },
                lines,
            })
        })
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    fn room(mode: ScenarioGameMode) -> (Simulation, InternedId) {
        let mut sim = Simulation::with_seed(1);
        let mut ids = Vec::new();
        for (index, name) in ["Host", "Watcher", "Guest", "Neutral", "Computer"]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house =
                crate::sim::house_state::HouseState::new(id, 0, None, index != 4, 0, 10);
            house.set_multiplay_passive_for_test(index == 3);
            sim.houses_mut_for_test().register(house);
            ids.push(id);
        }
        let session = sim.session_mut_for_test();
        session.set_game_mode(mode);
        session.install_observer_houses_for_test(vec![ids[1]]);
        (sim, ids[1])
    }

    #[test]
    fn the_observer_lists_the_human_players_of_a_network_game_only() {
        let (sim, observer) = room(ScenarioGameMode::Lan);
        let listed: Vec<_> = observer_houses(&sim, observer)
            .expect("an observer's strip")
            .iter()
            .map(|house| sim.interner().resolve(house.house).to_owned())
            .collect();
        assert_eq!(listed, ["Host", "Guest"]);

        let host = sim.interner().get("Host").expect("host");
        assert_eq!(observer_houses(&sim, host), None);
        let (sim, observer) = room(ScenarioGameMode::Skirmish);
        assert_eq!(observer_houses(&sim, observer), Some(Vec::new()));
    }
}
