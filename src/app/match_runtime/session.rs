pub(crate) use crate::sim::scenario_session::ScenarioGameMode as SessionMode;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ModeHolder {
    Shell(SessionMode),

    World,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum NetworkVacancy {
    Open,
    Closed,
    #[serde(rename = "observer")]
    OpenObserver,

    Waiting,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct MatchSession {
    mode: ModeHolder,
    offline_player_name: Option<String>,

    multiplayer_settings_initialized: bool,


    latency_fudge: i32,


    pause_event_limiters: PauseEventLimiters,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct WallBucketTimer {
    start: Option<u32>,
    duration: u32,
}

impl WallBucketTimer {
    pub(crate) fn start(now_bucket: u32, duration: u32) -> Self {
        Self {
            start: Some(now_bucket),
            duration,
        }
    }

    pub(crate) fn deadline_bucket(self) -> Option<u32> {
        self.start.map(|start| start.wrapping_add(self.duration))
    }

    pub(crate) fn remaining(self, now_bucket: u32) -> u32 {
        match self.start {
            None => self.duration,
            Some(start) => {
                let elapsed = now_bucket.wrapping_sub(start) as i32;
                if elapsed < self.duration as i32 {
                    (self.duration as i32 - elapsed) as u32
                } else {
                    0
                }
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct PauseEventLimiters {
    pub(crate) latency: WallBucketTimer,
    pub(crate) speed: WallBucketTimer,
}

impl PauseEventLimiters {
    pub(crate) const COOLDOWN_BUCKETS: u32 = 900;
}

impl Default for MatchSession {
    fn default() -> Self {
        Self {
            mode: ModeHolder::Shell(SessionMode::Campaign),
            offline_player_name: None,
            multiplayer_settings_initialized: false,
            latency_fudge: 0,
            pause_event_limiters: PauseEventLimiters::default(),
        }
    }
}

impl MatchSession {
    pub(crate) fn staged_tiberium(&self) -> crate::sim::scenario_session::TiberiumFlags {
        crate::sim::scenario_session::TiberiumFlags::COLD
    }

    pub(crate) fn prepare_multiplayer_settings(&mut self, main: &crate::sim::rng::MainRngDraws) {
        if !self.multiplayer_settings_initialized {
            // 첫 멀티플레이 설정에서 사용하던 메인 RNG 순서를 유지한다.
            let _ = main.ranged(0, 32768);
            self.multiplayer_settings_initialized = true;
        }
    }

    pub(crate) fn begin_offline(&mut self, mode: SessionMode, local_player_name: Option<String>) {
        debug_assert!(
            !mode.is_network(),
            "offline launch cannot start a network session"
        );
        self.begin_local_loading(mode, local_player_name);
    }

    pub(crate) fn begin_replay(&mut self, mode: SessionMode, local_player_name: String) {
        self.begin_local_loading(mode, Some(local_player_name));
    }

    pub(crate) fn begin_direct_jol(&mut self, local_player_name: String) {
        self.begin_local_loading(SessionMode::Jol, Some(local_player_name));
    }

    fn begin_local_loading(&mut self, mode: SessionMode, local_player_name: Option<String>) {
        self.mode = ModeHolder::Shell(mode);
        self.offline_player_name = local_player_name;
    }

    pub(crate) fn restore_from_save(&mut self, mode: SessionMode, local_player_name: Option<&str>) {
        self.begin_local_loading(mode, local_player_name.map(str::to_owned));
        self.mode = ModeHolder::World;
    }

    pub(crate) fn shell_mode(&self) -> Option<SessionMode> {
        match self.mode {
            ModeHolder::Shell(mode) => Some(mode),
            ModeHolder::World => None,
        }
    }

    pub(crate) fn hand_mode_to_world(&mut self, world_mode: SessionMode) {
        if let ModeHolder::Shell(mode) = self.mode {
            debug_assert_eq!(
                mode, world_mode,
                "the loader builds the world with the shell's GameMode"
            );
        }
        self.mode = ModeHolder::World;
    }

    pub(crate) fn retake_mode_from_world(&mut self, world_mode: SessionMode) {
        if self.mode == ModeHolder::World {
            self.mode = ModeHolder::Shell(world_mode);
        }
    }

    pub(crate) fn local_player_name(&self) -> Option<&str> {
        self.offline_player_name.as_deref()
    }

    pub(crate) fn latency_fudge(&self) -> i32 {
        self.latency_fudge
    }

    pub(crate) fn set_latency_fudge(&mut self, value: i32) {
        self.latency_fudge = value;
    }

    pub(crate) fn pause_event_limiters_mut(&mut self) -> &mut PauseEventLimiters {
        &mut self.pause_event_limiters
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct NetworkRoom {
    pub(crate) tournament: bool,
    pub(crate) clan: bool,
}

impl NetworkRoom {

    pub(crate) const fn tournament_or_clan(self) -> bool {
        self.tournament || self.clan
    }
}

#[cfg(all(test, tests_app_match))]
mod tests;
