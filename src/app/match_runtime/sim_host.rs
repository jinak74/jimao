use std::any::Any;
use std::sync::{Arc, Condvar, PoisonError};

use crate::app::presentation::frame::PresentationFrame;
use crate::app::sidebar_projection::SidebarTypes;
use crate::sim::command_queue::{FrameChecksumState, MultiplayerChecksumHistory};
use crate::sim::runtime::SimRuntime;
use crate::util::sync::Mutex;
use crate::util::time::{Duration, Instant};

pub(crate) type SimJobResult = Box<dyn Any + Send>;

pub(crate) type SimJob = Box<dyn FnOnce(&mut SimRuntime) -> SimJobResult + Send>;
type Returned = (SimRuntime, std::thread::Result<SimJobResult>);

pub(crate) type SimWake = Arc<dyn Fn() + Send + Sync>;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SimWrite {

    Command,

    Debug,

    Lifecycle,

    Tick,

    Network,

    Presentation,

    Rules,
}

#[derive(Default)]
pub(crate) struct SimHost {

    runtime: Option<SimRuntime>,

    dominator_ripples: crate::sim::world::RetainedDominatorRipples,

    lent: bool,

    job_result: Option<SimJobResult>,

    lent_jobs: u32,
    early_returns: u32,

    worker: Option<SimWorker>,

    ended: Option<Returned>,

    presentation: Option<Box<SimRuntime>>,

    spare: Option<crate::sim::world::Simulation>,

    snapshot_costs: std::cell::Cell<SnapshotCosts>,

    lend_cost: Option<Duration>,
    copy_cost: Duration,

    wake: Option<SimWake>,

    frame: std::cell::OnceCell<Box<PresentationFrame>>,

    sidebar_types: SidebarTypes,

    status_rows: bool,


    frame_checksums: FrameChecksumState,
}

impl SimHost {

    pub(crate) fn runtime(&self) -> Option<&SimRuntime> {
        if self.lent {
            return self.presentation.as_deref();
        }
        self.runtime.as_ref()
    }

    pub(crate) fn home_runtime(&self) -> Option<&SimRuntime> {
        self.runtime.as_ref()
    }

    pub(crate) fn reclaim_for_save(&mut self) {
        self.reclaim(true);
    }

    pub(crate) fn is_installed(&self) -> bool {
        self.lent || self.runtime.is_some()
    }

    pub(crate) fn is_lent(&self) -> bool {
        self.lent
    }

    pub(crate) fn thread_enabled(&self) -> bool {
        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        return sim_thread_available()
            && self.worker.as_ref().is_some_and(|worker| worker.running);
        #[cfg(not(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        )))]
        sim_thread_available()
    }

