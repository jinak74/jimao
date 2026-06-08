use super::combos::apply_combo_selection as apply_combo_selection_for_test;
use super::*;
use crate::app::loading::init::MapMenuEntry;
use crate::map::preview::PreviewSection;
use crate::map::skirmish_scenarios::{
    SkirmishScenarioKind, SkirmishScenarioRecord, SkirmishScenarioSource,
};
use crate::map::waypoints::Waypoint;
use crate::rules::ini_parser::IniFile;
use crate::skirmish_launch::{
    LaunchCountry, LaunchStartPosition, LaunchTeam, LaunchValidationError, SKIRMISH_AI_SLOT_COUNT,
};
use crate::ui::shell::page::PageCue;
use crate::ui::skirmish_shell::layout::compute_choose_map_modal_layout;
use crate::ui::skirmish_shell::page;
use crate::ui::skirmish_shell::{
    COMBO_DROPDOWN_ROW_H, COMBO_FACE_H, RectPx, checkbox_text_rect, combo_face_rect, compute_layout,
    compute_layout_for_rows,
};
use jimao_gui::shell::list::ListMetrics;
use jimao_gui::shell::trackbar::THUMB_W;

thread_local! {
    static PAGE: std::cell::RefCell<(
        crate::ui::shell::controller::DialogController,
        Option<(super::super::SkirmishShellLayout, Vec<MapMenuEntry>)>,
        (i32, i32),
    )> = Default::default();
    static SOUNDS: std::cell::RefCell<Vec<PageCue>> = Default::default();
}

fn drain_sounds() -> Vec<PageCue> {
    SOUNDS.take()
}

fn drive(
    shell: &mut SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    at: page::Pointer,
    x: i32,
    y: i32,
) -> Option<SkirmishShellAction> {
    PAGE.with_borrow_mut(|(controller, seen, last)| {
        *seen = Some((layout.clone(), maps.to_vec()));
        *last = (x, y);
        let (cues, action) = page::pointer(
            controller,
            shell,
            layout,
            maps,
            &Default::default(),
            at,
            x,
            y,
        );
        SOUNDS.with_borrow_mut(|sounds| sounds.extend(cues));
        action
    })
}

fn handle_option_mouse_down(
    shell: &mut SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    x: i32,
    y: i32,
) -> SkirmishShellAction {
    drive(shell, layout, maps, page::Pointer::Down, x, y).unwrap_or(SkirmishShellAction::None)
}

fn handle_option_mouse_move(
    shell: &mut SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    x: i32,
    y: i32,
) {
    drive(shell, layout, maps, page::Pointer::Move, x, y);
}

fn handle_option_mouse_up(shell: &mut SkirmishShellState) {
    let (seen, (x, y)) = PAGE.with_borrow(|(_, seen, last)| (seen.clone(), *last));
    let (layout, maps) = seen.expect("a press came first");
    drive(shell, &layout, &maps, page::Pointer::Up, x, y);
}

fn handle_option_mouse_wheel(
    shell: &mut SkirmishShellState,
    maps: &[MapMenuEntry],
    lines: f32,
) -> bool {
    PAGE.with_borrow_mut(|(controller, seen, _)| {
        let layout = seen
            .as_ref()
            .map_or_else(|| compute_layout(800, 600), |(layout, _)| layout.clone());
        page::wheel(controller, shell, &layout, maps, &Default::default(), lines)
    })
}

fn seen_layout() -> super::super::SkirmishShellLayout {
    PAGE.with_borrow(|(_, seen, _)| seen.as_ref().map(|(layout, _)| layout.clone()))
        .unwrap_or_else(|| compute_layout(800, 600))
}

fn open_list(
    shell: &mut SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) {
    let face = combo_rect(layout, shell, id).expect("the combo shows");
    handle_option_mouse_down(shell, layout, maps, face.x + face.w - 2, face.y + 2);
    assert_eq!(open_combo_dropdown(shell).map(|open| open.id), Some(id));
}

fn read_page<R>(
    shell: &SkirmishShellState,
    read: impl FnOnce(&jimao_gui::Gui, jimao_gui::NodeId) -> R,
) -> R {
    PAGE.with_borrow_mut(|(controller, seen, _)| {
        let (layout, maps) = seen
            .clone()
            .unwrap_or_else(|| (compute_layout(800, 600), Vec::new()));
        let root = page::sync_page(controller, shell, &layout, &maps, &Default::default()).unwrap();
        read(controller.gui(), root)
    })
}

fn hovered_shell_control(
    layout: &super::super::SkirmishShellLayout,
    shell: &SkirmishShellState,
    maps: &[MapMenuEntry],
    x: i32,
    y: i32,
) -> Option<SkirmishHoverTarget> {
    PAGE.with_borrow_mut(|(controller, seen, _)| {
        *seen = Some((layout.clone(), maps.to_vec()));
        let root = page::sync_page(controller, shell, layout, maps, &Default::default());
        controller.on_pointer_move(x, y);
        controller.drain_events();
        page::hover_target(controller.gui(), root, shell, maps, x, y)
    })
}

fn hit_test_owner_draw_button(
    layout: &super::super::SkirmishShellLayout,
    x: i32,
    y: i32,
) -> Option<OwnerDrawButton> {
    match hovered_shell_control(layout, &SkirmishShellState::default(), &[], x, y) {
        Some(SkirmishHoverTarget::OwnerDrawButton(button)) => Some(button),
        _ => None,
    }
}

fn open_combo_dropdown(shell: &SkirmishShellState) -> Option<OpenComboDropdown> {
    read_page(shell, |gui, _| page::open_combo(gui, shell))
}

