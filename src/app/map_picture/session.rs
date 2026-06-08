use anyhow::{Context, Result, bail, ensure};

use super::canvas::{Canvas, Field, Picture, Place, Resource, Tile, WorldRect, tiles};
use super::{MapPictureRequest, PictureArea, placement};
use crate::app::AppState;
use crate::app::presentation::render::GameRenderOutput;
use crate::map::map_file::MapHeader;
use crate::map::preview::DecodedPreview;
use crate::ui::game_screen::GameScreen;
use crate::util::time::{Duration, Instant};

const FRAME: (u32, u32) = (2048, 2048);

const TIMEOUT: Duration = Duration::from_secs(120);

const SETTLE_FRAMES: u32 = 2;
const PUMP_INTERVAL: Duration = Duration::from_millis(1);

struct Plan {
    tiles: Vec<Tile>,
    canvas: Canvas,

    battlefield: (u32, u32),

    candidates: Vec<Place>,

    fallback: WorldRect,
}

pub(crate) struct MapPictureSession {
    request: MapPictureRequest,
    started_at: Instant,

    header: Option<WorldRect>,

    own: Option<(MapHeader, DecodedPreview)>,
    settle_frames: u32,
    plan: Option<Plan>,
    next_tile: usize,
    readback_armed: bool,
    outcome: Option<std::result::Result<(), String>>,
}

impl MapPictureSession {
    pub(crate) fn new(request: MapPictureRequest) -> Self {
        Self {
            request,
            started_at: Instant::now(),
            header: None,
            own: None,
            settle_frames: 0,
            plan: None,
            next_tile: 0,
            readback_armed: false,
            outcome: None,
        }
    }

    pub(crate) fn size(&self) -> (u32, u32) {
        FRAME
    }

    pub(crate) fn prepare_state(&mut self, state: &mut AppState) -> Result<()> {
        let config = state
            .platform
            .game_config
            .as_ref()
            .context("JIMAO has no game folder")?;
        let assets = state
            .process_assets
            .manager()
            .context("the game's archives are not loaded")?;
        let loaded = crate::map::source::load_map_ini_by_name_or_path_with_assets(
            &config.paths.ra2_dir,
            &self.request.map,
            assets,
        )?;
        let (_, sha256) = loaded
            .source
            .physical_identity()
            .context("the map is not a file")?;
        ensure!(
            sha256.eq_ignore_ascii_case(&self.request.sha256),
            "{} changed since its picture was asked for",
            self.request.map
        );
        self.header =
            crate::map::scenario_menu::preview_source_bounds_from_verified_source(&loaded.ini)
                .as_ref()
                .and_then(WorldRect::of_preview_bounds);
        if self.request.area == PictureArea::Preview {
            let preview = crate::map::preview::decode_preview_image_from_ini(&loaded.ini)
                .inspect_err(|error| log::warn!("{}'s own preview: {error}", self.request.map))
                .ok()
                .flatten();
            self.own = crate::map::map_file::parse_header(&loaded.ini)
                .ok()
                .zip(preview);
        }

        let mut session = crate::app::initialize::quickplay_launch_session(
            self.request.map.clone(),
            &state.frontend.skirmish_modes,
        )
        .context("the game has no Battle mode")?;
        session.options.shroud = false;
        session.options.fog_of_war = false;
        crate::app::frontend::skirmish_session::prepare_external_skirmish_countries(
            &mut state.process_assets,
            &session,
        );

        let seed = crate::app::match_bootstrap::MatchSeed {
            value: 0,
            source: crate::app::match_bootstrap::MatchSeedSource::Controlled,
            seed_authority_certifying: false,
        };
        state.platform.capture_presentation.map_picture = true;
        crate::app::loading::pump::begin_loading(
            state,
            crate::app::loading::pump::LoadingRequest::unverified_legacy_skirmish(session, seed),
        );
        state.match_state.input.zoom_level = 1.0;
        state.match_state.input.zoom_target = 1.0;
        Ok(())
    }

    pub(crate) fn drive_before_render(
        &mut self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &GameScreen,
        match_state: &mut crate::app::match_runtime::state::MatchState,
        persistence: &crate::app::persistence::PersistenceState,
    ) -> Result<()> {
        ensure!(self.outcome.is_none(), "the map picture already ended");
        ensure!(
            self.started_at.elapsed() < TIMEOUT,
            "the map picture took longer than {} seconds",
            TIMEOUT.as_secs()
        );
        match screen {
            GameScreen::Loading => return Ok(()),
            GameScreen::InGame => {}
            GameScreen::MissionResult { title, detail } => bail!("{title}: {detail}"),
            _ => bail!("{} did not load", self.request.map),
        }
        if self.plan.is_none() {
            self.plan = Some(self.plan(platform, renderer, screen, match_state, persistence)?);

            match_state.input.cursor_x = (FRAME.0 - 80) as f32;
            match_state.input.cursor_y = (FRAME.1 - 44) as f32;
        }
        let plan = self.plan.as_ref().expect("planned above");
        let camera = plan.tiles[self.next_tile].camera;
        let (width, height) = (
            renderer.render_width(screen) as f32,
            renderer.render_height(screen) as f32,
        );
        crate::app::input::camera::set_camera_position(
            &mut match_state.input,
            (camera.0 as f32, camera.1 as f32),
        );

        crate::app::input::camera::clamp_camera_to_playable_area(
            platform,
            renderer,
            match_state,
            persistence,
            width,
            height,
        );
        Ok(())
    }

