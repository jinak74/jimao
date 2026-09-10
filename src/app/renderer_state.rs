use crate::render::batch::BatchRenderer;
use crate::render::bit_font::BitFont;
use crate::render::gpu::GpuContext;
use crate::ui::game_screen::GameScreen;

pub(crate) struct RendererState {
    pub(crate) gpu: GpuContext,
    pub(crate) batch_renderer: BatchRenderer,
    pub(crate) headquarters_art: Option<crate::app::frontend::headquarters_art::HeadquartersArt>,
    pub(crate) battle_hud_art: crate::render::battle_hud_art::BattleHudAtlas,
    pub(crate) battle_hud_custom_art: Option<(u64, Option<crate::render::battle_hud_art::BattleHudAtlas>)>,
    pub(crate) performance_overlay:
        crate::app::diagnostics::performance_overlay::PerformanceOverlay,
    pub(crate) terrain_draw_renderer: crate::render::terrain_draw::TerrainDrawRenderer,

    pub(crate) pass_log: crate::app::presentation::render::FramePassLog,
    pub(crate) combat_light_renderer: crate::render::combat_light::CombatLightRenderer,

    pub(crate) screen_presentation: crate::render::screen_presentation::ScreenPresentationPass,

    pub(crate) instance_pool: crate::render::batch::InstanceBufferPool,

    pub(crate) depth_view: wgpu::TextureView,

    pub(crate) shell_surface_presenter: crate::render::shell_surface_present::ShellSurfacePresenter,

    pub(crate) upscale_pass: Option<crate::render::upscale_pass::UpscalePass>,

    pub(crate) sidebar_surface: Option<crate::app::presentation::sidebar_surface::SidebarSurface>,

    pub(crate) in_game_shell_surface: Option<crate::render::scaled_copy::ScaledSurface>,

    pub(super) status_screen_fill: crate::render::batch::BatchTexture,

    pub(crate) status_card_glow: crate::render::batch::BatchTexture,

    pub(crate) bit_font: BitFont,

    pub(crate) window_ui: crate::app::presentation::window_ui::WindowUi,

    pub(crate) outcome_banner_art:
        Option<crate::app::presentation::outcome_banner::OutcomeBannerArt>,

    pub(crate) vxl_pose_frame_cache:
        std::cell::RefCell<crate::render::unit_pose_cache::VxlPoseFrameCache>,

    pub(crate) model_frame: std::cell::RefCell<crate::render::model_draw::ModelFrame>,

    pub(crate) retail_screenshot_frame_cache: crate::render::screenshot::PresentedFrameCache,

    pub(crate) terrain_picture: crate::app::presentation::render::terrain_picture::TerrainPicture,

    pub(crate) native_z_seed: crate::render::native_z::ZSeed,

    pub(crate) hd_voxels_seen: bool,

    pub(crate) hd_art_zoom_pending: bool,
}

impl RendererState {
    pub(crate) fn sync_battle_hud_art(&mut self, mods: &crate::app::mods::Mods) {
        let revision = mods.battle_hud_revision();
        if revision == 0 {
            self.battle_hud_custom_art = None;
            return;
        }
        if self.battle_hud_custom_art.as_ref().is_some_and(|(known, _)| *known == revision) {
            return;
        }
        let custom = crate::render::battle_hud_art::BattleHudAtlas::load(
            &self.gpu,
            &self.batch_renderer,
            mods.battle_hud(),
        );
        let art = match custom {
            Ok(art) => Some(art),
            Err(error) => {
                log::warn!("Could not load MOD battle HUD art: {error:#}");
                None
            }
        };
        self.battle_hud_custom_art = Some((revision, art));
    }

    pub(crate) fn battle_hud_art(&self) -> &crate::render::battle_hud_art::BattleHudAtlas {
        self.battle_hud_custom_art
            .as_ref()
            .and_then(|(_, art)| art.as_ref())
            .unwrap_or(&self.battle_hud_art)
    }


    pub(crate) fn render_size(&self, screen: &GameScreen) -> (u32, u32) {
        render_dimensions(
            screen,
            (self.gpu.config.width, self.gpu.config.height),
            self.upscale_pass
                .as_ref()
                .map(|up| (up.src_width(), up.src_height())),
        )
    }

    pub(crate) fn render_width(&self, screen: &GameScreen) -> u32 {
        self.render_size(screen).0
    }

    pub(crate) fn render_height(&self, screen: &GameScreen) -> u32 {
        self.render_size(screen).1
    }

    pub(crate) fn match_zoom_pass(
        &self,
        screen: &GameScreen,
    ) -> Option<&crate::render::upscale_pass::UpscalePass> {
        (*screen == GameScreen::InGame)
            .then_some(self.upscale_pass.as_ref())
            .flatten()
    }

    pub(crate) fn tactical_zoom(
        &self,
        screen: &GameScreen,
    ) -> Option<crate::ui::main_menu_dialogs::options::ZoomGeometry> {
        self.match_zoom_pass(screen).map(|pass| pass.geometry())
    }

    pub(crate) fn frame_scale(&self, screen: &GameScreen) -> f32 {
        self.tactical_zoom(screen).map_or(1.0, |zoom| zoom.scale())
    }

    pub(crate) fn composition_size(&self, screen: &GameScreen) -> (u32, u32) {
        self.tactical_zoom(screen)
            .map_or_else(|| self.render_size(screen), |zoom| zoom.frame_size())
    }

    pub(crate) fn frame_to_composition(
        &self,
        screen: &GameScreen,
        rect: (u32, u32, u32, u32),
    ) -> [u32; 4] {
        scale_frame_rect(
            self.frame_scale(screen),
            self.composition_size(screen),
            rect,
        )
    }

    pub(crate) fn game_frame_texture(&self) -> &wgpu::Texture {
        self.combat_light_renderer.composition_texture()
    }

    pub(crate) fn copy_game_frame_to(
        &self,
        encoder: &mut wgpu::CommandEncoder,
        destination: &wgpu::Texture,
    ) {
        let source = self.game_frame_texture();
        debug_assert_eq!(destination.size(), source.size());
        encoder.copy_texture_to_texture(
            wgpu::TexelCopyTextureInfo {
                texture: source,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyTextureInfo {
                texture: destination,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            source.size(),
        );
    }
}

pub(crate) fn scale_frame_rect(
    scale: f32,
    (target_width, target_height): (u32, u32),
    (x, y, width, height): (u32, u32, u32, u32),
) -> [u32; 4] {
    let edge = |v: u32, limit: u32| ((v as f32 * scale).round() as u32).min(limit);
    let left = edge(x, target_width);
    let top = edge(y, target_height);
    let right = edge(x.saturating_add(width), target_width);
    let bottom = edge(y.saturating_add(height), target_height);
    [left, top, right - left, bottom - top]
}

fn render_dimensions(
    screen: &GameScreen,
    window: (u32, u32),
    tactical_source: Option<(u32, u32)>,
) -> (u32, u32) {
    match screen {
        GameScreen::MainMenu | GameScreen::MissionResult { .. } => window,
        GameScreen::Loading | GameScreen::InGame => tactical_source.unwrap_or(window),
    }
}
