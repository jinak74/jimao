use serde::Serialize;

#[derive(Debug, Serialize)]
pub struct Located {

    pub archive: String,

    pub entry_id: String,
    pub size: u32,

    pub format: String,

    pub detail: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub note: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct FindReport {
    pub name: String,
    pub found: bool,
    pub hash_crc32: String,
    pub hash_westwood: String,

    pub winner: Option<Located>,

    pub loose_override: bool,

    pub shadowed_by: Vec<Located>,

    pub catalog_only: Vec<Located>,
    pub name_db: NameDb,
}

#[derive(Debug, Clone, Copy, Serialize)]
#[serde(rename_all = "kebab-case")]
pub enum NameDb {

    XccIni,

    IniOnly,
}

#[derive(Debug, Serialize)]
pub struct LsRow {
    pub index: usize,
    pub entry_id: String,
    pub size: u32,
    pub name: String,

    pub identified: bool,
    pub format: String,
    pub detail: String,
}

#[derive(Debug, Serialize)]
pub struct LsReport {
    pub archive: String,

    pub entry_count: usize,

    pub matched: usize,
    pub total_bytes: usize,

    pub identified_count: usize,
    pub shown: usize,
    pub offset: usize,
    pub limit: usize,
    pub name_db: NameDb,
    pub entries: Vec<LsRow>,
}

#[derive(Debug, Serialize)]
pub struct ArchiveRow {
    pub name: String,
    pub entry_count: usize,
    pub total_bytes: usize,

    pub name_lookup_reachable: bool,
}

#[derive(Debug, Serialize)]
pub struct ShpFrameInfo {
    pub index: usize,

    pub x: u16,
    pub y: u16,
    pub w: u16,
    pub h: u16,

    pub format: u8,
    pub compressed: bool,

    pub radar_color: [u8; 3],
    pub pixel_count: usize,

    pub index0_count: usize,
    pub nonzero_count: usize,
}

#[derive(Debug, Serialize)]
pub struct TmpTileInfo {
    pub index: usize,
    pub present: bool,
    pub height: u8,
    pub terrain_type: u8,
    pub ramp_type: u8,
    pub radar_left: [u8; 3],
    pub radar_right: [u8; 3],
    pub pixel_w: u32,
    pub pixel_h: u32,
    pub offset_x: i32,
    pub offset_y: i32,
    pub has_damaged_data: bool,
}

#[derive(Debug, Serialize)]
pub struct VxlLimbInfo {
    pub index: usize,
    pub name: String,
    pub size: [u8; 3],
    pub scale: f32,
    pub bounds: [f32; 6],
    pub transform: [f32; 12],
    pub normals_mode: u8,
    pub voxel_count: usize,
}

#[derive(Debug, Serialize)]
pub struct HvaInfo {
    pub name: String,
    pub frame_count: u32,
    pub section_count: u32,
    pub section_names: Vec<String>,