fn combo_list(
    shell: &SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> Option<jimao_gui::ComboDropDown> {
    PAGE.with_borrow_mut(|(controller, seen, _)| {
        *seen = Some((layout.clone(), maps.to_vec()));
        page::sync_page(controller, shell, layout, maps, &Default::default())?;
        let gui = controller.gui();
        if let Some(node) = gui.popup()
            && page::open_combo(gui, shell).is_some_and(|open| open.id == id)
        {
            return gui.combo_drop_down(node);
        }
        let face = combo_rect(layout, shell, id)?;
        controller.gui_mut().close_popup();
        controller.on_pointer_down(face.x + face.w - 2, face.y + 2);
        let gui = controller.gui();
        let list = gui.popup().and_then(|node| gui.combo_drop_down(node));
        controller.gui_mut().close_popup();
        controller.drain_events();
        list
    })
}

fn combo_dropdown_rect(
    shell: &SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> Option<RectPx> {
    Some(combo_list(shell, layout, maps, id)?.popup.rect)
}

fn combo_dropdown_content_rect(
    shell: &SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> Option<RectPx> {
    Some(combo_list(shell, layout, maps, id)?.popup.content())
}

fn combo_dropdown_scrollbar_rect(
    shell: &SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> Option<RectPx> {
    combo_list(shell, layout, maps, id)?.popup.scrollbar()
}

fn combo_dropdown_scroll_thumb_rect(
    shell: &SkirmishShellState,
    layout: &super::super::SkirmishShellLayout,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> Option<RectPx> {
    let popup = combo_list(shell, layout, maps, id)?.popup;
    let (bar, thumb) = (popup.scrollbar()?, popup.thumb()?);
    Some(RectPx::new(bar.x, thumb.y, bar.w, thumb.h))
}

fn combo_dropdown_needs_scrollbar(
    shell: &SkirmishShellState,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> bool {
    let layout = seen_layout();
    combo_dropdown_scrollbar_rect(shell, &layout, maps, id).is_some()
}

fn combo_dropdown_visible_row_count(
    shell: &SkirmishShellState,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> usize {
    let layout = seen_layout();
    combo_list(shell, &layout, maps, id).map_or(0, |list| list.popup.visible_rows)
}

fn combo_dropdown_max_top_index(
    shell: &SkirmishShellState,
    maps: &[MapMenuEntry],
    id: SkirmishComboId,
) -> usize {
    let layout = seen_layout();
    combo_list(shell, &layout, maps, id)
        .map_or(0, |list| list.popup.total - list.popup.visible_rows)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DropdownScrollbarPressState {
    id: SkirmishComboId,
    part: DropdownScrollbarPart,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct DropdownScrollDragState {
    id: SkirmishComboId,
}

fn dropdown_scroll_press(shell: &SkirmishShellState) -> Option<DropdownScrollbarPressState> {
    use jimao_gui::shell::list::ListScrollPart;
    read_page(shell, |gui, _| {
        let open = page::open_combo(gui, shell)?;
        let part = gui.combo_drop_down(gui.popup()?)?.captured_part?;
        let part = match part {
            ListScrollPart::Up => DropdownScrollbarPart::UpArrow,
            ListScrollPart::Down => DropdownScrollbarPart::DownArrow,
            ListScrollPart::Thumb => DropdownScrollbarPart::Thumb,
            ListScrollPart::Track => DropdownScrollbarPart::Track,
        };
        Some(DropdownScrollbarPressState { id: open.id, part })
    })
}

fn dropdown_scroll_drag(shell: &SkirmishShellState) -> Option<DropdownScrollDragState> {
    dropdown_scroll_press(shell)
        .filter(|press| press.part == DropdownScrollbarPart::Thumb)
        .map(|press| DropdownScrollDragState { id: press.id })
}

fn trackbar_hold(shell: &SkirmishShellState) -> Option<(SkirmishTrackbarId, bool)> {
    read_page(shell, |gui, _| {
        let id = gui.id_of(gui.pressed()?)?;
        let id = [
            (0x529, SkirmishTrackbarId::GameSpeed0x529),
            (0x511, SkirmishTrackbarId::Credits0x511),
            (0x50C, SkirmishTrackbarId::UnitCount0x50c),
        ]
        .into_iter()
        .find(|(node, _)| *node == id)?
        .1;
        Some((id, gui.dragging()))
    })
}

fn test_map_entry(name: &str) -> MapMenuEntry {
    test_map_entry_with_starts(name, 8)
}

fn test_map_entry_with_starts(name: &str, start_count: usize) -> MapMenuEntry {
    MapMenuEntry {
        file_name: name.to_string(),
        display_name: name.to_string(),
        author: None,
        preview: PreviewSection::default(),
        multiplayer_start_waypoints: (0..start_count)
            .map(|idx| Waypoint {
                index: idx as u32,
                rx: idx as u16,
                ry: idx as u16,
            })
            .collect(),
        player_capacity: i32::try_from(start_count).expect("test capacity fits i32"),
        preview_source_bounds: None,
    }
}

fn test_scenario_record(
    source_ordinal: usize,
    name: &str,
    game_modes: &str,
) -> SkirmishScenarioRecord {

    let ini = IniFile::from_str(&format!("[Basic]\nName={name}\nGameMode={game_modes}\n"));
    SkirmishScenarioRecord::concrete_from_ini(
        source_ordinal,
        SkirmishScenarioSource::LooseMap(format!("{name}.yrm")),
        &format!("{name}.yrm"),
        &ini,
    )
}

fn controlled_country_shell() -> SkirmishShellState {
    let ids = [
        "Americans",
        "Alliance",
        "French",
        "Germans",
        "British",
        "Africans",
        "Arabs",
        "Confederation",
        "Russians",
        "YuriCountry",
    ];
    let mut ini = String::from("[Countries]\n");
    for (index, id) in ids.iter().enumerate() {
        ini.push_str(&format!("{index}={id}\n"));
    }
    for id in ids {
        ini.push_str(&format!("[{id}]\nMultiplay=yes\nUIName=NAME:{id}\n"));
    }
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(&ini)).unwrap();
    let mut shell = SkirmishShellState::default();
    shell.refresh_country_catalog(&rules);
    shell
}

#[test]
fn country_catalog_uses_registered_identity_and_shared_native_eligibility() {
    let rules = crate::rules::ruleset::RuleSet::from_ini(&IniFile::from_str(
        "[Countries]\n0=Hidden\n1=Allocated\n2=Passive\n3=NoCaption\n[Hidden]\nMultiplay=no\nUIName=NAME:Hidden\n[Allocated]\nMultiplay=yes\nUIName=NAME:Allocated\n[Passive]\nMultiplay=yes\nMultiplayPassive=yes\nUIName=NAME:Passive\n[NoCaption]\nMultiplay=yes\n"
    )).unwrap();
    let expected = vec![
        SkirmishComboItem::Country(SkirmishCountryChoice::Random),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(1),
        )),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(2),
        )),
    ];
    assert_eq!(country_choices(&rules), expected);
    let mut shell = SkirmishShellState::default();
    shell.refresh_country_catalog(&rules);
    assert_eq!(combo_items(&shell, &[], SkirmishComboId::Side(0)), expected);
}





#[test]
fn owner_draw_button_hit_test_returns_control_identity() {
    let layout = compute_layout(800, 600);
    assert_eq!(
        hit_test_owner_draw_button(
            &layout,
            layout.static_rect(0x617).x + 1,
            layout.static_rect(0x617).y + 1
        ),
        Some(OwnerDrawButton::StartGame0x617)
    );
    assert_eq!(
        hit_test_owner_draw_button(
            &layout,
            layout.static_rect(0x5AA).x + 1,
            layout.static_rect(0x5AA).y + 1
        ),
        Some(OwnerDrawButton::ChooseMap0x5aa)
    );
    assert_eq!(
        hit_test_owner_draw_button(
            &layout,
            layout.static_rect(0x5C0).x + 1,
            layout.static_rect(0x5C0).y + 1
        ),
        Some(OwnerDrawButton::Back0x5c0)
    );
    assert_eq!(
        hit_test_owner_draw_button(
            &layout,
            layout.static_rect(0x617).x + layout.static_rect(0x617).w,
            layout.static_rect(0x617).y
        ),
        None
    );
}

fn first_admitted_row(rect: RectPx) -> i32 {
    rect.y + rect.h - 17
}

fn retail_ranges_shell() -> Option<SkirmishShellState> {
    let rules = crate::rules::retail_ini_fixture::retail_ini("rulesmd.ini")?;
    let shell = SkirmishShellState {
        trackbar_bounds: SkirmishTrackbarBounds::from_multiplayer_dialog_settings(&rules),
        ..Default::default()
    };
    Some(shell)
}

fn credits_thumb_x(shell: &SkirmishShellState, rect: RectPx) -> i32 {
    let range = shell
        .trackbar_bounds
        .visual_range(SkirmishTrackbarId::Credits0x511);
    rect.x
        + range.thumb_left(
            shell
                .trackbar_bounds
                .credits_visual_position(shell.starting_credits),
            rect.w,
        )
}


#[test]
fn player_name_press_selects_it_and_typing_replaces_it_within_nineteen_bytes() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let name = layout.player_name;
    handle_option_mouse_down(&mut shell, &layout, &[], name.x + 4, name.y + 4);
    handle_option_mouse_up(&mut shell);
    let typed = |shell: &mut SkirmishShellState, event| {
        PAGE.with_borrow_mut(|(controller, _, _)| {
            page::key(controller, shell, Some(event), |t| t.len() as u32 * 6)
        })
    };
    assert!(typed(
        &mut shell,
        jimao_gui::InputEvent::Text("Ace\r".into())
    ));
    assert_eq!(shell.player_name, "Ace", "the selected default went");
    let long = "é".repeat(PLAYER_NAME_EDIT_LIMIT_BYTES);
    typed(&mut shell, jimao_gui::InputEvent::Text(long));
    let bytes = crate::util::native_string::acp_encode(&shell.player_name).len();
    assert!(bytes <= PLAYER_NAME_EDIT_LIMIT_BYTES && bytes + 2 > PLAYER_NAME_EDIT_LIMIT_BYTES);
}

#[test]
fn player_name_press_while_focused_selects_it_again() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let name = layout.player_name;
    let click = |shell: &mut SkirmishShellState| {
        handle_option_mouse_down(shell, &layout, &[], name.x + 4, name.y + 4);
        handle_option_mouse_up(shell);
    };
    let typed = |shell: &mut SkirmishShellState, text: &str| {
        let event = jimao_gui::InputEvent::Text(text.into());
        PAGE.with_borrow_mut(|(controller, _, _)| {
            page::key(controller, shell, Some(event), |t| t.len() as u32)
        })
    };
    click(&mut shell);
    typed(&mut shell, "Ace");
    click(&mut shell);
    typed(&mut shell, "Bo");
    assert_eq!(
        shell.player_name, "Bo",
        "the second press selected the name again"
    );
}

#[test]
fn hovered_shell_control_resolves_core_controls_and_dropdown_rows() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = vec![test_map_entry("arena.map")];

    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            layout.static_rect(0x617).x,
            layout.static_rect(0x617).y
        ),
        Some(SkirmishHoverTarget::OwnerDrawButton(
            OwnerDrawButton::StartGame0x617
        ))
    );
    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            layout.player_name.x,
            layout.player_name.y
        ),
        Some(SkirmishHoverTarget::PlayerName0x6a0)
    );
    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            layout.status_help.x,
            layout.status_help.y
        ),
        Some(SkirmishHoverTarget::StatusHelp0x695)
    );
    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            layout.static_rect(0x54E).x,
            layout.static_rect(0x54E).y
        ),
        Some(SkirmishHoverTarget::Checkbox(
            SkirmishCheckboxId::ShortGame0x54e
        ))
    );
    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            layout.static_rect(0x511).x,
            layout.static_rect(0x511).y
        ),
        Some(SkirmishHoverTarget::Trackbar(
            SkirmishTrackbarId::Credits0x511
        ))
    );
    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            layout.rows.side_combos[0].x,
            layout.rows.side_combos[0].y
        ),
        Some(SkirmishHoverTarget::ComboFace(SkirmishComboId::Side(0)))
    );

    open_list(&mut shell, &layout, &maps, SkirmishComboId::AiType(0));
    let content =
        combo_dropdown_content_rect(&shell, &layout, &maps, SkirmishComboId::AiType(0)).unwrap();
    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &maps,
            content.x + 1,
            content.y + COMBO_DROPDOWN_ROW_H + 1,
        ),
        Some(SkirmishHoverTarget::ComboItem {
            id: SkirmishComboId::AiType(0),
            item: SkirmishComboItem::AiType(SkirmishAiRowType::Easy),
        })
    );
}