    pub(crate) fn pass_may_run(&mut self, wait: bool) -> bool {
        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        if let Some(worker) = &mut self.worker {
            worker.running |= worker.ready.load(std::sync::atomic::Ordering::Acquire);
        } else if self.is_installed()
            && sim_thread_available()
            && crate::web::sim_worker::available()
        {
            self.worker = Some(SimWorker::spawn());
        }
        self.job_ended() || (wait && !BROWSER_THREADS)
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn set_wake(&mut self, wake: SimWake) {
        self.wake = Some(wake);
    }

    #[cfg(not(target_arch = "wasm32"))]
    pub(crate) fn has_wake(&self) -> bool {
        self.wake.is_some()
    }

    fn job_ended(&mut self) -> bool {
        if !self.lent || self.ended.is_some() {
            return true;
        }
        let worker = self.worker.as_ref().expect("a lent runtime has a worker");
        self.ended = worker.returned.take();

        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        if self.ended.is_none() {
            crate::web::sim_worker::raise_worker_panic();
        }
        self.ended.is_some()
    }

    pub(crate) fn lend(&mut self, job: SimJob) -> bool {
        self.reclaim(true);
        if self.runtime.is_none() {
            return false;
        }
        self.lent_jobs += 1;
        if self.lent_jobs == EARLY_RETURN_REPORT_JOBS {
            self.report_early_returns();
        }

        let copy_started = Instant::now();
        self.capture_frame(true);
        self.copy_cost = copy_started.elapsed();
        let runtime = self.runtime.take().expect("installed runtime");
        self.worker
            .get_or_insert_with(SimWorker::spawn)
            .jobs
            .put(Some((runtime, job, self.wake.clone())));
        self.lent = true;
        true
    }

    fn report_early_returns(&mut self) {
        if self.lent_jobs > 0 {
            let costs = self.snapshot_costs.take();
            log::info!(
                "Simulation thread: {} of the last {} ticks were taken back early; \
                 frame capture {:.3} ms mean over {}, world copy {:.3} ms mean over {}",
                self.early_returns,
                self.lent_jobs,
                costs.capture_ms(),
                costs.captures,
                costs.copy_ms(),
                costs.copies,
            );
        }
        self.lent_jobs = 0;
        self.early_returns = 0;
    }

    fn reclaim(&mut self, early: bool) {
        if !self.lent {
            return;
        }
        self.lent = false;
        self.early_returns += u32::from(early);
        let wait_started = Instant::now();
        let (runtime, result) = match self.ended.take() {
            Some(returned) => returned,
            None => self
                .worker
                .as_ref()
                .expect("a lent runtime has a worker")
                .wait(),
        };
        let waited = wait_started.elapsed();
        self.runtime = Some(runtime);

        let drop_started = Instant::now();
        self.forget_frame();
        self.lend_cost = Some(self.copy_cost + waited + drop_started.elapsed());
        match result {
            Ok(result) => self.job_result = Some(result),
            Err(panic) => std::panic::resume_unwind(panic),
        }
    }

    pub(crate) fn take_job_result(&mut self) -> Option<SimJobResult> {
        self.reclaim(false);
        self.job_result.take()
    }

    pub(crate) fn take_departed_senders(&mut self) -> Vec<i8> {
        if !self.lent
            && !self
                .runtime()
                .is_some_and(|runtime| runtime.simulation.has_departed_senders())
        {
            return Vec::new();
        }
        self.write_sim(SimWrite::Network)
            .map(|runtime| runtime.simulation.take_departed_senders())
            .unwrap_or_default()
    }

    pub(crate) fn take_radar_terrain_marks(&mut self) -> Option<Vec<(u16, u16)>> {
        if !self.lent
            && !self
                .runtime()
                .is_some_and(SimRuntime::has_radar_terrain_dirty)
        {
            return None;
        }
        self.reclaim(true);
        self.runtime
            .as_mut()
            .map(SimRuntime::take_radar_terrain_dirty)
    }

    pub(crate) fn write_sim(&mut self, _route: SimWrite) -> Option<&mut SimRuntime> {
        self.reclaim(true);
        self.forget_frame();
        self.runtime.as_mut()
    }

    fn forget_frame(&mut self) {
        if let Some(frame) = self.frame.take() {
            frame.retire();
        }
        if let Some(copy) = self.presentation.take() {
            self.spare = Some(copy.simulation);
        }
    }

    pub(crate) fn ensure_frame(&mut self) {
        if !self.lent {
            self.capture_frame(cfg!(debug_assertions));
        }
    }

    fn capture_frame(&mut self, world: bool) {
        let _ = self.frame();
        if world
            && self.presentation.is_none()
            && let (Some(frame), Some(runtime)) = (self.frame.get(), self.runtime.as_mut())
        {

            frame.display_members(&runtime.simulation);
            let viewer = runtime.simulation.session().current_house();
            let reuse = self.spare.take();
            let started = Instant::now();
            self.presentation = Some(Box::new(runtime.presentation_copy(viewer, reuse)));
            let mut costs = self.snapshot_costs.get();
            costs.copy += started.elapsed();
            costs.copies += 1;
            self.snapshot_costs.set(costs);
        }
    }

    pub(crate) fn frame(&self) -> Option<&PresentationFrame> {
        if self.lent {
            return self.frame.get().map(Box::as_ref);
        }
        let runtime = self.runtime.as_ref()?;
        Some(self.frame.get_or_init(|| {
            let started = Instant::now();
            let frame = Box::new(PresentationFrame::capture(
                runtime,
                &self.sidebar_types,
                self.status_rows,
            ));
            let mut costs = self.snapshot_costs.get();
            costs.capture += started.elapsed();
            costs.captures += 1;
            self.snapshot_costs.set(costs);
            frame
        }))
    }

    pub(crate) fn ask_sidebar_types(&mut self, types: &SidebarTypes) {
        if self.sidebar_types.covers(types) {
            return;
        }
        self.sidebar_types = self.sidebar_types.union(types);
        if !self.lent {
            self.forget_frame();
        }
    }

    pub(crate) fn show_status_rows(&mut self, on: bool) {
        if self.status_rows == on {
            return;
        }
        self.status_rows = on;
        if !self.lent {
            self.forget_frame();
        }
    }

    pub(crate) fn lend_cost(&self) -> Option<Duration> {
        self.lend_cost
    }

    pub(crate) fn presentation(&self) -> Option<&SimRuntime> {
        self.presentation.as_deref().or(self.runtime.as_ref())
    }

    pub(crate) fn tick_parts(&mut self) -> Option<(&mut SimRuntime, &mut FrameChecksumState)> {
        self.reclaim(true);
        self.forget_frame();
        let runtime = self.runtime.as_mut()?;
        Some((runtime, &mut self.frame_checksums))
    }

    pub(crate) fn lend_parts(&mut self) -> Option<(&mut SimRuntime, &mut FrameChecksumState)> {
        self.reclaim(true);
        let runtime = self.runtime.as_mut()?;
        Some((runtime, &mut self.frame_checksums))
    }

    pub(crate) fn checksum_history(&self) -> &MultiplayerChecksumHistory {
        self.frame_checksums.checksum_history()
    }

    pub(crate) fn install(&mut self, mut runtime: Option<SimRuntime>) {
        drop(self.take_runtime());
        if let Some(incoming) = &mut runtime {
            self.dominator_ripples.resume_in(&mut incoming.simulation);
        }
        self.runtime = runtime;

        if self.thread_enabled()
            && let Some(runtime) = self.runtime.as_mut()
        {
            let viewer = runtime.simulation.session().current_house();
            self.spare = Some(runtime.presentation_copy(viewer, None).simulation);
        }
    }

    pub(crate) fn take_runtime(&mut self) -> Option<SimRuntime> {
        self.reclaim(true);
        self.report_early_returns();
        self.job_result = None;
        self.lend_cost = None;
        self.forget_frame();
        self.sidebar_types = SidebarTypes::default();
        self.spare = None;
        let mut runtime = self.runtime.take()?;
        self.dominator_ripples.take_from(&mut runtime.simulation);
        Some(runtime)
    }
}

pub(crate) fn home_answer<T: Clone>(
    host: &SimHost,
    kept: &std::cell::RefCell<T>,
    ask: impl FnOnce() -> T,
) -> T {
    if host.is_lent() {
        return kept.borrow().clone();
    }
    let answer = ask();
    *kept.borrow_mut() = answer.clone();
    answer
}

#[derive(Clone, Copy, Debug, Default)]
struct SnapshotCosts {
    capture: Duration,
    captures: u32,
    copy: Duration,
    copies: u32,
}

impl SnapshotCosts {
    fn capture_ms(self) -> f64 {
        self.capture.as_secs_f64() * 1000.0 / f64::from(self.captures.max(1))
    }

