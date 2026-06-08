use anyhow::Result;

use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;

mod headquarters;

fn has_campaign_text(value: &str) -> bool {
    let value = value.trim();
    !value.is_empty() && !value.starts_with("MISSING:")
}

fn campaign_label(process_assets: &ProcessAssets, key: &str) -> Option<String> {
    let key = crate::ui::campaign_shell::headquarters_text_key(key.trim());
    if !has_campaign_text(key) {
        return None;
    }
    let text = if key.starts_with("JIM:") {
        crate::i18n::find(key)?
    } else {
        process_assets.csf.as_ref()?.get(key)?.to_owned()
    };
    (has_campaign_text(&text) && !text.trim().eq_ignore_ascii_case(key)).then_some(text)
}

fn campaign_summary(process_assets: &ProcessAssets, campaign: &str) -> Option<String> {
    let campaigns = process_assets.campaigns()?;
    let key = campaigns.get(campaigns.find_index(campaign)?)?.summary();
    campaign_label(process_assets, key)
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::has_campaign_text;

    #[test]
    fn campaign_labels_reject_missing_values_before_display() {
        for text in ["", " \t", "MISSING:''", " MISSING:'Brief:UNLOADED' "] {
            assert!(!has_campaign_text(text));
        }
        assert!(has_campaign_text("Protect the evacuation route."));
    }
}

pub(crate) fn render_campaign_page(
    _platform: &mut PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    _match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    _persistence: &PersistenceState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> Result<bool> {
    let Some(art) = renderer.headquarters_art.as_ref() else {
        return Ok(false);
    };
    Ok(headquarters::render(
        art,
        renderer,
        frontend,
        process_assets,
        encoder,
        destination,
    ))
}
