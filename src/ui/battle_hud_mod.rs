use std::collections::BTreeMap;
use std::io::{self, Cursor};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

use serde::Deserialize;

use crate::util::mod_package::ModFolder;

const VERSION: u32 = 1;
const MAX_CONFIG_BYTES: usize = 32 * 1024;
const MAX_PNG_BYTES: usize = 2 * 1024 * 1024;
const MAX_IMAGE_SIDE: u32 = 2048;
const MAX_IMAGE_MEMORY: u64 = 24 * 1024 * 1024;
static NEXT_REVISION: AtomicU64 = AtomicU64::new(1);

#[derive(Clone, Copy, Debug, Deserialize, Eq, PartialEq)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HudDock {
    Left,
    Right,
}

#[derive(Clone, Copy, Debug, Default, Deserialize, Eq, PartialEq)]
#[serde(default, deny_unknown_fields)]
pub(crate) struct HudLayoutPrefs {
    pub(crate) panel_width: Option<u16>,
    pub(crate) minimap_size: Option<u16>,
    pub(crate) margin: Option<u16>,
    pub(crate) gap: Option<u16>,
    pub(crate) slots: Option<u8>,
    pub(crate) show_minimap: Option<bool>,
    pub(crate) show_resource_strip: Option<bool>,
    pub(crate) dock: Option<HudDock>,
}

impl HudLayoutPrefs {
    fn validate(self, section: &str) -> Result<(), String> {
        for (key, value, limits) in [
            ("panel_width", self.panel_width, 192..=480),
            ("minimap_size", self.minimap_size, 96..=320),
            ("margin", self.margin, 0..=40),
            ("gap", self.gap, 2..=24),
            ("slots", self.slots.map(u16::from), 2..=4),
        ] {
            if let Some(value) = value
                && !limits.contains(&value)
            {
                return Err(format!(
                    "{section}.{key} must be between {} and {}",
                    limits.start(),
                    limits.end()
                ));
            }
        }
        Ok(())
    }

    fn overlay(self, overrides: Self) -> Self {
        Self {
            panel_width: overrides.panel_width.or(self.panel_width),
            minimap_size: overrides.minimap_size.or(self.minimap_size),
            margin: overrides.margin.or(self.margin),
            gap: overrides.gap.or(self.gap),
            slots: overrides.slots.or(self.slots),
            show_minimap: overrides.show_minimap.or(self.show_minimap),
            show_resource_strip: overrides.show_resource_strip.or(self.show_resource_strip),
            dock: overrides.dock.or(self.dock),
        }
    }
}

#[derive(Clone, Copy, Debug, Default, Eq, PartialEq)]
pub(crate) struct HudStylePrefs {
    pub(crate) accent: Option<[u8; 3]>,
    pub(crate) opacity: Option<u8>,
}

#[derive(Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
struct StyleSpec {
    accent: Option<String>,
    opacity: Option<u8>,
}

impl StyleSpec {
    fn validate(self) -> Result<HudStylePrefs, String> {
        let accent = self.accent.as_deref().map(parse_color).transpose()?;
        if self
            .opacity
            .is_some_and(|opacity| !(40..=100).contains(&opacity))
        {
            return Err("style.opacity must be between 40 and 100".into());
        }
        Ok(HudStylePrefs {
            accent,
            opacity: self.opacity,
        })
    }
}

fn parse_color(color: &str) -> Result<[u8; 3], String> {
    fn rgb(color: &str) -> Option<[u8; 3]> {
        let [r1, r2, g1, g2, b1, b2] = color.strip_prefix('#')?.as_bytes() else {
            return None;
        };
        let pair = |first: u8, second: u8| {
            let first = char::from(first).to_digit(16)? as u8;
            let second = char::from(second).to_digit(16)? as u8;
            Some(first * 16 + second)
        };
        Some([pair(*r1, *r2)?, pair(*g1, *g2)?, pair(*b1, *b2)?])
    }
    rgb(color).ok_or_else(|| "style.accent must be a #RRGGBB color".into())
}

