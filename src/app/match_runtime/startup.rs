use crate::app::match_bootstrap::{
    MatchCorrelationId, PreparedCampaignStartup, PreparedMatchStartup, RustL0Observation,
    RustL0Receipt,
};
use crate::sim::world::Simulation;
use crate::skirmish_launch::SkirmishLaunchSession;

#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub(crate) struct MatchStartup {
    phase: StartupPhase,
}

#[derive(Clone, Debug, Default, PartialEq, Eq)]
enum StartupPhase {
    #[default]
    Noncertifying,
    Loading(MatchCorrelationId),
    Accepted {
        startup: Box<PreparedMatchStartup>,
        receipt: Box<RustL0Receipt>,
    },

    CampaignInstalled(Box<PreparedCampaignStartup>),

    Restored(Option<Box<PreparedCampaignStartup>>),

    Legacy(Box<SkirmishLaunchSession>),
}

impl MatchStartup {

    pub(crate) fn begin(&mut self, correlation: Option<MatchCorrelationId>) {
        self.phase = correlation.map_or(StartupPhase::Noncertifying, StartupPhase::Loading);
    }

    pub(crate) fn clear(&mut self) {
        self.phase = StartupPhase::Noncertifying;
    }

    pub(crate) fn install_legacy(&mut self, launch: SkirmishLaunchSession) {
        self.phase = StartupPhase::Legacy(Box::new(launch));
    }

    pub(crate) fn offline_launch(&self) -> Option<&SkirmishLaunchSession> {
        match &self.phase {
            StartupPhase::Accepted { startup, .. } => Some(startup.session.launch_session()),
            StartupPhase::Legacy(launch) => Some(launch),
            _ => None,
        }
    }

    pub(crate) fn acknowledge_saved_load(&mut self, campaign: Option<PreparedCampaignStartup>) {
        self.phase = StartupPhase::Restored(campaign.map(Box::new));
    }

    pub(crate) fn acknowledge(
        &mut self,
        startup: PreparedMatchStartup,
        simulation: Option<&Simulation>,
        screen_is_loading: bool,
    ) -> Result<(), String> {
        let simulation =
            simulation.ok_or_else(|| "accepted map load produced no Simulation".to_string())?;
        let StartupPhase::Loading(active_correlation) = self.phase else {
            return Err("accepted map load lost its active correlation".to_string());
        };
        let receipt = RustL0Observation {
            startup: &startup,
            simulation,
            active_correlation,
            prior_receipt: None,
            screen_is_loading,
        }
        .acknowledge()
        .map_err(|error| error.to_string())?;
        self.phase = StartupPhase::Accepted {
            startup: Box::new(startup),
            receipt: Box::new(receipt),
        };
        Ok(())
    }

    pub(crate) fn acknowledge_campaign(
        &mut self,
        startup: &PreparedCampaignStartup,
        simulation: Option<&Simulation>,
        screen_is_loading: bool,
    ) -> Result<(), String> {
        let simulation =
            simulation.ok_or_else(|| "campaign map load produced no Simulation".to_string())?;
        let session = &simulation.session();
        if !matches!(self.phase, StartupPhase::Noncertifying) || !screen_is_loading {
            return Err("campaign map load lost its loading admission".to_string());
        }
        if !session.started()
            || session.game_mode_nonzero()
            || session.tick() != 0
            || session.binary_frame() != 0
            || session.seed() != u64::from(startup.seed.value)
            || !session.map_name().eq_ignore_ascii_case(startup.scenario())
            || session.campaign_mission_counter() != Some(startup.mission_counter())
            || session.campaign_index() != i32::try_from(startup.campaign_index()).ok()
            || session.campaign_restart_carry_over()
                != Some(
                    startup
                        .carry_over()
                        .copied()
                        .unwrap_or(crate::sim::campaign_carry_over::CampaignCarryOver::CLEARED),
                )
            || session
                .campaign_house_difficulties()
                .is_none_or(|(player, computer)| {
                    player as i32 != startup.difficulty()
                        || computer as i32 != 2 - startup.difficulty()
                })
        {
            return Err(
                "campaign map load did not install its selected tick-zero Scenario".to_string(),
            );
        }
        self.phase = StartupPhase::CampaignInstalled(Box::new(startup.clone()));
        Ok(())
    }

    pub(crate) fn campaign_installed(&self) -> bool {
        matches!(self.phase, StartupPhase::CampaignInstalled(_))
    }

    pub(crate) fn installed_campaign(&self) -> Option<&PreparedCampaignStartup> {
        match &self.phase {
            StartupPhase::CampaignInstalled(startup) | StartupPhase::Restored(Some(startup)) => {
                Some(startup)
            }
            _ => None,
        }
    }

    pub(crate) fn restored(&self) -> bool {
        matches!(self.phase, StartupPhase::Restored(_))
    }

    pub(crate) fn accepted(&self) -> Option<(&PreparedMatchStartup, &RustL0Receipt)> {
        match &self.phase {
            StartupPhase::Accepted { startup, receipt } => {
                Some((startup.as_ref(), receipt.as_ref()))
            }
            _ => None,
        }
    }

    pub(crate) fn startup(&self) -> Option<&PreparedMatchStartup> {
        self.accepted().map(|(startup, _)| startup)
    }

    pub(crate) fn receipt(&self) -> Option<&RustL0Receipt> {
        self.accepted().map(|(_, receipt)| receipt)
    }

    pub(crate) fn admits_ordinary_tick(&self) -> bool {

        crate::app::match_bootstrap::accepted_tick_is_admitted(self.startup(), self.receipt())
    }

    pub(crate) fn admits_exact_step(&self) -> bool {
        self.restored()
            || ((self.accepted().is_some() || self.campaign_installed())
                && self.admits_ordinary_tick())
    }
}

#[cfg(all(test, tests_app_match))]
mod tests {
    use super::*;

}
