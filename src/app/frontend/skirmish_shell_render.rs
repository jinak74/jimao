use crate::app::frontend::state::FrontendState;
use crate::app::input::ime::ImeState;

mod chrome;
mod controls;
mod draw_order;
pub(crate) mod gui_paint;
pub(super) mod headquarters_controls;
mod in_game_shell;
pub(crate) use in_game_shell::{
    current_in_game_shell_layout, in_game_shell_cursor, in_game_shell_size,
    native_in_game_shell_active, prepare_in_game_pictures,
};
mod pause_menu;
pub(crate) use pause_menu::render_pause_menu_shell;
mod saved_games;
pub(crate) use saved_games::render_saved_game_shell;
mod launcher_options;
pub(crate) use launcher_options::{paint_options_settings, render_launcher_options};
mod modals;
mod modern;
mod network_failure;
pub(crate) use modals::render_saved_game_loading;
pub(crate) use network_failure::render_network_failure;
mod preview;
mod text;

pub(crate) use preview::{
    SkirmishPreviewTexture, is_random_map_sentinel_entry, start_marker_picture,
};
pub(super) use text::text_covered_by_overlay;

pub(crate) use text::{
    skirmish_labels, skirmish_right_panel_label_strings,
    skirmish_selected_map_name,
};

pub(crate) fn choose_map_search_ime_area(
    ime: &ImeState,
    bit_font: &BitFont,
    layout: &ChooseMapModalLayout,
    search: &str,
) -> crate::ui::shell::geom::RectPx {
    let display = text::map_search_display(ime, search);
    text::map_search_caret_rect(bit_font, &display, layout.map_search, layout.scale)
        .unwrap_or(layout.map_search)
}

use crate::app::AppState;
use crate::render::bit_font::BitFont;
use crate::ui::skirmish_shell::{ChooseMapModalLayout, SkirmishShellAction};

const PRESSED_BUTTON_CONTENT_OFFSET_Y: i32 = 2;
const START_MARKER_OFFSET_X: i32 = -9;
const START_MARKER_OFFSET_Y: i32 = -6;
const BUTTON_DISABLED_ALPHA: f32 = 0x80 as f32 / 255.0;
const SHELL_PARENT_BACKGROUND_DEPTH: f32 = 0.00090;
const SHELL_LOWER_STRIP_DEPTH: f32 = 0.00077;
const SHELL_CONTROL_DEPTH: f32 = 0.00055;
const SHELL_CONTROL_TEXT_DEPTH: f32 = 0.00039;
const SHELL_SWATCH_DEPTH: f32 = 0.00054;
const SHELL_EDIT_FRAME_DEPTH: f32 = 0.00053;
const SHELL_EDIT_SELECTION_DEPTH: f32 = 0.00040;
const SHELL_EDIT_CARET_DEPTH: f32 = 0.00037;
const SHELL_DROPDOWN_DEPTH: f32 = 0.00034;
const SHELL_DROPDOWN_TEXT_DEPTH: f32 = 0.00029;

const SHELL_CURSOR_DEPTH: f32 = 0.00001;

const SHELL_LABEL_TEXT_RGB: [f32; 3] = [1.0, 1.0, 0.0];
const SHELL_DISABLED_TEXT_RGB_FROM_PACKED_0000009F: [f32; 3] = [0x9F as f32 / 255.0, 0.0, 0.0];
const COMBODROPWIN_TEXT_INSET_X: i32 = 3;

const OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7: [f32; 3] = [
    0xA7 as f32 / 255.0,
    0xBE as f32 / 255.0,
    0xC5 as f32 / 255.0,
];
const OWNERDRAW_BEVEL_DARK_RGB_FROM_PACKED_00807A68: [f32; 3] = [
    0x68 as f32 / 255.0,
    0x7A as f32 / 255.0,
    0x80 as f32 / 255.0,
];
const OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF: [f32; 3] = [1.0, 0.0, 0.0];
const SHELL_DROPDOWN_BG_RGB_PENDING_COMBODROPWIN_SOURCE_CAPTURE: [f32; 3] = [0.015, 0.024, 0.018];
const SHELL_SCROLLBAR_TRACK_RGB_PENDING_SCROLLBAR_SOURCE_CAPTURE: [f32; 3] = [0.035, 0.042, 0.034];
const SHELL_MODAL_BG_RGB: [f32; 3] = [0.020, 0.032, 0.025];
const SHELL_MODAL_PANEL_RGB: [f32; 3] = [0.050, 0.060, 0.044];

