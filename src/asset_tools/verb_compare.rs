use std::collections::{BTreeMap, BTreeSet, HashSet};
use std::path::{Path, PathBuf};

use crate::asset_tools::canvas::{self, Rgba, SheetCell};
use crate::asset_tools::identify;
use crate::asset_tools::names::NameDict;
use crate::asset_tools::palette;
use crate::asset_tools::report::{CompareReport, CompareVariant, ErrorReport, RenderOutputs};
use crate::asset_tools::sanitise_name;
use crate::assets::asset_manager::AssetManager;
use crate::assets::aud_file;
use crate::assets::csf_file::CsfFile;
use crate::assets::fnt_file::FntFile;
use crate::assets::hva_file::HvaFile;
use crate::assets::mix_hash::mix_hash;
use crate::assets::pcx_file::PcxFile;
use crate::assets::shp_file::ShpFile;
use crate::assets::tmp_file::TmpFile;
use crate::assets::vpl_file::VplFile;
use crate::assets::vxl_file::VxlFile;
use crate::rules::art_data::ArtRegistry;

const DEFAULT_OUT_ROOT: &str = "target/asset";

const COMPARE_SUBDIR: &str = "compare";

const FALLBACK_DIR_NAME: &str = "asset";

const SHEET_STEM: &str = "compare";

const FORMAT_SHP: &str = "shp";

const PAL_ENTRY_COUNT: usize = 256;

const ABSENT_VALUE: &str = "(absent)";

const LOOSE_PREFIX: &str = "loose:";

const MAX_NAMED_ARCHIVES: usize = 6;

const MAX_HEADER_DIFFERENCES: usize = 3;

const MAX_HEADER_LINE_CHARS: usize = 96;

const CANVAS_OUTLINE_COLOR: [u8; 4] = [0, 200, 255, 255];

const MIN_SCALE: u32 = 1;
const MAX_SCALE: u32 = 16;

const MAX_OUTPUT_PIXELS: u64 = 64_000_000;

#[derive(Debug, Clone)]
pub struct CompareOptions {

    pub frame: usize,
    pub scale: Option<u32>,
    pub out: PathBuf,

    pub no_render: bool,
}

