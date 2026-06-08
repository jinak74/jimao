use super::gui_paint::HostRows;
use super::{
    SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F, SHELL_LABEL_TEXT_RGB,
};
use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::assets::csf_file::CsfFile;
use crate::i18n::tr;
use crate::render::bit_font::BitFont;
use crate::render::shell_text::{ShellTextDraw, TextRect};
use crate::skirmish_launch::{LaunchCountry, LaunchStartPosition};
use crate::ui::shell::geom::ShellScale;
use crate::ui::skirmish_shell::{
    COMBO_FACE_H, COMBO_TEXT_LEFT_INSET, ChooseMapModalLayout, RectPx, SkirmishAiRowType,
    SkirmishCheckboxId, SkirmishComboId, SkirmishComboItem, SkirmishCountryChoice, combo_text_rect,
};

pub(super) fn skirmish_ui_label(
    process_assets: &ProcessAssets,
    key: &str,
    fallback: &str,
) -> String {
    let app_key = match key {
        "GUI:SkirmishGame" => "JIM:HqSkirmish",
        "GUI:Battle" => "JIM:HqSkirmishBattle",
        "GUI:FreeForAll" => "JIM:HqSkirmishFreeForAll",
        "GUI:TeamGame" => "JIM:HqSkirmishTeamAlliance",
        "GUI:StartGame" => "JIM:HqSkirmishStartGame",
        "GUI:GameOptions" => "JIM:HqSkirmishGameOptions",
        "GUI:Back" => "JIM:HqBack",
        "GUI:Players" => "JIM:HqSkirmishPlayers",
        "GUI:Side" => "JIM:HqSkirmishSide",
        "GUI:Color" => "JIM:HqSkirmishColor",
        "GUI:StartPosition" => "JIM:HqSkirmishStartPosition",
        "GUI:Team" => "JIM:HqSkirmishTeam",
        "GUI:GameSpeed" => "JIM:HqSkirmishGameSpeed",
        "GUI:Credits" => "JIM:HqSkirmishCredits",
        "GUI:UnitCount" => "JIM:HqSkirmishUnitCount",
        "GUI:ShortGame" => "JIM:HqSkirmishShortGame",
        "GUI:MCVRepacks" => "JIM:HqSkirmishMcvRepacks",
        "GUI:CratesAppear" => "JIM:HqSkirmishCrates",
        "GUI:SuperWeaponsAllowed" => "JIM:HqSkirmishSuperWeapons",
        "GUI:BuildOffAlly" => "JIM:HqSkirmishBuildOffAlly",
        "GUI:None" => "JIM:HqSkirmishNone",
        "GUI:AIEasy" => "JIM:HqSkirmishAiEasy",
        "GUI:AINormal" => "JIM:HqSkirmishAiNormal",
        "GUI:AIHard" => "JIM:HqSkirmishAiHard",
        "GUI:RandomEx" => "JIM:HqSkirmishRandom",
        "GUI:SelectEngagement" => "JIM:HqSkirmishEngagement",
        "GUI:GameType" => "JIM:HqSkirmishGameType",
        "GUI:GameMap" => "JIM:HqSkirmishGameMap",
        "GUI:UseMap" => "JIM:HqSkirmishUseMap",
        "GUI:Cancel" => "JIM:HqSkirmishCancel",
        "GUI:CreateRandomMap" => "JIM:HqSkirmishCreateRandomMap",
        "GUI:OK" => "JIM:HqSkirmishOk",
        _ => key,
    };
    process_assets.csf_label(app_key, fallback)
}

pub(super) fn checkbox_label(id: SkirmishCheckboxId) -> (&'static str, &'static str) {
    match id {
        SkirmishCheckboxId::ShortGame0x54e => ("GUI:ShortGame", "Short Game"),
        SkirmishCheckboxId::McvRepacks0x693 => ("GUI:MCVRepacks", "MCV Repacks"),
        SkirmishCheckboxId::CratesAppear0x696 => ("GUI:CratesAppear", "Crates Appear"),
        SkirmishCheckboxId::SuperWeapons0x69a => ("GUI:SuperWeaponsAllowed", "Super Weapons"),
        SkirmishCheckboxId::BuildOffAlly0x69d => ("GUI:BuildOffAlly", "Build Off Ally"),
    }
}

