use crate::util::time::Instant;
use std::collections::{BTreeMap, HashMap};

use crate::app::process_assets::ProcessAssets;
use crate::map::houses::{HouseColorMap, HouseRoster};
use crate::map::overlay::TerrainObject;
use crate::map::terrain::TerrainGrid;
use crate::render::bridge_atlas::BridgeAtlas;
use crate::render::overlay_atlas::OverlayAtlas;
use crate::render::radar::minimap::MinimapRenderer;
use crate::render::selection_overlay::SelectionOverlay;
use crate::render::sidebar_cameo_atlas::SidebarCameoAtlas;
use crate::render::sidebar_chrome::SidebarChromeSet;
use crate::render::sprite_atlas::SpriteAtlas;
use crate::render::tile_atlas::TileAtlas;
use crate::render::unit_atlas::UnitAtlas;
use crate::rules::house_colors::{HouseColorIndex, RELATION_ALLY, RELATION_ENEMY, RELATION_SELF};
use crate::ui::sidebar::{SidebarChromeLayoutSpec, SidebarTab};

pub(crate) struct MatchPresentationState {
    pub(crate) unit_motion: super::unit_motion::UnitMotion,

    pub(crate) sinking_waterlines: std::cell::RefCell<crate::render::sinking::SinkingWaterlines>,

    pub(crate) voxel_images: std::cell::RefCell<crate::render::voxel_image_cache::VoxelImageCache>,

    pub(crate) zshape_skips: std::cell::RefCell<crate::render::zshape_skips::ZShapeSkips>,
    pub(crate) tile_atlas: Option<TileAtlas>,

    pub(crate) building_zshape: Option<crate::render::building_zshape::BuildingZShape>,
    pub(crate) unit_atlas: Option<UnitAtlas>,

    pub(crate) palette_set: Option<crate::render::palette_textures::PaletteSet>,

    pub(crate) surface_palette: std::cell::OnceCell<crate::assets::pal_file::Palette>,
    pub(crate) sprite_atlas: Option<SpriteAtlas>,

    pub(crate) atlas_growth: crate::render::entity_atlas_growth::EntityAtlasGrowth,

    pub(crate) atlas_check: crate::render::entity_atlas_growth::EntityAtlasCheck,

    pub(crate) atlas_refresh_owed: bool,
    pub(crate) overlay_atlas: Option<OverlayAtlas>,
    pub(crate) bridge_atlas: Option<BridgeAtlas>,
    pub(crate) sidebar_cameo_atlas: Option<SidebarCameoAtlas>,
    pub(crate) sidebar_chrome: Option<SidebarChromeSet>,

    pub(crate) outcome_banner_side_art:
        Option<crate::app::presentation::outcome_banner::OutcomeBannerArt>,

    pub(crate) ares_status_texts: Option<crate::app::presentation::sidebar_build::AresStatusTexts>,

    pub(crate) status_texts: StatusTexts,

    pub(crate) end_game_banner: Option<crate::app::presentation::outcome_banner::EndGameBanner>,
    pub(crate) outcome_banner_presentation:
        crate::app::presentation::outcome_banner::OutcomeBannerPresentation,
    pub(crate) software_cursor: Option<crate::app::presentation::render::SoftwareCursor>,
    pub(crate) terrain_grid: Option<TerrainGrid>,

    pub(crate) overlays: crate::app::presentation::overlay_index::OverlayRenderIndex,

    pub(crate) terrain_objects: Vec<TerrainObject>,

    pub(crate) overlay_names: BTreeMap<u8, String>,

    pub(crate) overlay_radar_colors: HashMap<(u8, u8), [u8; 3]>,

    pub(crate) house_color_map: HouseColorMap,
    pub(crate) house_roster: HouseRoster,

    pub(crate) relation_colors: bool,

    pub(crate) team_colors: bool,

    pub(crate) team_by_owner: Option<HashMap<String, Option<u8>>>,

    pub(crate) superweapon_building_timers: bool,

    pub(crate) convenience_help: bool,

    pub(crate) relation_color_map: Option<HouseColorMap>,

    pub(crate) relation_color_generation: u64,
    pub(crate) lighting: super::lighting::MatchLighting,
    pub(crate) line_trails: super::line_trails::LineTrails,
    pub(crate) lasers: super::lasers::Lasers,

    pub(crate) flying_credits: std::cell::RefCell<super::flying_credits::FlyingCredits>,
    pub(crate) talk_bubble: super::talk_bubble::TalkBubble,
    pub(crate) electric_bolts: super::electric_bolts::ElectricBolts,

