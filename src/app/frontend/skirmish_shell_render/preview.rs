use std::cell::OnceCell;
use std::path::Path;

use crate::app::frontend::state::FrontendState;
use crate::app::loading::init::MapMenuEntry;
use crate::app::persistence::PersistenceState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::assets::asset_manager::AssetManager;
use crate::map::preview::{DecodedPreview, PreviewSourceBounds};
use crate::render::batch::BatchTexture;
use crate::rules::ini_parser::IniFile;
use crate::ui::shell::geom::ShellScale;
use crate::ui::skirmish_shell::RectPx;

use super::{START_MARKER_OFFSET_X, START_MARKER_OFFSET_Y};

pub(crate) struct SkirmishPreviewTexture {
    pub selected_map_idx: usize,
    pub texture: BatchTexture,

    pub width: u32,
    pub height: u32,

    pub setup_preview_generation: Option<u32>,

    pub hd_setting: bool,

    pub hd_picture: Option<(i32, i32)>,

    pub briefing: OnceCell<Option<String>>,
}

impl SkirmishPreviewTexture {
    fn upload(renderer: &RendererState, source: DecodedPreview) -> Option<Self> {
        let limit = renderer.gpu.device.limits().max_texture_dimension_2d;
        if !preview_fits_texture(source.width, source.height, source.rgba.len(), limit) {
            return None;
        }
        let (gpu, (width, height)) = (&renderer.gpu, (source.width, source.height));
        let texture = (renderer.batch_renderer).create_texture(gpu, &source.rgba, width, height);
        Some(Self {
            selected_map_idx: usize::MAX,
            texture,
            width,
            height,
            setup_preview_generation: None,
            hd_setting: false,
            hd_picture: None,
            briefing: OnceCell::new(),
        })
    }
}

fn preview_fits_texture(width: u32, height: u32, rgba_len: usize, maximum_side: u32) -> bool {
    width != 0
        && height != 0
        && width <= maximum_side
        && height <= maximum_side
        && u64::from(width)
            .checked_mul(u64::from(height))
            .and_then(|pixels| pixels.checked_mul(4))
            == Some(rgba_len as u64)
}

pub(super) fn start_marker_top_left(anchor_x: i32, anchor_y: i32, scale: ShellScale) -> (i32, i32) {
    (
        anchor_x + (START_MARKER_OFFSET_X as f32 * scale.factor()).round() as i32,
        anchor_y + (START_MARKER_OFFSET_Y as f32 * scale.factor()).round() as i32,
    )
}

pub(crate) struct StartMarkerPicture {
    pub(crate) width: u32,
    pub(crate) height: u32,
    pub(crate) origin: (i32, i32),
    pub(crate) rgba: Vec<u8>,
}

pub(crate) fn start_marker_picture(
    art: &crate::render::chrome_atlas::ChromePiece,
    label: &str,
) -> Option<StartMarkerPicture> {
    use crate::render::text_engine::fonts::{BASELINE, BOLD, LATIN_SIZE};
    use swash::scale::{Render, ScaleContext, Source};
    use swash::zeno::Vector;

    let font = swash::FontRef::from_index(BOLD, 0)?;
    let mut context = ScaleContext::new();
    let mut scaler = context.builder(font).size(LATIN_SIZE).build();
    let advances = font.glyph_metrics(&[]).scale(LATIN_SIZE);
    let sprite = start_marker_top_left(0, 0, crate::ui::shell::geom::RETAIL_SCALE);
    let text = super::text::start_marker_label_origin(0, 0, crate::ui::shell::geom::RETAIL_SCALE);
    let tint = super::SHELL_LABEL_TEXT_RGB.map(|channel| (channel * 255.0).round() as u8);
    let mut left = sprite.0;
    let mut top = sprite.1;
    let mut right = sprite.0 + art.width as i32;
    let mut bottom = sprite.1 + art.height as i32;
    let mut x = text.0 as f32;
    let baseline = text.1 + BASELINE as i32;
    let mut glyphs = Vec::new();
    for character in label.chars() {
        let id = font.charmap().map(character);
        if id == 0 {
            return None;
        }
        if let Some(image) = Render::new(&[Source::Outline])
            .offset(Vector::new(x - x.floor(), 0.0))
            .render(&mut scaler, id)
            .filter(|image| image.placement.width > 0 && image.placement.height > 0)
        {
            let px = x.floor() as i32 + image.placement.left;
            let py = baseline - image.placement.top;
            left = left.min(px);
            top = top.min(py);
            right = right.max(px + image.placement.width as i32);
            bottom = bottom.max(py + image.placement.height as i32);
            glyphs.push((px, py, image));
        }
        x += advances.advance_width(id);
    }

    let (width, height) = ((right - left) as u32, (bottom - top) as u32);
    let mut rgba = vec![0; width as usize * height as usize * 4];
    let at = |x: i32, y: i32| ((y - top) as usize * width as usize + (x - left) as usize) * 4;
    let stride = art.width as usize;
    for (index, pixel) in art.rgba.chunks_exact(4).enumerate() {
        if pixel[3] != 0 {
            let start = at(sprite.0 + (index % stride) as i32, sprite.1 + (index / stride) as i32);
            rgba[start..start + 4].copy_from_slice(pixel);
        }
    }
    for (x, y, image) in glyphs {
        let stride = image.placement.width as usize;
        for (i, alpha) in image.data.into_iter().enumerate() {
            if alpha == 0 {
                continue;
            }
            let start = at(x + (i % stride) as i32, y + (i / stride) as i32);
            let dst = &mut rgba[start..start + 4];
            let foreground = u32::from(alpha) * 255;
            let background = u32::from(dst[3]) * u32::from(255 - alpha);
            let opacity = foreground + background;
            for channel in 0..3 {
                dst[channel] = ((u32::from(tint[channel]) * foreground
                    + u32::from(dst[channel]) * background
                    + opacity / 2) / opacity) as u8;
            }
            dst[3] = ((opacity + 127) / 255) as u8;
        }
    }
    Some(StartMarkerPicture {
        width,
        height,
        origin: (-left, -top),
        rgba,
    })
}

