use crate::rules::rule_policy::{BootstrapRuleProfile, RulePolicy};
use crate::sim::campaign_carry_over::CampaignCarryOver;
use crate::sim::scenario_session::{ExecutionTopology, ScenarioGameMode};
use crate::sim::world::{Simulation, SimulationRngState};
use crate::skirmish_launch::{LaunchStartPosition, SKIRMISH_AI_SLOT_COUNT, SkirmishLaunchSession};

#[derive(Clone, Copy, Debug, Eq, PartialEq, Ord, PartialOrd, Hash)]
pub struct MatchCorrelationId(u64);

impl MatchCorrelationId {
    pub const fn get(self) -> u64 {
        self.0
    }
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum MatchSeedSource {
    WindowsGetTickCount,
    Controlled,
    NonWindowsDevelopmentFallback,

    AuthoritativeJol,

    SavedScenario,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub struct MatchSeed {
    pub value: u32,
    pub source: MatchSeedSource,

    pub seed_authority_certifying: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct AcceptedBattleSession {
    launch: SkirmishLaunchSession,
}

impl AcceptedBattleSession {
    pub fn launch_session(&self) -> &SkirmishLaunchSession {
        &self.launch
    }

    pub fn selected_map_file(&self) -> &str {
        self.launch
            .selected_map_file
            .as_deref()
            .expect("accepted sessions always own a selected map record")
    }
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum UnverifiedStartupReason {
    MissingMap,
    NonBattleMode,
    RandomLocalCountry,
    RandomAiCountry { index: usize },
    RandomLocalColor,
    RandomAiColor { index: usize },
    AutoLocalStart,
    AutoAiStart { index: usize },
    InvalidActiveAiCount { count: usize },
    IncompleteLedger,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum StartupSessionClassification {
    AcceptedExplicitFixedBattle(Box<AcceptedBattleSession>),
    UnverifiedLegacy(UnverifiedStartupReason),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedMatchStartup {
    pub correlation: MatchCorrelationId,
    pub seed: MatchSeed,
    pub session: AcceptedBattleSession,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct CampaignLaunchOptions {
    pub game_speed: i32,
    pub build_off_ally: bool,

    pub scenario_directory: Option<std::path::PathBuf>,
}

impl CampaignLaunchOptions {

    pub(crate) fn for_speed_control(enabled: bool, game_speed: i32) -> Option<Self> {
        enabled.then(|| Self {
            game_speed,
            build_off_ally: crate::sim::game_options::GameOptions::default().build_off_ally,
            scenario_directory: None,
        })
    }
}

fn prepare_campaign_scenario(
    scenario: &str,
    campaign: &crate::rules::campaigns::CampaignDefinition,
    launch_options: Option<&CampaignLaunchOptions>,
) -> Option<(String, Option<String>)> {

    let scenario = if scenario.is_empty() {
        campaign.scenario()
    } else {
        scenario
    };
    if !crate::map::source::is_logical_name(scenario) {
        log::warn!("Campaign scenario {scenario:?} is not a map name and is not opened");
        return None;
    }
    let logical_name = scenario.to_ascii_uppercase();
    let mut source = None;
    if let Some(dir) = launch_options.and_then(|options| options.scenario_directory.as_deref()) {
        match crate::assets::client_install::resolve_client_file(dir, scenario) {
            Ok(Some(path)) => source = Some(path.to_str()?.to_owned()),
            Ok(None) if !scenario.contains(['/', '\\']) => (),
            _ => {
                log::warn!(
                    "Campaign scenario {scenario:?} is missing or outside its launch directory"
                );
                return None;
            }
        }
    }
    let source = source.or_else(|| (logical_name != scenario).then(|| scenario.to_owned()));
    Some((logical_name, source))
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedCampaignStartup {
    campaign_index: usize,
    campaign: crate::rules::campaigns::CampaignDefinition,

    scenario: String,

    scenario_file: Option<String>,

    mission_counter: i32,
    difficulty: i32,
    launch_options: Option<CampaignLaunchOptions>,

    carry_over: Option<CampaignCarryOver>,

    play_action_movie: bool,
    pub seed: MatchSeed,
}

impl PreparedCampaignStartup {

    pub(crate) fn from_saved_scenario(
        campaigns: &crate::rules::campaigns::CampaignRegistry,
        simulation: &Simulation,
        source: &crate::map::source::LoadedMapSource,
        ra2_dir: Option<&std::path::Path>,
        launch_dir: Option<&std::path::Path>,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
    ) -> Option<Self> {
        let session = simulation.session();
        if session.game_mode_nonzero() {
            return None;
        }
        if !crate::map::source::is_logical_name(session.map_name()) {
            log::warn!(
                "Saved campaign map {:?} is not a map name; Restart and the next mission are off",
                session.map_name()
            );
            return None;
        }
        let campaign_index = usize::try_from(session.campaign_index()?).ok()?;
        let campaign = campaigns.get(campaign_index)?;
        let (scenario_file, scenario_directory) =
            source.restored_campaign_lookup(ra2_dir, launch_dir, assets, session.map_name())?;
        Some(Self {
            campaign_index,
            campaign: campaign.clone(),
            scenario: session.map_name().to_owned(),
            scenario_file: scenario_file.map(str::to_owned),
            mission_counter: session.campaign_mission_counter()?,
            difficulty: session.campaign_house_difficulties()?.0 as i32,

            launch_options: Some(CampaignLaunchOptions {
                game_speed: session.game_options().game_speed,
                build_off_ally: session.game_options().build_off_ally,
                scenario_directory: scenario_directory.map(std::path::Path::to_path_buf),
            }),
            carry_over: session.campaign_restart_carry_over(),
            play_action_movie: false,
            seed: MatchSeed {
                value: session.seed() as u32,
                source: MatchSeedSource::SavedScenario,
                seed_authority_certifying: false,
            },
        })
    }

    pub fn campaign_index(&self) -> usize {
        self.campaign_index
    }

    pub fn campaign(&self) -> &crate::rules::campaigns::CampaignDefinition {
        &self.campaign
    }

    pub fn scenario(&self) -> &str {
        &self.scenario
    }

    pub fn selected_map_file(&self) -> &str {
        self.scenario_file.as_deref().unwrap_or(&self.scenario)
    }

    pub(crate) fn scenario_directory(&self) -> Option<&std::path::Path> {
        self.launch_options.as_ref()?.scenario_directory.as_deref()
    }

    pub fn mission_counter(&self) -> i32 {
        self.mission_counter
    }

    pub fn difficulty(&self) -> i32 {
        self.difficulty
    }

    pub fn game_options(&self) -> Option<crate::sim::game_options::GameOptions> {
        self.launch_options
            .as_ref()
            .map(|options| crate::sim::game_options::GameOptions {
                game_speed: options.game_speed,
                build_off_ally: options.build_off_ally,
                ..Default::default()
            })
    }

    pub fn carry_over(&self) -> Option<&CampaignCarryOver> {
        self.carry_over.as_ref()
    }

    pub fn plays_action_movie(&self) -> bool {
        self.play_action_movie
    }

    pub fn restart(
        &self,
        difficulty: i32,
        game_speed: i32,
        clock: &mut impl MatchSeedClock,
    ) -> Self {
        Self {
            campaign_index: self.campaign_index,
            campaign: self.campaign.clone(),
            scenario: self.scenario.clone(),
            scenario_file: self.scenario_file.clone(),
            mission_counter: self.mission_counter,
            difficulty,
            launch_options: self
                .launch_options
                .as_ref()
                .map(|options| CampaignLaunchOptions {
                    game_speed,
                    ..options.clone()
                }),
            carry_over: Some(self.carry_over.unwrap_or(CampaignCarryOver::CLEARED)),
            play_action_movie: false,
            seed: read_match_seed(clock),
        }
    }

    pub fn next_mission(
        &self,
        scenario: String,
        mission_counter: i32,
        difficulty: i32,
        game_speed: i32,
        carry_over: CampaignCarryOver,
        clock: &mut impl MatchSeedClock,
    ) -> Option<Self> {
        let (scenario, scenario_file) =
            prepare_campaign_scenario(&scenario, &self.campaign, self.launch_options.as_ref())?;
        Some(Self {
            campaign_index: self.campaign_index,
            campaign: self.campaign.clone(),
            scenario_file,
            scenario,
            mission_counter,
            difficulty,
            launch_options: self
                .launch_options
                .as_ref()
                .map(|options| CampaignLaunchOptions {
                    game_speed,
                    ..options.clone()
                }),
            carry_over: Some(carry_over),
            play_action_movie: true,
            seed: read_match_seed(clock),
        })
    }
}

pub fn prepare_campaign_startup(
    campaigns: &crate::rules::campaigns::CampaignRegistry,
    name: &str,
    difficulty: i32,
    scenario: Option<&str>,
    launch_options: Option<CampaignLaunchOptions>,
    clock: &mut impl MatchSeedClock,
) -> Option<PreparedCampaignStartup> {
    let campaign_index = campaigns.find_index(name)?;
    prepare_campaign_startup_at_index(
        campaigns,
        campaign_index,
        difficulty,
        scenario,
        launch_options,
        clock,
    )
}

pub(crate) fn prepare_campaign_startup_at_index(
    campaigns: &crate::rules::campaigns::CampaignRegistry,
    campaign_index: usize,
    difficulty: i32,
    scenario: Option<&str>,
    launch_options: Option<CampaignLaunchOptions>,
    clock: &mut impl MatchSeedClock,
) -> Option<PreparedCampaignStartup> {
    let campaign = campaigns.get(campaign_index)?;

    if scenario.is_none_or(str::is_empty) && !campaign.enabled() {
        return None;
    }
    let (scenario, scenario_file) = prepare_campaign_scenario(
        scenario.unwrap_or_default(),
        campaign,
        launch_options.as_ref(),
    )?;
    Some(PreparedCampaignStartup {
        campaign_index,

        scenario_file,
        scenario,
        campaign: campaign.clone(),
        mission_counter: 1,
        difficulty,
        launch_options,
        carry_over: None,
        play_action_movie: true,
        seed: read_match_seed(clock),
    })
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum LoadingStartup {
    DirectJol(Box<PreparedDirectJolStartup>),

    Replay {
        launch: Box<crate::sim::scenario_bootstrap::MatchLaunchDescriptor>,
        seed: MatchSeed,
        game_mode: ScenarioGameMode,
        native_id_prefix: u32,
    },
    AuthoredCampaignReplay {
        start: Box<crate::sim::scenario_bootstrap::AuthoredCampaignStart>,
        logical_map: String,
        local_map: String,
        map_sha256: String,
        seed: MatchSeed,
        game_mode: ScenarioGameMode,
        game_speed: i32,
        native_id_prefix: u32,
    },
    Campaign(PreparedCampaignStartup),
    Accepted(PreparedMatchStartup),
    UnverifiedLegacy {
        session: SkirmishLaunchSession,
        seed: MatchSeed,
    },
    Generic {
        selected_map_file: String,
    },
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct PreparedDirectJolStartup {
    pub(crate) launch: crate::sim::scenario_bootstrap::MatchLaunchDescriptor,
    pub(crate) source: crate::map::source::LoadedMapSource,
    pub(crate) content: jimao_jol_protocol::Content,
    pub(crate) seed: MatchSeed,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, serde::Serialize, serde::Deserialize)]
pub(crate) struct MatchSpec {
    topology: ExecutionTopology,
    rules: RulePolicy,
}

impl MatchSpec {
    pub(crate) const fn topology(self) -> ExecutionTopology {
        self.topology
    }

    pub(crate) const fn rules(self) -> RulePolicy {
        self.rules
    }
}

impl LoadingStartup {
    pub(crate) fn authored_campaign(
        &self,
    ) -> Option<crate::sim::scenario_bootstrap::AuthoredCampaignLaunch<'_>> {
        let (start, local_source) = match self {
            Self::AuthoredCampaignReplay { start, .. } => (start.as_ref(), Some(0)),
            _ => return None,
        };
        Some(crate::sim::scenario_bootstrap::AuthoredCampaignLaunch {
            start,
            mode: self.session_mode(),
            local_source,
        })
    }

    pub(crate) fn authored_campaign_speed(&self) -> Option<i32> {
        match self {
            Self::AuthoredCampaignReplay { game_speed, .. } => Some(*game_speed),
            _ => None,
        }
    }

    pub(crate) fn is_replay(&self) -> bool {
        matches!(
            self,
            Self::Replay { .. } | Self::AuthoredCampaignReplay { .. }
        )
    }

    pub(crate) fn match_spec(&self) -> MatchSpec {
        let mut spec =
            self.match_spec_for_construction(self.session_mode().bootstrap_rule_profile());
        if let Self::Replay { launch, .. } = self
            && let Some(policy) = launch.rule_policy_override()
        {
            spec.rules = policy;
        }
        spec
    }

    pub(crate) fn match_spec_for_construction(&self, profile: BootstrapRuleProfile) -> MatchSpec {
        let class = self.launch_session().map(|launch| launch.mode.class);
        let mode = self.session_mode();
        if let Some(authored) = self.authored_campaign() {
            return MatchSpec {
                topology: mode.execution_topology(),
                rules: authored.start.rule_policy(),
            };
        }
        let rule_override = match self {
            Self::Replay { launch, .. } => launch.rule_policy_override(),
            Self::DirectJol(_)
            | Self::AuthoredCampaignReplay { .. }
            | Self::Campaign(_)
            | Self::Accepted(_)
            | Self::UnverifiedLegacy { .. }
            | Self::Generic { .. } => None,
        };
        MatchSpec {
            topology: mode.execution_topology(),
            rules: rule_override
                .map(|policy| policy.with_bootstrap(profile))
                .unwrap_or_else(|| mode.stock_rule_policy_for_bootstrap(profile, class)),
        }
    }

    pub(crate) fn match_seed(&self) -> Option<u32> {
        match self {
            Self::DirectJol(startup) => Some(startup.seed.value),
            Self::Replay { seed, .. }
            | Self::AuthoredCampaignReplay { seed, .. }
            | Self::UnverifiedLegacy { seed, .. } => Some(seed.value),
            Self::Campaign(startup) => Some(startup.seed.value),
            Self::Accepted(startup) => Some(startup.seed.value),
            Self::Generic { .. } => None,
        }
    }

    pub(crate) fn native_id_prefix(&self) -> Option<u32> {
        match self {
            Self::Replay {
                native_id_prefix, ..
            } => Some(*native_id_prefix),
            _ => None,
        }
    }

    pub(crate) fn physical_map_file(&self) -> &str {
        if let Self::AuthoredCampaignReplay { local_map, .. } = self {
            return local_map;
        }
        let source = match self {
            Self::DirectJol(startup) => Some(&startup.source),
            _ => None,
        };
        if let Some(crate::map::source::LoadedMapSource::Loose { path, .. }) = source
            && let Some(path) = path.to_str()
        {
            return path;
        }
        self.selected_map_file()
    }

    pub fn selected_map_file(&self) -> &str {
        match self {
            Self::Campaign(startup) => startup.selected_map_file(),
            Self::Accepted(startup) => startup.session.selected_map_file(),
            Self::DirectJol(startup) => startup
                .launch
                .session()
                .selected_map_file
                .as_deref()
                .expect("validated JOL map"),
            Self::Replay { launch, .. } => launch
                .session()
                .selected_map_file
                .as_deref()
                .expect("validated replay map"),
            Self::AuthoredCampaignReplay { logical_map, .. } => logical_map,
            Self::UnverifiedLegacy { session, .. } => {
                session.selected_map_file.as_deref().unwrap_or("auto")
            }
            Self::Generic { selected_map_file } => selected_map_file,
        }
    }

    pub(crate) fn ai_file(
        &self,
        assets: &crate::assets::asset_manager::AssetManager,
    ) -> crate::rules::retail_sources::AiFile {
        crate::rules::retail_sources::match_ai_file(
            assets,
            self.session_mode().is_network(),
            self.launch_session()
                .is_none_or(SkirmishLaunchSession::seats_computers),
        )
    }

    pub fn launch_session(&self) -> Option<&SkirmishLaunchSession> {
        match self {
            Self::Campaign(_) | Self::AuthoredCampaignReplay { .. } => None,
            Self::Accepted(startup) => Some(startup.session.launch_session()),
            Self::DirectJol(startup) => Some(startup.launch.session()),
            Self::Replay { launch, .. } => Some(launch.session()),
            Self::UnverifiedLegacy { session, .. } => Some(session),
            Self::Generic { .. } => None,
        }
    }

    pub fn accepted(&self) -> Option<&PreparedMatchStartup> {
        match self {
            Self::Accepted(startup) => Some(startup),
            Self::DirectJol(_)
            | Self::Campaign(_)
            | Self::Replay { .. }
            | Self::AuthoredCampaignReplay { .. }
            | Self::UnverifiedLegacy { .. }
            | Self::Generic { .. } => None,
        }
    }

    pub fn campaign(&self) -> Option<&PreparedCampaignStartup> {
        match self {
            Self::Campaign(startup) => Some(startup),
            _ => None,
        }
    }

    pub(crate) fn session_mode(&self) -> crate::app::match_runtime::session::SessionMode {
        use crate::app::match_runtime::session::SessionMode;
        match self {
            Self::DirectJol(_) => SessionMode::Jol,
            Self::Replay { game_mode, .. } | Self::AuthoredCampaignReplay { game_mode, .. } => {
                *game_mode
            }
            Self::Campaign(_) => SessionMode::Campaign,
            Self::Accepted(_) | Self::UnverifiedLegacy { .. } | Self::Generic { .. } => {
                SessionMode::Skirmish
            }
        }
    }

    #[cfg(test)]
    pub fn seed_or_else(&self, unverified_fallback: impl FnOnce() -> u32) -> u32 {
        match self {
            Self::DirectJol(startup) => startup.seed.value,
            Self::Campaign(startup) => startup.seed.value,
            Self::Accepted(startup) => startup.seed.value,
            Self::Replay { seed, .. } => seed.value,
            Self::AuthoredCampaignReplay { seed, .. } => seed.value,
            Self::UnverifiedLegacy { seed, .. } => seed.value,
            Self::Generic { .. } => unverified_fallback(),
        }
    }
}

pub fn classify_startup_session(session: &SkirmishLaunchSession) -> StartupSessionClassification {
    let Some(selected_map) = session.selected_map_file.as_deref() else {
        return StartupSessionClassification::UnverifiedLegacy(UnverifiedStartupReason::MissingMap);
    };
    let trimmed_map = selected_map.trim();
    if trimmed_map.is_empty()
        || trimmed_map.len() != selected_map.len()
        || trimmed_map.eq_ignore_ascii_case("auto")
    {
        return StartupSessionClassification::UnverifiedLegacy(UnverifiedStartupReason::MissingMap);
    }

    let mode = &session.mode;
    let is_stock_battle =
        mode.id == crate::skirmish_launch::BATTLE_MODE_ID && mode.matching_stock().is_some();
    if !is_stock_battle {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::NonBattleMode,
        );
    }
    if session.opponents.len() > SKIRMISH_AI_SLOT_COUNT {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::InvalidActiveAiCount {
                count: session.opponents.len(),
            },
        );
    }
    if session.humans.len() != 1
        || session.local_player_index != 0
        || session.humans[0].is_observer()
    {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::IncompleteLedger,
        );
    }
    if session.local_player().name.is_empty() {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::IncompleteLedger,
        );
    }
    if session.local_slot().country_random {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::RandomLocalCountry,
        );
    }
    if session.local_slot().color_random {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::RandomLocalColor,
        );
    }
    if matches!(
        session.local_slot().start_position,
        LaunchStartPosition::Auto
    ) {
        return StartupSessionClassification::UnverifiedLegacy(
            UnverifiedStartupReason::AutoLocalStart,
        );
    }
    for (index, slot) in session.opponents.iter().enumerate() {
        if slot.country_random {
            return StartupSessionClassification::UnverifiedLegacy(
                UnverifiedStartupReason::RandomAiCountry { index },
            );
        }
        if slot.color_random {
            return StartupSessionClassification::UnverifiedLegacy(
                UnverifiedStartupReason::RandomAiColor { index },
            );
        }
        if matches!(slot.start_position, LaunchStartPosition::Auto) {
            return StartupSessionClassification::UnverifiedLegacy(
                UnverifiedStartupReason::AutoAiStart { index },
            );
        }
    }

    StartupSessionClassification::AcceptedExplicitFixedBattle(Box::new(AcceptedBattleSession {
        launch: session.clone(),
    }))
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum MatchCorrelationError {
    #[error("match correlation space is exhausted")]
    Exhausted,
}

pub fn allocate_match_correlation(
    next: &mut u64,
) -> Result<MatchCorrelationId, MatchCorrelationError> {
    if *next == 0 || *next == u64::MAX {
        return Err(MatchCorrelationError::Exhausted);
    }
    let correlation = MatchCorrelationId(*next);
    *next += 1;
    Ok(correlation)
}

pub trait MatchSeedClock {
    fn low_u32(&mut self) -> u32;
    fn source(&self) -> MatchSeedSource;
    fn seed_authority_certifying(&self) -> bool;
}

#[derive(Default)]
pub struct OrdinaryMatchSeedClock;

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetTickCount() -> u32;
}

impl MatchSeedClock for OrdinaryMatchSeedClock {
    fn low_u32(&mut self) -> u32 {
        #[cfg(windows)]
        {

            unsafe { GetTickCount() }
        }
        #[cfg(not(windows))]
        {
            use crate::util::time::{SystemTime, UNIX_EPOCH};
            let now = SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default();
            now.subsec_nanos() ^ (now.as_secs() as u32).rotate_left(16)
        }
    }

    fn source(&self) -> MatchSeedSource {
        #[cfg(windows)]
        {
            MatchSeedSource::WindowsGetTickCount
        }
        #[cfg(not(windows))]
        {
            MatchSeedSource::NonWindowsDevelopmentFallback
        }
    }

    fn seed_authority_certifying(&self) -> bool {
        cfg!(windows)
    }
}

pub fn prepare_match_startup(
    correlation: MatchCorrelationId,
    session: AcceptedBattleSession,
    clock: &mut impl MatchSeedClock,
) -> PreparedMatchStartup {
    PreparedMatchStartup {
        correlation,
        seed: read_match_seed(clock),
        session,
    }
}

pub fn read_match_seed(clock: &mut impl MatchSeedClock) -> MatchSeed {
    MatchSeed {
        value: clock.low_u32(),
        source: clock.source(),
        seed_authority_certifying: clock.seed_authority_certifying(),
    }
}

pub struct RustL0Observation<'a> {
    pub startup: &'a PreparedMatchStartup,
    pub simulation: &'a Simulation,
    pub active_correlation: MatchCorrelationId,
    pub prior_receipt: Option<&'a RustL0Receipt>,
    pub screen_is_loading: bool,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub struct RustL0Receipt {
    pub correlation: MatchCorrelationId,
    pub seed: u32,
    pub seed_source: MatchSeedSource,
    pub seed_authority_certifying: bool,
    pub session: AcceptedBattleSession,
    pub tick: u64,
    pub total_sim_ms: u64,
    pub binary_frame: u32,
    pub rngs: SimulationRngState,
}

#[derive(Clone, Copy, Debug, Eq, PartialEq, thiserror::Error)]
pub enum RustL0Error {
    #[error("a Rust L0 receipt already exists")]
    DuplicateReceipt,
    #[error("loaded startup correlation does not match the active attempt")]
    CorrelationMismatch,
    #[error("installed simulation seed does not match the prepared startup")]
    SeedMismatch,
    #[error("simulation tick is not zero")]
    NonzeroTick,
    #[error("simulation elapsed time is not zero")]
    NonzeroSimulationTime,
    #[error("simulation binary frame is not zero")]
    NonzeroBinaryFrame,
    #[error("the acknowledgement was not observed on the Loading screen")]
    ScreenNotLoading,
}

impl RustL0Observation<'_> {
    pub fn acknowledge(&self) -> Result<RustL0Receipt, RustL0Error> {
        if self.prior_receipt.is_some() {
            return Err(RustL0Error::DuplicateReceipt);
        }
        if self.startup.correlation != self.active_correlation {
            return Err(RustL0Error::CorrelationMismatch);
        }
        if self.simulation.session().seed() != u64::from(self.startup.seed.value) {
            return Err(RustL0Error::SeedMismatch);
        }
        if self.simulation.session().tick() != 0 {
            return Err(RustL0Error::NonzeroTick);
        }
        if self.simulation.session().total_sim_ms() != 0 {
            return Err(RustL0Error::NonzeroSimulationTime);
        }
        if self.simulation.session().binary_frame() != 0 {
            return Err(RustL0Error::NonzeroBinaryFrame);
        }
        if !self.screen_is_loading {
            return Err(RustL0Error::ScreenNotLoading);
        }

        Ok(RustL0Receipt {
            correlation: self.startup.correlation,
            seed: self.startup.seed.value,
            seed_source: self.startup.seed.source,
            seed_authority_certifying: self.startup.seed.seed_authority_certifying,
            session: self.startup.session.clone(),
            tick: self.simulation.session().tick(),
            total_sim_ms: self.simulation.session().total_sim_ms(),
            binary_frame: self.simulation.session().binary_frame(),
            rngs: self.simulation.rng_state(),
        })
    }
}

pub fn accepted_tick_is_admitted(
    startup: Option<&PreparedMatchStartup>,
    receipt: Option<&RustL0Receipt>,
) -> bool {
    let Some(startup) = startup else {
        return true;
    };
    receipt.is_some_and(|receipt| {
        receipt.correlation == startup.correlation
            && receipt.seed == startup.seed.value
            && receipt.seed_source == startup.seed.source
            && receipt.seed_authority_certifying == startup.seed.seed_authority_certifying
            && receipt.session == startup.session
            && receipt.tick == 0
            && receipt.total_sim_ms == 0
            && receipt.binary_frame == 0
    })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::skirmish_launch::{
        AiDifficulty, LaunchCountry, LaunchTeam, SkirmishAiSlot, SkirmishLaunchMode,
        SkirmishLaunchOptions, SkirmishLocalSlot,
    };

    fn explicit_session() -> SkirmishLaunchSession {
        SkirmishLaunchSession::from_rows(
            SkirmishLaunchMode {
                class: crate::skirmish_modes::MpModeClass::Battle,
                id: 1,
                ui_name_key: "GUI:Battle".into(),
                tooltip_key: "STT:ModeBattle".into(),
                override_file: "MPBattleMD.ini".into(),
                map_filter: "standard".into(),
                random_maps_allowed: true,
                allies_allowed: true,
                must_ally: false,
            },
            Some("DeepFrze.map".into()),
            vec![crate::skirmish_launch::SkirmishHumanSlot {
                raw_slot_index: Some(0),
                name: "Player".into(),
                slot: SkirmishLocalSlot {
                    country: LaunchCountry::America,
                    country_random: false,
                    color_index: 0,
                    color_random: false,
                    start_position: LaunchStartPosition::Position(0),
                    team: LaunchTeam::None,
                },
                role: crate::skirmish_launch::LaunchHumanRole::from_observer(false),
            }],
            0,
            vec![SkirmishAiSlot {
                raw_slot_index: 1,
                country: LaunchCountry::Russia,
                country_random: false,
                color_index: 1,
                color_random: false,
                start_position: LaunchStartPosition::Position(1),
                team: LaunchTeam::None,
                difficulty: AiDifficulty::Easy,
            }],
            SkirmishLaunchOptions::default(),
        )
    }

    fn accepted_session() -> AcceptedBattleSession {
        match classify_startup_session(&explicit_session()) {
            StartupSessionClassification::AcceptedExplicitFixedBattle(session) => *session,
            other => panic!("explicit fixture was not accepted: {other:?}"),
        }
    }

    struct CountingClock {
        value: u32,
        reads: usize,
    }

    impl MatchSeedClock for CountingClock {
        fn low_u32(&mut self) -> u32 {
            self.reads += 1;
            self.value
        }

        fn source(&self) -> MatchSeedSource {
            MatchSeedSource::Controlled
        }

        fn seed_authority_certifying(&self) -> bool {
            true
        }
    }

    fn prepared(seed: u32) -> PreparedMatchStartup {
        let mut next = 1;
        let correlation = allocate_match_correlation(&mut next).unwrap();
        let mut clock = CountingClock {
            value: seed,
            reads: 0,
        };
        prepare_match_startup(correlation, accepted_session(), &mut clock)
    }

    #[test]
    fn stock_startups_project_rules_independently_of_live_transport() {
        use crate::app::match_runtime::session::SessionMode;

        let offline_startup = LoadingStartup::Accepted(prepared(73));
        assert_eq!(
            offline_startup.session_mode(),
            SessionMode::from_game_mode(5)
        );
        assert!(crate::app::mod_additions::reach(&offline_startup));
        let offline = offline_startup.match_spec();
        assert_eq!(offline.topology(), ExecutionTopology::LocalOffline);
        assert_eq!(offline.rules(), RulePolicy::stock_multiplayer());

        let mut session = explicit_session();
        let replay = |session: &SkirmishLaunchSession, game_mode| LoadingStartup::Replay {
            launch: Box::new(
                crate::sim::scenario_bootstrap::MatchLaunchDescriptor::from_resolved(
                    session.clone(),
                )
                .unwrap(),
            ),
            seed: MatchSeed {
                value: 73,
                source: MatchSeedSource::SavedScenario,
                seed_authority_certifying: false,
            },
            game_mode,
            native_id_prefix: 0,
        };
        let jol_replay = replay(&session, SessionMode::Jol);
        assert_eq!(
            jol_replay.match_spec().topology(),
            ExecutionTopology::LockstepNetwork
        );
        assert_eq!(
            jol_replay.match_spec().rules(),
            offline.rules().with_allows_ownerless_terrain_logic(false)
        );

        let mode_zero_replay = replay(&session, SessionMode::Campaign);
        assert_eq!(
            mode_zero_replay.match_spec().rules(),
            RulePolicy::stock_campaign()
        );
        assert_eq!(
            mode_zero_replay.match_spec_for_construction(BootstrapRuleProfile::Multiplayer),
            offline,
            "the recorded mode zero does not turn an authored skirmish map into a campaign"
        );

        session.mode = SkirmishLaunchMode::stock(3).unwrap();
        let network = replay(&session, SessionMode::Lan);
        let co_op = network.match_spec();
        assert_eq!(co_op.topology(), ExecutionTopology::LockstepNetwork);
        assert_eq!(co_op.rules().bootstrap(), BootstrapRuleProfile::Multiplayer);
        assert!(co_op.rules().shared_allied_victory());
        assert!(co_op.rules().skips_network_score_dialog());
        assert_eq!(
            co_op.rules(),
            co_op.rules().with_ares_psychic_reveal_exclusions(false)
        );
        assert!(!crate::app::mod_additions::reach(&network));

        let spec = serde_json::to_value(co_op).unwrap();
        assert_eq!(spec.as_object().unwrap().len(), 2);
        assert_eq!(serde_json::from_value::<MatchSpec>(spec).unwrap(), co_op);
    }

    #[test]
    fn saved_campaign_keeps_later_map_identity_for_restart_and_victory() {
        let (campaigns, restored) = restored_campaign("SOV03UMD.MAP");
        let source = crate::map::source::LoadedMapSource::Mix {
            logical_name: "SOV03UMD.MAP".into(),
            source_archive: "mapsmd03.mix".into(),
            entry_id: 0,
            payload_len: 0,
            source_sha256: String::new(),
        };
        let saved = PreparedCampaignStartup::from_saved_scenario(
            &campaigns, &restored, &source, None, None, None,
        )
        .expect("a later map keeps its saved catalog index");
        assert_eq!(saved.campaign_index(), 1);
        assert_eq!(saved.campaign().id(), "SOV1");
        assert_eq!(saved.scenario(), "SOV03UMD.MAP");
        assert_eq!(saved.mission_counter(), 3);
        let mut admission = crate::app::match_runtime::startup::MatchStartup::default();
        admission.acknowledge_saved_load(Some(saved));
        assert!(admission.restored());
        assert!(admission.admits_exact_step());
        assert!(admission.receipt().is_none());
        assert!(
            !admission.campaign_installed(),
            "no fresh-load receipt is fabricated"
        );
        let saved = admission.installed_campaign().unwrap();
        let mut clock = CountingClock {
            value: 88,
            reads: 0,
        };
        let retry = saved.restart(2, 1, &mut clock);
        assert_eq!(retry.campaign_index(), 1);
        assert_eq!(retry.scenario(), "SOV03UMD.MAP");
        assert_eq!(retry.mission_counter(), 3);
        assert_eq!(retry.carry_over(), Some(&CampaignCarryOver::CLEARED));
        assert!(!retry.plays_action_movie());
        let next = saved
            .next_mission(
                "SOV04UMD.MAP".into(),
                4,
                2,
                1,
                restored.save_campaign_carry_over(),
                &mut clock,
            )
            .unwrap();
        assert_eq!(next.campaign_index(), 1);
        assert_eq!(next.scenario(), "SOV04UMD.MAP");
        assert_eq!(next.mission_counter(), 4);
        assert!(next.plays_action_movie());
        assert_eq!(clock.reads, 2, "only the two fresh starts sample a seed");
    }

    fn restored_campaign(
        map_name: &str,
    ) -> (crate::rules::campaigns::CampaignRegistry, Simulation) {
        use crate::sim::scenario_session::ScenarioDescriptor;
        use crate::sim::snapshot::GameSnapshot;

        let mut campaigns = crate::rules::campaigns::CampaignRegistry::default();
        campaigns.apply_ini(
            &crate::rules::ini_parser::IniFile::from_str(
                "[Battles]\n0=ALL1\n1=SOV1\n[ALL1]\nCD=2\nScenario=ALL01UMD.MAP\n[SOV1]\nCD=2\nScenario=SOV01UMD.MAP\n",
            ),
            &crate::rules::movies::MovieRegistry::default(),
        );
        let mut sim = Simulation::from_descriptor(&ScenarioDescriptor {
            map_name: map_name.into(),
            seed: 71,
            ..Default::default()
        });
        sim.session_mut_for_test()
            .initialize_campaign_for_test(1, 3, CampaignCarryOver::CLEARED);
        let bytes = GameSnapshot::save(&sim, 0, 0, "SOV03UMD.MAP", 0);
        let restored = GameSnapshot::load(&bytes)
            .unwrap()
            .into_simulation_for_test();
        (campaigns, restored)
    }

    #[test]
    fn a_saved_campaign_names_no_file_outside_the_map_folders() {
        use crate::map::source::test_support::TestDirectory;
        use std::path::Path;
        let loose = |path: &Path| crate::map::source::LoadedMapSource::Loose {
            path: path.to_path_buf(),
            payload_len: 0,
            source_sha256: String::new(),
            cache_lease: Default::default(),
        };
        let folder = |label: &str| {
            let folder = TestDirectory::new(label);
            std::fs::create_dir(folder.path().join("Maps")).unwrap();
            folder.write("Maps/sov03umd.map", b"[Map]");
            folder
        };
        let map = |folder: &TestDirectory| folder.path().join("Maps").join("sov03umd.map");
        let (game, client, elsewhere) = (
            folder("saved-campaign-game"),
            folder("saved-campaign-client"),
            folder("saved-campaign-elsewhere"),
        );
        let (campaigns, restored) = restored_campaign("SOV03UMD.MAP");
        let saved = |path: &Path| {
            PreparedCampaignStartup::from_saved_scenario(
                &campaigns,
                &restored,
                &loose(path),
                Some(game.path()),
                Some(client.path()),
                None,
            )
            .unwrap()
        };

        for (inside, next_from) in [
            (map(&game), game.path().join("Maps")),
            (map(&client), client.path().to_path_buf()),
        ] {
            let startup = saved(&inside);
            assert_eq!(startup.selected_map_file(), inside.to_str().unwrap());
            assert_eq!(startup.scenario_directory(), Some(next_from.as_path()));
        }

        let through_parent = game
            .path()
            .join("..")
            .join(elsewhere.path().file_name().unwrap())
            .join("Maps")
            .join("sov03umd.map");
        assert!(through_parent.is_file());
        for outside in [map(&elsewhere), through_parent] {
            let startup = saved(&outside);
            assert_eq!(startup.selected_map_file(), "sov03umd.map", "{outside:?}");
            assert_eq!(startup.scenario_directory(), None, "{outside:?}");
        }
        let share = saved(Path::new(r"\\host\share\sov03umd.map"));
        assert!(crate::map::source::is_logical_name(
            share.selected_map_file()
        ));
        assert_eq!(share.scenario_directory(), None);

        let startup = saved(&map(&game));
        let mut clock = CountingClock { value: 1, reads: 0 };
        for name in [
            r"\\host\share\NEXT.MAP",
            "../NEXT.MAP",
            "/dev/zero",
            "COM1.MAP",
        ] {
            let next =
                startup.next_mission(name.into(), 4, 2, 1, CampaignCarryOver::CLEARED, &mut clock);
            assert!(next.is_none(), "{name}");
        }
        assert_eq!(clock.reads, 0, "a refused name reads no seed");
        let (campaigns, restored) = restored_campaign("../SOV03UMD.MAP");
        assert!(
            PreparedCampaignStartup::from_saved_scenario(
                &campaigns,
                &restored,
                &loose(&map(&game)),
                Some(game.path()),
                None,
                None,
            )
            .is_none()
        );
    }

    #[test]
    fn saved_loose_campaign_restarts_from_the_current_install() {
        let (campaigns, sim) = restored_campaign("SOV03UMD.MAP");
        let mut clock = CountingClock {
            value: 12,
            reads: 0,
        };
        let install =
            crate::map::source::test_support::TestDirectory::new("saved-campaign-install");
        let mut restart = |path| {
            let source = crate::map::source::LoadedMapSource::Loose {
                path,
                cache_lease: Default::default(),
                payload_len: 12,
                source_sha256: "saved-digest".into(),
            };
            PreparedCampaignStartup::from_saved_scenario(
                &campaigns,
                &sim,
                &source,
                Some(install.path()),
                None,
                None,
            )
            .unwrap()
            .restart(1, 1, &mut clock)
        };

        install.write("Physical.map", b"[Map]");
        let original = install.path().join("Physical.map");
        assert_eq!(
            restart(original.clone()).selected_map_file(),
            original.to_str().unwrap()
        );
        let moved = install.path().join("moved");
        std::fs::create_dir(&moved).unwrap();
        std::fs::rename(&original, moved.join("Physical.map")).unwrap();
        let retry = restart(original);
        assert!(moved.join(retry.selected_map_file()).is_file());
        assert_eq!(retry.selected_map_file(), "Physical.map");

        #[cfg(unix)]
        {
            use std::os::unix::ffi::OsStrExt;
            let path = std::ffi::OsStr::from_bytes(b"/game/\xff/Mission.map");
            assert_eq!(restart(path.into()).selected_map_file(), "Mission.map");
            assert_eq!(
                restart(r"C:\other\Physical.map".into()).selected_map_file(),
                "SOV03UMD.MAP"
            );
        }
    }

    #[test]
    fn speed_control_campaign_preserves_uncapped_speed_through_start_and_restart() {
        use crate::app::frontend::startup_options::consume_retail_switches;
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[Battles]\n0=ALL1\n[ALL1]\nCD=2\nScenario=ALL01UMD.MAP\n",
        );
        let mut campaigns = crate::rules::campaigns::CampaignRegistry::default();
        campaigns.apply_ini(&ini, &crate::rules::movies::MovieRegistry::default());
        let (ordinary, _) = consume_retail_switches(Vec::new());
        assert!(
            CampaignLaunchOptions::for_speed_control(ordinary.campaign_speed_control, 0).is_none()
        );
        let (enabled, rest) = consume_retail_switches(vec!["-speedcontrol".into()]);
        assert!(rest.is_empty());
        let mut clock = CountingClock {
            value: 731,
            reads: 0,
        };
        let startup = prepare_campaign_startup(
            &campaigns,
            "ALL1",
            1,
            None,
            CampaignLaunchOptions::for_speed_control(enabled.campaign_speed_control, 0),
            &mut clock,
        )
        .unwrap();
        let options = startup.game_options().unwrap();
        assert_eq!(options.game_speed, 0);
        assert_eq!(
            options.build_off_ally,
            crate::sim::game_options::GameOptions::default().build_off_ally
        );
        let restart = startup.restart(1, 4, &mut clock);
        assert_eq!(restart.game_options().unwrap().game_speed, 4);
        assert_eq!(restart.scenario(), startup.scenario());
        assert_eq!(restart.campaign_index(), startup.campaign_index());
        let campaign = LoadingStartup::Campaign(startup).match_spec();
        assert_eq!(campaign.topology(), ExecutionTopology::LocalOffline);
        assert_eq!(
            campaign.rules().bootstrap(),
            crate::rules::rule_policy::BootstrapRuleProfile::Campaign
        );
        assert!(!campaign.rules().shared_allied_victory());
    }

