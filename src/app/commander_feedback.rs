use std::collections::{BTreeMap, BTreeSet, VecDeque};

use crate::app::PlatformState;
use crate::app::audio_runtime::AppAudioRuntime;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::sim_host::SimHost;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::map::entities::EntityCategory;
use crate::rules::personality::{FeedbackAudience, FeedbackEntry, FeedbackEvent, PersonalityDef};
use crate::sim::intern::InternedId;
use crate::sim::scenario_session::ScenarioGameMode;
use crate::ui::game_screen::GameScreen;

const START_GREETING_DELAY_TICKS: u64 = 20;

const TROUBLE_SCAN_TICKS: u64 = 75;

const FIRST_SEEN_SCAN_TICKS: u64 = 15;

const QUEUE_LIMIT: usize = 8;

#[derive(Debug, Clone, Copy, Default)]
struct TroubleWatch {

    baseline: u32,
    last_scan_tick: u64,

    quiet_until_ms: u64,
}

struct Queued {
    timeout_seconds: Option<u32>,
}

struct ClipRequest {
    house: InternedId,
    entry: FeedbackEntry,

    relation: Relation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Relation {

    Ally,

    Enemy,
}

impl Relation {

    fn audience(self) -> FeedbackAudience {
        match self {
            Self::Ally => FeedbackAudience::ALLIES,
            Self::Enemy => FeedbackAudience::ENEMIES,
        }
    }

    fn label(self) -> &'static str {
        match self {
            Self::Ally => "ally",
            Self::Enemy => "enemy",
        }
    }
}

fn speaks_to(event: FeedbackEvent, relation: Relation) -> bool {
    match event {
        FeedbackEvent::StartGame | FeedbackEvent::InTrouble => relation == Relation::Ally,
        FeedbackEvent::FirstSeen | FeedbackEvent::DefeatedLocalPlayer => {
            relation == Relation::Enemy
        }

        FeedbackEvent::DefeatedByLocalPlayer | FeedbackEvent::Lost => true,
    }
}

struct Observed {
    house: InternedId,
    personality: u16,
    event: FeedbackEvent,
    seed: u64,
    relation: Relation,
}

struct Scan {
    house: InternedId,
    personality: u16,

    buildings_lost: u32,
    tick: u64,
    seed: u64,

    relation: Relation,
}

#[derive(Default)]
pub(crate) struct CommanderFeedback {

    greeted: BTreeSet<InternedId>,

    seen: BTreeSet<InternedId>,

    announced: BTreeSet<InternedId>,

    local_defeat_announced: bool,

    last_clip: BTreeMap<InternedId, String>,
    trouble: BTreeMap<InternedId, TroubleWatch>,
    queue: VecDeque<ClipRequest>,

    logged_start: bool,

    passes: u64,

    verdict_wait: Option<VerdictWait>,

    verdict_held: bool,

    verdict_released: bool,

    verdict_card_at_ms: Option<u64>,

    verdict_line_withheld: bool,

    verdict_line_said: bool,
}

#[derive(Debug, Clone, Copy)]
struct VerdictWait {

    since_ms: u64,

    start_passes: u64,
}

pub(crate) const MAX_HELD_RESULT_MS: u64 = 45_000;

impl CommanderFeedback {

    pub(crate) fn retire(&mut self) {
        *self = Self::default();
    }

    pub(crate) fn result_waits(&self) -> bool {
        self.verdict_wait.is_some()
    }

    fn verdict_line_clear(&self, radar_pending: bool) -> bool {
        !self.verdict_held && self.queue.is_empty() && !radar_pending
    }

    fn withhold_verdict_line(&mut self, flagged: bool, holds: bool) -> bool {
        if !flagged {
            self.verdict_line_withheld = holds;
        }
        self.verdict_line_owed()
    }

    fn verdict_line_owed(&self) -> bool {
        self.verdict_line_withheld && !self.verdict_line_said
    }

    fn take_verdict_line(&mut self) -> bool {
        let owed = self.verdict_line_owed();
        self.verdict_line_said |= owed;
        owed
    }
}

pub(crate) fn verdict_is_waiting_for_clip(presentation: &MatchPresentationState) -> bool {
    presentation.commander_feedback.result_waits()
}

pub(crate) fn verdict_card_shown_at_ms(presentation: &MatchPresentationState) -> Option<u64> {
    presentation.commander_feedback.verdict_card_at_ms
}

pub(crate) fn skip_verdict_clip(
    platform: &PlatformState,
    renderer: &RendererState,
    diag: &DiagnosticsState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    persistence: &PersistenceState,
    wall_ms: u64,
) {
    if !verdict_is_waiting_for_clip(&match_state.match_presentation) {
        return;
    }

    crate::app::radar_movie::retire(
        platform,
        renderer,
        diag,
        frontend,
        match_state,
        process_assets,
        audio,
        persistence,
        wall_ms,
    );
    let feedback = &mut match_state.match_presentation.commander_feedback;
    feedback.queue.clear();
    feedback.verdict_wait = None;

    feedback.verdict_released = true;
    log::info!("The commander clip is skipped; the verdict goes out now");
}