    fn copy_ms(self) -> f64 {
        self.copy.as_secs_f64() * 1000.0 / f64::from(self.copies.max(1))
    }
}

const BROWSER_THREADS: bool = cfg!(all(
    feature = "wasm-threads",
    target_arch = "wasm32",
    target_os = "unknown"
));

const EARLY_RETURN_REPORT_JOBS: u32 = 1024;

struct SimWorker {

    jobs: Arc<Handoff<Option<LentJob>>>,
    returned: Arc<Handoff<Returned>>,

    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    ready: Arc<std::sync::atomic::AtomicBool>,

    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    running: bool,
}

impl SimWorker {
    #[cfg(not(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    )))]
    fn spawn() -> Self {
        let (jobs, returned) = (Arc::new(Handoff::default()), Arc::new(Handoff::default()));
        let (job_queue, send_back) = (Arc::clone(&jobs), Arc::clone(&returned));
        std::thread::Builder::new()
            .name("simulation".into())

            .stack_size(crate::util::GAME_STACK_BYTES)
            .spawn(move || run_jobs(&job_queue, &send_back))
            .expect("start the simulation thread");
        Self { jobs, returned }
    }

    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    fn spawn() -> Self {
        let (jobs, returned) = (Arc::new(Handoff::default()), Arc::new(Handoff::default()));
        let (job_queue, send_back) = (Arc::clone(&jobs), Arc::clone(&returned));
        let ready = Arc::new(std::sync::atomic::AtomicBool::new(false));
        let started = Arc::clone(&ready);
        crate::web::sim_worker::spawn(Box::new(move || {
            started.store(true, std::sync::atomic::Ordering::Release);
            run_jobs(&job_queue, &send_back);
        }));
        Self {
            jobs,
            returned,
            ready,
            running: false,
        }
    }

