use crate::asset_tools::names::NameDict;
use crate::asset_tools::report::{PaletteCandidate, PaletteChoice};
use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::rules::art_data::ArtRegistry;
use crate::rules::ini_parser::IniFile;

pub struct PaletteLoad {
    pub palette: Palette,
    pub name: String,
    pub reason: String,

    pub confidence: &'static str,

    pub production_site: Option<&'static str>,
}

impl PaletteLoad {
    pub fn choice(&self) -> PaletteChoice {
        PaletteChoice {
            name: self.name.clone(),
            reason: self.reason.clone(),
            confidence: self.confidence.to_string(),
            production_site: self.production_site.map(str::to_string),
        }
    }
}

pub struct PaletteCandidateRow {
    pub name: String,
    pub reason: String,
    pub exists: bool,
}

impl PaletteCandidateRow {
    pub fn to_report(&self) -> PaletteCandidate {
        PaletteCandidate {
            name: self.name.clone(),
            reason: self.reason.clone(),
            exists: self.exists,
        }
    }
}

pub struct PaletteInference {
    pub chosen: Option<PaletteLoad>,
    pub candidates: Vec<PaletteCandidateRow>,
}

const ARCHIVE_PALETTE_MAP: &[(&str, &[&str])] = &[
    ("isotem", &["isotem.pal"]),
    ("isotemp", &["isotem.pal"]),
    ("isosno", &["isosno.pal"]),
    ("isosnow", &["isosno.pal"]),
    ("isourb", &["isourb.pal"]),
    ("isodes", &["isodes.pal"]),
    ("isolun", &["isolun.pal"]),
    ("isoubn", &["isoubn.pal"]),
    ("tem", &["temperat.pal", "unittem.pal"]),
    ("temperat", &["temperat.pal", "unittem.pal"]),
    ("sno", &["snow.pal", "unitsno.pal"]),
    ("snow", &["snow.pal", "unitsno.pal"]),
    ("urb", &["urban.pal", "uniturb.pal"]),
    ("urban", &["urban.pal", "uniturb.pal"]),
    ("des", &["desert.pal", "unitdes.pal"]),
    ("desert", &["desert.pal", "unitdes.pal"]),
    ("lun", &["lunar.pal", "unitlun.pal"]),
    ("lunar", &["lunar.pal", "unitlun.pal"]),
    ("sidec01", &["sidebar.pal"]),
    ("sidec02", &["sidebar.pal"]),
    ("sidec02md", &["sidebar.pal"]),
    ("cameo", &["cameo.pal"]),
    ("cameomd", &["cameomd.pal", "cameo.pal"]),
    ("conquer", &["unittem.pal"]),
    ("conqmd", &["unittem.pal"]),
    ("local", &["unittem.pal"]),
    ("localmd", &["unittem.pal"]),
    ("cache", &["unittem.pal"]),
    ("cachemd", &["unittem.pal"]),
    ("mapsmd03", &["unittem.pal"]),
    ("maps01", &["unittem.pal"]),
    ("maps02", &["unittem.pal"]),
    ("expandmd01", &["unittem.pal"]),
    ("ra2", &["unittem.pal"]),
    ("ra2md", &["unittem.pal"]),
];

const FALLBACK_CHAIN: &[&str] = &[
    "unittem.pal",
    "temperat.pal",
    "isotem.pal",
    "uniturb.pal",
    "unitsno.pal",
    "unitdes.pal",
    "unitlun.pal",
    "anim.pal",
    "sidebar.pal",
    "cameo.pal",
];

pub fn load_art_registry(asset_manager: &AssetManager) -> ArtRegistry {

    let _ares_way = crate::rules::ares_switch::read_ares_way(asset_manager.ships_ares());
    for ini_name in ["artmd.ini", "art.ini"] {
        let Some(data) = asset_manager.get(ini_name) else {
            continue;
        };
        let Ok(ini) = IniFile::from_bytes(&data) else {
            continue;
        };
        return ArtRegistry::from_ini(&ini);
    }
    ArtRegistry::empty()
}

