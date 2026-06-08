use super::launcher_options::surface::{ACCENT, MUTED, Surface};
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::frontend::state::FrontendState;
use crate::app::input::sound::DIALOG;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::i18n::tr;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::sound::{self, SoundButton, SoundControl};

pub(crate) fn render_sound_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<()> {
    let layout = crate::app::input::sound::sync(platform, renderer, frontend, match_state, persistence)
        .ok_or_else(|| anyhow::anyhow!("Audio settings geometry is not available"))?;
    let presentation = &match_state.match_presentation;
    let dialog = presentation.sound_dialog.as_ref()
        .ok_or_else(|| anyhow::anyhow!("Audio settings are closed"))?;
    let frame = crate::app::state::sidebar_frame(
        platform, persistence, renderer, &frontend.screen, &presentation.sidebar_layout_spec,
    );
    let (width, height) = frame.layout_size();
    let font_size = (height as f32 / 42.0).clamp(12.0, 19.0);
    let mut paint = Surface::new(renderer, Some(frame), font_size)
        .ok_or_else(|| anyhow::anyhow!("JIMAO audio artwork is not available"))?;
    paint.panel(RectPx::new(18, 18, width as i32 - 36, height as i32 - 36));
    paint.heading(&tr("JIM:HeadquartersSettingsAudio"), layout.title);
    paint.fill(
        RectPx::new(layout.title.x, layout.title.y + layout.title.h + 3, layout.title.w, 1),
        ACCENT, 0.55, 0.58,
    );
    let ui = (DIALOG.ui)(presentation).ok_or_else(|| anyhow::anyhow!("Audio dialog controls are missing"))?;
    let root = ui.root_in(sound::DIALOG);
    let gui = ui.gui();
    let positions = dialog.positions();
    for (index, label) in [
        "JIM:HeadquartersSettingsMusic", "JIM:HeadquartersSettingsEffects", "JIM:HeadquartersSettingsVoice",
    ].into_iter().enumerate() {
        let rect = layout.labels[index];
        paint.line(&tr(label), rect, font_size, MUTED, true, TextAlign::Left);
        paint.line(&format!("{}%", positions[index] * 10), rect, font_size, ACCENT, true, TextAlign::Right);
    }
    for id in SoundControl::ALL {
        let Some(node) = root.and_then(|root| gui.find_id(root, i32::from(id.id()))) else { continue; };
        let label = if id == SoundControl::Button(SoundButton::Back) {
            tr("JIM:HqBack")
        } else {
            sound::caption(id.id()).map(|(key, fallback)| process_assets.csf_label(key, fallback)).unwrap_or_default()
        };
        paint.control(gui, node, RETAIL_SCALE, &label, id == SoundControl::Button(SoundButton::Play),
            (id == SoundControl::Button(SoundButton::Play)).then_some(dialog.selected_theme().is_some()));
    }
    if let Some(help) = crate::app::input::dialog_page::help(ui, None) {
        paint.help(&process_assets.csf_text(help), layout.footer);
    }
    paint.draw(renderer, encoder, destination, Scene::Frontline, "JIMAO battle audio");
    Ok(())
}