    fn wait(&self) -> Returned {

        #[cfg(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        ))]
        loop {
            if let Some(returned) = self.returned.take() {
                return returned;
            }
            crate::web::sim_worker::raise_worker_panic();
            std::hint::spin_loop();
        }
        #[cfg(not(all(
            feature = "wasm-threads",
            target_arch = "wasm32",
            target_os = "unknown"
        )))]
        self.returned.wait()
    }
}

impl Drop for SimWorker {
    fn drop(&mut self) {
        self.jobs.put(None);
    }
}

type LentJob = (SimRuntime, SimJob, Option<SimWake>);

fn run_jobs(jobs: &Handoff<Option<LentJob>>, returned: &Handoff<Returned>) {
    while let Some((mut runtime, job, wake)) = jobs.wait() {
        let result = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| job(&mut runtime)));

        crate::app::diagnostics::thread_load::note_simulation_thread();
        returned.put((runtime, result));
        if let Some(wake) = wake {
            wake();
        }
    }
}

struct Handoff<T> {
    value: Mutex<Option<T>>,
    filled: Condvar,
}

impl<T> Default for Handoff<T> {
    fn default() -> Self {
        Self {
            value: Mutex::new(None),
            filled: Condvar::new(),
        }
    }
}

impl<T> Handoff<T> {
    fn put(&self, value: T) {
        *self.value.lock().unwrap_or_else(PoisonError::into_inner) = Some(value);
        self.filled.notify_one();
    }

    fn take(&self) -> Option<T> {
        self.value
            .lock()
            .unwrap_or_else(PoisonError::into_inner)
            .take()
    }

    fn wait(&self) -> T {
        let mut value = self.value.lock().unwrap_or_else(PoisonError::into_inner);
        loop {
            if let Some(value) = value.take() {
                return value;
            }
            value = self
                .filled
                .wait(value)
                .unwrap_or_else(PoisonError::into_inner);
        }
    }
}

fn sim_thread_available() -> bool {
    (!cfg!(all(feature = "wasm", target_arch = "wasm32")) || BROWSER_THREADS)
        && !cfg!(test)
        && browser_sim_thread() != Some("0")
}

fn browser_sim_thread() -> Option<&'static str> {
    #[cfg(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    ))]
    return Some(BROWSER_SIM_THREAD.get_or_init(|| "0".to_owned()).as_str());
    #[cfg(not(all(
        feature = "wasm-threads",
        target_arch = "wasm32",
        target_os = "unknown"
    )))]
    None
}

#[cfg(all(
    feature = "wasm-threads",
    target_arch = "wasm32",
    target_os = "unknown"
))]
static BROWSER_SIM_THREAD: std::sync::OnceLock<String> = std::sync::OnceLock::new();