pub fn infer(
    asset_manager: &AssetManager,
    dict: &NameDict,
    art_registry: &ArtRegistry,
    asset_name: Option<&str>,
    source_archive: &str,
    override_name: Option<&str>,
) -> PaletteInference {

    type Proposal = (String, String, &'static str, Option<&'static str>);
    let mut proposals: Vec<Proposal> = Vec::new();
    let mut propose =
        |name: String, reason: String, confidence: &'static str, site: Option<&'static str>| {
            if !proposals.iter().any(|(existing, ..)| *existing == name) {
                proposals.push((name, reason, confidence, site));
            }
        };

    if let Some(override_name) = override_name {
        let trimmed = override_name.trim();
        if !trimmed.is_empty() {
            propose(
                trimmed.to_ascii_lowercase(),
                "override".to_string(),
                "declared",
                None,
            );
        }
    }

    if let Some(binding) =
        crate::asset_tools::palette_production::binding_for(&lower_name(asset_name), source_archive)
    {
        propose(
            binding.palette.to_ascii_lowercase(),
            format!("production:{}", binding.rule),
            "production",
            Some(binding.site),
        );
    }

    let lower = asset_name.unwrap_or_default().to_ascii_lowercase();
    let source_lower = source_archive.to_ascii_lowercase();

    let base_name = lower
        .strip_suffix(".shp")
        .or_else(|| lower.strip_suffix(".vxl"))
        .or_else(|| lower.strip_suffix(".hva"))
        .unwrap_or(&lower);
    if let Some(pal_base) = art_registry.resolve_declared_palette_id(base_name, "") {
        propose(
            format!("{pal_base}.pal"),
            "art.ini Palette=".to_string(),
            "declared",
            None,
        );
    }

    let archive_base = archive_basename(&source_lower);
    for &(pattern, palettes) in ARCHIVE_PALETTE_MAP {
        if archive_base == pattern {
            for pal in palettes {
                propose(
                    (*pal).to_string(),
                    format!("archive-map:{pattern}"),
                    "heuristic",
                    None,
                );
            }
            break;
        }
    }

    if lower == "radary.shp" {
        propose(
            "radaryuri.pal".to_string(),
            "filename-heuristic:yuri-radar".to_string(),
            "heuristic",
            None,
        );
    }
    if lower.contains("mouse") || lower.contains("cursor") || lower.contains("pointer") {
        propose(
            "mousepal.pal".to_string(),
            "filename-heuristic:cursor".to_string(),
            "heuristic",
            None,
        );
    }
    if lower.contains("icon") || source_lower.contains("cameo") {
        propose(
            "cameomd.pal".to_string(),
            "filename-heuristic:cameo".to_string(),
            "heuristic",
            None,
        );
        propose(
            "cameo.pal".to_string(),
            "filename-heuristic:cameo".to_string(),
            "heuristic",
            None,
        );
    }
    if is_sidebar_ui(&lower, &source_lower) {
        for pal in ["sidebar.pal", "uibkgd.pal", "uibkgdy.pal"] {
            propose(
                pal.to_string(),
                "filename-heuristic:sidebar-ui".to_string(),
                "heuristic",
                None,
            );
        }
    }
    if lower.contains("anim") || source_lower.contains("anim") {
        propose(
            "anim.pal".to_string(),
            "filename-heuristic:anim".to_string(),
            "heuristic",
            None,
        );
    }
    if lower.starts_with("ls") || lower.starts_with("load") || lower.contains("loading") {
        for pal in ["ls800bkg.pal", "ls640bkg.pal", "load.pal"] {
            propose(
                pal.to_string(),
                "filename-heuristic:loading-screen".to_string(),
                "heuristic",
                None,
            );
        }
    }

    for pal in FALLBACK_CHAIN {
        propose(
            (*pal).to_string(),
            "fallback-chain".to_string(),
            "heuristic",
            None,
        );
    }

    let mut candidates: Vec<PaletteCandidateRow> = Vec::with_capacity(proposals.len());
    let mut chosen: Option<PaletteLoad> = None;

    for (name, reason, confidence, site) in proposals {

        let bytes = palette_bytes_in(asset_manager, source_archive, &name).or_else(|| {
            crate::asset_tools::locate::locate(asset_manager, &name)
                .map(|resolved| resolved.bytes.to_vec())
        });
        let exists = bytes.is_some();
        if chosen.is_none()
            && let Some(bytes) = bytes
            && let Some(load) = load_palette(&name, &bytes, &reason, confidence, site)
        {
            chosen = Some(load);
        }
        candidates.push(PaletteCandidateRow {
            name,
            reason,
            exists,
        });
    }

    if chosen.is_none()
        && let Some(archive) = asset_manager.archive(source_archive)
    {
        for entry in archive.entries() {
            if entry.size as usize != PAL_BYTES {
                continue;
            }
            let Some(bytes) = archive.get_by_id(entry.id) else {
                continue;
            };
            let name = dict
                .lookup(entry.id)
                .map(str::to_string)
                .unwrap_or_else(|| format!("archive-pal {:#010X}", entry.id as u32));
            let reason = "last-resort-768-byte-scan".to_string();
            if let Some(load) = load_palette(&name, bytes, &reason, "heuristic", None) {
                candidates.push(PaletteCandidateRow {
                    name: load.name.clone(),
                    reason: reason.clone(),
                    exists: true,
                });
                chosen = Some(load);
                break;
            }
        }
    }

    PaletteInference { chosen, candidates }
}