fn applies(frontend: &FrontendState, match_state: &MatchState) -> bool {
    crate::app::state::active_rules(frontend, match_state)
        .map(|rules| {
            let rules = rules.commander_feedback();
            rules.enabled && rules.personalities
        })
        .unwrap_or(true)
        && frontend.screen == GameScreen::InGame

        && match_state.scenario_exit.is_none()
        && !match_state.match_diagnostics.is_replay_playback()
}

pub(crate) fn retire(presentation: &mut MatchPresentationState) {
    presentation.commander_feedback.retire();
}

pub(crate) fn may_speak(
    frontend: &FrontendState,
    match_state: &MatchState,
    profile: &RetailOptionsProfile,
) -> bool {
    profile.commander_feedback
        && applies(frontend, match_state)
        && match_state.sim_runtime.runtime().is_some_and(|runtime| {
            runtime.simulation.session().game_mode() == ScenarioGameMode::Skirmish
        })
        && crate::app::state::active_rules(frontend, match_state)
            .is_some_and(|rules| !rules.personalities().is_empty())
}

pub(crate) fn holds_terminal_outcome(
    frontend: &FrontendState,
    match_state: &MatchState,
    profile: &RetailOptionsProfile,
) -> bool {
    profile.custom_end_game_movie && may_speak(frontend, match_state, profile)
}

pub(crate) fn withholds_verdict_line(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    profile: &RetailOptionsProfile,
) -> bool {
    let flagged = local_outcome(&match_state.sim_runtime).is_some();
    let holds = !flagged && holds_terminal_outcome(frontend, match_state, profile);
    match_state
        .match_presentation
        .commander_feedback
        .withhold_verdict_line(flagged, holds)
}

pub(crate) fn take_withheld_verdict_line(presentation: &mut MatchPresentationState) -> bool {
    presentation.commander_feedback.take_verdict_line()
}

fn local_outcome(sim_runtime: &SimHost) -> Option<crate::sim::house_state::HouseOutcomeState> {
    sim_runtime.runtime().and_then(|runtime| {
        let sim = &runtime.simulation;
        sim.houses().get(&sim.session().current_house()?)?.outcome()
    })
}

pub(crate) fn owe_the_verdict_a_clip(
    frontend: &FrontendState,
    match_state: &mut MatchState,
    profile: &RetailOptionsProfile,
    wall_ms: u64,
) -> bool {
    let feedback = &match_state.match_presentation.commander_feedback;
    if feedback.verdict_released {
        return false;
    }

    let Some(wait) = feedback.verdict_wait else {
        if !holds_terminal_outcome(frontend, match_state, profile) {
            return false;
        }
        log::info!(
            "The verdict waits for the commander clip ({} queued, {} playing)",
            feedback.queue.len(),
            crate::app::radar_movie::has_pending(&match_state.match_presentation),
        );
        let feedback = &mut match_state.match_presentation.commander_feedback;
        feedback.verdict_held = true;
        feedback.verdict_card_at_ms = Some(wall_ms);
        feedback.verdict_wait = Some(VerdictWait {
            since_ms: wall_ms,
            start_passes: feedback.passes,
        });

        match_state.scenario_elapsed_clock.pause(wall_ms);
        return true;
    };
    let outstanding = !feedback.queue.is_empty()
        || crate::app::radar_movie::has_pending(&match_state.match_presentation);
    if wall_ms.saturating_sub(wait.since_ms) >= MAX_HELD_RESULT_MS {
        log::warn!(
            "The commander clip is still pending after {MAX_HELD_RESULT_MS} ms; \
             the verdict goes out"
        );
    } else if outstanding || feedback.passes <= wait.start_passes {
        return true;
    } else {
        log::info!("The commander clip has finished; the verdict goes out");
    }
    let feedback = &mut match_state.match_presentation.commander_feedback;
    feedback.verdict_wait = None;
    feedback.verdict_released = true;
    false
}

fn trouble_loss(lost: u32, needed: i32) -> Option<u32> {
    (i64::from(lost) >= i64::from(needed).max(1)).then_some(lost)
}

fn house_name(sim_runtime: &SimHost, house: InternedId) -> String {
    sim_runtime
        .runtime()
        .map(|runtime| runtime.simulation.resolve(house).to_string())
        .unwrap_or_else(|| format!("{house:?}"))
}