    pub(crate) radiation_beams: super::radiation_beams::RadiationBeams,

    pub(crate) tactical_composite: super::tactical_composite::TacticalComposite,

    pub(crate) airstrike_shades: super::airstrike_lines::AirstrikeShades,

    pub(crate) placement_range_pulse: crate::app::presentation::radial_indicators::RangePulse,
    pub(crate) superweapon_range_pulse: crate::app::presentation::radial_indicators::RangePulse,

    pub(crate) detail: std::cell::RefCell<super::detail::DetailState>,

    pub(crate) ares_fps_counter: bool,

    pub(crate) pixel_fx: crate::render::pixel_fx_sparkles::PixelFxCells,

    pub(crate) hidden_super_anims: std::collections::BTreeSet<crate::sim::anim_class::AnimId>,

    pub(crate) super_timer_blinks: crate::app::presentation::super_timers::TimerBlinks,

    pub(crate) super_timer_next_flip_ms: Option<u64>,

    pub(crate) super_timer_dock: crate::app::presentation::super_timers::TimerDock,

    pub(crate) super_timer_frame: crate::app::presentation::super_timers::TimerFrame,

    pub(crate) outcome_banner_huds: crate::app::presentation::outcome_banner::BannerHuds,

    pub(crate) layout_edit_hud: crate::app::presentation::text_hud::TextHud,

    pub(crate) tooltip_hud: crate::app::presentation::text_hud::TextHud,

    pub(crate) message_hud: crate::app::presentation::text_hud::TextHud,

    pub(crate) super_timer_hud: crate::app::presentation::text_hud::TextHud,
    pub(crate) combat_lights: crate::app::presentation::combat_lights::CombatLightRuntime,

    pub(crate) screen_shake: super::screen_shake::ScreenShakeState,
    pub(crate) minimap: Option<MinimapRenderer>,

    pub(crate) radar_anim: Option<crate::render::radar::anim::RadarAnimState>,
    pub(crate) radar_movies: crate::app::radar_movie::RadarMovies,

    pub(crate) commander_feedback: crate::app::commander_feedback::CommanderFeedback,
    pub(crate) chrono_screen: crate::app::chrono_screen::ChronoScreenPresentation,
    pub(crate) scenario_pause: crate::app::match_runtime::scenario_pause::ScenarioPauseClock,

    pub(crate) radar_animation_source:
        Option<crate::render::sidebar_chrome::ResolvedSidebarChromeIdentity>,

    pub(crate) radar_content_insets: Option<[u32; 4]>,

    pub(crate) has_radar: bool,

    pub(crate) loaded_radar_housing:
        Option<crate::sim::snapshot::saved_local_view::SavedRadarHousing>,

    pub(crate) selection_overlay: Option<SelectionOverlay>,

    #[cfg(feature = "phobos")]
    pub(crate) digital_display_enabled: bool,

    #[cfg(feature = "phobos")]
    pub(crate) show_placement_preview: bool,

    #[cfg(feature = "phobos")]
    pub(crate) show_flash_on_selecting: bool,

    #[cfg(feature = "phobos")]
    pub(crate) center_pause_menu_background: bool,

    #[cfg(feature = "phobos")]
    pub(crate) show_power_plant_enhancer_range: bool,

    #[cfg(feature = "phobos")]
    pub(crate) placement_preview_art:
        std::cell::RefCell<super::placement_preview::PlacementPreviewArt>,

    #[cfg(feature = "phobos")]
    pub(crate) sw_sidebar: super::sw_sidebar::SwSidebarState,

    #[cfg(feature = "phobos")]
    pub(crate) sw_sidebar_art: Option<crate::render::sw_sidebar_art::SwSidebarArt>,

    pub(crate) beacon_art: Option<crate::render::beacon_art::BeaconArt>,

    pub(crate) shroud_buffer: Option<crate::render::shroud_buffer::ShroudBuffer>,

    pub(crate) theater_name: String,

    pub(crate) theater_ext: String,

    pub(crate) target_lines: crate::app::presentation::target_lines::TargetLineState,

    pub(crate) cached_cell_body_instances: Vec<crate::render::batch::SpriteInstance>,

    pub(crate) cached_terrain_instances: Vec<crate::render::batch::SpriteInstance>,

    pub(crate) power_bar_anim: crate::ui::sidebar::PowerBarAnimState,