const PAL_BYTES: usize = 768;

fn palette_bytes_in(
    asset_manager: &AssetManager,
    source_archive: &str,
    palette_name: &str,
) -> Option<Vec<u8>> {
    let archive = asset_manager.archive(source_archive)?;
    archive
        .get_by_id(crate::assets::mix_hash::mix_hash(palette_name))
        .map(<[u8]>::to_vec)
}

fn load_palette(
    name: &str,
    bytes: &[u8],
    reason: &str,
    confidence: &'static str,
    site: Option<&'static str>,
) -> Option<PaletteLoad> {
    Some(PaletteLoad {
        palette: Palette::from_bytes(bytes).ok()?,
        name: name.to_string(),
        reason: reason.to_string(),
        confidence,
        production_site: site,
    })
}

fn lower_name(asset_name: Option<&str>) -> String {
    asset_name.unwrap_or_default().to_ascii_lowercase()
}

pub(super) fn archive_basename(source_lower: &str) -> &str {
    let last = source_lower
        .rsplit("->")
        .next()
        .unwrap_or(source_lower)
        .trim();
    last.strip_suffix(".mix").unwrap_or(last)
}

fn is_sidebar_ui(lower: &str, source_lower: &str) -> bool {
    const UI_SUBSTRINGS: &[&str] = &[
        "radar", "power", "repair", "sell", "clock", "credits", "dialog", "title", "button", "btn",
        "scroll", "tooltip", "menu", "sidebar",
    ];
    lower.starts_with("side")
        || lower.starts_with("tab")
        || UI_SUBSTRINGS.iter().any(|s| lower.contains(s))
        || source_lower.contains("sidec")
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;

    #[test]
    fn the_newurban_iso_palette_is_spelled_as_the_engine_spells_it() {

        assert!(
            ARCHIVE_PALETTE_MAP
                .iter()
                .all(|(_, palettes)| !palettes.contains(&"isonurb.pal"))
        );
    }

    #[test]
    fn sidebar_detection_covers_name_and_archive() {
        assert!(is_sidebar_ui("tab00.shp", "cameo.mix"));
        assert!(is_sidebar_ui("powerp.shp", "ra2.mix"));
        assert!(is_sidebar_ui("anything.shp", "ra2.mix -> sidec02.mix"));
        assert!(!is_sidebar_ui("harv.shp", "conquer.mix"));
    }
}
