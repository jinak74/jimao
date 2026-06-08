use super::launcher_options::surface::{ACCENT, MUTED, Surface};
use crate::app::frontend::headquarters_art::Scene;
use crate::app::frontend::headquarters_typography::TextAlign;
use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::i18n::tr;
use crate::ui::main_menu_dialogs::options::Category;
use crate::ui::shell::geom::{RETAIL_SCALE, RectPx};
use crate::ui::shell::pause_menu::{
    INTERNET_CAPTIONS, INTERNET_GROUP_LABEL, INTERNET_VALUES, InternetSlider, KEYBOARD_LABEL,
    PauseMenuButton, PauseMenuButtonState,
};

pub(crate) fn render_pause_menu_shell(
    platform: &mut PlatformState,
    renderer: &mut RendererState,
    frontend: &FrontendState,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
    buttons: [PauseMenuButtonState; 8],
) -> anyhow::Result<()> {
    let (layout, page_layout) = crate::app::input::pause_menu::sync(
        platform, renderer, frontend, match_state, persistence, &buttons,
    ).ok_or_else(|| anyhow::anyhow!("Pause settings geometry is not available"))?;
    let frame = crate::app::state::sidebar_frame(
        platform, persistence, renderer, &frontend.screen,
        &match_state.match_presentation.sidebar_layout_spec,
    );
    let (width, height) = frame.layout_size();
    let (width, height) = (width as i32, height as i32);
    let font_size = (height as f32 / 42.0).clamp(12.0, 19.0);
    let mut paint = Surface::new(renderer, Some(frame), font_size)
        .ok_or_else(|| anyhow::anyhow!("JIMAO settings artwork is not available"))?;
    let presentation = &match_state.match_presentation;
    let caption = |(key, fallback): (&str, &str)| process_assets.csf_label(key, fallback);
    let shared_pause = crate::app::input::pause_menu::multiplayer_control(match_state)
        .map(|control| control.caption);
    let root = presentation.dialog_ui.root_in(layout.template.dialog());
    let gui = presentation.dialog_ui.gui();
    paint.panel(RectPx::new(20, 18, (width - 40).max(0), (height - 36).max(0)));
    let heading = page_layout.as_ref().map_or_else(
        || caption(layout.template.title().caption()),
        |page| if page.category == Category::GameControls { tr("JIM:HqSettings") }
            else { process_assets.csf_label(page.category.heading(), tr("JIM:HqSettings").as_str()) },
    );
    paint.heading(&heading, layout.title);
    paint.fill(RectPx::new(layout.title.x, layout.title.y + layout.title.h + 3, layout.title.w, 1),
        ACCENT, 0.55, 0.58);

    for (button, _) in layout.buttons() {
        let Some(node) = root.and_then(|root| gui.find_id(root, i32::from(layout.template.id(button)))) else { continue; };
        let label = match button {
            PauseMenuButton::SharedPause => shared_pause.map(tr).unwrap_or_default(),
            PauseMenuButton::Resume if shared_pause.is_some() => tr("JIM:ReturnToGame"),
            PauseMenuButton::Keyboard => caption(KEYBOARD_LABEL),
            _ => layout.template.control(button).map(|control| caption(control.caption())).unwrap_or_default(),
        };
        paint.control(gui, node, RETAIL_SCALE, &label,
            matches!(button, PauseMenuButton::Resume | PauseMenuButton::GameControls),
            Some(buttons[button as usize].enabled));
    }
    if let Some(internet) = layout.internet {
        paint.line(&caption(INTERNET_GROUP_LABEL), internet.group, font_size, ACCENT, true, TextAlign::Left);
        for (index, slider) in InternetSlider::ALL.into_iter().enumerate() {
            if let Some(bounds) = layout.rect(INTERNET_CAPTIONS[index]) {
                paint.line(&caption(slider.caption()), bounds, font_size, MUTED, false, TextAlign::Left);
            }
            if let Some(bounds) = layout.rect(INTERNET_VALUES[index]) {
                paint.line(&caption(presentation.internet_pause.value_caption(slider)), bounds, font_size, ACCENT, true, TextAlign::Right);
            }
            if let Some(node) = root.and_then(|root| gui.find_id(root, i32::from(slider.id()))) {
                paint.control(gui, node, RETAIL_SCALE, "", false, None);
            }
        }
    }
    if let (Some(page_layout), Some(page)) = (&page_layout, &presentation.options_page) {
        super::launcher_options::headquarters::paint_options(&mut paint, &page.dialog, page_layout);
    }
    let setting_help = presentation.options_page.as_ref().and_then(|p| p.dialog.shell_status_help());
    let help = setting_help.or_else(|| crate::app::input::pause_menu::hovered_help(presentation));
    if let Some(help) = help {
        paint.help(&process_assets.csf_text(help), layout.footer);
    }
    paint.draw(renderer, encoder, destination, Scene::Frontline, "JIMAO battle options");
    Ok(())
}