pub(crate) fn service(
    renderer: &RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
    profile: &RetailOptionsProfile,
    wall_ms: u64,
) {

    let mut feedback = std::mem::take(&mut match_state.match_presentation.commander_feedback);
    feedback.service_inner(
        renderer,
        frontend,
        match_state,
        process_assets,
        profile,
        wall_ms,
    );

    feedback.passes = feedback.passes.saturating_add(1);
    match_state.match_presentation.commander_feedback = feedback;
    say_the_verdict_line_when_clear(match_state, process_assets, audio);
}

fn say_the_verdict_line_when_clear(
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    audio: &mut AppAudioRuntime,
) {
    let radar_pending = crate::app::radar_movie::has_pending(&match_state.match_presentation);
    let feedback = &match_state.match_presentation.commander_feedback;
    if !feedback.verdict_line_owed() || !feedback.verdict_line_clear(radar_pending) {
        return;
    }
    let Some(outcome) = local_outcome(&match_state.sim_runtime) else {
        return;
    };
    if match_state
        .match_presentation
        .commander_feedback
        .take_verdict_line()
    {
        crate::app::match_runtime::sim_tick::play_outcome_eva(
            &match_state.sim_runtime,
            process_assets,
            audio,
            outcome.kind,
        );
    }
}

impl CommanderFeedback {
    fn service_inner(
        &mut self,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        profile: &RetailOptionsProfile,
        wall_ms: u64,
    ) {
        if !applies(frontend, match_state) {
            self.retire();
            return;
        }
        let Some((observed, scans)) = self.observe(frontend, match_state) else {

            self.retire();
            return;
        };
        if !profile.commander_feedback {
            self.mute(&observed, &scans);
            return;
        }
        for scan in scans {
            self.apply_scan(frontend, match_state, process_assets, scan, wall_ms);
        }
        for observed in observed {
            self.record_and_enqueue(frontend, match_state, process_assets, observed);
        }
        self.advance(renderer, match_state, process_assets);
    }

    fn observe(
        &mut self,
        frontend: &FrontendState,
        match_state: &MatchState,
    ) -> Option<(Vec<Observed>, Vec<Scan>)> {
        let runtime = match_state.sim_runtime.runtime()?;
        let sim = &runtime.simulation;

        if sim.session().game_mode() != ScenarioGameMode::Skirmish {
            return None;
        }
        let local = sim.session().current_house()?;
        let tick = sim.session().tick();
        let rules = crate::app::state::active_rules(frontend, match_state)?;
        let catalog = rules.personalities();
        if catalog.is_empty() {
            return None;
        }
        let local_defeated = sim
            .houses()
            .get(&local)
            .is_some_and(|house| house.is_defeated());

        let alliances = sim.house_alliances().as_map();
        let local_name = sim.resolve(local);

        let awaiting_contact = sim.houses().order().iter().copied().any(|id| {
            id != local
                && !self.seen.contains(&id)
                && !crate::map::houses::is_allied_with(alliances, local_name, sim.resolve(id))
        });
        let spotted = if awaiting_contact && tick % FIRST_SEEN_SCAN_TICKS == 0 {
            spotted_houses(sim, local)
        } else {
            BTreeSet::new()
        };

        let house_count = sim.houses().order().len();
        let mut observed = Vec::with_capacity(house_count);
        let mut scans = Vec::with_capacity(house_count);
        let mut speakers = 0usize;
        let mut roster = Vec::with_capacity(house_count);
        for (index, house_id) in sim.houses().order().iter().copied().enumerate() {
            let Some(house) = sim.houses().get(&house_id) else {
                continue;
            };

            if house_id == local {
                continue;
            }
            let Some(personality) = house.personality() else {
                continue;
            };
            if catalog.get(personality).is_none() {
                continue;
            }
            speakers += 1;
            let relation =
                if crate::map::houses::is_allied_with(alliances, local_name, sim.resolve(house_id))
                {
                    Relation::Ally
                } else {
                    Relation::Enemy
                };
            roster.push(format!("{} ({})", sim.resolve(house_id), relation.label()));
            let seed = feedback_seed(index, 0, tick);

            if speaks_to(FeedbackEvent::StartGame, relation)
                && !house.is_defeated()
                && tick >= START_GREETING_DELAY_TICKS
                && !self.greeted.contains(&house_id)
            {
                observed.push(Observed {
                    house: house_id,
                    personality,
                    event: FeedbackEvent::StartGame,
                    seed,
                    relation,
                });
            }
            if house.is_defeated() && !self.announced.contains(&house_id) {

                let event = match relation {
                    Relation::Ally => FeedbackEvent::Lost,
                    Relation::Enemy => FeedbackEvent::DefeatedByLocalPlayer,
                };
                if speaks_to(event, relation) {
                    observed.push(Observed {
                        house: house_id,
                        personality,
                        event,
                        seed,
                        relation,
                    });
                }
            }

            if speaks_to(FeedbackEvent::FirstSeen, relation)
                && !house.is_defeated()
                && !self.seen.contains(&house_id)
                && spotted.contains(&house_id)
            {
                observed.push(Observed {
                    house: house_id,
                    personality,
                    event: FeedbackEvent::FirstSeen,
                    seed: feedback_seed(index, 3, tick),
                    relation,
                });
            }

            if !house.is_defeated() {
                let last = self
                    .trouble
                    .get(&house_id)
                    .map_or(0, |watch| watch.last_scan_tick);
                if tick > 0 && tick.saturating_sub(last) >= TROUBLE_SCAN_TICKS {
                    scans.push(Scan {
                        house: house_id,
                        personality,
                        buildings_lost: house.stats().buildings_lost(),
                        tick,
                        seed: feedback_seed(index, 1, tick),
                        relation,
                    });
                }
            }
        }

        if local_defeated && !self.local_defeat_announced {
            for (index, house_id) in sim.houses().order().iter().copied().enumerate() {
                let Some(house) = sim.houses().get(&house_id) else {
                    continue;
                };
                if house_id == local || house.is_defeated() {
                    continue;
                }
                let Some(personality) = house.personality() else {
                    continue;
                };
                if catalog.get(personality).is_none() {
                    continue;
                }
                if !crate::map::houses::is_allied_with(alliances, local_name, sim.resolve(house_id))
                {
                    observed.push(Observed {
                        house: house_id,
                        personality,
                        event: FeedbackEvent::DefeatedLocalPlayer,
                        seed: feedback_seed(index, 2, tick),
                        relation: Relation::Enemy,
                    });
                    break;
                }
            }
        }

        if !self.logged_start {
            self.logged_start = true;

            let local_allies = local_name.trim().to_ascii_uppercase();
            log::info!(
                "Commander feedback active: {} personalities, {speakers} computer houses with a commander; \
                 local={local_name} allies={:?}; speakers: {}",
                catalog.len(),
                alliances.get(&local_allies),
                roster.join(", ")
            );
        }
        Some((observed, scans))
    }