fn team_label_spec(team: i32) -> (&'static str, &'static str) {
    match team {
        0 => ("LETTER_A", "A"),
        1 => ("LETTER_B", "B"),
        2 => ("LETTER_C", "C"),
        3 => ("LETTER_D", "D"),
        _ => ("GUI:NoneAsSymbols", "None"),
    }
}

pub(super) fn team_label(process_assets: &ProcessAssets, team: i32) -> String {
    room_team_label(team).unwrap_or_else(|| {
        let (key, fallback) = team_label_spec(team);
        process_assets.csf_label(key, fallback)
    })
}

fn room_team_label(team: i32) -> Option<String> {
    let team = u32::try_from(team)
        .ok()
        .filter(|team| *team >= u32::from(crate::skirmish_launch::NATIVE_TEAMS))?;
    Some(
        char::from_u32(u32::from(b'A') + team)
            .filter(char::is_ascii_uppercase)
            .map_or_else(|| (team + 1).to_string(), String::from),
    )
}

fn combo_item_label(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    item: SkirmishComboItem,
) -> String {
    match item {
        SkirmishComboItem::AiType(row_type) => {
            let (key, fallback) = row_type.label();
            skirmish_ui_label(process_assets, key, fallback)
        }
        SkirmishComboItem::Country(SkirmishCountryChoice::Random) => {
            tr("JIM:HqSkirmishRandom")
        }
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(country)) => {
            country_label(frontend, match_state, &process_assets.csf, country)
        }
        SkirmishComboItem::ColorSentinel(_) => tr("JIM:HqSkirmishRandom"),
        SkirmishComboItem::Color(_) => String::new(),
        SkirmishComboItem::Start(start) => match start {
            LaunchStartPosition::Auto => tr("JIM:HqSkirmishRandom"),
            LaunchStartPosition::Position(idx) => (idx + 1).to_string(),
        },
        SkirmishComboItem::Team(team) => team_label(process_assets, team),
        SkirmishComboItem::TeamTool { tool, refusal } => {
            crate::ui::team_tools::team_tool_text(tool, refusal)
        }
        SkirmishComboItem::TeamHeading => crate::ui::team_tools::presets_heading(),
        SkirmishComboItem::SeatAction { action, .. } => {
            crate::ui::team_tools::seat_action_text(action)
        }
    }
}

pub(super) fn country_label(
    frontend: &FrontendState,
    match_state: &MatchState,
    csf: &Option<CsfFile>,
    country: LaunchCountry,
) -> String {
    if let Some(rules) = crate::app::state::active_rules(frontend, match_state) {
        let Some(id) = rules.country_name(country.index()) else {
            return String::new();
        };
        let (key, _) = rules.country_display_name_sources(id);
        if let Some(label) = key.and_then(stock_country_label_key) {
            return tr(label);
        }
        return key
            .and_then(|key| csf.as_ref().and_then(|csf| csf.get(key)))
            .unwrap_or("")
            .to_owned();
    }
    String::new()
}

fn stock_country_label_key(csf_key: &str) -> Option<&'static str> {
    [
        ("Name:Americans", "JIM:HqSkirmishAmerica"),
        ("Name:Alliance", "JIM:HqSkirmishKorea"),
        ("Name:French", "JIM:HqSkirmishFrance"),
        ("Name:Germans", "JIM:HqSkirmishGermany"),
        ("Name:British", "JIM:HqSkirmishBritain"),
        ("Name:Africans", "JIM:HqSkirmishLibya"),
        ("Name:Arabs", "JIM:HqSkirmishIraq"),
        ("Name:Confederation", "JIM:HqSkirmishCuba"),
        ("Name:Russians", "JIM:HqSkirmishRussia"),
        ("Name:YuriCountry", "JIM:HqSkirmishYuri"),
    ]
    .into_iter()
    .find_map(|(key, app_key)| key.eq_ignore_ascii_case(csf_key).then_some(app_key))
}

