use super::{CAMPAIGN_LIST, CAMPAIGN_PAGE, DIFFICULTY_SLIDER, LOAD_BUTTON};
use crate::rules::ares_ui_settings::CampaignListSettings;
use crate::rules::campaigns::CampaignRegistry;
use crate::ui::shell::geom::RectPx;
use crate::ui::shell::menu_page::{MenuPageButtonSpec, MenuPageSpec};
use jimao_gui::shell::list::list_box_rect;
use jimao_gui::{NodeKind, NodeSpec, Prop, Value};

pub const PAGE: MenuPageSpec = MenuPageSpec {
    stacked: &[MenuPageButtonSpec::new(
        LOAD_BUTTON,
        122,
        "GUI:PlayMission",
        "STT:CampaignButtonLoad",
    )],
    ..CAMPAIGN_PAGE
};

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AresCampaignList {
    settings: CampaignListSettings,
    campaigns: Vec<usize>,
}

impl AresCampaignList {
    pub fn new(settings: CampaignListSettings, campaigns: Option<&CampaignRegistry>) -> Self {
        let campaigns = campaigns
            .into_iter()
            .flat_map(CampaignRegistry::iter)
            .enumerate()
            .filter(|(_, campaign)| !campaign.debug_only() || settings.show_debug())
            .map(|(index, _)| index)
            .collect();
        Self {
            settings,
            campaigns,
        }
    }

    pub fn campaigns(&self) -> &[usize] {
        &self.campaigns
    }

    pub fn campaign(&self, row: usize) -> Option<usize> {
        self.campaigns.get(row).copied()
    }

    pub fn shows_summary(&self) -> bool {
        self.settings.show_summary()
    }

    pub fn node(&self) -> NodeSpec {
        let rows = i32::try_from(self.campaigns.len()).unwrap_or(i32::MAX);
        NodeSpec::new(NodeKind::List)
            .id(CAMPAIGN_LIST.into())
            .tooltip("STT:CampaignList")
            .with(Prop::RowCount, Value::Int(rows))
    }
}

const WORK_AREA_WIDTH: i32 = 632;
const INITIAL_HEIGHT: i32 = 40;
const ITEM_HEIGHT: i32 = 19;
const SLIDER_WIDTH: i32 = 272;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ListLayout {

    pub caption: RectPx,

    pub list: RectPx,
    pub slider: RectPx,

    pub difficulty_label: RectPx,

    pub difficulty_value: RectPx,

    pub summary: Option<RectPx>,
}

impl ListLayout {

    pub fn new(list: &AresCampaignList) -> Self {
        let rows = list.settings.rows();
        let visible = i32::try_from(list.campaigns.len()).unwrap_or(i32::MAX);
        let scrollbar = if visible <= rows { 2 } else { 12 };
        let width = 60 * WORK_AREA_WIDTH / 100;
        let left = (WORK_AREA_WIDTH - width) / 2;
        let height = 2 + ITEM_HEIGHT * rows;
        let slider_left = (WORK_AREA_WIDTH - SLIDER_WIDTH) / 2;
        let slider_top = INITIAL_HEIGHT + height + 59;
        let label = |x| RectPx::new(x, slider_top + 26, SLIDER_WIDTH / 2, 20);
        Self {
            caption: RectPx::new(left, INITIAL_HEIGHT, width, 20),
            list: RectPx::new(left, INITIAL_HEIGHT + 30, width - scrollbar, height),
            slider: RectPx::new(slider_left, slider_top, SLIDER_WIDTH, 22),
            difficulty_label: label(slider_left),
            difficulty_value: label(WORK_AREA_WIDTH / 2),
            summary: list
                .shows_summary()
                .then(|| RectPx::new(left, slider_top + 65, width, 120)),
        }
    }

    pub(super) fn move_left(&mut self, by: i32) {
        let windows = [
            &mut self.caption,
            &mut self.list,
            &mut self.slider,
            &mut self.difficulty_label,
            &mut self.difficulty_value,
        ];
        for window in windows.into_iter().chain(&mut self.summary) {
            window.x -= by;
        }
    }

    pub fn control_rect(&self, id: u16) -> Option<RectPx> {
        match id {
            CAMPAIGN_LIST => Some(list_box_rect(self.list)),
            DIFFICULTY_SLIDER => Some(self.slider),
            _ => None,
        }
    }
}

jimao_gui::scaled_rects!(ListLayout {
    caption,
    list,
    slider,
    difficulty_label,
    difficulty_value,
    summary
});