#[test]
fn skirmish_status_help_includes_flag_and_right_panel_static_targets() {
    let layout = compute_layout(800, 600);
    let shell = controlled_country_shell();
    let maps = vec![test_map_entry("arena.map")];

    for flag in layout.flags.iter().take(layout.shown_rows) {
        let target = hovered_shell_control(&layout, &shell, &maps, flag.x, flag.y);
        assert_eq!(target, Some(SkirmishHoverTarget::FlagPicture));
        assert_eq!(
            status_help_key_for_hover(target.unwrap()),
            Some("STT:SkirmishPictureFlag")
        );
    }

    let game_type = layout.static_rect(crate::ui::skirmish_shell::layout::GAME_TYPE_STATIC);
    let game_type_target = hovered_shell_control(&layout, &shell, &maps, game_type.x, game_type.y);
    assert_eq!(
        game_type_target,
        Some(SkirmishHoverTarget::GameTypeLabel0x6ec)
    );
    assert_eq!(
        status_help_key_for_hover(game_type_target.unwrap()),
        Some("STT:SkirmishLabelGameType")
    );

    let map_label = layout.static_rect(crate::ui::skirmish_shell::layout::MAP_LABEL_STATIC);
    let map_label_target = hovered_shell_control(&layout, &shell, &maps, map_label.x, map_label.y);
    assert_eq!(
        map_label_target,
        Some(SkirmishHoverTarget::ScenarioLabel0x5a8)
    );
    assert_eq!(
        status_help_key_for_hover(map_label_target.unwrap()),
        Some("STT:SkirmishLabelScenario")
    );
}

#[test]
fn a_random_map_that_could_not_be_saved_says_so_over_the_hidden_chooser() {
    let layout = compute_choose_map_modal_layout(800, 600);
    let mut chooser = ChooseMapModalState::open(
        crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
        1,
        None,
        &[],
        &[],
        &layout,
    );
    chooser.hide();
    chooser.show_random_map_failure();

    let prompt = chooser.message_box.expect("the failure box");
    assert_eq!(prompt.answer(true), ChooseMapPromptAnswer::Close);
    assert!(chooser.is_hidden());
    assert!(chooser.close_prompt());
    assert!(!chooser.is_hidden());
}

#[test]
fn hovered_shell_control_blocks_parent_targets_when_modal_owns_input() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let chooser = compute_choose_map_modal_layout(800, 600);
    shell.choose_map_modal = Some(ChooseMapModalState::open(
        crate::ui::skirmish_shell::ChooseMapContext::Skirmish,
        1,
        None,
        &[],
        &[],
        &chooser,
    ));

    assert_eq!(
        hovered_shell_control(
            &layout,
            &shell,
            &[],
            layout.static_rect(0x617).x,
            layout.static_rect(0x617).y
        ),
        None
    );
}

#[test]
fn status_help_keys_use_verified_stt_mappings() {
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::OwnerDrawButton(
            OwnerDrawButton::StartGame0x617
        )),
        Some("STT:SkirmishButtonStartGame")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::PlayerName0x6a0),
        Some("STT:SkirmishEditPlayer")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::StatusHelp0x695),
        None
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::Checkbox(
            SkirmishCheckboxId::ShortGame0x54e
        )),
        Some("STT:SkirmishCBoxShortGame")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::Trackbar(
            SkirmishTrackbarId::Credits0x511
        )),
        Some("STT:SkirmishSliderCredits")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::MapPreview0x468),
        Some("STT:SkirmishMapThumbnail")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Side(0))),
        Some("STT:SkirmishComboCountry")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Start(0))),
        Some("STT:HostComboStart")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Team(0))),
        Some("STT:HostComboTeam")
    );
}

#[test]
fn status_help_color_row_uses_item_specific_stt_with_generic_miss_fallback() {
    for (item, key) in [
        (
            SkirmishComboItem::ColorSentinel(-2),
            "STT:PlayerColorRandom",
        ),
        (SkirmishComboItem::Color(0), "STT:PlayerColorGold"),
        (SkirmishComboItem::Color(5), "STT:PlayerColorSkyBlue"),
        (SkirmishComboItem::Color(7), "STT:PlayerColorPink"),
        (SkirmishComboItem::Color(8), "STT:PlayerColorObserver"),
    ] {
        assert_eq!(
            status_help_key_for_hover(SkirmishHoverTarget::ComboItem {
                id: SkirmishComboId::Color(0),
                item,
            }),
            Some(key)
        );
    }

    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboItem {
            id: SkirmishComboId::Color(0),
            item: SkirmishComboItem::Color(9),
        }),
        Some("STT:SkirmishComboColor")
    );
    assert_eq!(
        status_help_key_for_hover(SkirmishHoverTarget::ComboFace(SkirmishComboId::Color(0))),
        Some("STT:SkirmishComboColor")
    );
}

fn hovered_choose_map_modal_control(
    layout: &super::super::ChooseMapModalLayout,
    modal: &ChooseMapModalState,
    x: i32,
    y: i32,
) -> Option<ChooseMapHoverTarget> {
    use crate::ui::skirmish_shell::choose_map_page;
    let mut ui = crate::ui::shell::controller::DialogController::default();
    choose_map_page::sync_page(&mut ui, modal, layout);
    ui.on_pointer_move(x, y);
    choose_map_page::hover_target(ui.gui(), modal, x, y)
}


#[test]
fn checkbox_icon_click_toggles_but_label_click_does_not() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let checkbox = layout.static_rect(0x54E);
    let initial = shell.short_game;

    assert_eq!(
        handle_option_mouse_down(&mut shell, &layout, &[], checkbox.x, checkbox.y),
        SkirmishShellAction::None
    );
    assert_eq!(shell.short_game, !initial);
    assert_eq!(drain_sounds(), vec![PageCue::Checkbox]);

    let label = checkbox_text_rect(checkbox, crate::ui::shell::geom::RETAIL_SCALE);
    handle_option_mouse_down(&mut shell, &layout, &[], label.x, label.y + 1);
    assert_eq!(shell.short_game, !initial);
    assert!(drain_sounds().is_empty());
}

#[test]
fn a_press_above_the_admitted_strip_only_holds_the_mouse() {
    let layout = compute_layout(800, 600);
    let rect = layout.static_rect(0x511);
    for y in [rect.y, first_admitted_row(rect) - 1] {
        let mut shell = controlled_country_shell();
        handle_option_mouse_down(&mut shell, &layout, &[], rect.x + 39, y);
        handle_option_mouse_move(&mut shell, &layout, &[], rect.x, first_admitted_row(rect));
        assert_eq!(shell.starting_credits, CREDITS_MAX, "y={y}");
        assert_eq!(
            trackbar_hold(&shell),
            Some((SkirmishTrackbarId::Credits0x511, false))
        );
        assert!(drain_sounds().is_empty());
    }
}