    pub(crate) sidebar_gadget_state: crate::ui::sidebar::gadget_flash::SidebarGadgetState,

    pub(crate) in_game_chrome: crate::app::input::chrome_input::InGameChrome,

    pub(crate) sidebar_projection: crate::app::sidebar_projection::SidebarProjectionState,

    pub(crate) active_sidebar_tab: SidebarTab,

    pub(crate) sidebar_layout_spec: SidebarChromeLayoutSpec,

    pub(crate) match_layouts: crate::ui::match_layout::MatchLayoutFile,

    pub(crate) mod_layout_ini: Option<crate::rules::ini_parser::IniFile>,

    pub(crate) map_layout_parts: Vec<crate::ui::added_parts::AddedPart>,

    pub(crate) player_layout_text: Vec<u8>,

    pub(crate) layout_edit: Option<crate::app::input::layout_edit::LayoutEditState>,

    pub(crate) added_parts: std::sync::Arc<[crate::ui::added_parts::AddedPart]>,

    pub(crate) stock_parts: crate::app::presentation::layout_parts::StockParts,

    pub(crate) added_part_huds: crate::app::presentation::layout_parts::PartsHuds,

    pub(crate) minimap_hud: crate::app::presentation::picture_hud::AreaHud,

    pub(crate) chrome_paint: crate::app::presentation::sidebar_build::ChromePaint,

    pub(crate) sidebar_huds: crate::app::presentation::sidebar_build::SidebarHuds,

    pub(crate) added_grid_scroll: Vec<usize>,

    pub(crate) tooltips: crate::ui::tooltips::TooltipService,

    pub(crate) tooltip_epoch: Instant,

    pub(crate) message_list: crate::ui::messages::MessageList,

    pub(crate) chat: crate::app::input::chat::ChatState,

    pub(crate) beacons: crate::app::match_runtime::beacons::BeaconManager,

    pub(crate) in_game_menu: crate::ui::pause_menu::InGameMenuState,

    pub(crate) modal_latch: bool,
    pub(crate) pause_menu_has_saves: bool,

    pub(crate) dialog_ui: crate::ui::shell::controller::DialogController,

    pub(crate) connection_ui: crate::ui::shell::controller::DialogController,

    pub(crate) pause_menu_template: crate::ui::shell::pause_menu::PauseMenuTemplate,

    pub(crate) internet_pause: crate::app::input::pause_menu::InternetPauseControls,

    pub(crate) options_page: Option<crate::app::input::pause_menu::InGameOptionsPage>,

    pub(crate) options_page_category: Option<crate::ui::main_menu_dialogs::options::Category>,

    pub(crate) abort_secondary: crate::ui::shell::abort::AbortSecondary,
    pub(crate) sound_dialog: Option<crate::ui::shell::sound::SoundState>,

    pub(crate) diplomacy_page: crate::ui::shell::paging::RowPage,

    pub(crate) restate_text: String,
    pub(crate) saved_game_browser:
        Option<crate::ui::skirmish_shell::SavedSeedBrowserState<std::path::PathBuf>>,

    pub(crate) in_game_options: crate::ui::shell::in_game_options_state::InGameOptionsState,
}

impl MatchPresentationState {

    pub(crate) fn surface_palette(
        &self,
        assets: Option<&crate::assets::asset_manager::AssetManager>,
    ) -> Option<&crate::assets::pal_file::Palette> {
        if let Some(palette) = self.surface_palette.get() {
            return Some(palette);
        }
        let bytes = assets?.get_ref("palette.pal")?;
        let palette = crate::assets::pal_file::Palette::from_bytes(bytes).ok()?;
        Some(self.surface_palette.get_or_init(|| palette))
    }

    pub(crate) fn effective_house_color_map(&self) -> &HouseColorMap {
        self.relation_color_map
            .as_ref()
            .unwrap_or(&self.house_color_map)
    }

    pub(crate) fn colour_override(
        &self,
        sim: &crate::sim::world::Simulation,
        local_owner: Option<&str>,
        teams: Option<&HashMap<String, Option<u8>>>,
        enemy_teams: &crate::rules::team_colors::EnemyTeamPalette,
    ) -> Option<HouseColorMap> {
        if self.team_colors {
            team_house_colors(sim, &self.house_color_map, local_owner, teams, enemy_teams)
        } else if self.relation_colors {
            relation_house_colors(sim, &self.house_color_map, local_owner)
        } else {
            None
        }
    }

