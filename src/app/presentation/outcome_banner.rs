use crate::app::match_runtime::scenario_exit::ScenarioExitCascade;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::persistence::options_profile::RetailOptionsProfile;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::assets::{asset_manager::AssetManager, pal_file::Palette, shp_file::ShpFile};
use crate::render::batch::{BatchRenderer, BatchTexture, SpriteInstance};
use crate::render::gpu::GpuContext;
use crate::render::shell_ui_style_assets::{decode_ui_shp, ui_art_candidates};
use crate::sim::house_state::HouseOutcomeKind;
use crate::ui::game_screen::GameScreen;

#[derive(Default)]
pub(crate) struct OutcomeBannerPresentation {
    last_presented: Option<HouseOutcomeKind>,
}

impl OutcomeBannerPresentation {
    pub(crate) fn record_presented(&mut self, verdict: Option<HouseOutcomeKind>) {
        self.last_presented = verdict;
    }

    pub(crate) fn hold_on_exit(
        &self,
        verdict: HouseOutcomeKind,
        custom_banner: bool,
        visible_skirmish: bool,
    ) -> bool {
        custom_banner || (visible_skirmish && self.last_presented != Some(verdict))
    }
}

struct Frame {
    size: [u32; 2],
    offset: [u16; 2],
    atlas_x: u32,
}

pub(crate) struct OutcomeBannerArt {
    texture: BatchTexture,
    canvas: [i32; 2],
    atlas: [u32; 2],
    frames: Vec<Frame>,
}

const STOCK_IMAGE: &str = "GRFXTXT.SHP";
const STOCK_PALETTE: &str = "GRFXTXT.PAL";

impl OutcomeBannerArt {
    pub(crate) fn build(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
    ) -> Option<Self> {
        Self::build_slots(gpu, batch, assets, None, None)
    }

    pub(crate) fn build_for_side(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        image: Option<&str>,
        palette: Option<&str>,
    ) -> Option<Self> {
        Self::build_slots(gpu, batch, assets, image, palette)
    }

    fn build_slots(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        image: Option<&str>,
        palette: Option<&str>,
    ) -> Option<Self> {

        Self::build_exact(gpu, batch, assets, image.unwrap_or(STOCK_IMAGE), palette)
            .or_else(|| Self::build_exact(gpu, batch, assets, STOCK_IMAGE, palette))
    }

    fn build_exact(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        image: &str,
        palette: Option<&str>,
    ) -> Option<Self> {
        let texture_limit = gpu.device.limits().max_texture_dimension_2d;
        let (shp, atlas_width, atlas_height) =
            ui_art_candidates(assets, image).find_map(|asset| {
                let shp = if assets.mod_selected() {
                    decode_ui_shp(asset.bytes).ok()?
                } else {
                    ShpFile::from_bytes(asset.bytes).ok()?
                };

                if (shp.frames.len() as i16) <= 0 {
                    return None;
                }
                let width = shp
                    .frames
                    .iter()
                    .map(|frame| u32::from(frame.frame_width))
                    .sum::<u32>();
                let height = shp
                    .frames
                    .iter()
                    .map(|frame| u32::from(frame.frame_height))
                    .max()?;
                if width == 0 || height == 0 || width.max(height) > texture_limit {
                    return None;
                }
                log::debug!("Outcome banner {image} resolved from {}", asset.source);
                Some((shp, width, height))
            })?;

        let palette_for = |name| {
            ui_art_candidates(assets, name).find_map(|asset| Palette::from_bytes(asset.bytes).ok())
        };
        let palette = palette
            .and_then(palette_for)
            .or_else(|| palette_for(STOCK_PALETTE))?;
        let mut rgba = vec![0; atlas_width.checked_mul(atlas_height)?.checked_mul(4)? as usize];
        let mut x = 0;
        let mut frames = Vec::with_capacity(shp.frames.len());
        for (index, frame) in shp.frames.iter().enumerate() {
            let pixels = shp.frame_to_rgba(index, &palette).ok()?;
            let width = u32::from(frame.frame_width);
            let height = u32::from(frame.frame_height);
            for row in 0..height {
                for col in 0..width {
                    let from = ((row * width + col) * 4) as usize;
                    let to = ((row * atlas_width + x + col) * 4) as usize;
                    let pixel: [u8; 4] = pixels[from..from + 4].try_into().ok()?;

                    rgba[to..to + 4].copy_from_slice(
                        &crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
                            .quantize_rgba8(pixel),
                    );
                }
            }
            frames.push(Frame {
                size: [width, height],
                offset: [frame.frame_x, frame.frame_y],
                atlas_x: x,
            });
            x += width;
        }
        Some(Self {
            texture: batch.create_texture(gpu, &rgba, atlas_width, atlas_height),
            canvas: [i32::from(shp.width as i16), i32::from(shp.height as i16)],
            atlas: [atlas_width, atlas_height],
            frames,
        })
    }