#[test]
fn a_zero_money_increment_slides_credits_in_ones() {

    let ini = IniFile::from_str("[MultiplayerDialogSettings]\nMoneyIncrement=0\n");
    let mut shell = SkirmishShellState {
        trackbar_bounds: SkirmishTrackbarBounds::from_multiplayer_dialog_settings(&ini),
        ..Default::default()
    };
    let layout = compute_layout(800, 600);
    let rect = layout.static_rect(0x511);
    handle_option_mouse_down(
        &mut shell,
        &layout,
        &[],
        rect.x + 39,
        first_admitted_row(rect),
    );
    let range = shell
        .trackbar_bounds
        .range(SkirmishTrackbarId::Credits0x511);
    assert_eq!(range.step, 1);
    assert_eq!(
        shell.starting_credits,
        shell.trackbar_bounds.credits_from_visual_position(
            shell
                .trackbar_bounds
                .visual_range(SkirmishTrackbarId::Credits0x511)
                .value_at(39, rect.w)
        )
    );
    assert_eq!(shell.credits(), shell.starting_credits);
}


#[test]
fn trackbar_mouse_move_updates_while_capture_active() {
    let layout = compute_layout(800, 600);
    let Some(mut shell) = retail_ranges_shell() else {
        return;
    };
    let rect = layout.static_rect(0x511);
    let thumb_x = credits_thumb_x(&shell, rect);
    let y = first_admitted_row(rect);

    handle_option_mouse_down(&mut shell, &layout, &[], thumb_x, y);
    handle_option_mouse_move(&mut shell, &layout, &[], rect.x - 100, y);
    assert_eq!(shell.starting_credits, 5000);
    assert_eq!(drain_sounds(), vec![PageCue::ListClick]);

    handle_option_mouse_up(&mut shell);
    handle_option_mouse_move(&mut shell, &layout, &[], rect.x + 1000, y);
    assert_eq!(shell.starting_credits, 5000);
    assert_eq!(trackbar_hold(&shell), None);
    assert!(drain_sounds().is_empty());
}

#[test]
fn trackbar_rail_click_jumps_once_and_does_not_track_cursor() {
    let layout = compute_layout(800, 600);
    let Some(mut shell) = retail_ranges_shell() else {
        return;
    };
    let rect = layout.static_rect(0x511);

    handle_option_mouse_down(&mut shell, &layout, &[], 443, 319);

    handle_option_mouse_move(&mut shell, &layout, &[], 470, 319);

    let selected = shell.starting_credits;
    assert!((5000..10000).contains(&selected));
    assert_eq!(
        trackbar_hold(&shell),
        Some((SkirmishTrackbarId::Credits0x511, false))
    );
    assert_eq!(drain_sounds(), vec![PageCue::ListClick]);

    handle_option_mouse_up(&mut shell);
    handle_option_mouse_move(&mut shell, &layout, &[], rect.x - 100, 319);
    assert_eq!(shell.starting_credits, selected);
    assert_eq!(trackbar_hold(&shell), None);
    assert!(drain_sounds().is_empty());
}

#[test]
fn trackbar_repeated_drag_same_value_is_silent() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let rect = layout.static_rect(0x511);
    let thumb_x = credits_thumb_x(&shell, rect);
    let y = first_admitted_row(rect);

    handle_option_mouse_down(&mut shell, &layout, &[], thumb_x + THUMB_W / 2, y);
    handle_option_mouse_move(&mut shell, &layout, &[], rect.x + 66, y);
    assert_eq!(shell.credits(), 30_000);
    assert_eq!(drain_sounds(), vec![PageCue::ListClick]);
    handle_option_mouse_move(&mut shell, &layout, &[], rect.x + 66, y);
    assert_eq!(shell.credits(), 30_000);
    assert!(drain_sounds().is_empty());
}















#[test]
fn accepted_map_shrink_resets_and_hides_complete_opponent_rows_atomically() {
    let maps = [
        test_map_entry_with_starts("eight.mmx", 8),
        test_map_entry_with_starts("two.mmx", 2),
    ];
    let mut shell = SkirmishShellState {
        selected_map_idx: 0,
        ..Default::default()
    };
    for opponent in shell.opponents.iter_mut().take(4) {
        opponent.row_type = SkirmishAiRowType::Hard;
        opponent.enabled = true;
        opponent.country_random = false;
        opponent.color_claimed = true;
        opponent.start_position = LaunchStartPosition::Position(4);
        opponent.team = 1;
    }
    open_list(
        &mut shell,
        &compute_layout(800, 600),
        &maps,
        SkirmishComboId::Team(3),
    );

    assert!(accept_selected_map(&mut shell, &maps, 1));

    assert_eq!(shell.selected_map_idx, 1);
    assert!(player_row_visible(&shell, &maps, 1));
    assert!(!player_row_visible(&shell, &maps, 2));
    assert!(shell.opponents[0].is_active());
    for opponent in shell.opponents.iter().skip(1) {
        assert_eq!(opponent.row_type, SkirmishAiRowType::None);
        assert!(!opponent.enabled);
        assert!(opponent.country_random);
        assert!(!opponent.color_claimed);
        assert_eq!(opponent.start_position, LaunchStartPosition::Auto);
        assert_eq!(opponent.team, 3);
    }
    assert!(open_combo_dropdown(&shell).is_none());
}

#[test]
fn the_wide_page_scrolls_thirty_players_seven_computer_rows_at_a_time() {
    let maps = [test_map_entry_with_starts("thirty.mmx", 30)];
    let mut shell = SkirmishShellState::default();
    initialize_rows_for_selected_map(&mut shell, &maps);
    shell.set_wide(true, 30);
    let layout = super::super::compute_wide_layout(1920, 1080).expect("wide page");
    assert_eq!(layout.shown_rows, shell.shown_rows(30));
    assert_eq!(super::opponent_scroll_rows(&shell, &maps), Some((29, 7)));

    let mut seen = vec![0; 30];
    for first in [0, 7, 14, 21] {
        shell.first_opponent = first;
        for (row, count) in seen.iter_mut().enumerate().skip(1) {
            let shows = player_row_visible(&shell, &maps, row);
            let placed = combo_rect(&layout, &shell, SkirmishComboId::AiType(row - 1));
            assert_eq!(shows, placed.is_some(), "row {row} from {first}");
            *count += usize::from(shows);
        }
    }
    assert!(seen[1..29].iter().all(|&count| count == 1), "{seen:?}");
    assert_eq!(seen[29], 0);

    shell.first_opponent = 29;
    shell.set_wide(true, 30);
    assert_eq!(shell.first_opponent, 22);
    assert!(player_row_visible(&shell, &maps, 29));
    shell.set_wide(false, 30);
    assert_eq!((shell.first_opponent, shell.shown_rows(30)), (17, 13));
    assert!(player_row_visible(&shell, &maps, 29));
}

#[test]
fn switch_layout_is_a_button_on_the_wide_pages_alone() {
    use super::super::layout::LAYOUT_SWITCH;
    let maps = [test_map_entry_with_starts("thirty.mmx", 30)];
    let wide = super::super::compute_wide_layout(1920, 1080).expect("wide page");
    let panel = super::super::compute_wide_panel_map_layout(1920, 1080, 30).expect("wide page");
    for (panel_map, layout) in [(false, wide), (true, panel)] {
        let mut shell = SkirmishShellState::default();
        initialize_rows_for_selected_map(&mut shell, &maps);
        shell.panel_map = panel_map;
        shell.set_wide(true, 30);

        assert_eq!(layout.shown_rows, shell.shown_rows(30));
        let rows = super::opponent_scroll_rows(&shell, &maps);
        assert_eq!(rows, Some((29, layout.shown_rows - 1)));
        shell.first_opponent = 29;
        shell.set_wide(true, 30);
        assert!(player_row_visible(&shell, &maps, 29));

        let button = layout.static_rect(LAYOUT_SWITCH);
        let (x, y) = (button.x + button.w / 2, button.y + button.h / 2);
        drive(&mut shell, &layout, &maps, page::Pointer::Down, x, y);
        let action = drive(&mut shell, &layout, &maps, page::Pointer::Up, x, y);
        assert_eq!(action, Some(SkirmishShellAction::SwitchLayout));
    }
    assert!(compute_layout(800, 600).statics.get(LAYOUT_SWITCH).is_none());
}