#[derive(Clone, Copy, Debug, Deserialize, Eq, Ord, PartialEq, PartialOrd)]
#[serde(rename_all = "snake_case")]
pub(crate) enum HudArtSlot {
    Map,
    Control,
    Active,
    Panel,
    Queued,
    Utility,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct HudSpec {
    version: u32,
    #[serde(default)]
    layout: HudLayoutPrefs,
    #[serde(default)]
    compact: HudLayoutPrefs,
    #[serde(default)]
    wide: HudLayoutPrefs,
    #[serde(default)]
    style: StyleSpec,
    #[serde(default)]
    art: BTreeMap<HudArtSlot, String>,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) struct BattleHudMod {
    pub(crate) style: HudStylePrefs,
    compact: HudLayoutPrefs,
    wide: HudLayoutPrefs,
    art: BTreeMap<HudArtSlot, Arc<[u8]>>,
    revision: u64,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub(crate) enum LoadedBattleHud {
    Absent,
    Rejected,
    Custom(BattleHudMod),
}

impl BattleHudMod {
    pub(crate) fn load(folder: &ModFolder) -> LoadedBattleHud {
        let result = match folder.read_bounded_file(ModFolder::BATTLE_HUD_CONFIG, MAX_CONFIG_BYTES)
        {
            Ok(bytes) => Self::parse(folder, &bytes),
            Err(error)
                if error.kind() == io::ErrorKind::NotFound
                    || crate::util::case_insensitive_path::find(
                        folder,
                        ModFolder::BATTLE_HUD_CONFIG,
                    )
                    .is_none() =>
            {
                return LoadedBattleHud::Absent;
            }
            Err(error) => Err(error.to_string()),
        };
        match result {
            Ok(hud) => LoadedBattleHud::Custom(hud),
            Err(error) => {
                log::warn!(
                    "Could not load MOD battle HUD from {}: {error}",
                    folder.display()
                );
                LoadedBattleHud::Rejected
            }
        }
    }

    fn parse(folder: &ModFolder, bytes: &[u8]) -> Result<Self, String> {
        let bytes = bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes);
        let spec: HudSpec = serde_json::from_slice(bytes).map_err(|error| error.to_string())?;
        if spec.version != VERSION {
            return Err(format!("unsupported battle HUD version {}", spec.version));
        }
        spec.layout.validate("layout")?;
        spec.compact.validate("compact")?;
        spec.wide.validate("wide")?;
        let style = spec.style.validate()?;
        let art = spec
            .art
            .into_iter()
            .filter_map(|(slot, path)| match read_png(folder, &path) {
                Ok(bytes) => Some((slot, Arc::from(bytes))),
                Err(error) => {
                    log::warn!(
                        "Could not load MOD battle HUD sprite {slot:?} from {path:?}: {error}"
                    );
                    None
                }
            })
            .collect();
        Ok(Self {
            style,
            compact: spec.layout.overlay(spec.compact),
            wide: spec.layout.overlay(spec.wide),
            art,
            revision: NEXT_REVISION.fetch_add(1, Ordering::Relaxed),
        })
    }

    pub(crate) fn layout_for(&self, compact: bool) -> HudLayoutPrefs {
        if compact { self.compact } else { self.wide }
    }

    pub(crate) fn art(&self, slot: HudArtSlot) -> Option<&[u8]> {
        self.art.get(&slot).map(AsRef::as_ref)
    }

    pub(crate) fn revision(&self) -> u64 {
        self.revision
    }
}

fn read_png(folder: &ModFolder, path: &str) -> anyhow::Result<Vec<u8>> {
    anyhow::ensure!(
        path.split_once('/')
            .is_some_and(|(root, _)| root.eq_ignore_ascii_case(ModFolder::BATTLE_HUD_ART))
            && path
                .rsplit_once('.')
                .is_some_and(|(_, ext)| ext.eq_ignore_ascii_case("png")),
        "expected a PNG below {}/",
        ModFolder::BATTLE_HUD_ART
    );
    let bytes = folder.read_bounded_file(path, MAX_PNG_BYTES)?;
    let mut reader = image::ImageReader::with_format(Cursor::new(&bytes), image::ImageFormat::Png);
    let mut limits = image::Limits::default();
    limits.max_image_width = Some(MAX_IMAGE_SIDE);
    limits.max_image_height = Some(MAX_IMAGE_SIDE);
    limits.max_alloc = Some(MAX_IMAGE_MEMORY);
    reader.limits(limits);
    reader.decode()?;
    Ok(bytes)
}

#[cfg(all(test, tests_ui, not(target_arch = "wasm32")))]
mod tests {
    use super::*;