pub(super) fn project_preview_start_positions(
    bounds: &PreviewSourceBounds,
    fitted_preview_rect: RectPx,
) -> Vec<(i32, i32)> {
    if fitted_preview_rect.w <= 0
        || fitted_preview_rect.h <= 0
        || bounds.width == 0
        || bounds.height == 0
    {
        return Vec::new();
    }

    bounds
        .start_points
        .iter()
        .take(crate::skirmish_launch::SKIRMISH_MAX_SLOT_COUNT)
        .map(|point| {
            let x_per_mille = ((i64::from(point.x) - i64::from(bounds.origin_x)) * 1000)
                / i64::from(bounds.width);
            let y_per_mille = ((i64::from(point.y) - i64::from(bounds.origin_y)) * 1000)
                / i64::from(bounds.height);
            let x = i64::from(fitted_preview_rect.x)
                .checked_add(x_per_mille.checked_mul(i64::from(fitted_preview_rect.w))? / 1000)?;
            let y = i64::from(fitted_preview_rect.y)
                .checked_add(y_per_mille.checked_mul(i64::from(fitted_preview_rect.h))? / 1000)?;
            Some((i32::try_from(x).ok()?, i32::try_from(y).ok()?))
        })
        .collect::<Option<Vec<_>>>()
        .unwrap_or_default()
}

pub(super) fn selected_preview_texture_is_current(
    platform: &PlatformState,
    skirmish_preview_texture: &Option<
        crate::app::frontend::skirmish_shell_render::SkirmishPreviewTexture,
    >,
    persistence: &PersistenceState,
    selected_map_idx: usize,
    preview_box: RectPx,
) -> bool {
    skirmish_preview_texture.as_ref().is_some_and(|cached| {

        cached.setup_preview_generation.is_none()
            && cached.selected_map_idx == selected_map_idx
            && cached.hd_setting == persistence.hd_map_previews(platform.capture_choices())
            && cached
                .hd_picture
                .is_none_or(|size| size == (preview_box.w, preview_box.h))
    })
}

pub(super) fn is_random_map_sentinel_file_name(file_name: &str) -> bool {

    let name = file_name.rsplit(['\\', '/']).next().unwrap_or(file_name);
    name.eq_ignore_ascii_case(crate::map::skirmish_scenarios::RANDMAP_SED)
}

pub(crate) fn is_random_map_sentinel_entry(entry: &MapMenuEntry) -> bool {
    is_random_map_sentinel_file_name(&entry.file_name)
}