#[test]
fn an_eight_start_map_ejects_rows_past_the_eighth_and_drops_the_scrollbar() {
    let maps = [
        test_map_entry_with_starts("thirty.mmx", 30),
        test_map_entry_with_starts("eight.mmx", 8),
    ];
    let mut shell = SkirmishShellState::default();
    initialize_rows_for_selected_map(&mut shell, &maps);
    assert!(handle_option_mouse_wheel(&mut shell, &maps, -3.0));
    shell.opponents[9].row_type = SkirmishAiRowType::Normal;

    assert!(ai_rows_beyond_limit_occupied(&shell.opponents, 8));
    assert!(accept_selected_map(&mut shell, &maps, 1));
    assert_eq!(shell.opponents[9].row_type, SkirmishAiRowType::None);
    assert!(player_row_visible(&shell, &maps, 1));
    assert!(player_row_visible(&shell, &maps, 7));
    let layout = compute_layout(800, 600);
    assert!(opponent_scroll_geometry(&layout, &shell, &maps).is_none());
}

#[test]
fn accepted_map_growth_reveals_rows_without_reactivating_hidden_state() {
    let maps = [
        test_map_entry_with_starts("two.mmx", 2),
        test_map_entry_with_starts("eight.mmx", 8),
    ];
    let mut shell = SkirmishShellState {
        selected_map_idx: 0,
        ..Default::default()
    };
    initialize_rows_for_selected_map(&mut shell, &maps);

    assert!(accept_selected_map(&mut shell, &maps, 1));

    assert!(player_row_visible(&shell, &maps, 7));
    assert!(
        shell
            .opponents
            .iter()
            .skip(1)
            .all(|opponent| opponent.row_type == SkirmishAiRowType::None)
    );
}

#[test]
fn accepted_equal_capacity_map_does_not_rewrite_rows() {
    let maps = [
        test_map_entry_with_starts("first.mmx", 4),
        test_map_entry_with_starts("second.mmx", 4),
    ];
    let mut shell = controlled_country_shell();
    shell.opponents[2].row_type = SkirmishAiRowType::Normal;
    shell.opponents[2].enabled = true;
    shell.opponents[2].team = 2;

    assert!(accept_selected_map(&mut shell, &maps, 1));

    assert_eq!(shell.opponents[2].row_type, SkirmishAiRowType::Normal);
    assert_eq!(shell.opponents[2].team, 2);
}

#[test]
fn hidden_rows_are_excluded_from_combo_and_hover_input() {
    let maps = [test_map_entry_with_starts("two.mmx", 2)];
    let mut shell = controlled_country_shell();
    initialize_rows_for_selected_map(&mut shell, &maps);
    let layout = compute_layout(800, 600);
    let hidden_ai_type = layout.rows.ai_type_combos[1];

    assert!(!combo_enabled(&shell, &maps, SkirmishComboId::AiType(1)));
    assert_eq!(
        hovered_shell_control(&layout, &shell, &maps, hidden_ai_type.x, hidden_ai_type.y),
        None
    );
}

#[test]
fn negative_native_capacity_hides_every_ai_row_without_eight_player_fallback() {
    let mut map = test_map_entry_with_starts("negative.mmx", 0);
    map.player_capacity = -2;
    let maps = [map];
    let mut shell = controlled_country_shell();

    initialize_rows_for_selected_map(&mut shell, &maps);

    assert!(player_row_visible(&shell, &maps, 0));
    assert!(!player_row_visible(&shell, &maps, 1));
    assert!(
        shell
            .opponents
            .iter()
            .all(|opponent| opponent.row_type == SkirmishAiRowType::None)
    );
}

#[test]
fn ai_type_none_applies_inactive_combo_defaults() {
    let mut shell = controlled_country_shell();
    shell.opponents[0].row_type = SkirmishAiRowType::Hard;
    shell.opponents[0].enabled = true;
    shell.opponents[0].country_random = false;
    shell.opponents[0].country = LaunchCountry::Yuri;
    shell.opponents[0].color_index = 4;
    shell.opponents[0].color_claimed = true;
    shell.opponents[0].start_position = LaunchStartPosition::Position(5);
    shell.opponents[0].team = 1;

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(0),
        SkirmishComboItem::AiType(SkirmishAiRowType::None),
    );

    assert_eq!(shell.opponents[0].row_type, SkirmishAiRowType::None);
    assert!(!shell.opponents[0].enabled);
    assert!(shell.opponents[0].country_random);
    assert_eq!(shell.opponents[0].country, LaunchCountry::Yuri);
    assert_eq!(shell.opponents[0].color_index, 4);
    assert!(!shell.opponents[0].color_claimed);
    assert_eq!(shell.opponents[0].start_position, LaunchStartPosition::Auto);
    assert_eq!(shell.opponents[0].team, 3);
}






#[test]
fn side_combo_exposes_random_country_and_verified_dropdown_cap() {
    let layout = compute_layout(800, 600);
    let shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let items = combo_items(&shell, &maps, SkirmishComboId::Side(0));

    assert_eq!(
        items.first().copied(),
        Some(SkirmishComboItem::Country(SkirmishCountryChoice::Random))
    );
    assert_eq!(items.len(), LaunchCountry::ALL.len() + 1);

    let dropdown = combo_dropdown_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    assert_eq!(dropdown.y, layout.rows.side_combos[0].y + COMBO_FACE_H + 1);
    assert_eq!(dropdown.h, 7 * COMBO_DROPDOWN_ROW_H);
    assert_eq!(
        combo_dropdown_visible_row_count(&shell, &maps, SkirmishComboId::Side(0)),
        7
    );
    let content =
        combo_dropdown_content_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    let scrollbar =
        combo_dropdown_scrollbar_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    assert_eq!(content.w, dropdown.w - ListMetrics::RETAIL.scrollbar_w);
    assert_eq!(scrollbar.x, dropdown.x + content.w);
    assert_eq!(scrollbar.h, dropdown.h);
}

#[test]
fn dropdown_hover_uses_scrolled_rows_and_only_click_commits_the_choice() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let id = SkirmishComboId::Side(0);
    let rect = combo_rect(&layout, &shell, id).unwrap();
    let saved = selected_combo_item(&shell, id);

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    let scrollbar = combo_dropdown_scrollbar_rect(&shell, &layout, &maps, id).unwrap();
    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        scrollbar.x + 1,
        scrollbar.y + scrollbar.h - 1,
    );
    handle_option_mouse_up(&mut shell);
    drain_sounds();
    assert_eq!(open_combo_dropdown(&shell).unwrap().top_index, 1);

    let content = combo_dropdown_content_rect(&shell, &layout, &maps, id).unwrap();
    let x = content.x + 1;
    let y = content.y + 2 * COMBO_DROPDOWN_ROW_H + 1;
    handle_option_mouse_move(&mut shell, &layout, &maps, x, y);
    assert_eq!(open_combo_dropdown(&shell).unwrap().hot_row, Some(3));
    assert_eq!(selected_combo_item(&shell, id), saved);
    assert!(drain_sounds().is_empty());

    handle_option_mouse_move(&mut shell, &layout, &maps, scrollbar.x + 1, scrollbar.y + 1);
    assert_eq!(open_combo_dropdown(&shell).unwrap().hot_row, Some(3));
    assert_eq!(selected_combo_item(&shell, id), saved);

    let picked = combo_items(&shell, &maps, id)[3];
    handle_option_mouse_down(&mut shell, &layout, &maps, x, y);
    assert_eq!(selected_combo_item(&shell, id), Some(picked));
    assert!(open_combo_dropdown(&shell).is_none());
    assert_eq!(drain_sounds(), vec![PageCue::ComboClose],);
}

#[test]
fn dropdown_wheel_is_inert_and_content_click_uses_top_index() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.rows.side_combos[0];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);

    assert!(!handle_option_mouse_wheel(&mut shell, &maps, -1.0));
    assert_eq!(open_combo_dropdown(&shell).unwrap().top_index, 0);
    assert!(drain_sounds().is_empty());

    let content =
        combo_dropdown_content_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    handle_option_mouse_down(&mut shell, &layout, &maps, content.x + 2, content.y + 1);

    assert_eq!(
        selected_combo_item(&shell, SkirmishComboId::Side(0)),
        combo_items(&shell, &maps, SkirmishComboId::Side(0))
            .first()
            .copied()
    );
    assert_eq!(open_combo_dropdown(&shell), None);
    assert_eq!(drain_sounds(), vec![PageCue::ComboClose]);
}