    pub(crate) fn set_colour_override(&mut self, map: Option<HouseColorMap>) {
        if map != self.relation_color_map {
            self.relation_color_map = map;
            self.relation_color_generation = self.relation_color_generation.wrapping_add(1);
        }
    }
}

pub(crate) fn relation_house_colors(
    sim: &crate::sim::world::Simulation,
    house_colors: &HouseColorMap,
    local_owner: Option<&str>,
) -> Option<HouseColorMap> {
    let local = local_owner?;
    let allied = crate::map::houses::ally_test(sim.house_alliances().as_map(), local);
    Some(
        house_colors
            .iter()
            .map(|(owner, &color)| {
                let color = if passive_house(sim, owner) {
                    color
                } else if owner.eq_ignore_ascii_case(local) {
                    RELATION_SELF
                } else if allied(owner.as_str()) {
                    RELATION_ALLY
                } else {
                    RELATION_ENEMY
                };
                (owner.clone(), color)
            })
            .collect(),
    )
}

pub(crate) fn team_house_colors(
    sim: &crate::sim::world::Simulation,
    house_colors: &HouseColorMap,
    local_owner: Option<&str>,
    teams: Option<&HashMap<String, Option<u8>>>,
    palette: &crate::rules::team_colors::EnemyTeamPalette,
) -> Option<HouseColorMap> {
    let local = local_owner?;
    let allied = crate::map::houses::ally_test(sim.house_alliances().as_map(), local);
    let team_of_owner = |owner: &str| teams.and_then(|teams| team_of(teams, owner));

    let ranks = crate::rules::team_colors::enemy_team_ranks(
        house_colors.keys().filter_map(|owner| {
            (!passive_house(sim, owner)
                && !owner.eq_ignore_ascii_case(local)
                && !allied(owner.as_str()))
            .then(|| team_of_owner(owner))
            .flatten()
        }),
        None,
    );

    let mut taken: Vec<HouseColorIndex> = ranks
        .values()
        .filter_map(|rank| palette.team_color(*rank))
        .collect();
    let mut teamless: Vec<&String> = house_colors
        .keys()
        .filter(|owner| {
            !passive_house(sim, owner)
                && !owner.eq_ignore_ascii_case(local)
                && !allied(owner.as_str())
                && team_of_owner(owner).is_none()
        })
        .collect();
    teamless.sort();
    let mut teamless_colors: HashMap<&str, HouseColorIndex> = HashMap::with_capacity(teamless.len());
    for owner in teamless {
        if let Some(color) = palette.teamless_color(owner, &taken) {
            taken.push(color);
            teamless_colors.insert(owner.as_str(), color);
        }
    }
    Some(
        house_colors
            .iter()
            .map(|(owner, &color)| {
                let color = if passive_house(sim, owner) {
                    color
                } else if owner.eq_ignore_ascii_case(local) {
                    RELATION_SELF
                } else if allied(owner.as_str()) {
                    RELATION_ALLY
                } else if let Some(entry) = team_of_owner(owner)
                    .and_then(|team| ranks.get(&team))
                    .and_then(|rank| palette.team_color(*rank))
                {
                    entry
                } else if let Some(&entry) = teamless_colors.get(owner.as_str()) {
                    entry
                } else {
                    RELATION_ENEMY
                };
                (owner.clone(), color)
            })
            .collect(),
    )
}

fn team_of(teams: &HashMap<String, Option<u8>>, owner: &str) -> Option<u8> {
    teams.get(&owner.to_ascii_uppercase()).copied().flatten()
}

fn passive_house(sim: &crate::sim::world::Simulation, owner: &str) -> bool {
    sim.interner().get(owner).is_none_or(|id| {
        sim.houses()
            .get(&id)
            .is_some_and(|house| house.multiplay_passive())
    }) || owner.eq_ignore_ascii_case("Neutral")
}

#[cfg(all(test, tests_app_presentation))]
mod relation_colour_tests {
    use super::*;
    use crate::rules::house_colors::HouseColorIndex;
    use crate::sim::house_state::HouseState;
    use crate::sim::world::Simulation;

    #[test]
    fn relation_colours_spare_passive_houses_and_observers() {
        let mut sim = Simulation::with_seed(1);
        let mut colors = HouseColorMap::new();
        for (index, name) in ["Player", "Friend", "Foe", "Civ"].into_iter().enumerate() {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            house.set_multiplay_passive_for_test(name == "Civ");
            sim.register_house(house);
            colors.insert(name.to_owned(), HouseColorIndex(index as u8 + 3));
        }
        sim.house_alliances_mut_for_test()
            .insert("PLAYER".into(), ["FRIEND".into()].into());

        let seen = relation_house_colors(&sim, &colors, Some("Player")).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Friend"], RELATION_ALLY);
        assert_eq!(seen["Foe"], RELATION_ENEMY);
        assert_eq!(seen["Civ"], colors["Civ"]);
        assert_eq!(relation_house_colors(&sim, &colors, None), None);
    }