    fn record_and_enqueue(
        &mut self,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        observed: Observed,
    ) {
        let _ = self.enqueue(
            frontend,
            match_state,
            process_assets,
            observed.house,
            observed.personality,
            observed.event,
            observed.seed,
            observed.relation,
        );
        self.spend(&observed);
    }

    fn spend(&mut self, observed: &Observed) {
        match observed.event {
            FeedbackEvent::StartGame => {
                self.greeted.insert(observed.house);
            }
            FeedbackEvent::FirstSeen => {
                self.seen.insert(observed.house);
            }
            FeedbackEvent::DefeatedByLocalPlayer | FeedbackEvent::Lost => {
                self.announced.insert(observed.house);
            }
            FeedbackEvent::DefeatedLocalPlayer => {
                self.local_defeat_announced = true;
            }
            FeedbackEvent::InTrouble => {}
        }
    }

    fn mute(&mut self, observed: &[Observed], scans: &[Scan]) {
        self.queue.clear();
        for observed in observed {
            self.spend(observed);
        }

        for scan in scans {
            let watch = self.trouble.entry(scan.house).or_default();
            watch.baseline = scan.buildings_lost;
            watch.last_scan_tick = scan.tick;
        }
    }

    fn apply_scan(
        &mut self,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        scan: Scan,
        wall_ms: u64,
    ) {

        let rules = crate::app::state::active_rules(frontend, match_state)
            .map(|rules| rules.commander_feedback())
            .unwrap_or_default();

        let (quiet_until_ms, lost) = {
            let watch = self.trouble.entry(scan.house).or_insert(TroubleWatch {
                baseline: scan.buildings_lost,
                ..TroubleWatch::default()
            });
            watch.last_scan_tick = scan.tick;

            if !speaks_to(FeedbackEvent::InTrouble, scan.relation) {
                return;
            }

            let lost = scan.buildings_lost.saturating_sub(watch.baseline);
            if trouble_loss(lost, rules.trouble_buildings_lost).is_none() {
                if lost > 0 {
                    log::debug!(
                        "Commander feedback: {} lost {lost} building(s) since the last clip; \
                         {} are needed for InTrouble",
                        house_name(&match_state.sim_runtime, scan.house),
                        rules.trouble_buildings_lost.max(1),
                    );
                }
                return;
            }
            (watch.quiet_until_ms, lost)
        };
        if wall_ms < quiet_until_ms {
            return;
        }
        let timeout = self
            .enqueue(
                frontend,
                match_state,
                process_assets,
                scan.house,
                scan.personality,
                FeedbackEvent::InTrouble,
                scan.seed,
                scan.relation,
            )
            .and_then(|queued| queued.timeout_seconds)
            .unwrap_or(0);
        let quiet_ms = u64::from(timeout)
            .checked_mul(1000)
            .filter(|quiet| *quiet > 0)
            .unwrap_or_else(|| u64::from(rules.trouble_quiet_seconds).saturating_mul(1000));
        log::info!(
            "Commander feedback: {} is in trouble ({lost} building(s) lost since the last clip)",
            house_name(&match_state.sim_runtime, scan.house),
        );
        if let Some(watch) = self.trouble.get_mut(&scan.house) {
            watch.baseline = scan.buildings_lost;
            watch.quiet_until_ms = wall_ms + quiet_ms;
        }
    }