#[test]
fn dropdown_scrollbar_arrows_step_and_drag_clamp_top_index() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.rows.side_combos[0];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);
    let scrollbar =
        combo_dropdown_scrollbar_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        scrollbar.x + 1,
        scrollbar.y + scrollbar.h - 1,
    );
    assert_eq!(open_combo_dropdown(&shell).unwrap().top_index, 1);
    assert_eq!(
        dropdown_scroll_press(&shell),
        Some(DropdownScrollbarPressState {
            id: SkirmishComboId::Side(0),
            part: DropdownScrollbarPart::DownArrow,
        })
    );
    assert!(drain_sounds().is_empty());

    let thumb =
        combo_dropdown_scroll_thumb_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    handle_option_mouse_down(&mut shell, &layout, &maps, thumb.x + 1, thumb.y + 1);
    assert_eq!(
        dropdown_scroll_drag(&shell),
        Some(DropdownScrollDragState {
            id: SkirmishComboId::Side(0),
        })
    );
    assert_eq!(
        dropdown_scroll_press(&shell),
        Some(DropdownScrollbarPressState {
            id: SkirmishComboId::Side(0),
            part: DropdownScrollbarPart::Thumb,
        })
    );
    assert!(drain_sounds().is_empty());

    assert_eq!(open_combo_dropdown(&shell).unwrap().top_index, 1);
    handle_option_mouse_move(&mut shell, &layout, &maps, thumb.x + 1, thumb.y + 1);
    assert_eq!(open_combo_dropdown(&shell).unwrap().top_index, 0);
    handle_option_mouse_move(
        &mut shell,
        &layout,
        &maps,
        thumb.x + 1,
        scrollbar.y + scrollbar.h,
    );
    assert_eq!(
        open_combo_dropdown(&shell).unwrap().top_index,
        combo_dropdown_max_top_index(&shell, &maps, SkirmishComboId::Side(0))
    );
    assert!(drain_sounds().is_empty());
    handle_option_mouse_up(&mut shell);
    assert_eq!(dropdown_scroll_drag(&shell), None);
    assert_eq!(dropdown_scroll_press(&shell), None);
    assert!(drain_sounds().is_empty());
}

#[test]
fn skirmish_side_dropdown_scrollbar_track_click_jumps_to_native_top_index() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.rows.side_combos[0];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    drain_sounds();
    let scrollbar =
        combo_dropdown_scrollbar_rect(&shell, &layout, &maps, SkirmishComboId::Side(0)).unwrap();
    let max_top = combo_dropdown_max_top_index(&shell, &maps, SkirmishComboId::Side(0));
    let click_y = scrollbar.y + scrollbar.h - ListMetrics::RETAIL.arrow_h - 2;
    let selected_before = selected_combo_item(&shell, SkirmishComboId::Side(0));
    let expected = combo_list(&shell, &layout, &maps, SkirmishComboId::Side(0))
        .unwrap()
        .popup
        .scroll_geometry()
        .top_at_pointer(click_y);

    handle_option_mouse_down(&mut shell, &layout, &maps, scrollbar.x + 1, click_y);

    assert!(expected > 1);
    assert!(expected <= max_top);
    assert_eq!(open_combo_dropdown(&shell).unwrap().top_index, expected);
    assert_eq!(
        selected_combo_item(&shell, SkirmishComboId::Side(0)),
        selected_before
    );
    assert_eq!(
        open_combo_dropdown(&shell).unwrap().id,
        SkirmishComboId::Side(0)
    );
    assert_eq!(
        dropdown_scroll_press(&shell),
        Some(DropdownScrollbarPressState {
            id: SkirmishComboId::Side(0),
            part: DropdownScrollbarPart::Track,
        })
    );
    assert!(drain_sounds().is_empty());
}

#[test]
fn combo_arrow_opens_dropdown_and_selects_color_row() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();

    for opponent in &mut shell.opponents {
        opponent.row_type = SkirmishAiRowType::None;
        opponent.color_claimed = false;
    }
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.color_combos[0];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);

    assert_eq!(
        open_combo_dropdown(&shell),
        Some(OpenComboDropdown {
            id: SkirmishComboId::Color(0),
            top_index: 0,
            hot_row: Some(1),
        })
    );

    let dropdown = combo_dropdown_rect(&shell, &layout, &maps, SkirmishComboId::Color(0)).unwrap();
    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        dropdown.x + 2,
        dropdown.y + COMBO_DROPDOWN_ROW_H * 4 + 1,
    );

    assert_eq!(shell.player_color_index, 3);
    assert_eq!(open_combo_dropdown(&shell), None);
    assert_eq!(drain_sounds(), vec![PageCue::ComboClose]);
}

#[test]
fn skirmish_color_dropdown_normal_population_omits_initialized_row_8() {
    let mut shell = SkirmishShellState {
        player_color_index: 8,
        ..Default::default()
    };

    for opponent in &mut shell.opponents {
        opponent.row_type = SkirmishAiRowType::None;
        opponent.color_claimed = false;
    }
    let maps = [test_map_entry("map.mmx")];

    let items = combo_items(&shell, &maps, SkirmishComboId::Color(0));

    assert_eq!(items.first(), Some(&SkirmishComboItem::ColorSentinel(-2)));
    assert_eq!(
        &items[1..],
        &[
            SkirmishComboItem::Color(0),
            SkirmishComboItem::Color(1),
            SkirmishComboItem::Color(2),
            SkirmishComboItem::Color(3),
            SkirmishComboItem::Color(4),
            SkirmishComboItem::Color(5),
            SkirmishComboItem::Color(6),
            SkirmishComboItem::Color(7),
        ]
    );
    assert!(!items.contains(&SkirmishComboItem::Color(8)));
    assert_eq!(
        selected_combo_item(&shell, SkirmishComboId::Color(0)),
        Some(SkirmishComboItem::Color(7))
    );
    assert_eq!(
        selected_combo_item_index(&shell, &maps, SkirmishComboId::Color(0)),
        Some(8)
    );
}

#[test]
fn collapsed_combo_face_click_plays_open_sound_without_opening() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.rows.side_combos[0];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + 2, rect.y + 1);

    assert_eq!(open_combo_dropdown(&shell), None);
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    assert_eq!(
        open_combo_dropdown(&shell).map(|open| open.id),
        Some(SkirmishComboId::Side(0))
    );
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);
}

#[test]
fn switching_combos_closes_first_without_opening_second() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let combo_a = layout.rows.side_combos[0];
    let combo_b = layout.rows.start_combos[0];

    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        combo_a.x + combo_a.w - 1,
        combo_a.y + 1,
    );
    assert_eq!(
        open_combo_dropdown(&shell).map(|open| open.id),
        Some(SkirmishComboId::Side(0))
    );
    drain_sounds();

    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        combo_b.x + combo_b.w - 1,
        combo_b.y + 1,
    );
    assert_eq!(open_combo_dropdown(&shell), None);
    assert_eq!(drain_sounds(), vec![PageCue::ComboClose]);

    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        combo_b.x + combo_b.w - 1,
        combo_b.y + 1,
    );
    assert_eq!(
        open_combo_dropdown(&shell).map(|open| open.id),
        Some(SkirmishComboId::Start(0))
    );
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);
}

#[test]
fn start_dropdown_omits_starts_reserved_by_other_rows() {
    let mut shell = SkirmishShellState {
        player_start_position: LaunchStartPosition::Position(0),
        ..Default::default()
    };
    shell.opponents[0].start_position = LaunchStartPosition::Position(1);
    let maps = [test_map_entry_with_starts("map.mmx", 4)];

    let items = combo_items(&shell, &maps, SkirmishComboId::Start(2));

    assert!(items.contains(&SkirmishComboItem::Start(LaunchStartPosition::Auto)));
    assert!(!items.contains(&SkirmishComboItem::Start(LaunchStartPosition::Position(0))));
    assert!(!items.contains(&SkirmishComboItem::Start(LaunchStartPosition::Position(1))));
    assert!(items.contains(&SkirmishComboItem::Start(LaunchStartPosition::Position(2))));
    assert!(items.contains(&SkirmishComboItem::Start(LaunchStartPosition::Position(3))));
}