pub(super) fn decode_randmap_preview_from_runtime_file()
-> Option<crate::map::preview::DecodedPreview> {
    let config = crate::util::config::GameConfig::load().ok()?;
    let preview_path = crate::map::source::random_map_dir(&config.paths.ra2_dir)
        .join(crate::map::skirmish_scenarios::RANDMAP_PREVIEW);
    let bytes = match crate::util::file_system::read(&preview_path) {
        Ok(bytes) => bytes,
        Err(err) => {
            log::warn!(
                "Failed to read runtime random map preview {}: {err}",
                preview_path.display()
            );
            return None;
        }
    };
    let pcx = match crate::assets::pcx_file::PcxFile::from_bytes(&bytes) {
        Ok(pcx) => pcx,
        Err(err) => {
            log::warn!(
                "Failed to decode runtime random map preview {}: {err}",
                preview_path.display()
            );
            return None;
        }
    };

    Some(crate::map::preview::DecodedPreview {
        width: u32::from(pcx.width),
        height: u32::from(pcx.height),
        rgba: pcx.to_rgba(None),
    })
}

pub(super) fn decode_preview_for_map_entry(
    entry: &MapMenuEntry,
    ra2_dir: Option<&Path>,
    assets: Option<&AssetManager>,
) -> Option<DecodedPreview> {
    if is_random_map_sentinel_entry(entry) {
        return decode_randmap_preview_from_runtime_file();
    }

    if let Some(decoded) = entry.preview.decoded.as_ref() {
        return Some(decoded.clone());
    }

    if let Some(ra2_dir) = ra2_dir {

        let ini_path = crate::map::source::local_map_path(ra2_dir, &entry.file_name)
            .unwrap_or_else(|_| ra2_dir.join(&entry.file_name));
        if let Some(ini) = crate::map::source::read_map_ini_for_metadata(&ini_path)
            && let Some(preview) = decode_preview_from_ini(&ini, &entry.file_name)
        {
            return Some(preview);
        }
    }

    if let Some(assets) = assets {
        for candidate in crate::map::source::asset_map_candidates(&entry.file_name) {
            if let Some(bytes) = assets.get_ref(&candidate)
                && let Some(preview) = decode_preview_from_map_bytes(bytes, &candidate)
            {
                return Some(preview);
            }
        }
    }

    None
}

pub(super) fn decode_preview_from_map_bytes(bytes: &[u8], source: &str) -> Option<DecodedPreview> {
    let ini = match IniFile::from_bytes(bytes) {
        Ok(ini) => ini,
        Err(err) => {
            log::warn!("Failed to parse map INI for preview from {source}: {err}");
            return None;
        }
    };
    decode_preview_from_ini(&ini, source)
}

pub(super) fn decode_preview_from_ini(ini: &IniFile, source: &str) -> Option<DecodedPreview> {
    match crate::map::preview::decode_preview_image_from_ini(ini) {
        Ok(preview) => preview,
        Err(err) => {
            log::warn!("Failed to lazily decode map PreviewPack for {source}: {err}");
            None
        }
    }
}

pub(super) fn ensure_random_map_setup_preview_texture(
    renderer: &RendererState,
    frontend: &mut FrontendState,
) -> bool {
    let Some(modal) = frontend
        .skirmish_shell_state
        .random_map_setup_modal
        .as_ref()
    else {
        return false;
    };
    let Some(preview) = modal.generated_preview.as_ref() else {
        frontend.skirmish_preview_texture = None;
        return true;
    };
    let generation = modal.preview_generation;
    let already_current = frontend
        .skirmish_preview_texture
        .as_ref()
        .is_some_and(|texture| texture.setup_preview_generation == Some(generation));
    if already_current {
        return true;
    }
    let source = DecodedPreview {
        width: preview.width,
        height: preview.height,
        rgba: preview.rgba.clone(),
    };
    let selected_map_idx = frontend.skirmish_shell_state.selected_map_idx;
    frontend.skirmish_preview_texture =
        SkirmishPreviewTexture::upload(renderer, source).map(|texture| SkirmishPreviewTexture {
            selected_map_idx,
            setup_preview_generation: Some(generation),
            briefing: OnceCell::from(None),
            ..texture
        });
    true
}

pub(super) fn preview_map_idx(frontend: &FrontendState) -> Option<usize> {
    let shell = &frontend.skirmish_shell_state;
    let chooser = shell
        .choose_map_modal
        .as_ref()
        .filter(|_| shell.random_map_setup_modal.is_none() && shell.saved_seed_browser.is_none());

    let Some(chooser) = chooser else {
        return Some(shell.selected_map_idx);
    };
    if chooser.random_maps_selected() {
        return None;
    }
    let record = frontend.scenario_catalog.records().get(chooser.selected_record_index()?)?;
    frontend
        .scenario_catalog
        .shell_maps()
        .iter()
        .position(|map| map.file_name.eq_ignore_ascii_case(&record.file_name))
}