pub(super) fn combo_face_text_color(disabled: bool) -> [f32; 3] {
    if disabled {
        SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F
    } else {
        SHELL_LABEL_TEXT_RGB
    }
}

pub(super) fn button_label_rect_px(rect: RectPx, pressed: bool, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        crate::app::frontend::shell_pass::owner_draw_button_label_rect(rect, pressed)
    })
}

pub(super) fn rect_to_text_rect(rect: RectPx) -> TextRect {
    TextRect::of(rect)
}

pub(super) fn combo_face_text_fit_width(rect: RectPx, scale: ShellScale) -> u32 {
    let text = combo_text_rect(rect, scale);
    (text.w as f32 / scale.factor()).round().max(0.0) as u32
}

pub(super) fn combo_face_text_draw_rect(rect: RectPx, scale: ShellScale) -> RectPx {
    scale.derive_rect(rect, |rect| {
        RectPx::new(
            rect.x + COMBO_TEXT_LEFT_INSET,
            rect.y,
            (rect.w - COMBO_TEXT_LEFT_INSET).max(0),
            COMBO_FACE_H,
        )
    })
}

pub(super) fn fit_owner_draw_label<R>(
    font: &BitFont,
    label: &str,
    fit_width: u32,
    draw: impl FnOnce(&str) -> R,
) -> R {
    font.fitted(font.fit_line(label, fit_width), |font| {
        draw(&font.truncate_to_width(label, fit_width))
    })
}

fn rects_intersect(a: RectPx, b: RectPx) -> bool {
    a.w > 0
        && a.h > 0
        && b.w > 0
        && b.h > 0
        && a.x < b.x + b.w
        && a.x + a.w > b.x
        && a.y < b.y + b.h
        && a.y + a.h > b.y
}

pub(in crate::app::frontend) fn text_covered_by_overlay(rect: RectPx, overlays: &[RectPx]) -> bool {
    overlays
        .iter()
        .any(|overlay| rects_intersect(rect, *overlay))
}

pub(crate) fn skirmish_right_panel_label_strings(
    frontend: &FrontendState,
    process_assets: &ProcessAssets,
) -> (String, String, String) {
    let shell = &frontend.skirmish_shell_state;
    let label = |key: &str, fallback: &str| {
        skirmish_ui_label(process_assets, key, fallback)
    };
    let title = label("GUI:SkirmishGame", "Skirmish Game");
    let game_type = shell
        .selected_mode
        .resolve(&frontend.skirmish_modes)
        .map(|mode| label(&mode.ui_name_key, &mode.ui_name_key))
        .unwrap_or_else(|| label("GUI:Battle", "Battle"));

    let map_label = skirmish_selected_map_name(frontend)
        .map_or_else(|| label("GUI:None", "None"), str::to_owned);
    (title, game_type, map_label)
}

pub(crate) fn skirmish_selected_map_name(frontend: &FrontendState) -> Option<&str> {
    frontend
        .scenario_catalog
        .shell_maps()
        .get(frontend.skirmish_shell_state.selected_map_idx)
        .map(|map| map.display_name.as_str())
}

fn label_items(
    shell: &crate::ui::skirmish_shell::SkirmishShellState,
    maps: &[crate::map::scenario_menu::MapMenuEntry],
) -> Vec<SkirmishComboItem> {
    use crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT;
    let ai = [
        SkirmishAiRowType::None,
        SkirmishAiRowType::Easy,
        SkirmishAiRowType::Normal,
        SkirmishAiRowType::Hard,
    ]
    .map(SkirmishComboItem::AiType);
    let starts = std::iter::once(LaunchStartPosition::Auto)
        .chain((0..SKIRMISH_MAX_SLOT_COUNT as u8).map(LaunchStartPosition::Position))
        .map(SkirmishComboItem::Start);
    let teams = crate::ui::skirmish_shell::team_items(shell, maps);

    let menus = [SkirmishComboId::TeamMenu, SkirmishComboId::SeatMenu]
        .into_iter()
        .flat_map(|menu| crate::ui::skirmish_shell::combo_items(shell, maps, menu));
    ai.into_iter()
        .chain(shell.country_catalog.items().iter().copied())
        .chain([SkirmishComboItem::ColorSentinel(-2)])
        .chain(starts)
        .chain(teams)
        .chain(menus)
        .collect()
}