pub(crate) fn flag_pcx_for_side_item_data(item_data: i32) -> Option<&'static str> {
    match item_data {
        -3 => Some("obsi.pcx"),
        -2 => Some("rani.pcx"),
        0 => Some("usai.pcx"),
        1 => Some("japi.pcx"),
        2 => Some("frai.pcx"),
        3 => Some("geri.pcx"),
        4 => Some("gbri.pcx"),
        5 => Some("djbi.pcx"),
        6 => Some("arbi.pcx"),
        7 => Some("lati.pcx"),
        8 => Some("rusi.pcx"),
        9 => Some("yrii.pcx"),
        _ => None,
    }
}

pub(crate) fn render_skirmish_shell(
    state: &mut AppState,
    encoder: &mut wgpu::CommandEncoder,
    destination: &wgpu::Texture,
) -> anyhow::Result<SkirmishShellAction> {
    anyhow::ensure!(
        state.renderer.headquarters_art.is_some(),
        "headquarters artwork is required to render the skirmish page",
    );
    Ok(modern::render(state, encoder, destination))
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;
    use super::{
        chrome::*,
        controls::*,
        draw_order::{LowerStripRole, lower_strip_role},
        preview::*,
        text::*,
    };
    use crate::map::preview::PreviewSourceBounds;
    use crate::render::skirmish_shell_chrome::SkirmishShellChromeEntry;
    use crate::ui::skirmish_shell::{
        COMBO_DROPDOWN_ROW_H, RectPx, SkirmishShellState, compute_layout,
    };

    fn test_entry(width: f32, height: f32) -> SkirmishShellChromeEntry {
        SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [width, height],
        }
    }

    #[test]
    fn scrollbar_arrow_entry_uses_pressed_art_only_while_pressed() {
        let released = test_entry(20.0, 22.0);
        let pressed = test_entry(21.0, 23.0);

        assert_eq!(
            scrollbar_arrow_entry(Some(released), Some(pressed), false)
                .unwrap()
                .pixel_size,
            released.pixel_size
        );
        assert_eq!(
            scrollbar_arrow_entry(Some(released), Some(pressed), true)
                .unwrap()
                .pixel_size,
            pressed.pixel_size
        );
        assert_eq!(
            scrollbar_arrow_entry(Some(released), None, true)
                .unwrap()
                .pixel_size,
            released.pixel_size
        );
    }

    #[test]
    fn decode_preview_from_map_bytes_decodes_lazy_preview_pack() {
        let bytes = b"[Preview]\nSize=0,0,2,1\n[PreviewPack]\n1=CgAGABcBAgMEBQYRAAA=\n";
        let decoded = decode_preview_from_map_bytes(bytes, "packed.map").expect("decoded preview");

        assert_eq!(decoded.width, 2);
        assert_eq!(decoded.height, 1);
        assert_eq!(decoded.rgba, vec![1, 2, 3, 255, 4, 5, 6, 255]);
    }

    #[test]
    #[ignore = "requires the configured stock retail RA2/YR install"]
    fn official_pkt_backed_skirmish_map_preview_decodes_from_mix_and_fits_right_panel() {
        let config = crate::util::config::GameConfig::load().expect("game config");
        let mut assets = crate::assets::asset_manager::AssetManager::new(
            &config.paths.ra2_dir,
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .expect("assets");
        let records = crate::map::scenario_sources::list_skirmish_scenario_records_with_assets(
            &config.paths.ra2_dir,
            &mut assets,
            None,
        )
        .expect("scenario records");
        let record = records
            .iter()
            .find(|record| {
                matches!(
                    record.source,
                    crate::map::skirmish_scenarios::SkirmishScenarioSource::MissionsMdPkt
                ) && record.preview.has_packed_preview
            })
            .expect("official PKT-backed map with PreviewPack");
        let entry = record.to_map_menu_entry();

        let decoded = decode_preview_for_map_entry(
            &entry,
            Some(config.paths.ra2_dir.as_path()),
            Some(&assets),
        )
        .expect("official preview decoded");
        let preview_rect = compute_layout(800, 600).map_preview;
        let fitted = aspect_fit_rect(preview_rect, decoded.width, decoded.height);

        assert_eq!(
            decoded.rgba.len(),
            (decoded.width * decoded.height * 4) as usize
        );
        assert!(fitted.w > 0 && fitted.h > 0);
        assert_eq!(fitted.intersect(preview_rect), fitted);
    }

    #[test]
    fn button_segments_tile_middle_and_keep_caps() {
        let rect = RectPx::new(644, 241, 156, 42);
        let segments = build_button_segments(rect, 7.0, 64.0, 10.0);
        let expected = [
            (ButtonPiece::Left, 644.0, 7.0),
            (ButtonPiece::Middle, 651.0, 64.0),
            (ButtonPiece::Middle, 715.0, 64.0),
            (ButtonPiece::Middle, 779.0, 18.0),
            (ButtonPiece::Right, 790.0, 10.0),
        ];

        assert_eq!(segments.len(), expected.len());
        for (segment, (piece, x, width)) in segments.iter().zip(expected) {
            assert_eq!(segment.piece, piece);
            assert_eq!(segment.x, x);
            assert_eq!(segment.width, width);
        }
    }

    #[test]
    fn final_middle_segment_clips_when_width_is_not_tile_multiple() {
        let rect = RectPx::new(0, 0, 162, 37);
        let segments = build_button_segments(rect, 8.0, 60.0, 8.0);
        let middle_segments: Vec<_> = segments
            .iter()
            .filter(|s| s.piece == ButtonPiece::Middle)
            .collect();
        assert!(middle_segments.len() > 1);
        let last_middle = middle_segments.last().unwrap();
        assert!(last_middle.width < 60.0);
        assert!(last_middle.uv_width_ratio < 1.0);
    }

    #[test]
    fn button_segment_sprites_keep_native_art_height() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [8.0, 30.0],
        };
        let segment = ButtonSegment {
            piece: ButtonPiece::Left,
            x: 635.0,
            width: 8.0,
            uv_x_ratio: 0.0,
            uv_width_ratio: 1.0,
        };

        assert_eq!(button_segment_sprite_size(entry, segment), [8.0, 30.0]);
    }

    #[test]
    fn button_art_y_centers_native_height_and_offsets_pressed_enabled() {
        let rect = RectPx::new(644, 241, 156, 42);

        assert_eq!(button_art_y(rect, 30.0, false, false), 247.0);
        assert_eq!(button_art_y(rect, 30.0, true, false), 249.0);
        assert_eq!(button_art_y(rect, 30.0, true, true), 247.0);
    }

    #[test]
    fn button_middle_tile_uses_centered_source_phase_when_source_is_wider() {
        let rect = RectPx::new(10, 20, 40, 42);
        let segments = build_button_segments(rect, 7.0, 64.0, 10.0);
        let middle = segments
            .iter()
            .find(|segment| segment.piece == ButtonPiece::Middle)
            .unwrap();

        assert_eq!(middle.x, 17.0);
        assert_eq!(middle.width, 30.0);
        assert_f32_close(middle.uv_x_ratio, 17.0 / 64.0);
        assert_f32_close(middle.uv_width_ratio, 30.0 / 64.0);
    }

    #[test]
    fn pressed_buttons_select_down_skin_assets() {
        assert_eq!(
            button_piece_asset_names(false),
            ("bue_li30.pcx", "bue_mi30.pcx", "bue_ri30.pcx")
        );
        assert_eq!(
            button_piece_asset_names(true),
            ("bde_li30.pcx", "bde_mi30.pcx", "bde_ri30.pcx")
        );
    }

    #[test]
    fn right_panel_buttons_use_sdbtnanm_type1_frames() {
        assert_eq!(right_panel_button_sdbtnanm_frame_index(false, false), 2);
        assert_eq!(right_panel_button_sdbtnanm_frame_index(true, false), 4);
        assert_eq!(right_panel_button_sdbtnanm_frame_index(true, true), 2);
    }

    fn assert_f32_close(left: f32, right: f32) {
        assert!((left - right).abs() < 0.00001, "{left} != {right}");
    }

    #[test]
    fn flag_entry_draws_native_size_centered_when_smaller_than_rect() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.5, 0.25],
            pixel_size: [20.0, 10.0],
        };
        let mut out = Vec::new();

        push_flag_entry_clipped_centered(
            &mut out,
            entry,
            RectPx::new(100, 50, 30, 16),
            crate::ui::shell::geom::RETAIL_SCALE,
            0.00057,
        );

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].position, [105.0, 53.0]);
        assert_eq!(out[0].size, [20.0, 10.0]);
        assert_eq!(out[0].uv_origin, entry.uv_origin);
        assert_eq!(out[0].uv_size, entry.uv_size);
    }

    #[test]
    fn a_stretched_page_grows_the_flag_art_with_its_cell() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.5, 0.25],
            pixel_size: [20.0, 10.0],
        };
        let mut out = Vec::new();

        push_flag_entry_clipped_centered(
            &mut out,
            entry,
            RectPx::new(200, 100, 60, 32),
            crate::ui::shell::geom::shell_scale(1600, 1200),
            0.00057,
        );

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].size, [40.0, 20.0]);
        assert_eq!(out[0].position, [210.0, 106.0]);
        assert_eq!(out[0].uv_size, entry.uv_size);
    }

    #[test]
    fn flag_entry_centers_odd_delta_with_integer_truncation() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.5, 0.25],
            pixel_size: [47.0, 14.0],
        };
        let mut out = Vec::new();

        push_flag_entry_clipped_centered(
            &mut out,
            entry,
            RectPx::new(100, 50, 48, 16),
            crate::ui::shell::geom::RETAIL_SCALE,
            0.00057,
        );

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].position, [100.0, 51.0]);
        assert_eq!(out[0].size, [47.0, 14.0]);
        assert_eq!(out[0].uv_origin, entry.uv_origin);
        assert_eq!(out[0].uv_size, entry.uv_size);
    }

    #[test]
    fn flag_entry_clips_uvs_without_fit_scaling_when_larger_than_rect() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.25, 0.5],
            uv_size: [0.5, 0.25],
            pixel_size: [20.0, 10.0],
        };
        let mut out = Vec::new();

        push_flag_entry_clipped_centered(
            &mut out,
            entry,
            RectPx::new(100, 50, 12, 6),
            crate::ui::shell::geom::RETAIL_SCALE,
            0.00057,
        );

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].position, [100.0, 50.0]);
        assert_eq!(out[0].size, [12.0, 6.0]);
        assert_eq!(out[0].uv_origin, entry.uv_origin);
        assert_f32_close(out[0].uv_size[0], 0.3);
        assert_f32_close(out[0].uv_size[1], 0.15);
    }

    #[test]
    fn sdbtm_bottom_cap_clips_top_source_rows_without_scaling() {
        let entry = SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [0.84, 0.65],
            pixel_size: [168.0, 65.0],
        };
        let mut out = Vec::new();

        push_entry_top_clipped(
            &mut out,
            entry,
            RectPx::new(632, 577, 168, 23),
            1.0,
            0.00078,
        );

        assert_eq!(out.len(), 1);
        assert_eq!(out[0].position, [632.0, 577.0]);
        assert_eq!(out[0].size, [168.0, 23.0]);
        assert_eq!(out[0].uv_origin, entry.uv_origin);
        assert_f32_close(out[0].uv_size[0], 0.84);
        assert_f32_close(out[0].uv_size[1], 0.23);

        let mut stretched = Vec::new();
        push_entry_top_clipped(
            &mut stretched,
            entry,
            RectPx::new(632, 1154, 336, 46),
            2.0,
            0.00078,
        );

        assert_eq!(stretched.len(), 1);
        assert_eq!(stretched[0].size, [336.0, 46.0]);
        assert_f32_close(stretched[0].uv_size[0], 0.84);
        assert_f32_close(stretched[0].uv_size[1], 0.23);
    }

    #[test]
    fn side_item_data_maps_to_verified_flag_pcxs() {
        assert_eq!(flag_pcx_for_side_item_data(-3), Some("obsi.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(-2), Some("rani.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(0), Some("usai.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(1), Some("japi.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(2), Some("frai.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(3), Some("geri.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(4), Some("gbri.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(5), Some("djbi.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(6), Some("arbi.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(7), Some("lati.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(8), Some("rusi.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(9), Some("yrii.pcx"));
        assert_eq!(flag_pcx_for_side_item_data(10), None);
    }

    #[test]
    fn lower_strip_role_uses_only_verified_widths() {
        assert_eq!(
            lower_strip_role(&compute_layout(640, 480)),
            LowerStripRole::Lwscrns640
        );
        assert_eq!(
            lower_strip_role(&compute_layout(800, 600)),
            LowerStripRole::LwscrnlLarge
        );
        assert_eq!(
            lower_strip_role(&compute_layout(1024, 768)),
            LowerStripRole::LwscrnlLarge
        );
    }

    #[test]
    fn lower_strip_rect_uses_native_asset_size_at_screen_bottom() {
        let small = SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [472.0, 32.0],
        };
        let large = SkirmishShellChromeEntry {
            uv_origin: [0.0, 0.0],
            uv_size: [1.0, 1.0],
            pixel_size: [632.0, 32.0],
        };

        assert_eq!(
            lower_strip_rect(&compute_layout(640, 480), small),
            RectPx::new(0, 448, 472, 32)
        );
        assert_eq!(
            lower_strip_rect(&compute_layout(800, 600), large),
            RectPx::new(0, 568, 632, 32)
        );
        assert_eq!(
            lower_strip_rect(&compute_layout(1024, 768), large),
            RectPx::new(112, 652, 632, 32)
        );
    }

    #[test]
    fn randmap_sentinel_detection_uses_file_name_case_insensitive() {
        assert!(is_random_map_sentinel_file_name("RandMap.Sed"));
        assert!(is_random_map_sentinel_file_name("RandMap.SED"));
        assert!(is_random_map_sentinel_file_name("Maps\\RandMap.SED"));
        assert!(!is_random_map_sentinel_file_name("RandMap.img"));
        assert!(!is_random_map_sentinel_file_name("OtherMap.map"));
    }

    #[test]
    fn a_random_preview_numbers_the_last_generates_starts() {
        let mut header = crate::map::preview::ScenarioStartStaging {
            width: 40,
            height: 20,
            ..Default::default()
        };
        assert_eq!(
            start_marker_bounds(Some(header), None),
            None,
            "no Generate yet: count 0 draws nothing"
        );
        header.count = 1;
        header.pairs[0] = (10, 5);
        let bounds = start_marker_bounds(Some(header), None).expect("one staged start");
        assert_eq!(bounds.start_points.len(), 1);
        assert_eq!(
            start_marker_bounds(None, Some(&bounds)),
            Some(bounds),
            "an ordinary map keeps its own header"
        );
    }

    #[test]
    fn skirmish_preview_aspect_fit_uses_gamemd_integer_per_mille_truncation() {
        let layout = compute_layout(800, 600);
        let fitted = aspect_fit_rect(layout.map_preview, 138, 75);
        assert_eq!(fitted, RectPx::new(645, 54, 143, 78));
    }

    #[test]
    fn header_preview_points_project_with_integer_per_mille_math() {
        let bounds = PreviewSourceBounds {
            origin_x: 10,
            origin_y: 20,
            width: 100,
            height: 80,
            start_points: vec![
                crate::map::preview::PreviewStartPoint { x: 10, y: 20 },
                crate::map::preview::PreviewStartPoint { x: 60, y: 60 },
                crate::map::preview::PreviewStartPoint { x: 109, y: 99 },
            ],
        };
        let projected = project_preview_start_positions(&bounds, RectPx::new(644, 54, 144, 78));
        assert_eq!(projected, vec![(644, 54), (716, 93), (786, 130)]);
    }

    #[test]
    fn start_marker_instances_apply_verified_shape_offsets() {
        assert_eq!(
            start_marker_top_left(120, 70, crate::ui::shell::geom::RETAIL_SCALE),
            (111, 64)
        );
    }

    #[test]
    fn start_marker_overlays_use_destination_surface_clip_not_preview_rect() {
        let bounds = PreviewSourceBounds {
            origin_x: 0,
            origin_y: 0,
            width: 100,
            height: 100,
            start_points: vec![crate::map::preview::PreviewStartPoint { x: 140, y: 50 }],
        };
        let preview = RectPx::new(645, 54, 143, 78);

        let projected = project_preview_start_positions(&bounds, preview);

        assert_eq!(projected, vec![(845, 93)]);
        assert!(!preview.contains(projected[0].0, projected[0].1));
        assert_eq!(
            start_marker_top_left(
                projected[0].0,
                projected[0].1,
                crate::ui::shell::geom::RETAIL_SCALE
            ),
            (836, 87)
        );
        assert_eq!(
            start_marker_label_origin(
                projected[0].0,
                projected[0].1,
                crate::ui::shell::geom::RETAIL_SCALE
            ),
            (843, 87)
        );
    }

    #[test]
    fn start_marker_labels_use_startbut_overlay_origin_and_yellow_color() {
        assert_eq!(
            start_marker_label_origin(120, 70, crate::ui::shell::geom::RETAIL_SCALE),
            (118, 64)
        );
    }

    #[test]
    fn skirmish_dropdown_selected_row_fill_is_full_row() {
        use crate::ui::skirmish_shell::page::{self, Pointer};
        let layout = compute_layout(800, 600);
        let mut shell = SkirmishShellState::default();
        let mut ui = crate::ui::shell::controller::DialogController::default();
        let face = layout.color_combos[0];
        let labels = Default::default();
        page::pointer(
            &mut ui,
            &mut shell,
            &layout,
            &[],
            &labels,
            Pointer::Down,
            face.x + face.w - 2,
            face.y + 2,
        );
        let list = ui.gui().combo_drop_down(ui.gui().popup().unwrap()).unwrap();
        let content = list.popup.content();
        let selected = list.popup.row_rect(list.hot_row.unwrap()).unwrap();

        assert_eq!(
            selected,
            RectPx::new(
                content.x,
                content.y + COMBO_DROPDOWN_ROW_H,
                content.w,
                COMBO_DROPDOWN_ROW_H
            )
        );
    }

    #[test]
    fn skirmish_dropdown_ownerdraw_source_colors_are_decoded_bbggrr() {
        assert_f32_close(
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7[0],
            0xA7 as f32 / 255.0,
        );
        assert_f32_close(
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7[1],
            0xBE as f32 / 255.0,
        );
        assert_f32_close(
            OWNERDRAW_BEVEL_LIGHT_RGB_FROM_PACKED_00C5BEA7[2],
            0xC5 as f32 / 255.0,
        );
        assert_eq!(
            OWNERDRAW_SELECTED_RGB_FROM_DAT_00AC4604_PACKED_000000FF,
            [1.0, 0.0, 0.0]
        );
    }

    #[test]
    fn button_text_rect_follows_owner_draw_caller_contract() {
        let rect = RectPx::new(644, 241, 156, 42);
        let retail = crate::ui::shell::geom::RETAIL_SCALE;
        let released = super::text::button_label_rect_px(rect, false, retail);
        let pressed = super::text::button_label_rect_px(rect, true, retail);

        assert_eq!(
            (released.x, released.y, released.w, released.h),
            (644, 242, 154, 41)
        );
        assert_eq!(
            (pressed.x, pressed.y, pressed.w, pressed.h),
            (646, 246, 152, 37)
        );
    }
}
mod abort;
pub(crate) use abort::render_abort_shell;
mod diplomacy;
pub(crate) use diplomacy::render_diplomacy_shell;
mod restate;
pub(crate) use restate::render_restate_shell;

mod list;
pub(crate) use list::paint_list_frame;

mod sound;
pub(crate) use sound::render_sound_shell;

pub(crate) use chrome::type3_button_frames;
#[cfg(target_os = "android")]
pub(crate) use controls::push_new_edit;

mod keyboard;
mod shell_box;
pub(crate) use shell_box::skirmish_parts;
const POPUP_DEPTHS: crate::render::shell_paint::ModalDepths =
    crate::render::shell_paint::ModalDepths {
        background: 0.00060,
        button: 0.00057,
        text: 0.00038,
    };

mod surrender;
pub(crate) use keyboard::render_keyboard_shell;
pub(crate) use surrender::surrender_draw;