    #[test]
    fn cncnet_campaign_enters_a_selected_mission_and_keeps_continuation_identity() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[Battles]\n0=ALL1\n[ALL1]\nCD=2\nScenario=ALL01UMD.MAP\n",
        );
        let mut campaigns = crate::rules::campaigns::CampaignRegistry::default();
        campaigns.apply_ini(&ini, &crate::rules::movies::MovieRegistry::default());
        let mut clock = CountingClock {
            value: 731,
            reads: 0,
        };
        let startup = prepare_campaign_startup(
            &campaigns,
            "ALL1",
            2,
            Some("ALL04uMd.map"),
            Some(CampaignLaunchOptions {
                game_speed: 2,
                build_off_ally: false,
                scenario_directory: None,
            }),
            &mut clock,
        )
        .expect("campaign admission");
        assert_eq!(startup.scenario(), "ALL04UMD.MAP");
        assert_eq!(startup.selected_map_file(), "ALL04uMd.map");
        assert_eq!(startup.campaign().scenario(), "ALL01UMD.MAP");
        assert_eq!(startup.campaign().id(), "ALL1");
        assert_eq!(startup.campaign().cd(), 2);
        assert_eq!(startup.difficulty(), 2);
        assert_eq!(startup.game_options().unwrap().game_speed, 2);
        assert!(!startup.game_options().unwrap().build_off_ally);
        assert_eq!(startup.seed.value, 731);
        assert_eq!(clock.reads, 1);
        let next = startup
            .next_mission(
                "ALL05uMd.map".into(),
                2,
                2,
                4,
                CampaignCarryOver::CLEARED,
                &mut clock,
            )
            .unwrap();
        assert_eq!(next.campaign_index(), startup.campaign_index());
        assert_eq!(next.campaign(), startup.campaign());
        assert_eq!(next.scenario(), "ALL05UMD.MAP");
        assert_eq!(next.selected_map_file(), "ALL05uMd.map");
        assert_eq!(next.game_options().unwrap().game_speed, 4);
        assert!(!next.game_options().unwrap().build_off_ally);
        assert!(startup.plays_action_movie() && next.plays_action_movie());

        let mut sim = crate::sim::world::Simulation::new();
        sim.set_campaign_map_stage(17);
        let record = sim.save_campaign_carry_over();
        let fallback = next
            .next_mission(String::new(), 3, 2, 4, record, &mut clock)
            .unwrap();
        assert_eq!(fallback.scenario(), "ALL01UMD.MAP");
        assert_eq!(fallback.campaign_index(), startup.campaign_index());
        assert_eq!(fallback.mission_counter(), 3);
        assert_eq!(fallback.carry_over(), Some(&record));
        assert_eq!(fallback.carry_over().unwrap().map_stage(), 17);
    }

    #[test]
    fn restart_reenters_the_same_mission_without_the_action_movie() {
        let ini = crate::rules::ini_parser::IniFile::from_str(
            "[Battles]\n0=ALL1\n1=SOV1\n[ALL1]\nScenario=ALL01UMD.MAP\n[SOV1]\nScenario=SOV01UMD.MAP\n",
        );
        let mut campaigns = crate::rules::campaigns::CampaignRegistry::default();
        campaigns.apply_ini(&ini, &crate::rules::movies::MovieRegistry::default());
        let mut clock = CountingClock { value: 5, reads: 0 };
        let first = prepare_campaign_startup(&campaigns, "SOV1", 0, None, None, &mut clock)
            .expect("campaign admission");
        let mut won = crate::sim::world::Simulation::new();
        won.set_trigger_variable_for_test(true, 3, true);
        let record = won.save_campaign_carry_over();
        let second = first
            .next_mission("SOV02SMD.MAP".into(), 2, 0, 1, record, &mut clock)
            .unwrap();
        clock.value = 77;
        let restarted = second.restart(2, 1, &mut clock);
        assert_eq!(restarted.campaign_index(), second.campaign_index());
        assert_eq!(restarted.campaign(), second.campaign());
        assert_eq!(restarted.scenario(), "SOV02SMD.MAP");
        assert_eq!(restarted.selected_map_file(), second.selected_map_file());
        assert_eq!(restarted.mission_counter(), 2);
        assert_eq!(restarted.carry_over(), Some(&record));
        assert!(restarted.carry_over().unwrap().globals()[3]);
        assert_eq!(restarted.difficulty(), 2);
        assert_eq!(restarted.seed.value, 77);
        assert!(!restarted.plays_action_movie());

        assert_eq!(first.carry_over(), None);
        assert_eq!(
            first.restart(0, 1, &mut clock).carry_over(),
            Some(&CampaignCarryOver::CLEARED)
        );
    }

    fn acknowledge<'a>(
        startup: &'a PreparedMatchStartup,
        simulation: &'a Simulation,
    ) -> Result<RustL0Receipt, RustL0Error> {
        RustL0Observation {
            startup,
            simulation,
            active_correlation: startup.correlation,
            prior_receipt: None,
            screen_is_loading: true,
        }
        .acknowledge()
    }

    #[test]
    fn unresolved_choices_are_unverified() {
        let mut automatic_map = explicit_session();
        automatic_map.selected_map_file = Some("auto".into());
        assert_eq!(
            classify_startup_session(&automatic_map),
            StartupSessionClassification::UnverifiedLegacy(UnverifiedStartupReason::MissingMap)
        );

        let mut session = explicit_session();
        session.local_slot_mut().country_random = true;
        assert_eq!(
            classify_startup_session(&session),
            StartupSessionClassification::UnverifiedLegacy(
                UnverifiedStartupReason::RandomLocalCountry
            )
        );
        session.local_slot_mut().country_random = false;
        session.opponents[0].start_position = LaunchStartPosition::Auto;
        assert_eq!(
            classify_startup_session(&session),
            StartupSessionClassification::UnverifiedLegacy(UnverifiedStartupReason::AutoAiStart {
                index: 0
            })
        );
    }

    #[test]
    fn accepted_loading_seed_preserves_u32_boundaries_through_descriptor_and_simulation() {
        for value in [0, 1, 0x7fff_ffff, u32::MAX] {
            let loading = LoadingStartup::Accepted(prepared(value));
            let mut fallback_calls = 0;
            let descriptor = crate::sim::scenario_session::ScenarioDescriptor {
                seed: loading.seed_or_else(|| {
                    fallback_calls += 1;
                    0xDEAD_BEEF
                }),
                ..Default::default()
            };
            let simulation = Simulation::from_descriptor(&descriptor);
            let expected_rng = crate::sim::rng::SimRng::new(u64::from(value)).logical_state();
            let expected_mapgen = crate::sim::rng::SimRng::new(0).logical_state();

            assert_eq!(fallback_calls, 0);
            assert_eq!(descriptor.seed, value);
            assert_eq!(simulation.session().seed(), u64::from(value));
            assert_eq!(simulation.rng_state().scenario, expected_rng);
            assert_eq!(simulation.rng_state().main, expected_rng);
            assert_eq!(simulation.rng_state().mapgen, expected_mapgen);
        }
    }

    #[test]
    fn rust_l0_receipt_captures_each_rng_stream_exactly() {
        let startup = prepared(7);
        let mut simulation = Simulation::with_seed(7);
        simulation.scenario_rng_mut_for_test().next_u32();
        simulation.main_rng_mut_for_test().next_u32();
        simulation.mapgen_rng_mut_for_test().next_u32();
        let expected = simulation.rng_state();
        let receipt = RustL0Observation {
            startup: &startup,
            simulation: &simulation,
            active_correlation: startup.correlation,
            prior_receipt: None,
            screen_is_loading: true,
        }
        .acknowledge()
        .unwrap();
        assert_eq!(receipt.rngs, expected);
        assert!(!accepted_tick_is_admitted(Some(&startup), None));
        assert!(accepted_tick_is_admitted(Some(&startup), Some(&receipt)));
    }

    #[test]
    fn rust_l0_acknowledges_once_before_in_game() {
        let startup = prepared(11);
        let simulation = Simulation::with_seed(11);
        let receipt = acknowledge(&startup, &simulation).unwrap();
        assert_eq!(receipt.tick, 0);
        assert_eq!(receipt.total_sim_ms, 0);
        assert_eq!(receipt.binary_frame, 0);
        assert_eq!(
            RustL0Observation {
                startup: &startup,
                simulation: &simulation,
                active_correlation: startup.correlation,
                prior_receipt: Some(&receipt),
                screen_is_loading: true,
            }
            .acknowledge(),
            Err(RustL0Error::DuplicateReceipt)
        );
    }

    #[test]
    fn rust_l0_rejects_seed_or_active_correlation_mismatch() {
        let startup = prepared(16);
        let wrong_seed_simulation = Simulation::with_seed(17);
        assert_eq!(
            acknowledge(&startup, &wrong_seed_simulation),
            Err(RustL0Error::SeedMismatch)
        );

        let simulation = Simulation::with_seed(16);
        let mut next = 2;
        let other = allocate_match_correlation(&mut next).unwrap();
        assert_eq!(
            RustL0Observation {
                startup: &startup,
                simulation: &simulation,
                active_correlation: other,
                prior_receipt: None,
                screen_is_loading: true,
            }
            .acknowledge(),
            Err(RustL0Error::CorrelationMismatch)
        );
    }

    #[test]
    fn accepted_tick_rejects_each_mismatched_receipt_field_and_nonzero_clock() {
        let startup = prepared(20);
        let simulation = Simulation::with_seed(20);
        let receipt = acknowledge(&startup, &simulation).unwrap();
        assert!(accepted_tick_is_admitted(Some(&startup), Some(&receipt)));

        let mut rejected = Vec::new();

        let mut candidate = receipt.clone();
        candidate.correlation = MatchCorrelationId(candidate.correlation.get() + 1);
        rejected.push(("correlation", candidate));

        let mut candidate = receipt.clone();
        candidate.seed ^= 1;
        rejected.push(("seed", candidate));

        let mut candidate = receipt.clone();
        candidate.seed_source = MatchSeedSource::WindowsGetTickCount;
        rejected.push(("seed source", candidate));

        let mut candidate = receipt.clone();
        candidate.seed_authority_certifying = false;
        rejected.push(("seed authority", candidate));

        let mut candidate = receipt.clone();
        candidate
            .session
            .launch
            .local_player_mut()
            .name
            .push_str("-other");
        rejected.push(("session", candidate));

        let mut candidate = receipt.clone();
        candidate.tick = 1;
        rejected.push(("tick", candidate));

        let mut candidate = receipt.clone();
        candidate.total_sim_ms = 1;
        rejected.push(("total simulation time", candidate));

        let mut candidate = receipt.clone();
        candidate.binary_frame = 1;
        rejected.push(("binary frame", candidate));

        for (field, candidate) in rejected {
            assert!(
                !accepted_tick_is_admitted(Some(&startup), Some(&candidate)),
                "receipt mutation must be rejected: {field}"
            );
        }
        assert!(accepted_tick_is_admitted(None, None));
    }
}