pub(super) fn ensure_selected_preview_texture(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    preview_box: RectPx,
) {
    if ensure_random_map_setup_preview_texture(renderer, frontend) {
        return;
    }
    let Some(selected_map_idx) = preview_map_idx(frontend) else {
        frontend.skirmish_preview_texture = None;
        return;
    };
    ensure_map_preview_texture(
        platform,
        renderer,
        frontend,
        process_assets,
        persistence,
        selected_map_idx,
        preview_box,
    );
}

pub(super) fn ensure_map_preview_texture(
    platform: &PlatformState,
    renderer: &RendererState,
    frontend: &mut FrontendState,
    process_assets: &ProcessAssets,
    persistence: &PersistenceState,
    selected_map_idx: usize,
    preview_box: RectPx,
) {
    let selected_entry = frontend
        .scenario_catalog
        .shell_maps()
        .get(selected_map_idx)
        .cloned();

    if let Some(entry) = selected_entry.as_ref() {
        frontend
            .multiplayer_shell_runtime
            .observe_map_preview(entry);
    }
    let selected_is_random_sentinel = selected_entry
        .as_ref()
        .is_some_and(is_random_map_sentinel_entry);
    if !selected_is_random_sentinel
        && selected_preview_texture_is_current(
            platform,
            &frontend.skirmish_preview_texture,
            persistence,
            selected_map_idx,
            preview_box,
        )
    {
        return;
    }
    let hd_setting = persistence.hd_map_previews(platform.capture_choices());
    let ra2_dir = crate::app::state::ra2_dir(platform, process_assets);
    let decoded = selected_entry
        .as_ref()
        .and_then(|entry| decode_preview_for_map_entry(entry, ra2_dir, process_assets.manager()))

        .or_else(|| crate::app::map_library::catalog_preview(frontend, selected_map_idx));

    if hd_setting
        && selected_entry.is_some()
        && !selected_is_random_sentinel
        && let Some(picture) = crate::app::map_picture::picture_for_map(
            platform,
            frontend,
            process_assets,
            selected_map_idx,
        )
        && preview_fits_texture(
            picture.width,
            picture.height,
            picture.rgba.len(),
            renderer.gpu.device.limits().max_texture_dimension_2d,
        )
    {

        let own = decoded
            .as_ref()
            .map(|own| (own.width, own.height))
            .filter(|&own| same_shape(own, (picture.width, picture.height)));
        let (fit_w, fit_h) = own.unwrap_or((picture.width, picture.height));
        let fitted = aspect_fit_rect(preview_box, fit_w, fit_h);
        let texture = picture_texture(renderer, &picture, (fitted.w, fitted.h));
        frontend.skirmish_preview_texture = Some(SkirmishPreviewTexture {
            selected_map_idx,
            texture,
            width: fit_w,
            height: fit_h,
            setup_preview_generation: None,
            hd_setting,
            hd_picture: Some((preview_box.w, preview_box.h)),
            briefing: OnceCell::new(),
        });
        return;
    }

    frontend.skirmish_preview_texture = decoded
        .and_then(|decoded| SkirmishPreviewTexture::upload(renderer, decoded))
        .map(|texture| SkirmishPreviewTexture {
            selected_map_idx,
            hd_setting,
            ..texture
        });
}

fn picture_texture(
    renderer: &RendererState,
    picture: &DecodedPreview,
    size: (i32, i32),
) -> BatchTexture {
    let shrunk = (size.0 > 0 && size.1 > 0 && (size.0 as u32) < picture.width).then(|| {
        let (width, height) = (size.0 as u32, size.1 as u32);
        let rgba = crate::render::area_scale::scale(
            &picture.rgba,
            picture.width as usize,
            picture.height as usize,
            width as usize,
            height as usize,
        );
        (width, height, rgba)
    });
    let (width, height, rgba) = match &shrunk {
        Some((width, height, rgba)) => (*width, *height, rgba.as_slice()),
        None => (picture.width, picture.height, picture.rgba.as_slice()),
    };
    let (_, texture) = renderer.batch_renderer.create_updatable_texture(
        &renderer.gpu.device,
        &renderer.gpu.queue,
        rgba,
        width,
        height,
        wgpu::FilterMode::Linear,
    );
    texture
}

pub(super) fn should_draw_start_marker_overlays(
    fitted_preview_rect: Option<RectPx>,
    projected_start_positions: &[(i32, i32)],
) -> bool {
    fitted_preview_rect.is_some() && !projected_start_positions.is_empty()
}

pub(in crate::app::frontend) fn start_marker_bounds(
    generated: Option<crate::map::preview::ScenarioStartStaging>,
    own: Option<&PreviewSourceBounds>,
) -> Option<PreviewSourceBounds> {
    match generated {
        Some(header) => header.preview_source_bounds(),
        None => own.cloned(),
    }
}