pub(crate) fn skirmish_labels(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
) -> crate::ui::skirmish_shell::page::SkirmishLabels {
    let shell = &frontend.skirmish_shell_state;
    let maps = frontend.scenario_catalog.shell_maps();
    let label = |key: &str, fallback: &str| {
        skirmish_ui_label(process_assets, key, fallback)
    };
    let items = label_items(shell, maps)
        .into_iter()
        .map(|item| {
            (
                item,
                combo_item_label(frontend, match_state, process_assets, item),
            )
        })
        .collect();
    crate::ui::skirmish_shell::page::SkirmishLabels {
        items,
        random_country: tr("JIM:HqSkirmishRandom"),
        menus: [
            crate::ui::team_tools::TEAM_MENU_KEY,
            crate::ui::team_tools::SEAT_MENU_KEY,
        ]
        .map(tr),

        buttons: [
            ("GUI:StartGame", "Start Game"),
            (
                crate::ui::skirmish_shell::game_options::GAME_OPTIONS_LABEL,
                "Game Options",
            ),
            ("JIM:ChooseMap", ""),
            ("JIM:Setups", ""),
            ("JIM:SwitchLayout", ""),
            ("GUI:Back", "Back"),
        ]
        .map(|(key, fallback)| label(key, fallback)),
        headings: [
            ("GUI:Players", "Players"),
            ("GUI:Side", "Side"),
            ("GUI:Color", "Color"),
            ("GUI:StartPosition", "Start"),
            ("GUI:Team", "Team"),
            ("GUI:GameSpeed", "Game Speed"),
            ("GUI:Credits", "Credits"),
            ("GUI:UnitCount", "Unit Count"),
        ]
        .map(|(key, fallback)| label(key, fallback)),
        checkboxes: [
            SkirmishCheckboxId::ShortGame0x54e,
            SkirmishCheckboxId::McvRepacks0x693,
            SkirmishCheckboxId::CratesAppear0x696,
            SkirmishCheckboxId::SuperWeapons0x69a,
            SkirmishCheckboxId::BuildOffAlly0x69d,
        ]
        .map(|id| {
            let (key, fallback) = checkbox_label(id);
            label(key, fallback)
        }),
    }
}

pub(super) fn choose_map_rows(
    frontend: &FrontendState,
    process_assets: &ProcessAssets,
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
    layout: &ChooseMapModalLayout,
    modes: bool,
) -> HostRows {
    let (count, top, shown) = match modes {
        true => (
            modal.mode_rows().len(),
            modal.mode_top_index,
            modal.mode_geometry(layout).visible_rows,
        ),
        false => (
            modal.map_row_count(),
            modal.map_top_index,
            modal.map_geometry(layout).visible_rows,
        ),
    };
    let name = |row: usize| -> Option<String> {
        if modes {
            let chosen = modal.mode_rows().get(row)?;
            return Some(if chosen.id == crate::ui::skirmish_shell::ONLINE_MAPS_ROW {
                tr("JIM:OnlineMaps")
            } else if let Some(key) = chosen.online_category_label() {
                format!("  {}", tr(key))
            } else if chosen.id == crate::ui::skirmish_shell::RANDOM_MAPS_ROW {
                tr("JIM:RandomMaps")
            } else if chosen.id == crate::ui::skirmish_shell::FAVORITES_ROW {
                tr("JIM:Favorites")
            } else {
                let mode = chosen.resolve(&frontend.skirmish_modes)?;
                skirmish_ui_label(
                    process_assets,
                    &mode.ui_name_key,
                    &mode.ui_name_key,
                )
            });
        }

        choose_map_row_name(frontend, modal, row)
    };
    (0..count)
        .map(|row| {
            let shown = (top..top + shown).contains(&row);
            (
                shown.then(|| name(row)).flatten().unwrap_or_default(),
                u32::MAX,
            )
        })
        .collect()
}