    fn plan(
        &self,
        platform: &crate::app::PlatformState,
        renderer: &crate::app::renderer_state::RendererState,
        screen: &GameScreen,
        match_state: &crate::app::match_runtime::state::MatchState,
        persistence: &crate::app::persistence::PersistenceState,
    ) -> Result<Plan> {
        let view = crate::app::input::camera::tactical_view_area(&match_state.sim_runtime)
            .and_then(WorldRect::of_view_area)
            .context("the loaded map has no visible area")?;
        let (fallback, candidates) = match (self.request.area, &self.own) {
            (PictureArea::View, _) => (view, Vec::new()),
            (PictureArea::Preview, None) => (self.header.unwrap_or(view), Vec::new()),
            (PictureArea::Preview, Some((map, preview))) => (
                self.header.unwrap_or(view),
                placement::candidates(map, view, (preview.width, preview.height)),
            ),
        };
        let (largest_w, largest_h) = self.request.max_size;
        let (area, largest) = match placement::search_area(&candidates) {
            Some(search) => (
                search.union(fallback),
                (largest_w.saturating_mul(2), largest_h.saturating_mul(2)),
            ),
            None => (fallback, self.request.max_size),
        };
        let battlefield = crate::app::input::camera::tactical_viewport_size(
            platform,
            renderer,
            screen,
            &match_state.match_presentation,
            persistence,
        );
        let tiles = tiles(area, battlefield);
        let canvas = Canvas::new(area, largest).context("the picture's area is empty")?;
        log::info!(
            "Drawing {} in {} frames: {area:?}, visible {view:?}, {} places for its own preview",
            self.request.map,
            tiles.len(),
            candidates.len()
        );
        Ok(Plan {
            tiles,
            canvas,
            battlefield,
            candidates,
            fallback,
        })
    }

    fn preview_place(
        &self,
        picture: &Picture,
        candidates: &[Place],
        fallback: WorldRect,
    ) -> (Place, Option<(u32, u32)>) {
        let found = self.own.as_ref().and_then(|(_, preview)| {
            let (place, score) = placement::locate(preview, picture, candidates)?;
            Some((place, score, (preview.width, preview.height)))
        });
        match found {
            Some((place, score, shape)) => {
                log::info!(
                    "{}'s own preview shows {place:?} (match {score:.2})",
                    self.request.map
                );
                (place, Some(shape))
            }
            None => {
                log::info!(
                    "{}'s own preview matches no place; showing {fallback:?}",
                    self.request.map
                );
                (Place::from(fallback), None)
            }
        }
    }

    pub(crate) fn observe_after_render(
        &mut self,
        frontend: &crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        output: &GameRenderOutput,
    ) -> Result<bool> {
        if self.plan.is_none() || frontend.screen != GameScreen::InGame {
            return Ok(false);
        }
        if self.settle_frames < SETTLE_FRAMES {
            self.settle_frames += 1;
            return Ok(false);
        }
        self.readback_armed = output
            .drawn_sidebar_view(&match_state.match_presentation)
            .is_some()
            && !match_state.paused()
            && !frontend.main_menu_dialog_open();
        Ok(self.readback_armed)
    }

    pub(crate) fn readback_timeout(&self) -> Result<Duration> {
        TIMEOUT
            .checked_sub(self.started_at.elapsed())
            .filter(|remaining| !remaining.is_zero())
            .context("the map picture ran out of time")
    }