#[cfg(all(
    feature = "wasm-threads",
    target_arch = "wasm32",
    target_os = "unknown"
))]
pub(crate) fn set_browser_sim_thread(value: &str) {
    let _ = BROWSER_SIM_THREAD.set(value.to_owned());
}

pub(crate) fn sim_thread_always() -> bool {
    sim_thread_available() && browser_sim_thread() == Some("always")
}

const _: () = {
    const fn assert_send<T: Send>() {}
    assert_send::<SimHost>();
};

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;
    use crate::sim::command_queue::{ChecksumMismatch, FrameInfo, FrameInfoCompareGate};
    use crate::sim::world::Simulation;

    fn strike_dominator(runtime: &mut SimRuntime, cell: (i16, i16)) {
        *runtime.simulation.psychic_dominator_mut_for_test() =
            crate::sim::superweapon::psychic_dominator::PsychicDominatorState::for_test(
                2, cell, None, None,
            );
        runtime.advance_frame_for_tooling(&[], 67).unwrap();
    }

    #[test]
    fn player_load_keeps_the_live_workers_dominator_ripples_at_their_current_ages() {
        use crate::sim::snapshot::GameSnapshot;
        let mut outgoing = SimRuntime::from_simulation(Simulation::new());
        strike_dominator(&mut outgoing, (3, 4));
        let bytes = GameSnapshot::save(&outgoing.simulation, 0, 0, "", 0);
        let saved = GameSnapshot::load(&bytes)
            .unwrap()
            .into_simulation_for_test();
        assert_eq!(saved.ion_blasts().count(), 0);
        let mut host = SimHost::default();
        host.install(Some(outgoing));
        assert!(host.lend(Box::new(|runtime| {
            strike_dominator(runtime, (5, 6));
            Box::new(())
        })));
        host.install(Some(SimRuntime::from_simulation(saved)));
        let world = &host.runtime().unwrap().simulation;
        assert_eq!(
            world.ion_blasts().collect::<Vec<_>>(),
            [([896, 1152, 0], 2), ([1408, 1664, 0], 1)]
        );
    }

    #[test]
    fn scenario_restart_keeps_dominator_ripples_through_an_empty_shell() {
        let mut outgoing = SimRuntime::from_simulation(Simulation::new());
        strike_dominator(&mut outgoing, (3, 4));
        let mut host = SimHost::default();
        host.install(Some(outgoing));
        drop(host.take_runtime());
        host.install(None);
        let mut incoming = SimRuntime::from_simulation(Simulation::new());
        strike_dominator(&mut incoming, (7, 8));
        host.install(Some(incoming));
        let live = host.write_sim(SimWrite::Tick).unwrap();
        live.advance_frame_for_tooling(&[], 67).unwrap();
        assert_eq!(
            live.simulation.ion_blasts().collect::<Vec<_>>(),
            [([896, 1152, 0], 2), ([1920, 2176, 0], 2)]
        );
    }

    #[cfg(not(target_arch = "wasm32"))]
    #[test]
    fn returning_to_skirmish_can_write_rules_while_the_old_frame_is_being_freed() {
        crate::sim::parallel::on_single_worker_for_test(|| {
            let mut host = SimHost::default();
            host.install(Some(SimRuntime::from_simulation(Simulation::new())));
            host.ensure_frame();

            host.write_sim(SimWrite::Lifecycle)
                .unwrap()
                .simulation
                .retire_scenario_started();
            let runtime = host.write_sim(SimWrite::Rules).unwrap();
            let _rules = &mut runtime.resources_mut().rules;
        });
    }

    #[test]
    fn a_lent_runtime_serves_reads_from_the_frame_until_a_write_takes_it_back() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        host.write_sim(SimWrite::Tick)
            .unwrap()
            .simulation
            .session_mut_for_test()
            .set_tick_for_test(7);

        assert!(host.lend(Box::new(|runtime| {
            runtime
                .simulation
                .session_mut_for_test()
                .set_tick_for_test(8);
            Box::new(41_u32)
        })));
        assert!(host.is_installed());

        assert_eq!(host.runtime().unwrap().simulation.session().tick(), 7);
        let live = host.write_sim(SimWrite::Command).unwrap();
        assert_eq!(live.simulation.session().tick(), 8);
        assert!(!host.is_lent());
        assert_eq!((host.lent_jobs, host.early_returns), (1, 1));

        assert_eq!(host.presentation().unwrap().simulation.session().tick(), 8);

        assert!(host.lend_cost().is_some());
        let result = host.take_job_result().unwrap();
        assert_eq!(*result.downcast::<u32>().unwrap(), 41);
        assert!(host.take_job_result().is_none());

        assert!(host.lend(Box::new(|_| Box::new(()))));
        assert!(host.take_job_result().is_some());
        assert_eq!((host.lent_jobs, host.early_returns), (2, 1));
    }

    #[test]
    fn the_world_copy_leaves_the_triggers_with_the_live_world() {
        let mut runtime = SimRuntime::from_simulation(Simulation::new());
        runtime
            .simulation
            .set_trigger_variable_for_test(true, 3, true);
        let copy = runtime.presentation_copy(None, None);
        let refused = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            copy.simulation.global_variables()
        }));
        assert_eq!(refused.is_err(), cfg!(debug_assertions));
        assert!(runtime.simulation.global_variables()[3]);
    }

    #[test]
    fn the_world_copy_holds_the_anims_the_live_world_keeps() {
        use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
        use crate::sim::{anim_class::AnimWorldCoord, components::AnimClassSpawnDescriptor};
        let rules_ini = IniFile::from_str("[Animations]\n0=FIRE\n");
        let art_ini = IniFile::from_str("[FIRE]\nEnd=20\n");
        let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
        rules.install_art_data(ArtRegistry::from_ini(&art_ini));
        rules.bind_anim_frame_count_for_test("FIRE", 20);
        let mut sim = Simulation::with_seed(31);
        let fire = sim.intern("FIRE");
        let coord = AnimWorldCoord {
            x: 16512,
            y: 16512,
            z: 0,
        };
        let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
        let anim = sim
            .spawn_anim_at_world(
                &rules,
                AnimClassSpawnDescriptor::new(fire, rx, ry, sub_x, sub_y, z),
                coord,
            )
            .unwrap();
        let mut runtime = SimRuntime::from_simulation(sim);
        let copy = runtime.presentation_copy(None, None);
        assert!(copy.simulation.anim(anim).is_some());
        assert!(runtime.simulation.anim(anim).is_some());
    }

    #[test]
    fn a_new_sidebar_type_drops_a_home_frame_and_waits_out_a_lent_one() {
        let mut sim = Simulation::new();
        let (a, b, c) = (sim.intern("A"), sim.intern("B"), sim.intern("C"));
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(sim)));
        let answered = |host: &SimHost| host.frame().unwrap().scene.ui.sidebar_types().clone();
        host.ask_sidebar_types(&SidebarTypes::of([a]));
        assert_eq!(answered(&host), SidebarTypes::of([a]));
        host.ask_sidebar_types(&SidebarTypes::of([b]));
        assert_eq!(answered(&host), SidebarTypes::of([a, b]));
        assert!(host.lend(Box::new(|_| Box::new(()))));
        host.ask_sidebar_types(&SidebarTypes::of([c]));
        assert_eq!(answered(&host), SidebarTypes::of([a, b]));
        assert!(host.take_job_result().is_some());
        assert_eq!(answered(&host), SidebarTypes::of([a, b, c]));
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert_eq!(answered(&host), SidebarTypes::default());
    }

    #[test]
    fn taking_nothing_keeps_the_captured_frame() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.frame().is_some());
        assert!(host.take_departed_senders().is_empty());
        assert!(host.take_radar_terrain_marks().is_none());
        assert!(host.frame().is_some());
        assert_eq!(host.snapshot_costs.get().captures, 1);

        host.write_sim(SimWrite::Debug)
            .unwrap()
            .simulation
            .mark_radar_terrain_dirty_for_test([(3, 4)]);
        assert_eq!(host.take_radar_terrain_marks(), Some(vec![(3, 4)]));
        assert!(host.take_radar_terrain_marks().is_none());
    }

    #[test]
    fn a_tick_lent_after_its_setup_publishes_the_frame_already_captured() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        host.write_sim(SimWrite::Debug)
            .unwrap()
            .simulation
            .mark_radar_terrain_dirty_for_test([(3, 4)]);
        assert!(host.frame().is_some());
        assert_eq!(host.take_radar_terrain_marks(), Some(vec![(3, 4)]));
        let (runtime, _) = host.lend_parts().unwrap();
        runtime
            .simulation
            .prepare_unit_voice_visits(Default::default());
        assert!(host.lend(Box::new(|_| Box::new(()))));
        assert_eq!(host.snapshot_costs.get().captures, 1);
        assert!(host.take_job_result().is_some());
    }

    #[test]
    fn saving_reclaims_the_authoritative_world_and_keeps_the_frame_result() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.lend(Box::new(|runtime| {
            runtime.simulation.session_mut_for_test().set_tick_for_test(1);
            Box::new(42_u8)
        })));
        assert!(host.home_runtime().is_none());

        host.reclaim_for_save();

        let live = &host.home_runtime().unwrap().simulation;
        assert_eq!(live.session().tick(), 1);
        assert!(!live.entities().contains(0));
        let result = host.take_job_result().unwrap().downcast::<u8>().unwrap();
        assert_eq!(*result, 42);
    }

    #[test]
    fn a_pass_finds_a_running_job_without_waiting_and_an_ended_one_waits_lent() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        host.write_sim(SimWrite::Tick)
            .unwrap()
            .simulation
            .session_mut_for_test()
            .set_tick_for_test(7);
        let (go, wait) = std::sync::mpsc::channel::<()>();
        assert!(host.lend(Box::new(move |runtime| {
            wait.recv().unwrap();
            runtime
                .simulation
                .session_mut_for_test()
                .set_tick_for_test(8);
            Box::new(41_u32)
        })));

        assert!(!host.job_ended());
        go.send(()).unwrap();
        while !host.job_ended() {
            std::thread::yield_now();
        }

        assert!(host.is_lent());
        assert_eq!(host.runtime().unwrap().simulation.session().tick(), 7);
        let result = host.take_job_result().unwrap();
        assert_eq!(*result.downcast::<u32>().unwrap(), 41);
        assert_eq!(host.runtime().unwrap().simulation.session().tick(), 8);
        assert_eq!((host.lent_jobs, host.early_returns), (1, 0));
    }

    #[test]
    fn a_pass_goes_on_only_once_the_job_ended_and_its_end_wakes_the_loop() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        let woken = Arc::new(std::sync::atomic::AtomicU32::new(0));
        let counter = Arc::clone(&woken);
        host.set_wake(Arc::new(move || {
            counter.fetch_add(1, std::sync::atomic::Ordering::SeqCst);
        }));
        let (go, wait) = std::sync::mpsc::channel::<()>();
        assert!(host.lend(Box::new(move |_| {
            wait.recv().unwrap();
            Box::new(())
        })));

        assert!(!host.pass_may_run(false));
        assert_eq!(woken.load(std::sync::atomic::Ordering::SeqCst), 0);
        go.send(()).unwrap();
        while woken.load(std::sync::atomic::Ordering::SeqCst) == 0 {
            std::thread::yield_now();
        }
        assert!(host.pass_may_run(false));
        assert!(host.take_job_result().is_some());
        assert_eq!((host.lent_jobs, host.early_returns), (1, 0));
    }

    #[test]
    fn a_new_scenario_drops_the_last_job_result_and_a_job_panic_reaches_the_caller() {
        let mut host = SimHost::default();
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.lend(Box::new(|_| Box::new(()))));
        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert!(host.take_job_result().is_none());

        assert!(host.lend(Box::new(|_| panic!("tick failed"))));
        let caught = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            host.take_job_result();
        }));
        assert!(caught.is_err());

        assert!(host.runtime().is_some());
        host.install(None);
        assert!(!host.lend(Box::new(|_| Box::new(()))));
    }

    #[test]
    fn frame_zero_resets_the_checksum_ring_and_installs_do_not() {
        let mut host = SimHost::default();
        assert_eq!(host.frame_checksums.compare_gate(), None);
        host.frame_checksums
            .record_frame_checksum(0x1_05, 0xdead_beef);
        assert_eq!(host.checksum_history().get(0x05), 0xdead_beef);
        assert_eq!(host.checksum_history().get(0x2_05), 0xdead_beef);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(0x1_05, 0))
        );

        host.install(Some(SimRuntime::from_simulation(Simulation::new())));
        assert_eq!(host.checksum_history().get(0x05), 0xdead_beef);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(0x1_05, 0))
        );

        host.frame_checksums.record_frame_checksum(0, 0x1234_5678);
        assert_eq!(host.checksum_history().get(0), 0);
        assert_eq!(host.checksum_history().get(0x05), 0);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(0, 256))
        );
        host.frame_checksums.record_frame_checksum(1, 0x1234_5678);
        assert_eq!(host.checksum_history().get(1), 0x1234_5678);
    }

    #[test]
    fn frame_info_comparison_starts_at_frame_256_and_reads_current_checksum() {
        let mut host = SimHost::default();
        host.frame_checksums.record_frame_checksum(0, 1);
        host.frame_checksums.record_frame_checksum(255, 0x1122_3344);
        let info = |frame, checksum| FrameInfo {
            house_id: 2,
            event_frame: frame,
            checksum,
            timing_word: 0,
            delay: 0,
        };
        assert_eq!(
            host.frame_checksums.compare_frame_info(info(255, 0), 255),
            Ok(false)
        );

        host.frame_checksums.record_frame_checksum(256, 0x5566_7788);
        assert_eq!(
            host.frame_checksums
                .compare_frame_info(info(256, 0x5566_7788), 256),
            Ok(true)
        );
        assert_eq!(
            host.frame_checksums
                .compare_frame_info(info(256, 0x99), 256),
            Err(ChecksumMismatch {
                house_id: 2,
                event_frame: 256,
                delay: 0,
                history_index: 0,
                local_checksum: 0x5566_7788,
                remote_checksum: 0x99,
            })
        );
    }

    #[test]
    fn first_nonzero_frame_opens_comparison_without_startup_grace() {
        let mut host = SimHost::default();
        host.frame_checksums.record_frame_checksum(73, 0x1234_5678);
        let info = FrameInfo {
            house_id: 1,
            event_frame: 73,
            checksum: 0x1234_5678,
            timing_word: 0,
            delay: 0,
        };
        assert_eq!(host.frame_checksums.compare_frame_info(info, 73), Ok(true));
    }

    #[test]
    fn nonzero_checksum_restart_uses_frame_plus_256_as_timer_period() {
        let mut host = SimHost::default();
        host.frame_checksums.record_frame_checksum(100, 0x1234_5678);
        host.frame_checksums.reset_frame_checksum_history(100);
        assert_eq!(host.checksum_history().get(100), 0);
        assert_eq!(
            host.frame_checksums.compare_gate(),
            Some(FrameInfoCompareGate::new(100, 356))
        );
        let info = |frame, checksum| FrameInfo {
            house_id: 1,
            event_frame: frame,
            checksum,
            timing_word: 0,
            delay: 0,
        };
        assert_eq!(
            host.frame_checksums.compare_frame_info(info(455, 1), 455),
            Ok(false)
        );
        host.frame_checksums.record_frame_checksum(456, 0x8765_4321);
        assert_eq!(
            host.frame_checksums
                .compare_frame_info(info(456, 0x8765_4321), 456),
            Ok(true)
        );
    }
}
