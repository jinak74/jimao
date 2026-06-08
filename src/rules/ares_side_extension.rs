#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct AresSideExtension {

    pub default_disguise: Option<Option<String>>,

    pub crew: Option<Option<String>>,

    pub engineer: Option<Option<String>>,

    pub technician: Option<Option<String>>,

    pub survivor_divisor: Option<i32>,

    pub base_defenses: Option<Vec<String>>,

    pub base_defense_counts: Option<Vec<i32>>,

    pub paradrop_types: Option<Vec<String>>,

    pub paradrop_num: Option<Vec<i32>>,

    pub paradrop_aircraft: Option<Option<String>>,

    pub parachute_anim: Option<Option<String>>,

    pub tooltip_color: [u8; 3],

    pub message_text_color_index: i32,

    pub sidebar_mix_file_index: i32,

    pub sidebar_yuri_file_names: bool,

    pub eva_voice_index: i32,

    pub hunter_seeker: Option<Option<String>>,

    pub campaign_score_background: Option<String>,

    pub campaign_score_transition: Option<String>,

    pub campaign_score_animation: Option<String>,

    pub campaign_score_palette: Option<String>,

    pub multiplayer_score_background: Option<String>,

    pub multiplayer_score_bars: Option<String>,

    pub multiplayer_score_palette: Option<String>,

    pub campaign_score_under_par_theme: Option<String>,

    pub campaign_score_over_par_theme: Option<String>,

    pub multiplayer_score_win_theme: Option<String>,

    pub multiplayer_score_lose_theme: Option<String>,

    pub graphical_text_image: Option<String>,

    pub graphical_text_palette: Option<String>,

    pub dialog_background_image: Option<String>,

    pub dialog_background_palette: Option<String>,
}

impl AresSideExtension {

    pub fn score_art(&self) -> crate::rules::ruleset::SideScoreArt<'_> {
        crate::rules::ruleset::SideScoreArt {
            campaign_background: self.campaign_score_background.as_deref(),
            campaign_transition: self.campaign_score_transition.as_deref(),
            campaign_animation: self.campaign_score_animation.as_deref(),
            campaign_palette: self.campaign_score_palette.as_deref(),
            multiplayer_background: self.multiplayer_score_background.as_deref(),
            multiplayer_bars: self.multiplayer_score_bars.as_deref(),
            multiplayer_palette: self.multiplayer_score_palette.as_deref(),
        }
    }

    pub fn score_theme(&self, theme: crate::rules::ruleset::ScoreTheme) -> Option<&str> {
        let field = match theme {
            crate::rules::ruleset::ScoreTheme::Campaign { over_par: false } => {
                &self.campaign_score_under_par_theme
            }
            crate::rules::ruleset::ScoreTheme::Campaign { over_par: true } => {
                &self.campaign_score_over_par_theme
            }
            crate::rules::ruleset::ScoreTheme::Multiplayer { defeated: false } => {
                &self.multiplayer_score_win_theme
            }
            crate::rules::ruleset::ScoreTheme::Multiplayer { defeated: true } => {
                &self.multiplayer_score_lose_theme
            }
        };
        field.as_deref()
    }

    pub fn dialog_background(&self) -> Option<(&str, &str)> {
        let image = self.dialog_background_image.as_deref()?;
        let palette = self.dialog_background_palette.as_deref()?;
        (!image.is_empty() && !palette.is_empty()).then_some((image, palette))
    }
}

impl Default for AresSideExtension {
    fn default() -> Self {
        Self {
            default_disguise: None,
            crew: None,
            engineer: None,
            technician: None,
            survivor_divisor: None,
            base_defenses: None,
            base_defense_counts: None,
            paradrop_types: None,
            paradrop_num: None,
            paradrop_aircraft: None,
            parachute_anim: None,

            tooltip_color: [0, 0, 0],
            message_text_color_index: 0,
            sidebar_mix_file_index: 0,
            sidebar_yuri_file_names: false,
            eva_voice_index: -1,
            hunter_seeker: None,
            campaign_score_background: None,
            campaign_score_transition: None,
            campaign_score_animation: None,
            campaign_score_palette: None,
            multiplayer_score_background: None,
            multiplayer_score_bars: None,
            multiplayer_score_palette: None,
            campaign_score_under_par_theme: None,
            campaign_score_over_par_theme: None,
            multiplayer_score_win_theme: None,
            multiplayer_score_lose_theme: None,
            graphical_text_image: None,
            graphical_text_palette: None,
            dialog_background_image: None,
            dialog_background_palette: None,
        }
    }
}