#[test]
fn ai_type_dropdown_updates_active_row_state() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.rows.ai_type_combos[1];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);
    assert_eq!(drain_sounds(), vec![PageCue::ComboOpen]);
    let dropdown = combo_dropdown_rect(&shell, &layout, &maps, SkirmishComboId::AiType(1)).unwrap();
    handle_option_mouse_down(
        &mut shell,
        &layout,
        &maps,
        dropdown.x + 2,
        dropdown.y + COMBO_DROPDOWN_ROW_H * 2 + 1,
    );

    assert_eq!(shell.opponents[1].row_type, SkirmishAiRowType::Normal);
    assert!(shell.opponents[1].enabled);
    assert_eq!(shell.opponents[1].difficulty, AiDifficulty::Normal);
    assert_eq!(drain_sounds(), vec![PageCue::ComboClose]);
}

#[test]
fn inactive_ai_sibling_combo_does_not_open() {
    let layout = compute_layout(800, 600);
    let mut shell = controlled_country_shell();
    let maps = [test_map_entry("map.mmx")];
    let rect = layout.rows.side_combos[2];

    handle_option_mouse_down(&mut shell, &layout, &maps, rect.x + rect.w - 1, rect.y + 1);

    assert_eq!(open_combo_dropdown(&shell), None);
}

#[test]
fn color_default_state_each_row_excludes_other_claimed_colors() {

    let mut shell = controlled_country_shell();

    for opponent in shell.opponents.iter_mut().take(SKIRMISH_AI_SLOT_COUNT) {
        opponent.row_type = SkirmishAiRowType::Easy;
        opponent.color_claimed = true;
    }
    let maps = [test_map_entry("map.mmx")];

    for row in 0..SKIRMISH_AI_SLOT_COUNT + 1 {
        let items = combo_items(&shell, &maps, SkirmishComboId::Color(row));

        assert_eq!(items.len(), 2, "row {row} should see sentinel + self only");
        assert_eq!(items[0], SkirmishComboItem::ColorSentinel(-2));
        let expected_color = if row == 0 {
            shell.player_color_index
        } else {
            shell.opponents[row - 1].color_index
        };
        assert_eq!(items[1], SkirmishComboItem::Color(expected_color));
    }
}

#[test]
fn color_selection_evicts_prior_claimant() {

    let mut shell = SkirmishShellState {
        player_color_index: 0,
        player_color_claimed: true,
        ..Default::default()
    };
    shell.opponents[0].row_type = SkirmishAiRowType::Easy;
    shell.opponents[0].color_index = 5;
    shell.opponents[0].color_claimed = true;

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Color(0),
        SkirmishComboItem::Color(5),
    );

    assert_eq!(shell.player_color_index, 5);
    assert!(shell.player_color_claimed);
    assert!(
        !shell.opponents[0].color_claimed,
        "AI row 1 must have its claim evicted when the player takes its color"
    );

    assert_eq!(shell.opponents[0].color_index, 5);
}

#[test]
fn sentinel_release_makes_color_available_to_other_rows() {

    let mut shell = SkirmishShellState {
        player_color_index: 0,
        player_color_claimed: true,
        ..Default::default()
    };
    shell.opponents[0].row_type = SkirmishAiRowType::Easy;
    shell.opponents[0].color_index = 3;
    shell.opponents[0].color_claimed = true;
    shell.opponents[1].row_type = SkirmishAiRowType::Easy;
    shell.opponents[1].color_index = 6;
    shell.opponents[1].color_claimed = true;
    let maps = [test_map_entry("map.mmx")];

    let before = combo_items(&shell, &maps, SkirmishComboId::Color(2));
    assert!(!before.contains(&SkirmishComboItem::Color(3)));

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Color(1),
        SkirmishComboItem::ColorSentinel(-2),
    );

    assert!(!shell.opponents[0].color_claimed);
    assert_eq!(shell.opponents[0].color_index, 3, "cached color preserved");
    let after = combo_items(&shell, &maps, SkirmishComboId::Color(2));
    assert!(after.contains(&SkirmishComboItem::Color(3)));
}

#[test]
fn ai_type_none_releases_color() {

    let mut shell = SkirmishShellState {
        player_color_index: 0,
        player_color_claimed: true,
        ..Default::default()
    };
    shell.opponents[0].row_type = SkirmishAiRowType::Easy;
    shell.opponents[0].color_index = 4;
    shell.opponents[0].color_claimed = true;
    shell.opponents[1].row_type = SkirmishAiRowType::Easy;
    shell.opponents[1].color_index = 7;
    shell.opponents[1].color_claimed = true;
    let maps = [test_map_entry("map.mmx")];

    let before = combo_items(&shell, &maps, SkirmishComboId::Color(2));
    assert!(!before.contains(&SkirmishComboItem::Color(4)));

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(0),
        SkirmishComboItem::AiType(SkirmishAiRowType::None),
    );

    assert!(!shell.opponents[0].color_claimed);
    let after = combo_items(&shell, &maps, SkirmishComboId::Color(2));
    assert!(after.contains(&SkirmishComboItem::Color(4)));
}

#[test]
fn random_color_remains_the_selected_visible_sentinel() {
    let mut shell = SkirmishShellState {
        player_color_index: 3,
        player_color_claimed: false,
        ..Default::default()
    };
    shell.opponents[0].color_index = 6;
    shell.opponents[0].color_claimed = false;
    let maps = [test_map_entry("map.mmx")];

    assert_eq!(
        selected_combo_item(&shell, SkirmishComboId::Color(0)),
        Some(SkirmishComboItem::ColorSentinel(-2))
    );
    assert_eq!(
        selected_combo_item(&shell, SkirmishComboId::Color(1)),
        Some(SkirmishComboItem::ColorSentinel(-2))
    );
    assert_eq!(
        selected_combo_item_index(&shell, &maps, SkirmishComboId::Color(0)),
        Some(0)
    );
}


#[test]
fn all_colors_claimed_activation_leaves_row_without_claim() {

    let mut shell = SkirmishShellState {
        player_color_index: 0,
        player_color_claimed: true,
        ..Default::default()
    };
    for (idx, opponent) in shell.opponents.iter_mut().enumerate() {
        opponent.row_type = SkirmishAiRowType::Easy;
        opponent.color_index = idx + 1;
        opponent.color_claimed = true;
    }

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(0),
        SkirmishComboItem::AiType(SkirmishAiRowType::None),
    );

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Color(2),
        SkirmishComboItem::Color(1),
    );

    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(0),
        SkirmishComboItem::AiType(SkirmishAiRowType::Easy),
    );

    assert_eq!(shell.opponents[0].row_type, SkirmishAiRowType::Easy);
    assert!(
        !shell.opponents[0].color_claimed,
        "reactivation must not silently re-grab a color another row took"
    );
    assert!(
        shell.opponents[1].color_claimed && shell.opponents[1].color_index == 1,
        "the other row's claim on color 1 must be preserved"
    );
}

#[test]
fn ares_country_catalog_sorts_hides_and_exposes_flag_and_status() {
    use crate::rules::ini_parser::IniFile;
    let _ares = crate::rules::ares_switch::read_ares_way(true);
    let ini = IniFile::from_str(
        "[Countries]\n0=Low\n1=High\n2=Hidden\n3=Custom\n\
         [Low]\nMultiplay=yes\nUIName=NAME:Low\nListIndex=10\n\
         [High]\nMultiplay=yes\nUIName=NAME:High\nListIndex=1\n\
         [Hidden]\nMultiplay=yes\nUIName=NAME:Hidden\nListIndex=-1\n\
         [Custom]\nMultiplay=yes\nUIName=NAME:Custom\nListIndex=5\n\
         File.Flag=CustomFlag.PCX\nMenuText.Status=STT:Custom\n",
    );
    let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
        .process()
        .expect("country catalog rules");
    let rules =
        crate::rules::ruleset::RuleSet::from_processed_rules(&processed).expect("country catalog");
    let expected = vec![
        SkirmishComboItem::Country(SkirmishCountryChoice::Random),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(1),
        )),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(3),
        )),
        SkirmishComboItem::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(0),
        )),
    ];
    assert_eq!(country_choices(&rules), expected);
    let mut shell = SkirmishShellState::default();
    shell.refresh_country_catalog(&rules);
    assert_eq!(
        shell
            .country_catalog
            .flag_for_choice(false, LaunchCountry::from_country_index(3)),
        Some("customflag.pcx")
    );
    assert_eq!(
        shell
            .country_catalog
            .status_key_for_choice(SkirmishCountryChoice::Country(
                LaunchCountry::from_country_index(3)
            )),
        Some("STT:Custom")
    );
    assert_eq!(
        status_help_key_for_hover_with_catalog(
            SkirmishHoverTarget::ComboItem {
                id: SkirmishComboId::Side(0),
                item: SkirmishComboItem::Country(SkirmishCountryChoice::Country(
                    LaunchCountry::from_country_index(3)
                )),
            },
            Some(&shell.country_catalog),
        ),
        Some("STT:Custom")
    );
    assert_eq!(
        status_help_key_for_hover_with_catalog(
            SkirmishHoverTarget::ComboItem {
                id: SkirmishComboId::Side(0),
                item: SkirmishComboItem::Country(SkirmishCountryChoice::Random),
            },
            Some(&shell.country_catalog),
        ),
        Some("STT:PlayerSideRandom")
    );
}