    pub unmatched_hva_sections: Vec<String>,
    pub unmatched_vxl_limbs: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct AsciiGrid {
    pub frame: usize,
    pub w: u16,
    pub h: u16,

    pub rows: Vec<String>,
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum InfoBody {
    Shp {
        canvas: [u16; 2],
        frame_count: usize,
        frames_shown: usize,
        frames: Vec<ShpFrameInfo>,
        #[serde(skip_serializing_if = "Option::is_none")]
        ascii: Option<AsciiGrid>,
    },
    Tmp {
        template: [u32; 2],
        tile: [u32; 2],
        tile_count: usize,
        present_count: usize,
        tiles_shown: usize,
        tiles: Vec<TmpTileInfo>,
    },
    Vxl {
        limb_count: u32,
        body_size: u32,
        limbs: Vec<VxlLimbInfo>,
        #[serde(skip_serializing_if = "Option::is_none")]
        hva: Option<HvaInfo>,
    },
    Hva {
        frame_count: u32,
        section_count: u32,
        section_names: Vec<String>,
    },
    Pal {

        colors: Vec<String>,

        remap_band: [usize; 2],

        vga_6bit: bool,
        unique_colors: usize,
    },
    Csf {
        version: u32,
        language: u32,
        entry_count: usize,
    },
    Aud {
        sample_rate: u16,
        channels: u16,
        is_16bit: bool,
        format: u8,
        data_size: u32,
        output_size: u32,
    },
    Pcx {
        w: u16,
        h: u16,

        embedded_palette: bool,
    },
    Fnt {
        cell_height: u32,
        bitmap_rows: u32,
        bytes_per_row: u32,
        glyph_stride: u32,
    },
    Vpl {
        first_remap: u32,
        last_remap: u32,
        num_sections: u32,
    },

    Opaque {},
}

#[derive(Debug, Serialize)]
pub struct InfoReport {
    pub name: String,
    pub source_archive: String,
    pub entry_id: String,
    pub bytes: usize,
    pub format: String,
    pub detail: String,
    pub body: InfoBody,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PaletteChoice {
    pub name: String,

    pub reason: String,

    pub confidence: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub production_site: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CompareVariant {
    pub archive: String,
    pub entry_id: String,
    pub size: u32,
    pub format: String,
    pub detail: String,

    pub reachable: bool,

    pub fields: std::collections::BTreeMap<String, String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub png: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct CompareReport {
    pub name: String,
    pub variant_count: usize,

    pub differ: bool,

    pub differences: Vec<String>,
    pub variants: Vec<CompareVariant>,
    pub outputs: RenderOutputs,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct PaletteCandidate {
    pub name: String,
    pub reason: String,

    pub exists: bool,
}

#[derive(Debug, Serialize)]
pub struct PaletteReport {
    pub asset: String,
    pub source_archive: String,
    pub chosen: Option<PaletteChoice>,
    pub candidates: Vec<PaletteCandidate>,

    pub caveat: String,
}

#[derive(Debug, Serialize)]
pub struct RenderOutputs {
    pub dir: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub sheet: Option<String>,
    pub frames: Vec<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub index: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct RenderReport {
    pub kind: String,
    pub asset: String,
    pub source_archive: String,
    pub palette: Option<PaletteChoice>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub house_color: Option<u8>,
    pub canvas: [u32; 2],
    pub frame_count: usize,
    pub frames_rendered: Vec<usize>,

    pub scale: u32,

    pub mode: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
    pub outputs: RenderOutputs,
}

#[derive(Debug, Serialize)]
pub struct ExtractReport {
    pub asset: String,
    pub source_archive: String,
    pub entry_id: String,
    pub size: usize,
    pub format: String,
    pub detail: String,
    pub path: String,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct CsfEntry {
    pub key: String,

    pub value: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub raw: Option<String>,
    pub changed_by_normalization: bool,
}

#[derive(Debug, Serialize)]
pub struct CsfReport {
    pub source: String,
    pub source_archive: String,
    pub version: u32,
    pub language: u32,
    pub entry_count: usize,
    pub query: String,
    pub matched: usize,
    pub shown: usize,
    pub entries: Vec<CsfEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct SoundEntry {
    pub name: String,
    pub offset: u32,
    pub size: u32,
    pub sample_rate: u32,
    pub channels: u16,
    pub is_16bit: bool,
    pub is_ima_adpcm: bool,
    pub chunk_size: u32,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub decoded_samples: Option<usize>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub duration_ms: Option<u64>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub wav: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct SoundReport {

    pub sources: Option<crate::assets::asset_manager::AudioIndexSources>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub additional_sources: Vec<crate::assets::asset_manager::AudioIndexSources>,
    pub bag: String,
    pub entry_count: usize,
    pub matched: usize,
    pub shown: usize,
    pub entries: Vec<SoundEntry>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ArtCandidate {
    pub name: String,
    pub exists: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source_archive: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct AnimSlot {

    pub slot: String,

    pub kind: String,

    pub is_primary: bool,

    pub offset: [i32; 2],
    pub rate: u16,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub damaged_variant: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub garrisoned_variant: Option<String>,
    pub candidates: Vec<ArtCandidate>,
}

#[derive(Debug, Serialize)]
pub struct ArtForReport {
    pub type_id: String,
    pub theater: String,

    pub declared_image: String,
    pub effective_image_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub declared_palette: Option<String>,
    pub cameo_id: String,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub foundation: Option<String>,

    #[serde(skip_serializing_if = "Option::is_none")]
    pub bib_shape: Option<ArtCandidate>,
    pub shp_candidates: Vec<ArtCandidate>,
    pub cameo_candidates: Vec<ArtCandidate>,
    pub voxel_candidates: Vec<ArtCandidate>,

    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub building_anims: Vec<AnimSlot>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ScanRow {
    pub name: String,
    pub identified: bool,
    pub archive: String,
    pub entry_id: String,
    pub size: u32,
    pub format: String,
    pub detail: String,

    pub fields: std::collections::BTreeMap<String, String>,
}

#[derive(Debug, Serialize)]
pub struct ScanReport {
    pub scanned_archives: usize,
    pub scanned_entries: usize,
    pub matched: usize,
    pub shown: usize,
    pub offset: usize,
    pub limit: usize,

    pub predicates: Vec<String>,
    pub name_db: NameDb,
    pub rows: Vec<ScanRow>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ParseFailure {
    pub archive: String,
    pub entry_id: String,
    pub name: String,
    pub size: usize,
    pub error: String,
}

#[derive(Debug, Serialize)]
pub struct ParseCheckFormat {
    pub format: String,
    pub ok: u32,
    pub failed: u32,
    pub total_bytes: u64,

    pub failures: Vec<ParseFailure>,
}

#[derive(Debug, Serialize)]
pub struct ParseCheckReport {
    pub scanned_archives: usize,
    pub scanned_entries: usize,

    pub unsniffed: usize,
    pub unsniffed_bytes: u64,
    pub formats: Vec<ParseCheckFormat>,
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub warnings: Vec<String>,
}

#[derive(Debug, Serialize)]
pub struct ErrorReport {
    pub error: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub hint: Option<String>,
}

pub fn to_json<T: Serialize>(value: &T) -> String {
    serde_json::to_string_pretty(value)
        .unwrap_or_else(|err| format!("{{\"error\":\"serialisation failed: {err}\"}}"))
}