    pub(crate) fn texture(&self) -> &BatchTexture {
        &self.texture
    }

    fn quad(&self, index: usize, view: [i32; 2], camera: [f32; 2]) -> Option<SpriteInstance> {
        let frame = self.frames.get(index)?;
        let origin = centered_origin(view, self.canvas);
        Some(SpriteInstance {
            position: [
                origin[0] as f32 + f32::from(frame.offset[0]) + camera[0],
                origin[1] as f32 + f32::from(frame.offset[1]) + camera[1],
            ],
            size: frame.size.map(|value| value as f32),
            uv_origin: [frame.atlas_x as f32 / self.atlas[0] as f32, 0.0],
            uv_size: [
                frame.size[0] as f32 / self.atlas[0] as f32,
                frame.size[1] as f32 / self.atlas[1] as f32,
            ],
            depth: 0.00022,
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        })
    }
}

fn centered_origin(view: [i32; 2], canvas: [i32; 2]) -> [i32; 2] {

    std::array::from_fn(|axis| view[axis].wrapping_sub(canvas[axis]) / 2)
}

pub(crate) struct EndGameBanner {
    victory: Option<OutcomeBannerArt>,
    defeat: Option<OutcomeBannerArt>,
}

impl EndGameBanner {
    pub(crate) fn build(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        assets: &AssetManager,
        screens: &crate::rules::end_game::EndGameCatalog,
        country: &str,
    ) -> Option<Self> {
        let half = |kind| {
            let art = screens.presentation(country, kind)?.banner_art()?;
            if !assets.contains(&art.shape) {
                log::warn!(
                    "[EndGameScreens] {} is not installed; the retail end-game banner stays",
                    art.shape
                );
                return None;
            }
            OutcomeBannerArt::build_exact(gpu, batch, assets, &art.shape, art.palette.as_deref())
                .or_else(|| {
                    log::warn!(
                        "[EndGameScreens] {} could not be read; the retail end-game banner stays",
                        art.shape
                    );
                    None
                })
        };
        let victory = half(crate::rules::end_game::EndGameKind::Victory);
        let defeat = half(crate::rules::end_game::EndGameKind::Defeat);
        if victory.is_none() && defeat.is_none() {
            return None;
        }
        log::info!(
            "[EndGameScreens] in-game banner for {country}: victory={} defeat={}",
            victory.is_some(),
            defeat.is_some()
        );
        Some(Self { victory, defeat })
    }

    fn art(&self, kind: HouseOutcomeKind) -> Option<&OutcomeBannerArt> {
        match kind {
            HouseOutcomeKind::Victory => self.victory.as_ref(),
            HouseOutcomeKind::Defeat => self.defeat.as_ref(),
        }
    }
}

fn router_verdict(scenario_exit: &Option<ScenarioExitCascade>) -> Option<HouseOutcomeKind> {
    scenario_exit.as_ref()?.verdict()
}

fn local_outcome(match_state: &MatchState) -> Option<HouseOutcomeKind> {
    router_verdict(&match_state.scenario_exit)
        .or_else(|| sim_outcome(&match_state.sim_runtime.presentation()?.simulation))
}

fn sim_outcome(sim: &crate::sim::world::Simulation) -> Option<HouseOutcomeKind> {
    let owner = sim.session().current_house()?;
    sim.ready_outcome_for_owner(owner)
        .or_else(|| sim.houses().get(&owner)?.outcome())
        .map(|outcome| outcome.kind)
}

pub(crate) fn active_art<'a>(
    match_state: &'a MatchState,
    options_profile: &RetailOptionsProfile,
) -> Option<&'a OutcomeBannerArt> {
    if !options_profile.custom_end_game_banner {
        return None;
    }

    if !match_state
        .sim_runtime
        .presentation()?
        .simulation
        .session()
        .game_mode_nonzero()
    {
        return None;
    }

    let kind = local_outcome(match_state)?;
    match_state
        .match_presentation
        .end_game_banner
        .as_ref()?
        .art(kind)
        .filter(|art| art.frames.first().is_some() && art.canvas[0] > 0 && art.canvas[1] > 0)
}