    #[test]
    fn visual_preferences_inherit_and_override_by_viewport() {
        let root = tempfile::tempdir().unwrap();
        let folder = ModFolder::loose(root.path().to_owned());
        let hud = BattleHudMod::parse(
            &folder,
            br##"{
                "version": 1,
                "layout": {"panel_width": 280, "slots": 3, "show_minimap": true},
                "compact": {"panel_width": 208, "show_minimap": false, "dock": "left"},
                "wide": {"minimap_size": 176},
                "style": {"accent": "#31A4BB", "opacity": 85}
            }"##,
        )
        .unwrap();
        assert_eq!(hud.layout_for(true).panel_width, Some(208));
        assert_eq!(hud.layout_for(true).show_minimap, Some(false));
        assert_eq!(hud.layout_for(true).dock, Some(HudDock::Left));
        assert_eq!(hud.layout_for(true).slots, Some(3));
        assert_eq!(hud.layout_for(false).panel_width, Some(280));
        assert_eq!(hud.layout_for(false).minimap_size, Some(176));
        assert_eq!(hud.layout_for(false).show_minimap, Some(true));
        assert_eq!(hud.style.accent, Some([0x31, 0xa4, 0xbb]));
        assert_eq!(hud.style.opacity, Some(85));
    }

    #[test]
    fn invalid_config_uses_builtin_hud() {
        let root = tempfile::tempdir().unwrap();
        let folder = ModFolder::loose(root.path().to_owned());
        assert_eq!(BattleHudMod::load(&folder), LoadedBattleHud::Absent);
        for text in [
            r#"{"version": 2}"#,
            r#"{"version": 1, "wide": {"slots": 1}}"#,
            r#"{"version": 1, "wide": {"future": 2}}"#,
            r##"{"version": 1, "style": {"accent": "#garbage"}}"##,
            r#"{"version": 1, "style": {"opacity": 1}}"#,
        ] {
            std::fs::write(root.path().join(ModFolder::BATTLE_HUD_CONFIG), text).unwrap();
            assert_eq!(
                BattleHudMod::load(&folder),
                LoadedBattleHud::Rejected,
                "{text}"
            );
        }
        std::fs::write(
            root.path().join(ModFolder::BATTLE_HUD_CONFIG),
            vec![b' '; MAX_CONFIG_BYTES + 1],
        )
        .unwrap();
        assert_eq!(BattleHudMod::load(&folder), LoadedBattleHud::Rejected);
    }

    #[test]
    fn each_missing_unsafe_or_broken_art_uses_its_builtin_sprite() {
        let root = tempfile::tempdir().unwrap();
        let folder = ModFolder::loose(root.path().to_owned());
        let art = root.path().join("Battle-Hud");
        std::fs::create_dir(&art).unwrap();
        let mut in_memory = Cursor::new(Vec::new());
        image::RgbaImage::from_pixel(2, 2, image::Rgba([10, 20, 30, 255]))
            .write_to(&mut in_memory, image::ImageFormat::Png)
            .unwrap();
        let png = in_memory.into_inner();
        std::fs::write(art.join("Panel.PNG"), &png).unwrap();
        std::fs::write(root.path().join("outside.png"), &png).unwrap();
        std::fs::write(art.join("broken.png"), b"broken").unwrap();
        let hud = BattleHudMod::parse(
            &folder,
            br#"{
                "version": 1,
                "layout": {"slots": 4},
                "art": {
                    "panel": "battle-hud/panel.png",
                    "map": "battle-hud/../outside.png",
                    "control": "battle-hud/broken.png",
                    "active": "battle-hud/missing.png",
                    "queued": "outside.png",
                    "utility": "battle-hud/C:/wrong.png"
                }
            }"#,
        )
        .unwrap();
        assert_eq!(hud.art(HudArtSlot::Panel), Some(png.as_slice()));
        for slot in [
            HudArtSlot::Map,
            HudArtSlot::Control,
            HudArtSlot::Active,
            HudArtSlot::Queued,
            HudArtSlot::Utility,
        ] {
            assert_eq!(hud.art(slot), None);
        }
        assert_eq!(hud.layout_for(false).slots, Some(4));
    }
}