fn same_shape(own: (u32, u32), picture: (u32, u32)) -> bool {
    let cross = |a: u32, b: u32| u64::from(a) * u64::from(b);
    cross(own.0, picture.1).abs_diff(cross(own.1, picture.0)) <= u64::from(own.0) + u64::from(own.1)
}

pub(super) fn aspect_fit_rect(dst: RectPx, src_w: u32, src_h: u32) -> RectPx {
    if dst.w <= 0 || dst.h <= 0 || src_w == 0 || src_h == 0 {
        return RectPx::new(dst.x, dst.y, 0, 0);
    }

    let src_w = src_w as i32;
    let src_h = src_h as i32;
    let scale_w = dst.w * 1000 / src_w;
    let scale_h = dst.h * 1000 / src_h;
    let scale = scale_w.min(scale_h);
    let fitted_w = src_w * scale / 1000;
    let fitted_h = src_h * scale / 1000;
    RectPx::new(
        dst.x + dst.w / 2 - (src_w * scale) / 2000,
        dst.y + dst.h / 2 - (src_h * scale) / 2000,
        fitted_w,
        fitted_h,
    )
}

#[cfg(all(test, tests_app_frontend))]
mod tests {
    use super::*;

    #[test]
    fn preview_upload_respects_device_edges_and_exact_rgba_shape() {
        assert!(preview_fits_texture(1024, 1, 4096, 1024));
        assert!(!preview_fits_texture(1024, 1, 4096, 1023));
        assert!(!preview_fits_texture(1, 1024, 4096, 1023));
        assert!(!preview_fits_texture(1024, 1, 4095, 1024));
        assert!(!preview_fits_texture(0, 1, 0, 1024));
    }

    #[test]
    fn hd_picture_of_the_preview_place_fits_the_preview_rectangle() {

        let preview_box = RectPx::new(0, 0, 144, 112);
        assert!(same_shape((160, 81), (576, 292)));
        assert_ne!(
            aspect_fit_rect(preview_box, 576, 292),
            aspect_fit_rect(preview_box, 160, 81)
        );

        assert!(!same_shape((160, 81), (448, 448)));
    }

    #[test]
    fn verified_thirty_start_header_projects_every_marker_without_integer_wrap() {
        let mut text =
            "[Header]\nStartX=0\nStartY=0\nWidth=100\nHeight=100\nNumberStartingPoints=30\n"
                .to_owned();
        for index in 1..=30 {
            text.push_str(&format!("Waypoint{index}={index},{index}\n"));
        }
        let ini = IniFile::from_str(&text);
        let mut bounds =
            crate::map::scenario_menu::preview_source_bounds_from_verified_source(&ini).unwrap();
        let positions = project_preview_start_positions(&bounds, RectPx::new(10, 20, 200, 100));
        assert_eq!(
            positions.len(),
            30,
            "JIM's admitted start slots were truncated to the native eight-marker prefix"
        );
        assert!(positions.last().unwrap().0 > positions[7].0);
        bounds.origin_x = i32::MIN;
        bounds.width = 1;
        bounds.start_points.truncate(1);
        bounds.start_points[0].x = i32::MAX;
        assert!(
            project_preview_start_positions(&bounds, RectPx::new(10, 20, 200, 100)).is_empty(),
            "unrepresentable untrusted Header coordinates must not wrap into the preview"
        );
    }

    #[test]
    fn start_marker_picture_puts_art_and_number_at_the_shell_offsets() {
        let mut rgba = [10, 20, 30, 255].repeat(18 * 18);
        rgba[3] = 0;
        let art = crate::render::chrome_atlas::ChromePiece {
            label: "startbut".to_owned(),
            width: 18,
            height: 18,
            rgba,
        };
        let picture = start_marker_picture(&art, "10").unwrap();
        assert!(picture.width >= art.width);
        assert_eq!((picture.height, picture.origin), (18, (9, 6)));
        let pixel = |x: usize, y: usize| &picture.rgba[(y * picture.width as usize + x) * 4..][..4];
        assert_eq!(pixel(0, 0), [0, 0, 0, 0], "clear art pixels stay clear");
        assert_eq!(pixel(0, 1), [10, 20, 30, 255]);

        assert!(picture.rgba.chunks_exact(4).any(|pixel| pixel[0] > 200 && pixel[1] > 200));
        assert!(picture.rgba.chunks_exact(4).any(|pixel| (11..200).contains(&pixel[0])));
    }
}