impl Default for CompareOptions {
    fn default() -> Self {
        Self {
            frame: 0,
            scale: None,
            out: PathBuf::from(DEFAULT_OUT_ROOT),
            no_render: false,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct Difference {
    field: String,

    values: Vec<(String, String)>,
}

struct Variant<'a> {
    bytes: &'a [u8],
    report: CompareVariant,
}

pub fn run(
    asset_manager: &AssetManager,
    dict: &NameDict,
    art_registry: &ArtRegistry,
    name: &str,
    opts: &CompareOptions,
) -> Result<CompareReport, ErrorReport> {
    let entry_id = mix_hash(name);
    let holders = sweep_holders(asset_manager, entry_id);

    if holders.is_empty() {
        return Err(ErrorReport {
            error: format!("no archive holds {name}"),
            hint: Some(format!(
                "`asset find {name}` reports both hash spellings and every archive that was searched"
            )),
        });
    }

    let reachable: HashSet<String> = asset_manager
        .registered_archive_names()
        .into_iter()
        .collect();

    let mut warnings: Vec<String> = Vec::new();
    let mut variants: Vec<Variant<'_>> = Vec::new();
    let mut parse_failures: Vec<String> = Vec::new();

    for archive_name in &holders {
        let Some(bytes) = asset_manager
            .archive(archive_name)
            .and_then(|archive| archive.get_by_id(entry_id))
        else {

            warnings.push(format!(
                "\"{archive_name}\" holds the entry but its bytes could not be re-read, so it is \
                 not among the variants"
            ));
            continue;
        };

        let identified = identify::identify(bytes);
        let size = bytes.len() as u32;
        let (fields, parse_failed) = variant_fields(identified.format, bytes, size);
        if parse_failed {
            parse_failures.push(archive_name.clone());
        }

        variants.push(Variant {
            bytes,
            report: CompareVariant {
                archive: archive_name.clone(),
                entry_id: format!("{:#010X}", entry_id as u32),
                size,
                format: identified.format.to_string(),
                detail: identified.detail,
                reachable: reachable.contains(archive_name),
                fields,
                png: None,
            },
        });
    }

    if variants.is_empty() {
        return Err(ErrorReport {
            error: format!("no copy of {name} could be read back"),
            hint: (!warnings.is_empty()).then(|| warnings.join("; ")),
        });
    }

    let differences = compute_differences(&variants);
    let differ = !differences.is_empty();

    if variants.len() == 1 {
        warnings.push(single_copy_warning(name, &variants[0].report.archive));
    }
    warnings.extend(loose_override_warning(asset_manager, name));
    warnings.extend(unreachable_warning(&variants));
    if !parse_failures.is_empty() {
        warnings.push(format!(
            "{} variant(s) failed to parse and carry the common fields only ({})",
            parse_failures.len(),
            name_list(&parse_failures)
        ));
    }

    let sanitised = sanitise_name(name, FALLBACK_DIR_NAME);
    let dir = compare_dir(&opts.out, &sanitised);

    let mut outputs = RenderOutputs {

        dir: dir.display().to_string(),
        sheet: None,
        frames: Vec::new(),

        index: None,
    };

    if !opts.no_render {
        warnings.extend(unrenderable_format_warning(&variants));
        render_variants(
            asset_manager,
            dict,
            art_registry,
            name,
            opts,
            &sanitised,
            &dir,
            &mut variants,
            &differences,
            differ,
            &mut outputs,
            &mut warnings,
        )?;
    }

    Ok(CompareReport {
        name: name.to_string(),
        variant_count: variants.len(),
        differ,
        differences: differences.iter().map(report_line).collect(),
        variants: variants.into_iter().map(|variant| variant.report).collect(),
        outputs,
        warnings,
    })
}

fn sweep_holders(asset_manager: &AssetManager, entry_id: i32) -> Vec<String> {
    let mut holders: Vec<String> = Vec::new();
    asset_manager.visit_archives(|archive_name, archive| {
        if archive.get_by_id(entry_id).is_none() {
            return;
        }
        if holders.iter().any(|held| held == archive_name) {
            return;
        }
        holders.push(archive_name.to_string());
    });
    holders
}

fn variant_fields(format: &str, data: &[u8], size: u32) -> (BTreeMap<String, String>, bool) {
    let mut map: BTreeMap<String, String> = BTreeMap::new();
    map.insert("format".to_string(), format.to_string());
    map.insert("size".to_string(), size.to_string());
    map.insert(
        "checksum".to_string(),
        format!("{:016x}", content_checksum(data)),
    );

    let extra: Option<Vec<(&'static str, String)>> = match format {
        "shp" => ShpFile::from_bytes(data).ok().map(|shp| {
            vec![
                ("w", shp.width.to_string()),
                ("h", shp.height.to_string()),
                ("frames", shp.frames.len().to_string()),
            ]
        }),
        "tmp" => TmpFile::from_bytes(data).ok().map(|tmp| {
            let present = tmp.tiles.iter().filter(|slot| slot.is_some()).count();
            vec![
                ("tw", tmp.template_width.to_string()),
                ("th", tmp.template_height.to_string()),
                ("tiles", present.to_string()),
            ]
        }),
        "vxl" => VxlFile::from_bytes(data).ok().map(|vxl| {
            let voxels: usize = vxl.limbs.iter().map(|limb| limb.voxels.len()).sum();
            vec![
                ("limbs", vxl.limbs.len().to_string()),
                ("voxels", voxels.to_string()),
            ]
        }),
        "hva" => HvaFile::from_bytes(data).ok().map(|hva| {
            vec![
                ("frames", hva.frame_count.to_string()),
                ("sections", hva.section_count.to_string()),
            ]
        }),
        "csf" => CsfFile::from_bytes(data)
            .ok()
            .map(|csf| vec![("entries", csf.len().to_string())]),
        "pcx" => PcxFile::from_bytes(data)
            .ok()
            .map(|pcx| vec![("w", pcx.width.to_string()), ("h", pcx.height.to_string())]),
        "vpl" => VplFile::from_bytes(data)
            .ok()
            .map(|vpl| vec![("sections", vpl.num_sections.to_string())]),

        "pal" => Some(vec![("unique", unique_palette_colors(data).to_string())]),
        "fnt" => FntFile::from_bytes(data)
            .ok()
            .map(|fnt| vec![("cellh", fnt.cell_height.to_string())]),
        "aud" => aud_file::parse_header(data)
            .map(|header| vec![("rate", header.sample_rate.to_string())]),
        _ => Some(Vec::new()),
    };

    match extra {
        Some(pairs) => {
            for (key, value) in pairs {
                map.insert(key.to_string(), value);
            }
            (map, false)
        }
        None => (map, true),
    }
}

fn unique_palette_colors(data: &[u8]) -> usize {
    let mut colors: Vec<[u8; 3]> = data
        .as_chunks::<3>()
        .0
        .iter()
        .take(PAL_ENTRY_COUNT)
        .map(|rgb| [rgb[0], rgb[1], rgb[2]])
        .collect();
    colors.sort_unstable();
    colors.dedup();
    colors.len()
}

fn content_checksum(data: &[u8]) -> u64 {
    use crate::util::fnv::{FNV1A64_OFFSET_BASIS, fnv1a64_fold_bytes};
    fnv1a64_fold_bytes(FNV1A64_OFFSET_BASIS, data)
}

fn compute_differences(variants: &[Variant<'_>]) -> Vec<Difference> {
    let mut keys: BTreeSet<&str> = BTreeSet::new();
    for variant in variants {
        keys.extend(variant.report.fields.keys().map(String::as_str));
    }

    let mut differences: Vec<Difference> = Vec::new();
    for key in keys {
        let values: Vec<(String, String)> = variants
            .iter()
            .map(|variant| {
                (
                    variant.report.archive.clone(),
                    variant
                        .report
                        .fields
                        .get(key)
                        .cloned()
                        .unwrap_or_else(|| ABSENT_VALUE.to_string()),
                )
            })
            .collect();

        let first = values.first().map(|(_, value)| value.as_str());
        if values
            .iter()
            .all(|(_, value)| Some(value.as_str()) == first)
        {
            continue;
        }
        differences.push(Difference {
            field: key.to_string(),
            values,
        });
    }
    differences
}

fn report_line(difference: &Difference) -> String {
    let parts: Vec<String> = difference
        .values
        .iter()
        .map(|(archive, value)| format!("{archive}={value}"))
        .collect();
    format!("{}: {}", difference.field, parts.join(", "))
}

fn sheet_line(difference: &Difference) -> String {
    let parts: Vec<String> = difference
        .values
        .iter()
        .map(|(archive, value)| format!("{} {value}", archive_leaf(archive)))
        .collect();
    let line = format!("{}: {}", difference.field, parts.join("   "));
    let truncated: String = line.chars().take(MAX_HEADER_LINE_CHARS).collect();
    label_text(&truncated)
}

fn archive_leaf(archive: &str) -> &str {
    let leaf = archive.rsplit("->").next().unwrap_or(archive).trim();
    leaf.strip_prefix("nested:").unwrap_or(leaf).trim()
}

fn is_drawable_glyph(character: char) -> bool {
    matches!(character, ' ' | '-' | ':' | '/')
        || character.is_ascii_digit()
        || character.is_ascii_alphabetic()
}

fn label_text(text: &str) -> String {
    text.chars()
        .map(|character| {
            if is_drawable_glyph(character) {
                character
            } else {
                '-'
            }
        })
        .collect()
}

fn cell_label(archive: &str, w: u32, h: u32) -> String {
    format!("{} {w}x{h}", label_text(archive_leaf(archive)))
}

fn sheet_header(
    name: &str,
    variant_count: usize,
    drawn: usize,
    frame: usize,
    scale: u32,
    differ: bool,
    differences: &[Difference],
) -> Vec<String> {
    let verdict = if differ {
        "VARIANTS DIFFER"
    } else {
        "ALL VARIANTS IDENTICAL"
    };
    let mut header = vec![
        format!("compare {}", label_text(name)),
        format!("{variant_count} variants   {drawn} drawn   frame {frame}   scale {scale}x"),
        verdict.to_string(),
    ];
    for difference in differences.iter().take(MAX_HEADER_DIFFERENCES) {
        header.push(sheet_line(difference));
    }
    if differences.len() > MAX_HEADER_DIFFERENCES {
        header.push(format!(
            "and {} more differing fields in the report",
            differences.len() - MAX_HEADER_DIFFERENCES
        ));
    }
    header.push("cyan outline is the canvas bounds   checkerboard is transparent".to_string());
    header
}

fn render_variants(
    asset_manager: &AssetManager,
    dict: &NameDict,
    art_registry: &ArtRegistry,
    name: &str,
    opts: &CompareOptions,
    sanitised: &str,
    dir: &Path,
    variants: &mut [Variant<'_>],
    differences: &[Difference],
    differ: bool,
    outputs: &mut RenderOutputs,
    warnings: &mut Vec<String>,
) -> Result<(), ErrorReport> {

    let sprites: Vec<(usize, ShpFile)> = variants
        .iter()
        .enumerate()
        .filter(|(_, variant)| variant.report.format == FORMAT_SHP)
        .filter_map(|(index, variant)| {
            ShpFile::from_bytes(variant.bytes)
                .ok()
                .map(|shp| (index, shp))
        })
        .collect();
    if sprites.is_empty() {
        return Ok(());
    }

    let widest = sprites
        .iter()
        .map(|(_, shp)| u32::from(shp.width).max(1))
        .max()
        .unwrap_or(1);
    let tallest = sprites
        .iter()
        .map(|(_, shp)| u32::from(shp.height).max(1))
        .max()
        .unwrap_or(1);
    let requested = clamp_scale(
        opts.scale
            .unwrap_or_else(|| canvas::choose_scale(widest, tallest)),
    );
    let Some(scale) = fit_scale(widest, tallest, requested) else {
        warnings.push(format!(
            "the largest variant declares a {widest}x{tallest} canvas, past the \
             {MAX_OUTPUT_PIXELS}-pixel render budget; the structural diff is reported without images"
        ));
        return Ok(());
    };
    if scale < requested {
        warnings.push(format!(
            "scale reduced from {requested} to {scale} to stay inside the render budget"
        ));
    }

    std::fs::create_dir_all(dir).map_err(|err| ErrorReport {
        error: format!("could not create {}: {err}", dir.display()),
        hint: Some("pass a writable `--out` root".to_string()),
    })?;

    clear_stale_outputs(dir, sanitised);

    let mut cells: Vec<SheetCell> = Vec::with_capacity(sprites.len());

    for (index, shp) in &sprites {
        let archive = variants[*index].report.archive.clone();

        let inference = palette::infer(
            asset_manager,
            dict,
            art_registry,
            Some(name),
            &archive,
            None,
        );
        let Some(load) = inference.chosen else {
            warnings.push(format!(
                "no palette resolved for the copy in \"{archive}\", so it was not drawn"
            ));
            continue;
        };

        if opts.frame >= shp.frames.len() {
            warnings.push(format!(
                "the copy in \"{archive}\" has {} frame(s), so --frame {} is out of range and it \
                 was not drawn",
                shp.frames.len(),
                opts.frame
            ));
            continue;
        }

        let converted = shp.frame_to_rgba(opts.frame, &load.palette);
        let frame = &shp.frames[opts.frame];
        let frame_image = match converted {
            Ok(rgba) if frame.frame_width > 0 && frame.frame_height > 0 => {
                let decoded = Rgba::from_raw(
                    rgba,
                    u32::from(frame.frame_width),
                    u32::from(frame.frame_height),
                );
                if decoded.is_none() {
                    warnings.push(format!(
                        "frame {} of the copy in \"{archive}\" decoded short and was drawn empty",
                        opts.frame
                    ));
                }
                decoded
            }

            Ok(_) => None,
            Err(_) => {
                warnings.push(format!(
                    "frame {} of the copy in \"{archive}\" could not be converted and was drawn empty",
                    opts.frame
                ));
                None
            }
        };

        let canvas_w = u32::from(shp.width);
        let canvas_h = u32::from(shp.height);
        let composed = compose_variant_image(
            canvas_w,
            canvas_h,
            frame.frame_x,
            frame.frame_y,
            frame_image.as_ref(),
        );
        let upscaled = canvas::upscale_nearest(&composed, scale);

        let png_name = variant_png_name(sanitised, *index, &archive);
        let png_path = dir.join(&png_name);
        canvas::save_png(&png_path, &upscaled).map_err(|err| ErrorReport {
            error: format!("could not write {}: {err}", png_path.display()),
            hint: Some("pass a writable `--out` root".to_string()),
        })?;

        cells.push(SheetCell {
            image: upscaled,
            label: cell_label(&archive, canvas_w, canvas_h),
        });
        outputs.frames.push(png_path.display().to_string());
        variants[*index].report.png = Some(png_path.display().to_string());
    }

    if cells.is_empty() {
        return Ok(());
    }

    let header = sheet_header(
        name,
        variants.len(),
        cells.len(),
        opts.frame,
        scale,
        differ,
        differences,
    );
    let sheet = canvas::build_contact_sheet(&header, &cells);
    let sheet_path = dir.join(sheet_png_name(sanitised));
    canvas::save_png(&sheet_path, &sheet).map_err(|err| ErrorReport {
        error: format!("could not write {}: {err}", sheet_path.display()),
        hint: Some("pass a writable `--out` root".to_string()),
    })?;
    outputs.sheet = Some(sheet_path.display().to_string());

    Ok(())
}

fn compose_variant_image(
    canvas_w: u32,
    canvas_h: u32,
    frame_x: u16,
    frame_y: u16,
    frame_image: Option<&Rgba>,
) -> Rgba {
    let draw_w = canvas_w.max(1);
    let draw_h = canvas_h.max(1);

    let mut image = Rgba::checkerboard(draw_w, draw_h);
    if let Some(source) = frame_image {
        canvas::blit_over(&mut image, source, i64::from(frame_x), i64::from(frame_y));
    }
    canvas::draw_rect_outline(&mut image, 0, 0, draw_w, draw_h, CANVAS_OUTLINE_COLOR);
    image
}

fn single_copy_warning(name: &str, archive: &str) -> String {
    format!(
        "only one copy of {name} exists, in \"{archive}\" — there is nothing to compare it against"
    )
}

fn loose_override_warning(asset_manager: &AssetManager, name: &str) -> Option<String> {
    let resolved = asset_manager.resolve_ref(name)?;
    let source = resolved.source_archive.to_string();
    source.starts_with(LOOSE_PREFIX).then(|| {
        format!(
            "a loose file on disk (\"{source}\") shadows every archive copy — it is what the engine \
             loads, and it is not one of the variants below"
        )
    })
}

fn unreachable_warning(variants: &[Variant<'_>]) -> Option<String> {
    let unreachable: Vec<String> = variants
        .iter()
        .filter(|variant| !variant.report.reachable)
        .map(|variant| variant.report.archive.clone())
        .collect();
    (!unreachable.is_empty()).then(|| {
        format!(
            "{} variant(s) live in catalogued archives outside the name-lookup index — those bytes \
             exist but the engine's own lookup would not reach them ({})",
            unreachable.len(),
            name_list(&unreachable)
        )
    })
}

fn unrenderable_format_warning(variants: &[Variant<'_>]) -> Option<String> {
    let mut formats: Vec<String> = variants
        .iter()
        .filter(|variant| variant.report.format != FORMAT_SHP)
        .map(|variant| variant.report.format.clone())
        .collect();
    formats.sort_unstable();
    formats.dedup();
    (!formats.is_empty()).then(|| {
        format!(
            "`asset compare` draws SHP only, so the {} variant(s) carry the structural diff without \
             an image",
            formats.join(", ")
        )
    })
}

fn name_list(names: &[String]) -> String {
    if names.len() <= MAX_NAMED_ARCHIVES {
        return names.join(", ");
    }
    format!(
        "{}, and {} more",
        names[..MAX_NAMED_ARCHIVES].join(", "),
        names.len() - MAX_NAMED_ARCHIVES
    )
}

fn compare_dir(out: &Path, sanitised: &str) -> PathBuf {
    let root = std::path::absolute(out).unwrap_or_else(|_| out.to_path_buf());
    root.join(COMPARE_SUBDIR).join(sanitised)
}

fn variant_png_name(sanitised: &str, index: usize, archive: &str) -> String {
    format!(
        "{sanitised}.v{index:02}.{}.png",
        sanitise_name(archive_leaf(archive), FALLBACK_DIR_NAME)
    )
}

fn sheet_png_name(sanitised: &str) -> String {
    format!("{sanitised}.{SHEET_STEM}.png")
}

fn is_generated_output(file_name: &str, sanitised: &str) -> bool {
    let Some(rest) = file_name.strip_prefix(sanitised) else {
        return false;
    };
    let Some(rest) = rest.strip_prefix('.') else {
        return false;
    };
    let Some(stem) = rest.strip_suffix(".png") else {
        return false;
    };
    if stem == SHEET_STEM {
        return true;
    }
    let Some(rest) = stem.strip_prefix('v') else {
        return false;
    };

    let digits = rest.bytes().take_while(u8::is_ascii_digit).count();

    digits > 0 && rest.len() > digits + 1 && rest[digits..].starts_with('.')
}

fn clear_stale_outputs(dir: &Path, sanitised: &str) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let file_name = entry.file_name();
        let Some(file_name) = file_name.to_str() else {
            continue;
        };
        if is_generated_output(file_name, sanitised) {
            let _ = std::fs::remove_file(entry.path());
        }
    }
}

fn clamp_scale(scale: u32) -> u32 {
    scale.clamp(MIN_SCALE, MAX_SCALE)
}

fn fit_scale(w: u32, h: u32, requested: u32) -> Option<u32> {
    let area = u64::from(w.max(1)) * u64::from(h.max(1));
    if area > MAX_OUTPUT_PIXELS {
        return None;
    }
    let mut scale = clamp_scale(requested);
    while scale > MIN_SCALE && area * u64::from(scale) * u64::from(scale) > MAX_OUTPUT_PIXELS {
        scale -= 1;
    }
    Some(scale)
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;

    fn variant(archive: &str, fields: &[(&str, &str)]) -> Variant<'static> {
        Variant {
            bytes: &[],
            report: CompareVariant {
                archive: archive.to_string(),
                entry_id: "0x00000000".to_string(),
                size: 0,
                format: FORMAT_SHP.to_string(),
                detail: String::new(),
                reachable: true,
                fields: fields
                    .iter()
                    .map(|(key, value)| (key.to_string(), value.to_string()))
                    .collect(),
                png: None,
            },
        }
    }

    const SIDEC01: &str = "ra2.mix -> sidec01.mix";
    const SIDEC02: &str = "ra2.mix -> sidec02.mix";

    #[test]
    fn identical_variants_produce_no_differences() {
        let variants = [
            variant(SIDEC01, &[("w", "12"), ("h", "2"), ("size", "96")]),
            variant(SIDEC02, &[("w", "12"), ("h", "2"), ("size", "96")]),
        ];
        assert!(compute_differences(&variants).is_empty());
    }

    #[test]
    fn one_varying_field_yields_one_line_naming_every_value() {

        let variants = [
            variant(SIDEC01, &[("w", "12"), ("h", "2"), ("frames", "2")]),
            variant(SIDEC02, &[("w", "16"), ("h", "2"), ("frames", "2")]),
        ];
        let differences = compute_differences(&variants);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].field, "w");

        let line = report_line(&differences[0]);
        assert!(line.starts_with("w: "), "{line}");
        assert!(line.contains(&format!("{SIDEC01}=12")), "{line}");
        assert!(line.contains(&format!("{SIDEC02}=16")), "{line}");
    }

    #[test]
    fn differences_are_ordered_by_field_name() {
        let variants = [
            variant(SIDEC01, &[("w", "12"), ("h", "2"), ("frames", "2")]),
            variant(SIDEC02, &[("w", "16"), ("h", "4"), ("frames", "3")]),
        ];
        let fields: Vec<String> = compute_differences(&variants)
            .into_iter()
            .map(|difference| difference.field)
            .collect();
        assert_eq!(fields, ["frames", "h", "w"]);
    }

    #[test]
    fn a_field_only_one_variant_exposes_is_itself_a_difference() {

        let variants = [
            variant(SIDEC01, &[("format", "shp"), ("frames", "2")]),
            variant(SIDEC02, &[("format", "pcx")]),
        ];
        let differences = compute_differences(&variants);
        let frames = differences
            .iter()
            .find(|difference| difference.field == "frames")
            .expect("the frames field differs");
        assert!(report_line(frames).contains(ABSENT_VALUE));
    }

    #[test]
    fn differing_bytes_at_an_identical_structure_still_differ() {

        let variants = [
            variant(
                SIDEC01,
                &[
                    ("w", "60"),
                    ("h", "48"),
                    ("size", "2048"),
                    ("checksum", "aa"),
                ],
            ),
            variant(
                SIDEC02,
                &[
                    ("w", "60"),
                    ("h", "48"),
                    ("size", "2048"),
                    ("checksum", "bb"),
                ],
            ),
        ];
        let differences = compute_differences(&variants);
        assert_eq!(differences.len(), 1);
        assert_eq!(differences[0].field, "checksum");
    }

    #[test]
    fn a_lone_variant_never_differs_and_says_so() {
        let variants = [variant(SIDEC01, &[("w", "12"), ("h", "2")])];
        assert!(compute_differences(&variants).is_empty());

        let warning = single_copy_warning("POWERP.SHP", SIDEC01);
        assert!(warning.contains("only one copy"), "{warning}");
        assert!(warning.contains("POWERP.SHP"), "{warning}");
        assert!(warning.contains(SIDEC01), "{warning}");
    }

    #[test]
    fn archive_leaf_takes_the_last_link_of_the_chain() {
        assert_eq!(archive_leaf(SIDEC01), "sidec01.mix");
        assert_eq!(archive_leaf("ra2md.mix -> cachemd.mix"), "cachemd.mix");
        assert_eq!(archive_leaf("ra2.mix"), "ra2.mix");
        assert_eq!(archive_leaf("nested: expandmd01.mix"), "expandmd01.mix");
    }

    #[test]
    fn every_drawn_label_stays_inside_the_glyph_table() {

        let drawn = [
            cell_label(SIDEC01, 12, 2),
            label_text("POWERP.SHP"),
            sheet_line(&Difference {
                field: "w".to_string(),
                values: vec![
                    (SIDEC01.to_string(), "12".to_string()),
                    (SIDEC02.to_string(), "16".to_string()),
                ],
            }),
        ];
        for label in &drawn {
            assert!(
                label.chars().all(is_drawable_glyph),
                "undrawable glyph in {label:?}"
            );
        }

        assert_eq!(cell_label(SIDEC01, 12, 2), "sidec01-mix 12x2");
        assert_eq!(label_text("POWERP.SHP"), "POWERP-SHP");
    }

    #[test]
    fn the_sheet_header_carries_name_count_scale_and_verdict() {
        let differences = vec![Difference {
            field: "w".to_string(),
            values: vec![
                (SIDEC01.to_string(), "12".to_string()),
                (SIDEC02.to_string(), "16".to_string()),
            ],
        }];
        let header = sheet_header("POWERP.SHP", 2, 2, 0, 8, true, &differences);
        let text = header.join("\n");
        assert!(text.contains("POWERP-SHP"), "{text}");
        assert!(text.contains("2 variants"), "{text}");
        assert!(text.contains("scale 8x"), "{text}");
        assert!(text.contains("VARIANTS DIFFER"), "{text}");
        for line in &header {
            assert!(
                line.chars().all(is_drawable_glyph),
                "undrawable glyph in {line:?}"
            );
        }

        let same = sheet_header("POWERP.SHP", 2, 2, 0, 8, false, &[]);
        assert!(same.join("\n").contains("ALL VARIANTS IDENTICAL"));
    }

    #[test]
    fn the_sheet_header_elides_a_long_difference_list() {
        let differences: Vec<Difference> = ["a", "b", "c", "d", "e"]
            .iter()
            .map(|field| Difference {
                field: (*field).to_string(),
                values: vec![
                    (SIDEC01.to_string(), "1".to_string()),
                    (SIDEC02.to_string(), "2".to_string()),
                ],
            })
            .collect();
        let header = sheet_header("X.SHP", 2, 2, 0, 4, true, &differences);
        assert!(header.iter().any(|line| line.contains("and 2 more")));
    }

    #[test]
    fn compare_dir_is_absolute_and_sits_beside_the_render_tree() {
        let dir = compare_dir(Path::new(DEFAULT_OUT_ROOT), "POWERP.SHP");
        assert!(dir.is_absolute(), "{}", dir.display());
        assert!(
            dir.ends_with(Path::new(COMPARE_SUBDIR).join("POWERP.SHP")),
            "{}",
            dir.display()
        );

        assert_eq!(
            dir.parent().and_then(Path::file_name),
            Some(std::ffi::OsStr::new(COMPARE_SUBDIR)),
            "{}",
            dir.display()
        );
    }

    #[test]
    fn a_traversing_name_flattens_to_one_component() {
        let dir = compare_dir(
            Path::new(DEFAULT_OUT_ROOT),
            &sanitise_name("../../etc/x", FALLBACK_DIR_NAME),
        );
        assert!(dir.ends_with(".._.._etc_x"), "{}", dir.display());
        assert_eq!(
            dir.parent().and_then(Path::file_name),
            Some(std::ffi::OsStr::new(COMPARE_SUBDIR)),
            "{}",
            dir.display()
        );
    }

    #[test]
    fn generated_output_predicate_matches_only_our_own_files() {
        assert!(is_generated_output("gi.shp.v00.ra2.mix.png", "gi.shp"));
        assert!(is_generated_output("gi.shp.v12.conquer.mix.png", "gi.shp"));
        assert!(is_generated_output("gi.shp.compare.png", "gi.shp"));

        assert!(!is_generated_output("gi.shp.v00.ra2.mix.png", "e1.shp"));
        assert!(!is_generated_output("gi.shp.000.png", "gi.shp"));
        assert!(!is_generated_output("gi.shp.sheet.png", "gi.shp"));
        assert!(!is_generated_output("index.tsv", "gi.shp"));
        assert!(!is_generated_output("gi.shp.v00.png", "gi.shp"));
        assert!(!is_generated_output("gi.shp.vxx.ra2.mix.png", "gi.shp"));
    }

    #[test]
    fn common_fields_are_populated_for_every_format() {

        let bad_shp: [u8; 8] = [0xFF, 0xFF, 0, 0, 0, 0, 0, 0];
        let (fields, parse_failed) = variant_fields("shp", &bad_shp, 8);
        assert!(parse_failed);
        assert_eq!(fields.get("size").map(String::as_str), Some("8"));
        assert_eq!(fields.get("format").map(String::as_str), Some("shp"));
        assert!(fields.contains_key("checksum"));
        assert!(!fields.contains_key("w"));

        let (fields, parse_failed) = variant_fields("bik", &[0u8; 4], 4);
        assert!(!parse_failed);
        assert_eq!(fields.get("size").map(String::as_str), Some("4"));
    }

    #[test]
    fn scale_selection_stays_inside_the_budget() {
        assert_eq!(fit_scale(12, 2, 16), Some(16));
        assert_eq!(clamp_scale(0), MIN_SCALE);
        assert_eq!(clamp_scale(999), MAX_SCALE);

        assert_eq!(fit_scale(20_000, 20_000, 1), None);
    }

    #[test]
    fn the_unrenderable_format_warning_names_each_format_once() {
        let mut variants = [
            variant(SIDEC01, &[]),
            variant(SIDEC02, &[]),
            variant("ra2.mix", &[]),
        ];
        variants[1].report.format = "pcx".to_string();
        variants[2].report.format = "pcx".to_string();

        let warning = unrenderable_format_warning(&variants).expect("a non-SHP variant is present");
        assert_eq!(warning.matches("pcx").count(), 1, "{warning}");

        variants[1].report.format = FORMAT_SHP.to_string();
        variants[2].report.format = FORMAT_SHP.to_string();
        assert!(unrenderable_format_warning(&variants).is_none());
    }

    #[test]
    fn the_unreachable_warning_fires_only_for_catalogued_variants() {
        let mut variants = [variant(SIDEC01, &[]), variant(SIDEC02, &[])];
        assert!(unreachable_warning(&variants).is_none());

        variants[1].report.reachable = false;
        let warning = unreachable_warning(&variants).expect("one variant is unreachable");
        assert!(warning.contains(SIDEC02), "{warning}");
        assert!(!warning.contains(SIDEC01), "{warning}");
    }

    #[test]
    fn name_list_elides_past_the_cap() {
        let few: Vec<String> = (0..3).map(|n| format!("a{n}.mix")).collect();
        assert_eq!(name_list(&few), "a0.mix, a1.mix, a2.mix");

        let many: Vec<String> = (0..9).map(|n| format!("a{n}.mix")).collect();
        let listed = name_list(&many);
        assert!(listed.ends_with("and 3 more"), "{listed}");
    }
}