pub(crate) fn texture<'a>(
    outcome_banner_art: &'a Option<OutcomeBannerArt>,
    match_state: &'a MatchState,
    options_profile: &RetailOptionsProfile,
) -> Option<&'a BatchTexture> {
    active_art(match_state, options_profile)
        .or(match_state
            .match_presentation
            .outcome_banner_side_art
            .as_ref())
        .or(outcome_banner_art.as_ref())
        .map(OutcomeBannerArt::texture)
}

impl OutcomeBannerArt {

    fn fit_quad(&self, view: [i32; 2], camera: [f32; 2]) -> Option<SpriteInstance> {
        let frame = self.frames.first()?;
        if self.canvas[0] <= 0 || self.canvas[1] <= 0 || view[0] <= 0 || view[1] <= 0 {
            return None;
        }
        let scale = (view[0] as f32 / self.canvas[0] as f32)
            .min(view[1] as f32 / self.canvas[1] as f32)
            .min(1.0);
        if scale <= 0.0 {
            return None;
        }
        let size = [self.canvas[0] as f32 * scale, self.canvas[1] as f32 * scale];
        Some(SpriteInstance {
            position: [
                (view[0] as f32 - size[0]) / 2.0 + f32::from(frame.offset[0]) * scale + camera[0],
                (view[1] as f32 - size[1]) / 2.0 + f32::from(frame.offset[1]) * scale + camera[1],
            ],
            size,
            uv_origin: [frame.atlas_x as f32 / self.atlas[0] as f32, 0.0],
            uv_size: [
                frame.size[0] as f32 / self.atlas[0] as f32,
                frame.size[1] as f32 / self.atlas[1] as f32,
            ],
            depth: 0.00022,
            tint: [1.0; 3],
            alpha: 1.0,
            ..Default::default()
        })
    }
}

fn result_view(kind: HouseOutcomeKind, campaign: bool) -> (usize, &'static str) {
    match (campaign, kind) {
        (true, HouseOutcomeKind::Victory) => (0, "TXT_SCENARIO_WON"),
        (true, HouseOutcomeKind::Defeat) => (1, "TXT_SCENARIO_LOST"),
        (false, HouseOutcomeKind::Victory) => (2, "TXT_VICTORIOUS"),
        (false, HouseOutcomeKind::Defeat) => (3, "TXT_LOST"),
    }
}

pub(crate) fn visible_verdict(match_state: &MatchState) -> Option<HouseOutcomeKind> {
    local_outcome(match_state).filter(|_| {
        crate::app::presentation::field_parts::shows(
            &match_state.match_presentation,
            crate::ui::field_layout::FieldPart::Banner,
        )
    })
}

pub(crate) struct BannerHuds {
    picture: crate::app::presentation::picture_hud::PictureHud,
    text: crate::app::presentation::text_hud::TextHud,
}

impl Default for BannerHuds {
    fn default() -> Self {
        Self {
            picture: Default::default(),
            text: crate::app::presentation::text_hud::TextHud::named(BANNER),
        }
    }
}

const BANNER: &str = "Banner";

impl BannerHuds {

    pub(crate) fn clear(&mut self) {
        self.picture.begin();
        self.picture.finish();
        self.text.begin();
    }
}

pub(crate) fn instances(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    outcome_kind: HouseOutcomeKind,
    huds: &mut BannerHuds,
) -> (Vec<SpriteInstance>, Vec<SpriteInstance>) {
    let quad = banner_quad(
        platform,
        renderer,
        screen,
        match_state,
        process_assets,
        persistence,
        outcome_kind,
    );
    huds.picture.begin();
    huds.picture.part(BANNER);
    huds.text.begin();
    let font = &renderer.bit_font;
    let result = match quad {
        BannerQuad::Picture(quad, camera) => {
            let [x, y] = [quad.position[0] - camera[0], quad.position[1] - camera[1]];
            huds.picture.picture(
                crate::app::presentation::picture_hud::covering(x, y, quad.size[0], quad.size[1]),
                quad,
            );
            (huds.picture.finish().to_vec(), Vec::new())
        }
        BannerQuad::Text(text, origin, camera) => {
            huds.picture.finish();
            huds.text.text_tinted(
                jimao_gui::Rect::new(
                    origin[0],
                    origin[1],
                    font.text_width(&text) as i32,
                    font.cell_height() as i32,
                ),
                &text,
                [origin[0] as f32 + camera[0], origin[1] as f32 + camera[1]],
                crate::app::presentation::text_hud::rgb([255; 3]),
                0.00022,
                None,
                Some([1.0; 3]),
            );
            huds.text.finish(font);
            (Vec::new(), huds.text.glyphs().copied().collect())
        }
    };
    result
}