#[test]
fn saved_setup_loads_back_through_the_combo_rules() {
    use SkirmishComboId as Id;
    use SkirmishComboItem as Item;
    let maps = [test_map_entry_with_starts("four.map", 4)];
    let country = |index| {
        Item::Country(SkirmishCountryChoice::Country(
            LaunchCountry::from_country_index(index),
        ))
    };
    let page = || {
        let mut shell = controlled_country_shell();
        initialize_rows_for_selected_map(&mut shell, &maps);
        shell
    };
    let mut shell = page();
    for (id, item) in [
        (Id::Side(0), country(6)),
        (Id::Color(0), Item::Color(2)),
        (Id::Start(0), Item::Start(LaunchStartPosition::Position(3))),
        (Id::Team(0), Item::Team(1)),
        (Id::AiType(0), Item::AiType(SkirmishAiRowType::Hard)),
        (Id::Side(1), country(2)),
        (Id::Color(1), Item::Color(5)),
        (Id::Start(1), Item::Start(LaunchStartPosition::Position(0))),
        (Id::Team(1), Item::Team(0)),
        (Id::AiType(1), Item::AiType(SkirmishAiRowType::Normal)),
        (Id::Side(2), country(8)),
        (Id::Team(2), Item::Team(1)),
    ] {
        apply_combo_selection_for_test(&mut shell, id, item);
    }
    shell.game_speed = 2;
    shell.starting_credits = 7500;
    shell.short_game = false;
    shell.crates = false;
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    assert_eq!(saved.computers.len(), 3, "a four-start map shows three");

    let mut loaded = page();
    for (id, item) in [
        (Id::AiType(2), Item::AiType(SkirmishAiRowType::Easy)),
        (Id::Color(3), Item::Color(2)),
        (Id::Start(3), Item::Start(LaunchStartPosition::Position(3))),
    ] {
        apply_combo_selection_for_test(&mut loaded, id, item);
    }
    loaded.game_speed = 5;
    saved.apply(&mut loaded, &maps);
    assert_eq!(SkirmishSavedSetup::capture(&loaded, &maps), saved);

    let mut clash = saved.clone();
    clash.computers[1].seat.color = Some(5);
    clash.computers[1].seat.start = LaunchStartPosition::Position(4);
    clash.apply(&mut loaded, &maps);
    let shown = SkirmishSavedSetup::capture(&loaded, &maps);
    assert_eq!(shown.computers[0].seat.color, Some(5));
    assert_eq!(shown.computers[1].seat.color, None);
    assert_eq!(shown.computers[1].seat.start, LaunchStartPosition::Auto);
}

#[test]
fn saved_setup_keeps_computer_rows_scrolled_out_of_view() {
    let maps = [test_map_entry_with_starts("thirty.mmx", 30)];
    let page = || {
        let mut shell = controlled_country_shell();
        initialize_rows_for_selected_map(&mut shell, &maps);
        shell
    };

    let mut shell = page();
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(28),
        SkirmishComboItem::AiType(SkirmishAiRowType::Hard),
    );
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Start(29),
        SkirmishComboItem::Start(LaunchStartPosition::Position(29)),
    );
    assert!(!player_row_visible(&shell, &maps, 29));
    let saved = SkirmishSavedSetup::capture(&shell, &maps);
    assert_eq!(saved.computers.len(), 29);

    let mut loaded = page();
    saved.apply(&mut loaded, &maps);
    assert_eq!(loaded.opponents[28].row_type, SkirmishAiRowType::Hard);
    assert_eq!(SkirmishSavedSetup::capture(&loaded, &maps), saved);
}

#[test]
fn a_scrolling_start_or_team_list_keeps_the_face_width_for_its_captions() {

    let maps = [test_map_entry_with_starts("ten.mmx", 10)];
    let mut shell = SkirmishShellState::default();
    initialize_rows_for_selected_map(&mut shell, &maps);
    let layout = compute_layout(800, 600);
    assert_eq!(
        combo_items(&shell, &maps, SkirmishComboId::Team(0)),
        std::iter::once(-2)
            .chain(0..i32::from(crate::skirmish_launch::SKIRMISH_TEAMS))
            .map(SkirmishComboItem::Team)
            .collect::<Vec<_>>()
    );
    for id in [SkirmishComboId::Start(0), SkirmishComboId::Team(0)] {
        assert!(combo_dropdown_needs_scrollbar(&shell, &maps, id), "{id:?}");
        let face = combo_face_rect(combo_rect(&layout, &shell, id).unwrap(), layout.scale);
        let content = combo_dropdown_content_rect(&shell, &layout, &maps, id).unwrap();
        let bar = combo_dropdown_scrollbar_rect(&shell, &layout, &maps, id).unwrap();
        assert_eq!((content.x, content.w), (face.x, face.w), "{id:?}");
        assert_eq!(bar.x, face.x + face.w, "{id:?}");
    }
}

#[test]
fn a_low_row_of_the_longer_list_opens_its_list_upward() {
    let maps = [test_map_entry_with_starts("thirty.mmx", 30)];
    let mut shell = SkirmishShellState::default();
    initialize_rows_for_selected_map(&mut shell, &maps);
    for row in [1, 12] {
        apply_combo_selection_for_test(
            &mut shell,
            SkirmishComboId::AiType(row - 1),
            SkirmishComboItem::AiType(SkirmishAiRowType::Easy),
        );
    }
    let layout = compute_layout_for_rows(800, 600, 30);
    let list_and_face = |id| {
        let face = combo_face_rect(combo_rect(&layout, &shell, id).unwrap(), layout.scale);
        (
            combo_dropdown_rect(&shell, &layout, &maps, id).unwrap(),
            face,
        )
    };

    let (list, face) = list_and_face(SkirmishComboId::Start(12));
    assert!(face.y + face.h + 1 + list.h > layout.status_help.y);
    assert_eq!(list.y + list.h, face.y - 1);
    let (list, face) = list_and_face(SkirmishComboId::Start(1));
    assert_eq!(list.y, face.y + face.h + 1);
}

#[test]
fn seat_actions_and_ai_teams_go_through_the_rows() {
    use crate::skirmish_launch::AiDifficulty;
    use crate::ui::team_tools::{SeatAction, TeamPreset};
    let maps = [test_map_entry_with_starts("four.mmx", 4)];
    let mut shell = SkirmishShellState::default();
    initialize_rows_for_selected_map(&mut shell, &maps);
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::AiType(0),
        SkirmishComboItem::AiType(SkirmishAiRowType::Easy),
    );
    apply_combo_selection_for_test(
        &mut shell,
        SkirmishComboId::Team(0),
        SkirmishComboItem::Team(0),
    );
    apply_seat_action(&mut shell, &maps, SeatAction::FillAi(None), || {
        AiDifficulty::Hard
    });
    let types: Vec<SkirmishAiRowType> = shell.opponents[..4]
        .iter()
        .map(|opponent| opponent.row_type)
        .collect();
    assert_eq!(
        types,
        [
            SkirmishAiRowType::Easy,
            SkirmishAiRowType::Hard,
            SkirmishAiRowType::Hard,
            SkirmishAiRowType::None,
        ]
    );
    assert!(apply_team_preset(&mut shell, &maps, TeamPreset::AiTeams(2)));
    let teams: Vec<i32> = shell.opponents[..3]
        .iter()
        .map(|opponent| opponent.team)
        .collect();
    assert_eq!((shell.player_team, teams), (0, vec![0, 0, 1]));
    assert!(!apply_team_preset(
        &mut shell,
        &maps,
        TeamPreset::AiTeams(4)
    ));
    apply_seat_action(&mut shell, &maps, SeatAction::RemoveAi, || {
        AiDifficulty::Hard
    });
    assert!(shell.opponents.iter().all(|opponent| !opponent.is_active()));
}