    #[test]
    fn team_colours_keep_self_blue_and_split_enemies_by_team() {
        let mut sim = Simulation::with_seed(2);
        let mut colors = HouseColorMap::new();
        for (index, name) in ["Player", "Mate", "Rival", "Other", "Stray", "Civ"]
            .into_iter()
            .enumerate()
        {
            let id = sim.intern(name);
            let mut house = HouseState::new(id, index as i32, None, true, 0, 10);
            house.set_multiplay_passive_for_test(name == "Civ");
            sim.register_house(house);
            colors.insert(name.to_owned(), HouseColorIndex(index as u8 + 3));
        }
        sim.house_alliances_mut_for_test()
            .insert("PLAYER".into(), ["MATE".into()].into());

        let mut teams: HashMap<String, Option<u8>> = HashMap::new();
        teams.insert("PLAYER".into(), Some(0));
        teams.insert("MATE".into(), Some(0));
        teams.insert("RIVAL".into(), Some(1));
        teams.insert("OTHER".into(), Some(2));
        teams.insert("STRAY".into(), None);
        teams.insert("CIV".into(), Some(1));

        let palette = crate::rules::team_colors::EnemyTeamPalette::with_entries(&[
            HouseColorIndex(5),
            HouseColorIndex(7),
            HouseColorIndex(9),
        ]);
        let seen =
            team_house_colors(&sim, &colors, Some("Player"), Some(&teams), &palette).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF, "your own house stays blue");
        assert_eq!(seen["Mate"], RELATION_ALLY, "allies stay green");
        assert_eq!(
            seen["Rival"],
            palette.entries()[0],
            "first enemy team is red"
        );
        assert_eq!(
            seen["Other"],
            palette.entries()[1],
            "the second enemy team takes the next colour"
        );
        assert_eq!(
            seen["Stray"],
            palette.entries()[2],
            "a teamless enemy takes the colour no team holds"
        );

        assert_eq!(seen["Civ"], colors["Civ"]);

        assert_eq!(
            team_house_colors(&sim, &colors, None, Some(&teams), &palette),
            None
        );

        let mut teamless_player = teams.clone();
        teamless_player.insert("PLAYER".into(), None);
        let seen = team_house_colors(
            &sim,
            &colors,
            Some("Player"),
            Some(&teamless_player),
            &palette,
        )
        .unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Rival"], palette.entries()[0]);

        let seen = team_house_colors(&sim, &colors, Some("Player"), None, &palette).unwrap();
        assert_eq!(seen["Player"], RELATION_SELF);
        assert_eq!(seen["Mate"], RELATION_ALLY);
        for enemy in ["Rival", "Other", "Stray"] {
            assert!(
                palette.entries().contains(&seen[enemy]),
                "{enemy} takes a warm palette colour"
            );
        }

        let empty = crate::rules::team_colors::EnemyTeamPalette::default();
        let seen = team_house_colors(&sim, &colors, Some("Player"), Some(&teams), &empty).unwrap();
        assert_eq!(seen["Rival"], RELATION_ENEMY);
        assert_eq!(seen["Player"], RELATION_SELF);
    }
}

#[derive(Debug, Clone)]
pub(crate) struct StatusTexts {
    pub(crate) ready: String,
    pub(crate) hold: String,
    pub(crate) charging: String,
    pub(crate) active: String,
}

impl StatusTexts {
    pub(crate) fn resolve(process_assets: &ProcessAssets) -> Self {
        Self {
            ready: process_assets.csf_label("TXT_READY", "Ready"),
            hold: process_assets.csf_label("TXT_HOLD", "On Hold"),
            charging: process_assets.csf_label("TXT_CHARGING", "Charging"),
            active: process_assets.csf_label("TXT_FIRESTORM_ON", "Firestorm On"),
        }
    }
}

impl Default for StatusTexts {
    fn default() -> Self {
        Self {
            ready: "Ready".to_owned(),
            hold: "On Hold".to_owned(),
            charging: "Charging".to_owned(),
            active: "Firestorm On".to_owned(),
        }
    }
}