enum BannerQuad {
    Picture(SpriteInstance, [f32; 2]),
    Text(String, [i32; 2], [f32; 2]),
}

fn banner_quad(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    outcome_kind: HouseOutcomeKind,
) -> BannerQuad {
    let campaign = !match_state
        .sim_runtime
        .presentation()
        .is_some_and(|runtime| runtime.simulation.session().game_mode_nonzero());
    let (frame, label) = result_view(outcome_kind, campaign);
    use crate::app::presentation::field_parts;
    use crate::ui::field_layout::FieldPart;

    let [_, _, width, height] = field_parts::rect(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
        FieldPart::Banner,
    );
    let view = [width, height];
    let camera = field_parts::lane_camera(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
        FieldPart::Banner,
    );
    if let Some(quad) = active_art(match_state, &persistence.options_profile)
        .and_then(|art| art.fit_quad(view, camera))
    {
        return BannerQuad::Picture(quad, camera);
    }
    if let Some(quad) = match_state
        .match_presentation
        .outcome_banner_side_art
        .as_ref()
        .or(renderer.outcome_banner_art.as_ref())
        .and_then(|art| art.quad(frame, view, camera))
    {
        return BannerQuad::Picture(quad, camera);
    }
    let text = process_assets.csf_text(label);
    let font = &renderer.bit_font;
    let origin = centered_origin(
        view,
        [font.text_width(&text) as i32, font.cell_height() as i32],
    );
    BannerQuad::Text(text, origin, camera)
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn a_victory_keeps_its_banner_after_the_house_clears_won() {
        use crate::sim::house_state::HouseState;
        use crate::sim::runtime::SimRuntime;
        use crate::sim::scenario_session::ScenarioGameMode;
        use crate::sim::world::{FrameEffects, Simulation, TickLane};
        let mut sim = Simulation::with_seed(0x004F_8657);
        let owner = sim.intern("Human");
        let mut house = HouseState::new(owner, 0, None, true, 0, 10);
        assert!(house.accept_win_result(0, 0, false));
        sim.houses_mut_for_test().register(house);
        sim.session_mut_for_test()
            .set_game_mode(ScenarioGameMode::Skirmish);
        sim.session_mut_for_test()
            .set_current_house_for_test(Some(owner));
        assert_eq!(sim_outcome(&sim), Some(HouseOutcomeKind::Victory));
        let mut runtime = SimRuntime::from_simulation(sim);
        runtime
            .advance_frame(&[], 67, TickLane::Ordinary, &mut FrameEffects::default())
            .unwrap();
        assert!(!runtime.simulation.houses()[&owner].has_won());
        assert_eq!(
            sim_outcome(&runtime.simulation),
            Some(HouseOutcomeKind::Victory)
        );
    }

    #[test]
    fn retail_result_art_is_bound_as_native_ui_shp_and_palette() {
        let Some((_directory, assets)) = crate::rules::retail_ini_fixture::retail_assets() else {
            return;
        };
        let shp = ShpFile::from_bytes(
            assets
                .get_ref("GRFXTXT.SHP")
                .expect("InitGame literal shape"),
        )
        .unwrap();
        let palette = Palette::from_bytes(
            assets
                .get_ref("GRFXTXT.PAL")
                .expect("InitGame literal palette"),
        )
        .unwrap();
        assert!(shp.frames.len() >= 4, "Flag bodies select frames0..3");
        for index in 0..4 {
            let rgba = shp.frame_to_rgba(index, &palette).unwrap();
            assert_eq!(
                rgba.len(),
                usize::from(shp.frames[index].frame_width)
                    * usize::from(shp.frames[index].frame_height)
                    * 4
            );
            assert!(rgba.as_chunks::<4>().0.iter().any(|pixel| pixel[3] != 0));
        }
    }
}
