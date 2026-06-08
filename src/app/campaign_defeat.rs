use super::{App, AppState};
use crate::app::match_bootstrap::PreparedCampaignStartup;

#[derive(Debug)]
pub(crate) struct CampaignDefeat {
    retry: Option<Box<PreparedCampaignStartup>>,
}

impl App {
    pub(super) fn begin_campaign_defeat(state: &mut AppState) {
        let retry =
            Self::prepare_campaign_restart(&state.match_state, &state.persistence.options_profile)
                .map(Box::new);
        let movie = state
            .match_state
            .map_basic
            .lose
            .as_deref()
            .and_then(|name| {
                let movies = state.process_assets.native_rules()?.movies();
                movies.name(movies.find_index(name)).map(str::to_owned)
            });
        Self::close_finished_scenario(state);
        let defeat = CampaignDefeat { retry };
        match movie {
            Some(movie) => Self::start_fullscreen_movie(
                state,
                &movie,
                crate::app::frontend::fullscreen_movie::MovieReturn::CampaignDefeat(Box::new(
                    defeat,
                )),
            ),
            None => Self::open_campaign_replay_prompt(
                &state.platform.window,
                &state.renderer,
                &mut state.frontend,
                &state.process_assets,
                &state.persistence.options_profile,
                defeat,
            ),
        }
    }

    pub(super) fn open_campaign_replay_prompt(
        window: &crate::app::state::PlatformWindow,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &mut crate::app::frontend::state::FrontendState,
        process_assets: &crate::app::process_assets::ProcessAssets,
        options_profile: &crate::app::persistence::options_profile::RetailOptionsProfile,
        defeat: CampaignDefeat,
    ) {
        use crate::i18n::tr;
        use crate::ui::shell::modal::ShellBox;

        let headquarters = tr("JIM:CampaignDefeatHeadquarters");
        let shell_box = if defeat.retry.is_some() {
            ShellBox::message(
                tr("JIM:CampaignDefeatPrompt"),
                tr("JIM:CampaignDefeatRetry"),
                headquarters,
                String::new(),
            )
        } else {
            ShellBox::notice(tr("JIM:CampaignDefeatReturn"), headquarters)
        };
        Self::destroy_current_shell_dialog(frontend);
        frontend.shell_route = crate::app::shell_route::ShellRoute::MainMenu;
        Self::open_shell_message_box(
            window,
            renderer,
            frontend,
            process_assets,
            options_profile,
            shell_box,
            crate::app::frontend::state::ShellMessageBoxPurpose::CampaignReplay(defeat.retry),
        );
    }

    pub(super) fn answer_campaign_replay(
        state: &mut AppState,
        retry: Option<Box<PreparedCampaignStartup>>,
        answer: usize,
    ) {
        match (answer == 0, retry) {
            (true, Some(startup)) => {
                log::info!("Campaign defeat: replaying {}", startup.scenario());
                Self::start_campaign_scenario(
                    state,
                    crate::app::loading::pump::LoadingRequest::campaign(*startup),
                );
            }
            (true, None) => {
                log::warn!("Campaign defeat: no campaign start to replay; returning to the shell");
                Self::resume_shell_after_campaign_defeat(state);
            }
            (false, _) => Self::resume_shell_after_campaign_defeat(state),
        }
        state.platform.window.request_redraw();
    }

    fn resume_shell_after_campaign_defeat(state: &mut AppState) {
        Self::destroy_current_shell_dialog(&mut state.frontend);
        state.frontend.shell_route = crate::app::shell_route::ShellRoute::MainMenu;
        Self::resume_shell_after_match(state);
    }
}