    pub(crate) fn complete_after_readback(
        &mut self,
        renderer: &crate::app::renderer_state::RendererState,
        frontend: &crate::app::frontend::state::FrontendState,
        match_state: &crate::app::match_runtime::state::MatchState,
        process_assets: &crate::app::process_assets::ProcessAssets,
        format: wgpu::TextureFormat,
        pixels: &[u8],
    ) -> Result<bool> {
        ensure!(
            std::mem::take(&mut self.readback_armed),
            "a frame arrived that was not asked for"
        );

        ensure!(
            matches!(
                format,
                wgpu::TextureFormat::Bgra8Unorm
                    | wgpu::TextureFormat::Bgra8UnormSrgb
                    | wgpu::TextureFormat::Rgba8Unorm
                    | wgpu::TextureFormat::Rgba8UnormSrgb
            ),
            "the frame is {format:?}, not an 8-bit colour frame"
        );
        let plan = self.plan.as_mut().context("no plan for the frame")?;

        let input = &match_state.input;
        let camera = (input.camera_x.round() as i32, input.camera_y.round() as i32);
        plan.canvas.add(
            plan.tiles[self.next_tile].fills,
            camera,
            pixels,
            renderer.gpu.config.width,
            plan.battlefield,
        );
        self.next_tile += 1;
        self.settle_frames = 0;
        if self.next_tile < plan.tiles.len() {
            return Ok(false);
        }
        let Plan {
            canvas,
            candidates,
            fallback,
            ..
        } = self.plan.take().expect("planned");
        let mut picture = canvas.finish();
        let (area, factor) = (picture.area, picture.factor);
        let (width, height, rgb) = match self.request.area {
            PictureArea::View => (picture.width, picture.height, picture.rgb),
            PictureArea::Preview => {
                let (place, shape) = self.preview_place(&picture, &candidates, fallback);

                picture.mark_fields(&resource_fields(frontend, match_state));
                picture
                    .part(place, shape, self.request.max_size)
                    .context("the picture shows nothing of its place")?
            }
        };
        super::write_png(&self.request.output, width, height, &rgb)?;
        if let Some(path) = &self.request.markers {
            write_markers(path, match_state, process_assets, area, factor)?;
        }
        log::info!(
            "Wrote the {width}x{height} picture of {} in {:.1}s",
            self.request.map,
            self.started_at.elapsed().as_secs_f32()
        );
        self.outcome = Some(Ok(()));
        Ok(true)
    }

    pub(crate) fn is_finished(&self) -> bool {
        self.outcome.is_some()
    }

    pub(crate) fn next_wake_deadline(&self) -> Instant {
        Instant::now() + PUMP_INTERVAL
    }

    pub(crate) fn fail(&mut self, error: impl std::fmt::Display) {
        if self.outcome.is_none() {
            let error = error.to_string();
            log::error!("Map picture of {} failed: {error}", self.request.map);
            self.outcome = Some(Err(error));
        }
    }

    pub(crate) fn take_outcome(&mut self) -> Result<()> {
        match self.outcome.take() {
            Some(Ok(())) => Ok(()),
            Some(Err(error)) => bail!("{error}"),
            None => bail!("the map picture ended before it was written"),
        }
    }
}

fn resource_fields(
    frontend: &crate::app::frontend::state::FrontendState,
    match_state: &crate::app::match_runtime::state::MatchState,
) -> Vec<Field> {
    use crate::render::radar::minimap::{OverlayClassification, overlay_classification};
    let Some(view) = match_state.sim_view() else {
        return Vec::new();
    };
    let (Some(overlays), Some(terrain)) = (view.overlay_grid(), view.resolved_terrain()) else {
        return Vec::new();
    };
    let registry = crate::app::state::active_overlay_registry(frontend, match_state);
    let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(None);
    overlays
        .iter_occupied()
        .filter_map(|(rx, ry, cell)| {
            let resource = match overlay_classification(cell.overlay_id?, registry) {
                OverlayClassification::Ore => Resource::Ore,
                OverlayClassification::Gem => Resource::Gems,
                _ => return None,
            };
            let level = terrain.cell(rx, ry)?.level;
            Some(Field {
                centre: crate::util::lepton::lepton_to_screen(rx, ry, sub_x, sub_y, level),
                resource,
            })
        })
        .collect()
}

fn write_markers(
    path: &std::path::Path,
    match_state: &crate::app::match_runtime::state::MatchState,
    process_assets: &crate::app::process_assets::ProcessAssets,
    area: WorldRect,
    factor: u32,
) -> Result<()> {
    use base64::Engine;
    let assets = process_assets
        .manager()
        .context("start markers need the process assets")?;
    let art = crate::render::skirmish_shell_chrome::start_marker_art(assets)
        .context("start marker art STARTBUT.SHP is unavailable")?;
    let view = match_state
        .sim_view()
        .context("start markers lost the simulation")?;
    let terrain = view
        .resolved_terrain()
        .context("start markers lost the terrain")?;
    let (sub_x, sub_y) = crate::util::lepton::subcell_lepton_offset(None);
    let mut markers = Vec::new();
    for (&index, &(rx, ry)) in view.session().mp_start_waypoints() {
        let cell = terrain
            .cell(rx, ry)
            .with_context(|| format!("start waypoint {index} at ({rx}, {ry}) has no cell"))?;
        let label = (index + 1).to_string();
        let picture =
            crate::app::frontend::skirmish_shell_render::start_marker_picture(&art, &label)
                .with_context(|| format!("JIMAO Interface cannot draw start number {label}"))?;
        let (x, y) = crate::util::lepton::lepton_to_screen(rx, ry, sub_x, sub_y, cell.level);
        let rgba = base64::engine::general_purpose::STANDARD.encode(&picture.rgba);
        let marker = serde_json::json!({"label": label, "anchor": [x as i32, y as i32],
            "picture": {"size": [picture.width, picture.height],
                "origin": [picture.origin.0, picture.origin.1], "rgba": rgba}});
        markers.push(marker);
    }
    let json = serde_json::json!({"area": [area.x, area.y, area.w, area.h], "factor": factor,
        "start_markers": markers});
    std::fs::write(path, serde_json::to_vec(&json)?)
        .with_context(|| format!("write {}", path.display()))
}
