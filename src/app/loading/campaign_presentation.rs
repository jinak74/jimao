use super::composition::{loading_art_viewport_size, loading_authored_size, loading_base_origin};
use crate::assets::csf_file::CsfFile;
use crate::render::loading_screen_chrome::LoadingScreenWidth;
use crate::rules::campaign_loading::CampaignLoadingMetadata;
use crate::ui::shell::geom::{RectPx, ShellScale};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CampaignLoadingLayout {
    pub title: RectPx,
    pub body: RectPx,
    pub bar: RectPx,
    pub progress_point: [i32; 2],
}

impl CampaignLoadingLayout {

    pub(crate) fn scaled(self, scale: ShellScale) -> Self {
        Self {
            title: scale.scale_rect(self.title),
            body: scale.scale_rect(self.body),
            bar: scale.scale_rect(self.bar),
            progress_point: scale.scale_point(self.progress_point),
        }
    }

    pub(crate) fn for_authored_size(authored: [u32; 2]) -> Self {
        let [x, y] = loading_base_origin(authored);
        let [art_width, art_height] = loading_art_viewport_size(authored[0]);
        let title = RectPx::new(x, y, art_width, 40);
        let body = RectPx::new(x, y + 40, art_width, art_height - 80);
        let bar = RectPx::new(x, body.y + body.h, art_width, 40);
        let meter_offset_x = if authored[0] == super::composition::NARROW_LOADING_SCREEN_WIDTH {
            84
        } else {
            164
        };
        Self {
            title,
            body,
            bar,
            progress_point: [bar.x + meter_offset_x, bar.y + 7],
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct CampaignLoadingPresentation {
    pub width: LoadingScreenWidth,
    pub layout: CampaignLoadingLayout,
    pub background_name: String,
    pub background_palette_name: String,
    pub title: Option<String>,
    pub briefing: Option<String>,
    pub title_origin: [i32; 2],
    pub briefing_origin: [i32; 2],
}

impl CampaignLoadingPresentation {

    pub(crate) fn new(
        metadata: &CampaignLoadingMetadata,
        csf: &CsfFile,
        render_size: [u32; 2],
        scale: ShellScale,
    ) -> Self {
        let authored = loading_authored_size(render_size, scale);
        let width = LoadingScreenWidth::for_render_width(authored[0]);
        let (background_name, brief_location) = match width {
            LoadingScreenWidth::W640 => (
                metadata.background_name_640(),
                metadata.brief_location_640(),
            ),
            LoadingScreenWidth::W800 => (
                metadata.background_name_800(),
                metadata.brief_location_800(),
            ),
        };
        let layout = CampaignLoadingLayout::for_authored_size(authored);
        let localize = |key: &str| {
            (!background_name.is_empty() && !key.is_empty()).then(|| csf.text(key).into_owned())
        };
        Self {
            width,
            layout: layout.scaled(scale),
            background_name: background_name.to_owned(),
            background_palette_name: metadata.background_palette_name().to_owned(),
            title: localize(metadata.load_message_key()),
            briefing: localize(metadata.load_briefing_key()),
            title_origin: scale.scale_point([layout.title.x + 10, layout.title.y + 10]),
            briefing_origin: scale.scale_point([
                layout.body.x.wrapping_add(brief_location[0]),
                layout.body.y.wrapping_add(brief_location[1]),
            ]),
        }
    }

    pub(crate) const BRIEFING_WRAP_WIDTH: i32 = 400;

    pub(crate) const BRIEFING_BACKING_PADDING: i32 = 4;
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::CampaignLoadingLayout;
    use crate::ui::shell::geom::RectPx;
    use serde_json::Value;

}