    fn enqueue(
        &mut self,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        house: InternedId,
        personality: u16,
        event: FeedbackEvent,
        seed: u64,
        relation: Relation,
    ) -> Option<Queued> {
        if self.queue.len() >= QUEUE_LIMIT {
            return None;
        }
        let catalog = crate::app::state::active_rules(frontend, match_state)?.personalities();
        let definition = catalog.get(personality)?;

        let avoid = self.last_clip.get(&house).map(String::as_str);
        let entry = choose_entry(
            definition,
            event,
            seed,
            relation,
            |video| clip_installed(process_assets, video),
            avoid,
        )?
        .clone();
        if let Some(video) = entry.video.as_deref() {
            self.last_clip.insert(house, video.to_owned());
        }
        let timeout_seconds = entry.timeout_seconds;
        self.queue.push_back(ClipRequest {
            house,
            entry,
            relation,
        });
        Some(Queued { timeout_seconds })
    }

    fn advance(
        &mut self,
        renderer: &RendererState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
    ) {

        if match_state.match_presentation.radar_anim.is_none()
            || crate::app::radar_movie::has_pending(&match_state.match_presentation)
        {
            return;
        }
        while let Some(request) = self.queue.pop_front() {
            let Some(video) = request.entry.video.as_deref() else {
                continue;
            };
            if !clip_installed(process_assets, video) {
                log::info!("Commander feedback clip {video}.BIK is not installed");
                continue;
            }
            log::info!(
                "Commander feedback: {video}.BIK for {} ({}, {:?})",
                house_name(&match_state.sim_runtime, request.house),
                request.relation.label(),
                request.entry.event
            );

            if crate::app::radar_movie::enqueue_file(
                &mut match_state.match_presentation,
                process_assets,
                renderer,
                video,
                false,
            ) {
                return;
            }
        }
    }
}

fn entry_pool<'a>(
    definition: &'a PersonalityDef,
    event: FeedbackEvent,
    audience: FeedbackAudience,
    installed: &impl Fn(&str) -> bool,
) -> Vec<&'a FeedbackEntry> {
    definition
        .feedback_for(event)
        .filter(|entry| entry.audience.contains(audience))
        .filter(|entry| entry.video.as_deref().is_some_and(installed))
        .collect()
}

fn choose_entry<'a>(
    definition: &'a PersonalityDef,
    event: FeedbackEvent,
    seed: u64,
    relation: Relation,
    installed: impl Fn(&str) -> bool,
    avoid: Option<&str>,
) -> Option<&'a FeedbackEntry> {
    let mut candidates = entry_pool(definition, event, relation.audience(), &installed);
    if candidates.is_empty() {
        return None;
    }
    if let Some(avoid) = avoid {
        if candidates.len() > 1 {
            candidates.retain(|entry| entry.video.as_deref() != Some(avoid));
        }
    }
    let pick = (seed % candidates.len() as u64) as usize;
    Some(candidates[pick])
}

#[derive(Debug, Clone, Copy)]
struct Sighting {
    owner: InternedId,
    category: EntityCategory,
    rx: u16,
    ry: u16,
}

fn spotted_houses(sim: &crate::sim::world::Simulation, local: InternedId) -> BTreeSet<InternedId> {
    let fog = sim.fog();
    contacts(
        sim.entities().values().map(|entity| Sighting {
            owner: entity.owner(),
            category: entity.category(),
            rx: entity.position.rx(),
            ry: entity.position.ry(),
        }),
        local,
        |rx, ry| fog.shows_objects_to(local, rx, ry, true, sim.resolved_terrain()),
    )
}

fn contacts(
    sightings: impl Iterator<Item = Sighting>,
    local: InternedId,
    visible: impl Fn(u16, u16) -> bool,
) -> BTreeSet<InternedId> {
    let mut spotted = BTreeSet::new();
    for sighting in sightings {
        if sighting.owner == local || spotted.contains(&sighting.owner) {
            continue;
        }
        if visible(sighting.rx, sighting.ry) {
            log::debug!(
                "Commander feedback: {:?} of {:?} in sight at ({}, {})",
                sighting.category,
                sighting.owner,
                sighting.rx,
                sighting.ry
            );
            spotted.insert(sighting.owner);
        }
    }
    spotted
}

