use std::fmt::Display;

use anyhow::Result;
use winit::dpi::PhysicalSize;

use crate::app::AppState;
use crate::app::PlatformState;
use crate::app::diagnostics::state::DiagnosticsState;
use crate::app::diagnostics::tactical_capture::session::TacticalCaptureSession;
use crate::app::frontend::state::FrontendState;
use crate::app::map_picture::session::MapPictureSession;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::render::GameRenderOutput;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::util::time::{Duration, Instant};

pub(crate) struct DesktopRun<T>(Option<T>);

const BROWSER: bool = cfg!(all(
    feature = "wasm",
    target_arch = "wasm32",
    target_os = "unknown"
));

impl<T> DesktopRun<T> {
    pub(crate) const NONE: Self = Self(None);

    pub(crate) fn new(run: T) -> Self {
        Self(Some(run))
    }

    pub(crate) fn as_ref(&self) -> Option<&T> {
        if BROWSER { None } else { self.0.as_ref() }
    }

    pub(crate) fn as_mut(&mut self) -> Option<&mut T> {
        if BROWSER { None } else { self.0.as_mut() }
    }

    pub(crate) fn is_some(&self) -> bool {
        self.as_ref().is_some()
    }

    pub(crate) fn is_none(&self) -> bool {
        self.as_ref().is_none()
    }
}

pub(crate) enum HiddenRun {
    Capture(Box<TacticalCaptureSession>),
    Picture(Box<MapPictureSession>),
}

impl HiddenRun {

    pub(crate) fn size(&self) -> (u32, u32) {
        match self {
            Self::Capture(session) => (session.request().width(), session.request().height()),
            Self::Picture(session) => session.size(),
        }
    }

    pub(crate) fn ares_setting(&self) -> Option<crate::util::ares_launch::AresSetting> {
        match self {
            Self::Capture(session) => session.request().ares_setting(),
            Self::Picture(_) => None,
        }
    }

    pub(crate) fn name(&self) -> &'static str {
        match self {
            Self::Capture(_) => "tactical capture",
            Self::Picture(_) => "map picture",
        }
    }

    pub(crate) fn prepare_state(&mut self, state: &mut AppState) -> Result<()> {
        match self {
            Self::Capture(session) => session.prepare_state(state),
            Self::Picture(session) => session.prepare_state(state),
        }
    }

    pub(crate) fn drive_before_render(&mut self, state: &mut AppState) -> Result<()> {
        match self {
            Self::Capture(session) => session.drive_before_render(state),
            Self::Picture(session) => session.drive_before_render(
                &state.platform,
                &state.renderer,
                &state.frontend.screen,
                &mut state.match_state,
                &state.persistence,
            ),
        }
    }

    pub(crate) fn observe_after_render(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        diag: &DiagnosticsState,
        frontend: &FrontendState,
        match_state: &mut MatchState,
        process_assets: &ProcessAssets,
        persistence: &PersistenceState,
        output: &GameRenderOutput,
    ) -> Result<bool> {
        match self {
            Self::Capture(session) => session.observe_after_render(
                platform,
                renderer,
                diag,
                frontend,
                match_state,
                process_assets,
                persistence,
                output,
            ),
            Self::Picture(session) => session.observe_after_render(frontend, match_state, output),
        }
    }

    pub(crate) fn readback_timeout(&self) -> Result<Duration> {
        match self {
            Self::Capture(session) => session.readback_timeout(),
            Self::Picture(session) => session.readback_timeout(),
        }
    }

    pub(crate) fn complete_after_readback(
        &mut self,
        platform: &PlatformState,
        renderer: &RendererState,
        frontend: &FrontendState,
        match_state: &MatchState,
        process_assets: &ProcessAssets,
        persistence: &PersistenceState,
        format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<bool> {
        match self {
            Self::Capture(session) => session
                .complete_after_readback(
                    platform,
                    renderer,
                    frontend,
                    match_state,
                    process_assets,
                    persistence,
                    format,
                    pixels,
                )
                .map(|()| true),
            Self::Picture(session) => session.complete_after_readback(
                renderer,
                frontend,
                match_state,
                process_assets,
                format,
                pixels,
            ),
        }
    }

    pub(crate) fn is_finished(&self) -> bool {
        match self {
            Self::Capture(session) => session.is_finished(),
            Self::Picture(session) => session.is_finished(),
        }
    }

    pub(crate) fn next_wake_deadline(&self) -> Instant {
        match self {
            Self::Capture(session) => session.next_wake_deadline(),
            Self::Picture(session) => session.next_wake_deadline(),
        }
    }

    pub(crate) fn fail(&mut self, error: impl Display) {
        match self {
            Self::Capture(session) => session.fail(error),
            Self::Picture(session) => session.fail(error),
        }
    }

    pub(crate) fn take_outcome(&mut self) -> Result<()> {
        match self {
            Self::Capture(session) => session.take_outcome(),
            Self::Picture(session) => session.take_outcome(),
        }
    }

    pub(crate) fn close_requested(&mut self) {
        match self {
            Self::Capture(session) => {
                session.fail("tactical-capture window closed before bundle completion")
            }
            Self::Picture(session) => session.fail("the map-picture window was closed"),
        }
    }

    pub(crate) fn accepts_size(&mut self, size: PhysicalSize<u32>) -> bool {
        let (width, height) = self.size();
        if size == PhysicalSize::new(width, height) {
            return true;
        }
        let kind = match self {
            Self::Capture(_) => "tactical-capture",
            Self::Picture(_) => "map-picture",
        };
        self.fail(format!(
            "{kind} surface resized to {}x{}, expected {width}x{height}",
            size.width, size.height
        ));
        false
    }

    pub(crate) fn reject_focus(&mut self) -> bool {
        match self {
            Self::Capture(session) => {
                session.record_focus_violation();
                true
            }
            Self::Picture(_) => false,
        }
    }

    pub(crate) fn reject_input(&mut self, kind: &str) -> bool {
        match self {
            Self::Capture(session) => {
                session.record_input_violation(kind);
                true
            }
            Self::Picture(_) => false,
        }
    }
}
