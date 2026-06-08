use crate::app::match_runtime::session::SessionMode;
use crate::net::beacon::BeaconRecord;
use crate::sim::radar::{RadarEventRequest, RadarEventType};

pub(crate) const BEACONS_PER_HOUSE: usize = 3;

pub(crate) const BEACON_TEXT_UNITS: usize = 0x80;

const EVA_BEACON_PLACED: &str = "EVA_BeaconPlaced";

const EVA_BEACON_DETECTED: &str = "EVA_BeaconDetected";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Beacon {

    pub(crate) coord: [i32; 3],

    pub(crate) active: bool,

    pub(crate) selected: bool,

    pub(crate) text: [u16; BEACON_TEXT_UNITS],
}

impl Beacon {

    fn placed(coord: [i32; 3]) -> Self {
        Self {
            coord,
            active: true,
            selected: false,
            text: [0; BEACON_TEXT_UNITS],
        }
    }

    pub(crate) fn label(&self) -> &[u16] {
        let end = self.text.iter().position(|unit| *unit == 0);
        &self.text[..end.unwrap_or(BEACON_TEXT_UNITS)]
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BeaconTarget {

    Selected,

    Slot { house: usize, slot: usize },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Deletion {
    None,

    Hidden,
    Removed {
        house: usize,
        slot: usize,

        searched: bool,
    },
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub(crate) struct BeaconManager {

    slots: std::collections::BTreeMap<usize, [Option<Beacon>; BEACONS_PER_HOUSE]>,
}

impl BeaconManager {
    fn row(&self, house: usize) -> Option<&[Option<Beacon>; BEACONS_PER_HOUSE]> {
        self.slots.get(&house)
    }

    pub(crate) fn can_place(&self, house: usize) -> bool {
        self.row(house)
            .is_none_or(|row| row.iter().any(Option::is_none))
    }

    pub(crate) fn store(
        &mut self,
        house: usize,
        coord: [i32; 3],
        slot: Option<usize>,
    ) -> Option<usize> {
        let row = self.slots.entry(house).or_default();
        let slot = match slot {
            None => row.iter().position(Option::is_none)?,
            Some(slot) if slot < BEACONS_PER_HOUSE => slot,
            Some(_) => return None,
        };
        row[slot] = Some(Beacon::placed(coord));
        Some(slot)
    }

    pub(crate) fn set_text(
        &mut self,
        target: BeaconTarget,
        text: Option<&[u16]>,
    ) -> Option<(usize, usize, Beacon)> {
        let (house, slot) = match target {
            BeaconTarget::Selected => self.selected()?,
            BeaconTarget::Slot { house, slot } => (house, slot),
        };
        let beacon = self.slots.get_mut(&house)?.get_mut(slot)?.as_mut()?;
        beacon.text = [0; BEACON_TEXT_UNITS];
        if let Some(text) = text {
            let units = text.iter().take_while(|unit| **unit != 0);
            for (to, unit) in beacon
                .text
                .iter_mut()
                .zip(units)
                .take(BEACON_TEXT_UNITS - 1)
            {
                *to = *unit;
            }
        }
        Some((house, slot, *beacon))
    }

    pub(crate) fn selected_of(&self, house: usize) -> Option<usize> {
        self.iter()
            .find_map(|(row, slot, beacon)| (row == house && beacon.selected).then_some(slot))
    }

    pub(crate) fn delete(&mut self, target: BeaconTarget, local: Option<usize>) -> Deletion {
        let (house, slot, searched) = match target {
            BeaconTarget::Selected => match self.selected() {
                Some((house, slot)) => (house, slot, true),
                None => return Deletion::None,
            },
            BeaconTarget::Slot { house, slot } => (house, slot, false),
        };
        let Some(record) = self.slots.get_mut(&house).and_then(|row| row.get_mut(slot)) else {
            return Deletion::None;
        };
        let Some(beacon) = record.as_mut() else {
            return Deletion::None;
        };
        if searched && Some(house) != local {
            beacon.active = false;
            beacon.selected = false;
            return Deletion::Hidden;
        }
        *record = None;
        Deletion::Removed {
            house,
            slot,
            searched,
        }
    }

    fn selected(&self) -> Option<(usize, usize)> {
        self.iter()
            .find_map(|(house, slot, beacon)| beacon.selected.then_some((house, slot)))
    }

    pub(crate) fn find_at(&self, coord: [i32; 3]) -> Option<(usize, usize)> {
        self.iter().find_map(|(house, slot, beacon)| {
            let squared: i64 = (0..3)
                .map(|axis| i64::from(coord[axis]) - i64::from(beacon.coord[axis]))
                .map(|delta| delta * delta)
                .sum();
            (squared < 128 * 128).then_some((house, slot))
        })
    }

    pub(crate) fn set_selected(&mut self, house: usize, slot: usize) {
        if let Some(Some(beacon)) = self.slots.get_mut(&house).and_then(|row| row.get_mut(slot)) {
            beacon.selected = true;
        }
    }

    pub(crate) fn clear_selection(&mut self) {
        for beacon in self.slots.values_mut().flatten().flatten() {
            beacon.selected = false;
        }
    }

    fn occupied(&self, house: usize) -> Vec<usize> {
        self.row(house).map_or_else(Vec::new, |row| {
            (0..BEACONS_PER_HOUSE)
                .filter(|slot| row[*slot].is_some())
                .collect()
        })
    }

    pub(crate) fn iter(&self) -> impl Iterator<Item = (usize, usize, &Beacon)> {
        self.slots.iter().flat_map(|(&house, row)| {
            row.iter().enumerate().filter_map(move |(slot, beacon)| {
                beacon.as_ref().map(|beacon| (house, slot, beacon))
            })
        })
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum PlacementFeedback {
    None,

    Local,

    Detected,
}

pub(crate) fn placement_feedback(
    mode: SessionMode,
    house: usize,
    local: Option<usize>,
    visible: bool,
    received: bool,
) -> PlacementFeedback {
    if !feedback_mode(mode) {
        PlacementFeedback::None
    } else if Some(house) == local && !received {
        PlacementFeedback::Local
    } else if visible {
        PlacementFeedback::Detected
    } else {
        PlacementFeedback::None
    }
}

pub(crate) fn feedback_mode(mode: SessionMode) -> bool {
    !mode.is_single_player()
}

fn coord_cell(coord: [i32; 3]) -> Option<(u16, u16)> {
    Some((
        u16::try_from(coord[0] / 256).ok()?,
        u16::try_from(coord[1] / 256).ok()?,
    ))
}

pub(crate) fn local_house_index(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
) -> Option<usize> {
    let sim = &sim_runtime.runtime()?.simulation;
    let local = sim.session().current_house()?;
    sim.houses().index_of(local)
}

pub(crate) fn visible_to_player(
    sim_runtime: &crate::app::match_runtime::sim_host::SimHost,
    house: usize,
    beacon: &Beacon,
) -> bool {
    let Some(runtime) = sim_runtime.runtime() else {
        return false;
    };
    let sim = &runtime.simulation;
    let (Some(local), Some(&owner)) = (
        sim.session().current_house(),
        sim.houses().order().get(house),
    ) else {
        return false;
    };
    let ally = |asker, other| {
        crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(sim.house_alliances()),
            sim.interner(),
            asker,
            other,
        )
    };
    beacon.active
        && ally(local, owner)
        && ally(owner, local)
        && sim
            .houses()
            .get(&owner)
            .is_some_and(|house| !house.is_defeated())
}

pub(crate) fn draws(
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Vec<crate::render::beacon_art::BeaconDraw> {
    let manager = &match_state.match_presentation.beacons;
    manager
        .iter()
        .filter(|(house, _, beacon)| visible_to_player(&match_state.sim_runtime, *house, beacon))
        .map(|(house, _, beacon)| crate::render::beacon_art::BeaconDraw {
            house,
            coord: beacon.coord,
            selected: beacon.selected,
        })
        .collect()
}

pub(crate) fn place_beacon(
    platform: &crate::app::state::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    persistence: &crate::app::persistence::PersistenceState,
    house: usize,
    coord: [i32; 3],
    slot: Option<usize>,
) {

    if !match_state
        .sim_runtime
        .runtime()
        .is_some_and(|runtime| runtime.simulation.houses().order().get(house).is_some())
    {
        return;
    }
    let received = slot.is_some();
    if match_state
        .match_presentation
        .beacons
        .store(house, coord, slot)
        .is_none()
    {
        return;
    };
    let visible = visible_to_player(&match_state.sim_runtime, house, &Beacon::placed(coord));
    match placement_feedback(
        match_state.session_mode(),
        house,
        local_house_index(&match_state.sim_runtime),
        visible,
        received,
    ) {
        PlacementFeedback::None => {}
        PlacementFeedback::Local => {
            use crate::app::input::messages::{HudMessage, post_hud_message};
            post_hud_message(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                HudMessage::BeaconHelp("TXT_BEACON_HELP1"),
            );
            post_hud_message(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                sfx_player,
                persistence,
                HudMessage::BeaconHelp("TXT_BEACON_HELP2"),
            );
            crate::app::input::dispatch::push_local_eva(
                &mut match_state.match_audio,
                EVA_BEACON_PLACED,
            );
            if let Some(sound_id) =
                crate::app::state::active_rules(frontend, match_state).and_then(|rules| {
                    Some(rules.sound_name(rules.general.place_beacon_sound.as_deref()?))
                })
            {
                match_state
                    .match_audio
                    .sound_events
                    .push(crate::audio::events::GameSoundEvent::UiSound { sound_id });
            }
        }
        PlacementFeedback::Detected => {
            if admit_radar_event(match_state, coord) {
                crate::app::input::dispatch::push_local_eva(
                    &mut match_state.match_audio,
                    EVA_BEACON_DETECTED,
                );
            }
        }
    }
}

fn admit_radar_event(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    coord: [i32; 3],
) -> bool {
    let Some((rx, ry)) = coord_cell(coord) else {
        return false;
    };
    let Some(runtime) = match_state.sim_runtime.runtime() else {
        return false;
    };
    let tick = runtime.simulation.session().tick();
    let rules = &runtime.resources.rules;
    match_state
        .match_presentation
        .minimap
        .as_mut()
        .is_some_and(|minimap| {
            minimap.admit_radar_event(
                RadarEventRequest::new(RadarEventType::BeaconPlaced, rx, ry),
                tick,
                Some(rules),
            )
        })
}

pub(crate) fn delete_beacon(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    target: BeaconTarget,
) {
    let local = local_house_index(&match_state.sim_runtime);

    match_state.match_presentation.beacons.delete(target, local);
}

pub(crate) fn edit_beacon_message(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    text: Option<&[u16]>,
    target: BeaconTarget,
) {
    let Some((house, _, beacon)) = match_state
        .match_presentation
        .beacons
        .set_text(target, text)
    else {
        return;
    };
    if !feedback_mode(match_state.session_mode()) {
        return;
    }
    let local = local_house_index(&match_state.sim_runtime);
    if Some(house) != local && visible_to_player(&match_state.sim_runtime, house, &beacon) {
        admit_radar_event(match_state, beacon.coord);
    }
}

pub(crate) fn receive_text(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    house: i8,
    slot: i8,
    text: &[u16],
) {
    let target = match (house, slot) {
        (-1, -1) => BeaconTarget::Selected,
        (house, slot) => match (usize::try_from(house), usize::try_from(slot)) {
            (Ok(house), Ok(slot)) if slot < BEACONS_PER_HOUSE => BeaconTarget::Slot { house, slot },
            _ => return,
        },
    };
    edit_beacon_message(match_state, Some(text), target);
}

pub(crate) fn own_selected(match_state: &crate::app::match_runtime::state::MatchState) -> bool {
    local_house_index(&match_state.sim_runtime).is_some_and(|house| {
        match_state
            .match_presentation
            .beacons
            .selected_of(house)
            .is_some()
    })
}

fn delete_all_beacons(
    match_state: &mut crate::app::match_runtime::state::MatchState,
    house: usize,
) {
    for slot in match_state.match_presentation.beacons.occupied(house) {
        delete_beacon(match_state, BeaconTarget::Slot { house, slot });
    }
}

pub(crate) fn local_player_defeated(
    platform: &crate::app::state::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    persistence: &crate::app::persistence::PersistenceState,
) {
    if let Some(local) = local_house_index(&match_state.sim_runtime) {
        delete_all_beacons(match_state, local);
    }
    crate::app::input::beacon::set_place_beacon_mode(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        crate::app::input::beacon::BeaconModeRequest::Off,
    );
}

pub(crate) fn receive(
    platform: &crate::app::state::PlatformState,
    renderer: &crate::app::renderer_state::RendererState,
    diag: &crate::app::diagnostics::state::DiagnosticsState,
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &mut crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    sfx_player: &mut Option<crate::audio::sfx::SfxPlayer>,
    persistence: &crate::app::persistence::PersistenceState,
    record: BeaconRecord,
) {
    match record {
        BeaconRecord::Placed { house, slot, coord } => {
            let (Ok(house), Ok(slot)) = (usize::try_from(house), usize::try_from(slot)) else {
                return;
            };
            if slot < BEACONS_PER_HOUSE {
                place_beacon(
                    platform,
                    renderer,
                    diag,
                    frontend,
                    match_state,
                    process_assets,
                    sfx_player,
                    persistence,
                    house,
                    coord,
                    Some(slot),
                );
            }
        }
        BeaconRecord::Deleted { house, slot } => {
            if let (Ok(house), Ok(slot)) = (usize::try_from(house), usize::try_from(slot)) {
                delete_beacon(match_state, BeaconTarget::Slot { house, slot });
            }
        }
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

    #[test]
    fn edits_reach_the_selected_or_named_record_and_keep_127_units() {
        let mut beacons = BeaconManager::default();
        beacons.store(1, [0; 3], None);
        beacons.store(4, [0; 3], None);
        let text: Vec<u16> = std::iter::repeat_n(u16::from(b'x'), 140).collect();
        assert_eq!(beacons.set_text(BeaconTarget::Selected, Some(&text)), None);
        assert_eq!(beacons.selected_of(4), None);
        beacons.set_selected(4, 0);
        assert_eq!(beacons.selected_of(1), None);
        assert_eq!(beacons.selected_of(4), Some(0));
        let (house, slot, edited) = beacons
            .set_text(BeaconTarget::Selected, Some(&text))
            .unwrap();
        assert_eq!((house, slot, edited.label().len()), (4, 0, 127));

        let (_, _, cleared) = beacons
            .set_text(BeaconTarget::Slot { house: 4, slot: 0 }, None)
            .unwrap();
        assert!(cleared.label().is_empty());
        let named = beacons
            .set_text(BeaconTarget::Slot { house: 1, slot: 0 }, Some(&text[..3]))
            .unwrap();
        assert_eq!(named.2.label().len(), 3);
        assert_eq!(
            beacons.set_text(BeaconTarget::Slot { house: 1, slot: 1 }, None),
            None
        );

        beacons.store(1, [9; 3], Some(0));
        assert!(
            beacons
                .iter()
                .all(|(_, _, beacon)| beacon.label().is_empty())
        );
    }

    #[test]
    fn three_slots_per_house_a_free_slot_or_the_received_one_is_filled() {
        let mut beacons = BeaconManager::default();
        for expected in 0..3 {
            assert!(beacons.can_place(1));
            assert_eq!(
                beacons.store(1, [expected, 0, 0], None),
                Some(expected as usize)
            );
        }
        assert!(!beacons.can_place(1), "CanPlaceBeacon: every slot held");
        assert_eq!(
            beacons.store(1, [9, 0, 0], None),
            None,
            "a placement is refused"
        );

        assert_eq!(beacons.store(1, [7, 7, 7], Some(1)), Some(1));
        let coords: Vec<_> = beacons.iter().map(|(_, _, beacon)| beacon.coord).collect();
        assert_eq!(coords, [[0, 0, 0], [7, 7, 7], [2, 0, 0]]);

        assert_eq!(
            beacons.delete(BeaconTarget::Slot { house: 1, slot: 0 }, Some(1)),
            Deletion::Removed {
                house: 1,
                slot: 0,
                searched: false
            }
        );
        assert_eq!(beacons.store(1, [5, 0, 0], None), Some(0));
        assert!(beacons.can_place(0) && beacons.can_place(31));
    }

    #[test]
    fn delete_removes_the_own_selected_beacon_and_hides_an_allys() {
        let mut beacons = BeaconManager::default();
        let cell = [10 * 256 + 128, 4 * 256 + 128, 104];
        beacons.store(2, cell, None);
        beacons.store(0, [128, 128, 0], None);

        let (house, slot) = beacons.find_at([cell[0], cell[1], 0]).unwrap();
        assert_eq!((house, slot), (2, 0));
        assert_eq!(beacons.find_at([cell[0] + 256, cell[1], 104]), None);
        beacons.set_selected(house, slot);
        assert_eq!(
            beacons.delete(BeaconTarget::Selected, Some(0)),
            Deletion::Hidden
        );
        let hidden = beacons.iter().find(|(house, _, _)| *house == 2).unwrap().2;
        assert!(!hidden.active && !hidden.selected, "flags & 0xFC");
        beacons.set_selected(0, 0);
        assert_eq!(
            beacons.delete(BeaconTarget::Selected, Some(0)),
            Deletion::Removed {
                house: 0,
                slot: 0,
                searched: true
            }
        );
        assert_eq!(
            beacons.delete(BeaconTarget::Selected, Some(0)),
            Deletion::None
        );
    }

    #[test]
    fn placement_feedback_is_local_or_allied_and_never_offline() {
        let lan = SessionMode::Lan;
        assert_eq!(
            placement_feedback(lan, 1, Some(1), false, false),
            PlacementFeedback::Local
        );
        assert_eq!(
            placement_feedback(lan, 2, Some(1), true, false),
            PlacementFeedback::Detected
        );
        assert_eq!(
            placement_feedback(lan, 2, Some(1), false, false),
            PlacementFeedback::None
        );
        for offline in [SessionMode::Skirmish, SessionMode::Campaign] {
            assert_eq!(
                placement_feedback(offline, 1, Some(1), true, false),
                PlacementFeedback::None
            );
        }
        assert_eq!(
            placement_feedback(SessionMode::Jol, 3, Some(3), false, false),
            PlacementFeedback::Local
        );

        assert_eq!(
            placement_feedback(lan, 1, Some(1), true, true),
            PlacementFeedback::Detected
        );
        assert_eq!(coord_cell([10 * 256 + 128, 255, 0]), Some((10, 0)));
    }
}