pub(super) fn choose_map_row_name(
    frontend: &FrontendState,
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
    row: usize,
) -> Option<String> {
    if let Some(seed) = modal.saved_seed_at(row) {
        return Some(seed.description.display_text());
    }
    if let Some(labels) = &modal.row_labels {
        return labels.get(row).cloned();
    }
    let record = frontend.scenario_catalog.records().get(*modal.filtered_record_indices.get(row)?)?;
    Some(if !modal.favorites_selected() && modal.is_favorite(record) {
        format!("* {}", record.display_name)
    } else {
        record.display_name.clone()
    })
}

pub(super) fn choose_map_empty_text(
    modal: &crate::ui::skirmish_shell::ChooseMapModalState,
) -> Option<String> {
    if modal.map_row_count() > 0 {
        None
    } else if modal.random_maps_selected() && modal.search.is_empty() {
        Some(tr("JIM:NoRandomMaps"))
    } else if modal.favorites_selected() && modal.search.is_empty() {
        Some(tr(if modal.favorites.is_empty() {
            "JIM:NoFavorites"
        } else {
            "JIM:NoFavoritesHere"
        }))
    } else {
        None
    }
}

pub(super) fn map_search_display(ime: &ImeState, search: &str) -> String {
    #[cfg(not(target_os = "android"))]
    let composition = ime.composition(crate::app::input::ime::ImeTarget::ChooseMapSearch);

    #[cfg(target_os = "android")]
    let composition = ime.open_composition();
    let composition = composition
        .map(|(text, _)| String::from_utf16_lossy(text))
        .unwrap_or_default();
    format!("{search}{composition}")
}

pub(super) fn map_search_caret_rect(
    font: &BitFont,
    search: &str,
    map_search: RectPx,
    scale: ShellScale,
) -> Option<RectPx> {
    if search.is_empty() {
        return None;
    }
    let inset = crate::ui::skirmish_shell::choose_map_page::MAP_SEARCH_INSET;
    Some(super::gui_paint::search_line_tail(font, search, map_search, inset, scale).1)
}

const START_MARKER_LABEL_OFFSET_X: i32 = -2;
const START_MARKER_LABEL_OFFSET_Y: i32 = -6;

pub(super) fn start_marker_label_origin(
    anchor_x: i32,
    anchor_y: i32,
    scale: ShellScale,
) -> (i32, i32) {
    (
        anchor_x + (START_MARKER_LABEL_OFFSET_X as f32 * scale.factor()).round() as i32,
        anchor_y + (START_MARKER_LABEL_OFFSET_Y as f32 * scale.factor()).round() as i32,
    )
}

pub(super) fn exclude_text_under(out: &mut Vec<ShellTextDraw>, dialog: RectPx) {
    let underlying = std::mem::take(out);
    for draw in underlying {
        let clip = draw.scissor;
        let x0 = clip.x as i32;
        let y0 = clip.y as i32;
        let x1 = x0 + clip.w as i32;
        let y1 = y0 + clip.h as i32;
        let cut_x0 = dialog.x.clamp(x0, x1);
        let cut_x1 = (dialog.x + dialog.w).clamp(x0, x1);
        let cut_y0 = dialog.y.clamp(y0, y1);
        let cut_y1 = (dialog.y + dialog.h).clamp(y0, y1);
        for (left, top, right, bottom) in [
            (x0, y0, x1, cut_y0),
            (x0, cut_y1, x1, y1),
            (x0, cut_y0, cut_x0, cut_y1),
            (cut_x1, cut_y0, x1, cut_y1),
        ] {
            if right > left && bottom > top {
                out.push(ShellTextDraw {
                    instances: draw.instances.clone(),
                    scissor: crate::render::shell_text::ScissorRect {
                        x: left as u32,
                        y: top as u32,
                        w: (right - left) as u32,
                        h: (bottom - top) as u32,
                    },
                });
            }
        }
    }
}