fn clip_installed(process_assets: &ProcessAssets, video: &str) -> bool {
    let file_name = format!("{video}.BIK");
    process_assets
        .manager()
        .is_some_and(|assets| assets.contains(&file_name))
}

fn feedback_seed(house_index: usize, kind: u64, tick: u64) -> u64 {
    tick.wrapping_mul(0x9E37_79B9_7F4A_7C15)
        .wrapping_add((house_index as u64) << 40)
        .wrapping_add(kind.wrapping_mul(0x0100_0000_01b3))
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    fn entry(event: FeedbackEvent, video: Option<&str>) -> FeedbackEntry {
        entry_to(event, video, FeedbackAudience::ALL)
    }

    fn entry_to(
        event: FeedbackEvent,
        video: Option<&str>,
        audience: FeedbackAudience,
    ) -> FeedbackEntry {
        FeedbackEntry {
            event,
            video: video.map(str::to_owned),
            audience,
            timeout_seconds: None,
        }
    }

    #[test]
    fn only_entries_with_a_clip_can_be_chosen() {
        let definition = PersonalityDef {
            feedback: vec![
                entry(FeedbackEvent::StartGame, None),
                entry(FeedbackEvent::StartGame, Some("AWAGR1")),
                entry(FeedbackEvent::StartGame, None),
                entry(FeedbackEvent::StartGame, Some("AWAGR2")),
            ],
            ..PersonalityDef::default()
        };
        for seed in 0..16 {
            let chosen = choose_entry(
                &definition,
                FeedbackEvent::StartGame,
                seed,
                Relation::Enemy,
                |_| true,
                None,
            )
            .expect("two entries carry a clip");
            assert_eq!(chosen.event, FeedbackEvent::StartGame);
            assert!(chosen.video.is_some(), "{:?}", chosen.video);
        }
        assert!(
            choose_entry(
                &definition,
                FeedbackEvent::Lost,
                0,
                Relation::Enemy,
                |_| { true },
                None
            )
            .is_none(),
            "an event with no entries has nothing to play"
        );
    }

    #[test]
    fn trouble_counts_losses_and_not_the_buildings_standing() {
        assert_eq!(
            trouble_loss(0, 1),
            None,
            "an untouched house is never in trouble"
        );
        assert_eq!(trouble_loss(1, 1), Some(1), "one lost building is enough");
        assert_eq!(trouble_loss(2, 3), None, "fewer than the threshold");
        assert_eq!(trouble_loss(3, 3), Some(3));

        assert_eq!(trouble_loss(0, 0), None);
        assert_eq!(trouble_loss(1, -5), Some(1));
    }

    #[test]
    fn the_entry_draw_is_stable_and_reaches_every_clip() {
        let definition = PersonalityDef {
            feedback: vec![
                entry(FeedbackEvent::InTrouble, Some("AWAND1")),
                entry(FeedbackEvent::InTrouble, Some("AWAND2")),
            ],
            ..PersonalityDef::default()
        };
        let mut seen = std::collections::BTreeSet::new();
        for tick in 0..32_u64 {
            let seed = feedback_seed(3, 1, tick);
            assert_eq!(seed, feedback_seed(3, 1, tick), "stable for one frame");
            let chosen = choose_entry(
                &definition,
                FeedbackEvent::InTrouble,
                seed,
                Relation::Enemy,
                |_| true,
                None,
            )
            .unwrap();
            seen.insert(chosen.video.clone().unwrap());
        }
        assert_eq!(seen.len(), 2, "both clips are reachable");
    }

    #[test]
    fn the_audience_decides_which_line_a_commander_says() {
        let definition = PersonalityDef {
            feedback: vec![
                entry_to(
                    FeedbackEvent::StartGame,
                    Some("GREETING"),
                    FeedbackAudience::ALLIES,
                ),
                entry_to(
                    FeedbackEvent::StartGame,
                    Some("TAUNT"),
                    FeedbackAudience::ENEMIES,
                ),
            ],
            ..PersonalityDef::default()
        };
        for seed in 0..16 {
            let ally = choose_entry(
                &definition,
                FeedbackEvent::StartGame,
                seed,
                Relation::Ally,
                |_| true,
                None,
            )
            .unwrap();
            let enemy = choose_entry(
                &definition,
                FeedbackEvent::StartGame,
                seed,
                Relation::Enemy,
                |_| true,
                None,
            )
            .unwrap();
            assert_eq!(ally.video.as_deref(), Some("GREETING"));
            assert_eq!(enemy.video.as_deref(), Some("TAUNT"));
        }
    }

    #[test]
    fn an_enemy_never_borrows_the_ally_opening() {
        let definition = PersonalityDef {
            feedback: vec![
                entry_to(
                    FeedbackEvent::StartGame,
                    Some("SOLGR1"),
                    FeedbackAudience::ALLIES,
                ),
                entry_to(
                    FeedbackEvent::FirstSeen,
                    Some("SOLTG1"),
                    FeedbackAudience::ENEMIES,
                ),
            ],
            ..PersonalityDef::default()
        };
        for seed in 0..8 {
            assert!(
                choose_entry(
                    &definition,
                    FeedbackEvent::StartGame,
                    seed,
                    Relation::Enemy,
                    |_| true,
                    None,
                )
                .is_none(),
                "an enemy has no opening line in retail data"
            );
            let ally = choose_entry(
                &definition,
                FeedbackEvent::StartGame,
                seed,
                Relation::Ally,
                |_| true,
                None,
            )
            .unwrap();
            assert_eq!(ally.video.as_deref(), Some("SOLGR1"));

            let met = choose_entry(
                &definition,
                FeedbackEvent::FirstSeen,
                seed,
                Relation::Enemy,
                |_| true,
                None,
            )
            .unwrap();
            assert_eq!(met.video.as_deref(), Some("SOLTG1"));
        }
    }

    #[test]
    fn the_same_clip_is_not_played_twice_in_a_row() {
        let definition = PersonalityDef {
            feedback: vec![
                entry_to(
                    FeedbackEvent::FirstSeen,
                    Some("SOLTG1"),
                    FeedbackAudience::ENEMIES,
                ),
                entry_to(
                    FeedbackEvent::FirstSeen,
                    Some("SOLTG2"),
                    FeedbackAudience::ENEMIES,
                ),
            ],
            ..PersonalityDef::default()
        };
        for seed in 0..8 {
            let second = choose_entry(
                &definition,
                FeedbackEvent::FirstSeen,
                seed,
                Relation::Enemy,
                |_| true,
                Some("SOLTG1"),
            )
            .unwrap();
            assert_eq!(second.video.as_deref(), Some("SOLTG2"));
        }

        let single = PersonalityDef {
            feedback: vec![entry_to(
                FeedbackEvent::FirstSeen,
                Some("SOLTG1"),
                FeedbackAudience::ENEMIES,
            )],
            ..PersonalityDef::default()
        };
        assert_eq!(
            choose_entry(
                &single,
                FeedbackEvent::FirstSeen,
                0,
                Relation::Enemy,
                |_| true,
                Some("SOLTG1")
            )
            .unwrap()
            .video
            .as_deref(),
            Some("SOLTG1")
        );
    }

    #[test]
    fn neither_side_borrows_the_other_line() {
        let enemy_only = PersonalityDef {
            feedback: vec![entry_to(
                FeedbackEvent::StartGame,
                Some("SOLTG1"),
                FeedbackAudience::ENEMIES,
            )],
            ..PersonalityDef::default()
        };
        assert!(
            choose_entry(
                &enemy_only,
                FeedbackEvent::StartGame,
                7,
                Relation::Ally,
                |_| true,
                None,
            )
            .is_none()
        );
        let ally_only = PersonalityDef {
            feedback: vec![entry_to(
                FeedbackEvent::StartGame,
                Some("SOLGR1"),
                FeedbackAudience::ALLIES,
            )],
            ..PersonalityDef::default()
        };
        assert!(
            choose_entry(
                &ally_only,
                FeedbackEvent::StartGame,
                7,
                Relation::Enemy,
                |_| true,
                None,
            )
            .is_none()
        );

        let either = PersonalityDef {
            feedback: vec![entry(FeedbackEvent::StartGame, Some("ANYGR1"))],
            ..PersonalityDef::default()
        };
        for relation in [Relation::Ally, Relation::Enemy] {
            assert_eq!(
                choose_entry(
                    &either,
                    FeedbackEvent::StartGame,
                    7,
                    relation,
                    |_| true,
                    None
                )
                .unwrap()
                .video
                .as_deref(),
                Some("ANYGR1")
            );
        }
    }

    #[test]
    fn every_class_of_object_is_a_first_contact() {
        let local = InternedId::from_index(0);
        let enemy = InternedId::from_index(1);
        for category in [
            EntityCategory::Structure,
            EntityCategory::Unit,
            EntityCategory::Infantry,
            EntityCategory::Aircraft,
        ] {
            let spotted = contacts(
                std::iter::once(Sighting {
                    owner: enemy,
                    category,
                    rx: 4,
                    ry: 9,
                }),
                local,
                |rx, ry| (rx, ry) == (4, 9),
            );
            assert_eq!(
                spotted.into_iter().collect::<Vec<_>>(),
                vec![enemy],
                "{category:?} in sight is a meeting"
            );
        }
    }

    #[test]
    fn contact_needs_sight_and_a_foreign_owner() {
        let local = InternedId::from_index(0);
        let enemy = InternedId::from_index(1);
        let sighting = |owner, rx| Sighting {
            owner,
            category: EntityCategory::Structure,
            rx,
            ry: 0,
        };
        let spotted = contacts(
            [
                sighting(enemy, 5),
                sighting(local, 1),
            ]
            .into_iter(),
            local,
            |rx, _| rx == 1,
        );
        assert!(spotted.is_empty());

        let spotted = contacts(
            [sighting(enemy, 5), sighting(enemy, 1)].into_iter(),
            local,
            |rx, _| rx == 1,
        );
        assert_eq!(spotted.into_iter().collect::<Vec<_>>(), vec![enemy]);
    }

    #[test]
    fn the_moment_decides_who_may_speak() {
        let allies = [FeedbackEvent::StartGame, FeedbackEvent::InTrouble];
        let enemies = [FeedbackEvent::FirstSeen, FeedbackEvent::DefeatedLocalPlayer];
        let either = [FeedbackEvent::DefeatedByLocalPlayer, FeedbackEvent::Lost];
        for event in allies {
            assert!(
                speaks_to(event, Relation::Ally),
                "{event:?} is for a friend"
            );
            assert!(
                !speaks_to(event, Relation::Enemy),
                "{event:?} is not an enemy's"
            );
        }
        for event in enemies {
            assert!(
                speaks_to(event, Relation::Enemy),
                "{event:?} is for an opponent"
            );
            assert!(
                !speaks_to(event, Relation::Ally),
                "{event:?} is not a friend's"
            );
        }
        for event in either {
            assert!(
                speaks_to(event, Relation::Ally) && speaks_to(event, Relation::Enemy),
                "{event:?} is the defeated house's own line"
            );
        }

        assert_eq!(allies.len() + enemies.len() + either.len(), 6);
    }

    #[test]
    fn a_missing_clip_is_skipped_for_every_audience() {
        let definition = PersonalityDef {
            feedback: vec![entry_to(
                FeedbackEvent::FirstSeen,
                Some("AWATG1"),
                FeedbackAudience::ENEMIES,
            )],
            ..PersonalityDef::default()
        };
        assert!(
            choose_entry(
                &definition,
                FeedbackEvent::FirstSeen,
                0,
                Relation::Enemy,
                |_| false,
                None
            )
            .is_none()
        );
    }

    #[test]
    fn the_flagging_frame_settles_the_result_line() {
        let mut withheld = CommanderFeedback::default();
        assert!(
            withheld.withhold_verdict_line(false, true),
            "the kill holds it"
        );
        assert!(
            withheld.withhold_verdict_line(true, false),
            "unticked: still owed"
        );
        assert!(withheld.take_verdict_line());
        assert!(!withheld.take_verdict_line(), "said once");

        let mut said = CommanderFeedback::default();
        assert!(
            !said.withhold_verdict_line(false, false),
            "the kill says it"
        );
        assert!(
            !said.withhold_verdict_line(true, true),
            "ticked: nothing owed"
        );
        assert!(!said.take_verdict_line());
    }

    #[test]
    fn a_muted_pass_spends_its_moments_and_keeps_the_verdict() {
        let ally = InternedId::from_index(1);
        let enemy = InternedId::from_index(2);
        let mut feedback = CommanderFeedback {
            queue: VecDeque::from([ClipRequest {
                house: enemy,
                entry: entry(FeedbackEvent::FirstSeen, Some("AWAGR1")),
                relation: Relation::Enemy,
            }]),
            passes: 4,
            verdict_wait: Some(VerdictWait {
                since_ms: 0,
                start_passes: 3,
            }),
            verdict_held: true,
            ..CommanderFeedback::default()
        };
        assert!(feedback.withhold_verdict_line(false, true));
        feedback.mute(
            &[Observed {
                house: enemy,
                personality: 0,
                event: FeedbackEvent::DefeatedByLocalPlayer,
                seed: 0,
                relation: Relation::Enemy,
            }],
            &[Scan {
                house: ally,
                personality: 0,
                buildings_lost: 3,
                tick: 75,
                seed: 0,
                relation: Relation::Ally,
            }],
        );
        assert!(feedback.queue.is_empty(), "nothing is said");
        assert!(feedback.announced.contains(&enemy), "the defeat is spent");
        let lost = 3 - feedback.trouble[&ally].baseline;
        assert_eq!(trouble_loss(lost, 1), None, "and so are the losses");
        assert!(feedback.result_waits(), "the router still waits");
        assert!(feedback.take_verdict_line(), "and still owes the line");
    }
}