pub(super) fn choose_map_prompt_labels(
    process_assets: &ProcessAssets,
    prompt: &crate::ui::skirmish_shell::ChooseMapPrompt,
) -> (String, String) {
    use crate::ui::skirmish_shell::ChooseMapPromptKind;
    let body = match prompt.kind {
        ChooseMapPromptKind::RandomMapFailed => tr("JIM:RandomMapSaveFailed"),
        ChooseMapPromptKind::EjectAi => {
            process_assets.csf_label("GUI:EjectAIPlayers", "GUI:EjectAIPlayers")
        }
    };
    (body, process_assets.csf_label("GUI:Ok", "OK"))
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn text_under_validation_dialog_is_suppressed_like_dropdown_text() {
        let dialog = RectPx::new(220, 239, 360, 122);
        let covered_combo_text = RectPx::new(260, 260, 100, 24);
        let clear_combo_text = RectPx::new(25, 71, 129, 24);

        assert!(text_covered_by_overlay(covered_combo_text, &[dialog]));
        assert!(!text_covered_by_overlay(clear_combo_text, &[dialog]));
    }

    #[test]
    fn adjacent_rects_do_not_count_as_dropdown_coverage() {
        let dropdown = RectPx::new(10, 20, 100, 50);
        let above = RectPx::new(10, 0, 100, 20);
        let below = RectPx::new(10, 70, 100, 20);

        assert!(!text_covered_by_overlay(above, &[dropdown]));
        assert!(!text_covered_by_overlay(below, &[dropdown]));
    }

    #[test]
    fn team_label_uses_native_sentinel_values() {
        assert_eq!(team_label_spec(-2), ("GUI:NoneAsSymbols", "None"));
        assert_eq!(team_label_spec(0), ("LETTER_A", "A"));
        assert_eq!(team_label_spec(1), ("LETTER_B", "B"));
        assert_eq!(team_label_spec(2), ("LETTER_C", "C"));
        assert_eq!(team_label_spec(3), ("LETTER_D", "D"));
    }

    #[test]
    fn room_teams_past_d_take_the_lobby_letters() {
        assert_eq!(room_team_label(-2), None);
        assert_eq!(room_team_label(3), None);
        assert_eq!(room_team_label(4).as_deref(), Some("E"));
        assert_eq!(room_team_label(14).as_deref(), Some("O"));
    }

    fn map_entry_with_starts(start_count: usize) -> crate::map::scenario_menu::MapMenuEntry {
        crate::map::scenario_menu::MapMenuEntry {
            file_name: "map.mmx".to_string(),
            display_name: "map.mmx".to_string(),
            author: None,
            preview: Default::default(),
            multiplayer_start_waypoints: (0..start_count)
                .map(|index| crate::map::waypoints::Waypoint {
                    index: index as u32,
                    rx: index as u16,
                    ry: index as u16,
                })
                .collect(),
            player_capacity: start_count as i32,
            preview_source_bounds: None,
        }
    }

    #[test]
    fn team_labels_cover_every_item_the_team_combo_offers() {
        let shell = crate::ui::skirmish_shell::SkirmishShellState::default();
        let maps = [map_entry_with_starts(13)];
        let offered =
            crate::ui::skirmish_shell::combo_items(&shell, &maps, SkirmishComboId::Team(0));
        assert!(
            offered.contains(&SkirmishComboItem::Team(14)),
            "a map past gamemd's eight starts runs teams to O"
        );
        let labels = label_items(&shell, &maps);
        let teams: Vec<_> = labels
            .into_iter()
            .filter(|item| matches!(item, SkirmishComboItem::Team(_)))
            .collect();
        assert_eq!(
            teams, offered,
            "the Team column's labels must name every item its list offers"
        );
    }

    #[test]
    fn combo_face_text_color_uses_disabled_source_for_inactive_siblings() {
        let shell = crate::ui::skirmish_shell::SkirmishShellState::default();

        assert_eq!(combo_face_text_color(false), SHELL_LABEL_TEXT_RGB);
        assert_eq!(
            combo_face_text_color(true),
            SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F
        );

        let sibling = |row| {
            let side = crate::ui::skirmish_shell::SkirmishComboId::Side(row);
            combo_face_text_color(!crate::ui::skirmish_shell::combo_enabled(&shell, &[], side))
        };
        assert_eq!(sibling(1), SHELL_LABEL_TEXT_RGB);
        assert_eq!(sibling(2), SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F);
    }

    #[test]
    fn an_owner_drawn_label_is_squeezed_before_it_is_cut() {
        let font = crate::render::bit_font::tests::make_vector_test_font();
        let label = "[Ŕåñðöɱ ~~~]";
        let natural = font.text_width(label);
        let squeezed = fit_owner_draw_label(&font, label, natural * 9 / 10, str::to_owned);
        assert_eq!(squeezed, label);
        let cut = fit_owner_draw_label(&font, label, natural / 3, str::to_owned);
        assert!(label.starts_with(&cut) && cut.len() < label.len(), "{cut}");
    }

    #[test]
    fn owner_draw_label_truncates_ascii_by_utf16_code_unit() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[
                (b'a' as u16, 6),
                (b'b' as u16, 6),
                (b'c' as u16, 6),
                (b'd' as u16, 6),
            ],
            4,
        );

        let label = font.truncate_to_width("abcd", 14);

        assert_eq!(label.as_ref(), "ab");
        assert!(font.text_width(label.as_ref()) <= 14);
    }

    #[test]
    fn a_long_map_search_scrolls_to_keep_its_end_and_caret_in_the_box() {
        let font = crate::render::bit_font::tests::make_test_font(&[(b'a' as u16, 6)], 4);
        let field = RectPx::new(338, 119, 196, 17);
        let long = "a".repeat(40);

        let inset = crate::ui::skirmish_shell::choose_map_page::MAP_SEARCH_INSET;
        let scale = crate::ui::shell::geom::RETAIL_SCALE;
        let (tail, _) =
            super::super::gui_paint::search_line_tail(&font, &long, field, inset, scale);
        assert_eq!(tail, &long[13..]);
        let caret = map_search_caret_rect(&font, &long, field, scale).unwrap();
        assert_eq!(caret, RectPx::new(529, 121, 2, 13));
        assert!(caret.x + caret.w <= field.x + field.w - 2);
        assert_eq!(
            map_search_caret_rect(&font, "", field, crate::ui::shell::geom::RETAIL_SCALE),
            None
        );
    }

    #[test]
    fn owner_draw_label_truncates_latin1_by_utf16_code_unit() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[(b'a' as u16, 6), (0x00e9, 8), (b'b' as u16, 6)],
            4,
        );

        let label = font.truncate_to_width("aéb", 16);

        assert_eq!(label.as_ref(), "aé");
        assert!(font.text_width(label.as_ref()) <= 16);
    }

    #[test]
    fn owner_draw_label_truncates_non_bmp_by_utf16_code_unit() {
        let font = crate::render::bit_font::tests::make_test_font(&[(b'a' as u16, 6)], 4);

        let label = fit_owner_draw_label(&font, "a😀", 13, str::to_owned);

        assert_eq!(label, "a\u{fffd}");
        assert_ne!(label, "a");
        assert!(font.text_width(&label) <= 13);
    }

    #[test]
    fn collapsed_combo_face_text_pretruncates_to_arrow_reserved_width() {
        let font = crate::render::bit_font::tests::make_test_font(
            &[
                (b'a' as u16, 6),
                (b'b' as u16, 6),
                (b'c' as u16, 6),
                (b'd' as u16, 6),
                (b' ' as u16, 4),
            ],
            4,
        );
        let combo = RectPx::new(423, 59, 44, 24);

        let draw_rect = combo_face_text_draw_rect(combo, crate::ui::shell::geom::RETAIL_SCALE);
        assert_eq!(draw_rect, RectPx::new(425, 59, 42, 24));
        assert_eq!(
            combo_face_text_fit_width(combo, crate::ui::shell::geom::RETAIL_SCALE),
            24
        );
        let label = font.truncate_to_width(
            "ab cd",
            combo_face_text_fit_width(combo, crate::ui::shell::geom::RETAIL_SCALE),
        );

        assert_eq!(label.as_ref(), "ab ");
        assert!(
            font.text_width(label.as_ref())
                <= combo_face_text_fit_width(combo, crate::ui::shell::geom::RETAIL_SCALE)
        );
    }
}
