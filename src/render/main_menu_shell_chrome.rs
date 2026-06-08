use anyhow::{Context, Result};

use crate::assets::asset_manager::AssetManager;
use crate::assets::pal_file::Palette;
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, BatchTexture};
use crate::render::chrome_atlas::{
    ChromeArt, ChromeAtlasEntry, ChromePiece, Need, load_palette, pack_chrome_atlas,
    read_palette, read_ui_shp, shp_file_piece, shp_piece,
};
use crate::render::gpu::GpuContext;
use crate::render::movie_backdrop::MovieBackdrop;

const SDBTNANM_WAVE_FRAMES: usize = 17;

const ATLAS_NAME: &str = "Main-menu shell chrome";

pub type MainMenuShellChromeEntry = ChromeAtlasEntry;

pub struct MainMenuShellChromeAtlas {
    pub texture: BatchTexture,

    pub button_wave_frames: [Option<MainMenuShellChromeEntry>; SDBTNANM_WAVE_FRAMES],
    pub right_panel_top_sdtp: Option<MainMenuShellChromeEntry>,

    pub top_panel: TopPanelArt,
    pub right_panel_tile_sdbtnbkgd: Option<MainMenuShellChromeEntry>,
    pub right_panel_bottom_sdbtm: Option<MainMenuShellChromeEntry>,
    pub lower_side_640_lwscrns: Option<MainMenuShellChromeEntry>,
    pub lower_side_large_lwscrnl: Option<MainMenuShellChromeEntry>,

    pub parent_background_640_mnscrns: Option<MainMenuShellChromeEntry>,

    pub parent_background_large_mnscrnl: Option<MainMenuShellChromeEntry>,

    pub parent_background_640_mnscrns_list: Option<MainMenuShellChromeEntry>,
    pub parent_background_large_mnscrnl_list: Option<MainMenuShellChromeEntry>,

    pub warning_monitor_frames: Vec<MainMenuShellChromeEntry>,
}

#[derive(Debug, Clone, Copy, Default)]
pub struct ListScrollArt {
    pub up_released: Option<MainMenuShellChromeEntry>,
    pub up_pressed: Option<MainMenuShellChromeEntry>,
    pub down_released: Option<MainMenuShellChromeEntry>,
    pub down_pressed: Option<MainMenuShellChromeEntry>,
    pub grip_top: Option<MainMenuShellChromeEntry>,
    pub grip_mid: Option<MainMenuShellChromeEntry>,
    pub grip_bottom: Option<MainMenuShellChromeEntry>,
}

fn blend_black_rgb565(rgba: &[u8], alpha: u8) -> Vec<u8> {
    let weight = u32::from(255 - alpha);
    let keep = |unit: u8| (u32::from(unit) * weight / 256) as u8;
    rgba.as_chunks::<4>()
        .0
        .iter()
        .flat_map(|texel| {
            [
                keep(texel[0] >> 3) << 3,
                keep(texel[1] >> 2) << 2,
                keep(texel[2] >> 3) << 3,
                texel[3],
            ]
        })
        .collect()
}

fn blended_black(piece: &ChromePiece, label: String, alpha: u8) -> ChromePiece {
    ChromePiece {
        label,
        width: piece.width,
        height: piece.height,
        rgba: blend_black_rgb565(&piece.rgba, alpha),
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub struct TopPanelArt {
    pub sdtp: [Option<MainMenuShellChromeEntry>; 2],
    pub warning: [Option<MainMenuShellChromeEntry>; 6],
}

pub fn build_main_menu_shell_chrome_atlas(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    assets: &AssetManager,
) -> Result<MainMenuShellChromeAtlas> {
    let mut art = ChromeArt::new(assets, "main-menu shell");
    art.pieces = load_main_menu_button_frames(assets)?;

    if let Some(pal) = load_palette(assets, "SHELL.PAL").as_ref() {
        art.shp("SDTP.SHP", pal, 0..1, "sdtp.shp", Need::Optional);
        art.shp_run("SDTP.SHP", pal, "sdtp.shp:top", usize::MAX);
        art.shp_run("SDWRNTMP.SHP", pal, "sdwrntmp.shp:warning", usize::MAX);

        for name in [
            "SDBTM.SHP",
            "LWSCRNS.SHP",
            "LWSCRNL.SHP",
            "MNSCRNS.SHP",
            "MNSCRNL.SHP",
        ] {
            art.shp(name, pal, 0..1, &name.to_ascii_lowercase(), Need::Optional);
        }
        let darkened: Vec<ChromePiece> = art
            .pieces
            .iter()
            .filter_map(|piece| {
                let name = piece.label.strip_suffix("#0")?;
                let list = format!("{name}:list#0");
                matches!(name, "mnscrns.shp" | "mnscrnl.shp").then(|| blended_black(piece, list, 0))
            })
            .collect();
        for piece in darkened {
            art.push(piece);
        }
    } else {
        log::warn!("Missing SHELL.PAL; skipping main-menu right-panel chrome SHPs");
    }
    if let Some(pal) = load_palette(assets, "SHELL2.PAL").as_ref() {
        art.shp("SDBTNBKGD.SHP", pal, 0..1, "sdbtnbkgd.shp", Need::Optional);

        art.shp_run("SDWRNANM.SHP", pal, "sdwrnanm.shp:monitor", usize::MAX);
    } else {
        log::warn!("Missing SHELL2.PAL; skipping main-menu right-panel tile and monitor SHPs");
    }

    let (texture, labels) = art
        .pack(gpu, batch, ATLAS_NAME)
        .context("Could not pack the required game-menu artwork")?;
    log::info!("Main-menu shell chrome atlas loaded");
    let button_wave_frames = labels.frames("sdbtnanm.shp:wave");
    let first = |label: &str| labels.frame(label, 0);
    Ok(MainMenuShellChromeAtlas {
        texture,
        button_wave_frames,
        right_panel_top_sdtp: first("sdtp.shp"),
        top_panel: TopPanelArt {
            sdtp: labels.frames("sdtp.shp:top"),
            warning: labels.frames("sdwrntmp.shp:warning"),
        },
        right_panel_tile_sdbtnbkgd: first("sdbtnbkgd.shp"),
        right_panel_bottom_sdbtm: first("sdbtm.shp"),
        lower_side_640_lwscrns: first("lwscrns.shp"),
        lower_side_large_lwscrnl: first("lwscrnl.shp"),
        parent_background_640_mnscrns: first("mnscrns.shp"),
        parent_background_large_mnscrnl: first("mnscrnl.shp"),
        parent_background_640_mnscrns_list: first("mnscrns.shp:list"),
        parent_background_large_mnscrnl_list: first("mnscrnl.shp:list"),
        warning_monitor_frames: labels.run("sdwrnanm.shp:monitor"),
    })
}

fn load_main_menu_button_frames(assets: &AssetManager) -> Result<Vec<ChromePiece>> {
    let palette = read_main_menu_button_palette(assets)?;
    let shp = read_main_menu_button_shape(assets)?;
    render_main_menu_button_frames(&shp, &palette)
}

pub(crate) fn inspect_main_menu_button_art(assets: &AssetManager) -> Vec<String> {
    let palette = read_main_menu_button_palette(assets);
    let shp = read_main_menu_button_shape(assets);
    match (palette, shp) {
        (Ok(palette), Ok(shp)) => render_main_menu_button_frames(&shp, &palette)
            .err()
            .map(|error| format!("{error:#}"))
            .into_iter()
            .collect(),
        (palette, shp) => palette
            .err()
            .into_iter()
            .chain(shp.err())
            .map(|error| format!("{error:#}"))
            .collect(),
    }
}

fn read_main_menu_button_palette(assets: &AssetManager) -> Result<Palette> {

    read_palette(assets, "SDBTNANM.PAL").or_else(|primary| {
        read_palette(assets, "SHELL2.PAL").with_context(|| {
            format!("Game-menu button palette failed: {primary:#}; fallback also failed")
        })
    })
}

fn read_main_menu_button_shape(assets: &AssetManager) -> Result<ShpFile> {
    read_ui_shp(assets, "SDBTNANM.SHP", |shp| {
        anyhow::ensure!(
            shp.frames.len() >= 5,
            "SDBTNANM.SHP has {} frames; game-menu buttons require frames 2, 3 and 4",
            shp.frames.len()
        );
        Ok(shp)
    })
}

fn render_main_menu_button_frames(shp: &ShpFile, palette: &Palette) -> Result<Vec<ChromePiece>> {
    (0..shp.frames.len().min(SDBTNANM_WAVE_FRAMES))
        .map(|frame| shp_piece(shp, &format!("sdbtnanm.shp:wave#{frame}"), palette, frame))
        .collect()
}

pub struct CampaignShellArt {
    pub texture: BatchTexture,
    pub background: Option<MainMenuShellChromeEntry>,

    pub background_dark: Option<MainMenuShellChromeEntry>,

    pub emblems: [Vec<MainMenuShellChromeEntry>; 4],

    pub(crate) wide_background: Option<crate::render::movie_backdrop::MovieBackdrop>,

    pub slider_thumb: Option<MainMenuShellChromeEntry>,

    pub slider_frame: Option<MainMenuShellChromeEntry>,
}

pub fn campaign_art_names(small: bool) -> [&'static str; 3] {
    if small {
        ["FSASM.SHP", "FSSSM.SHP", "FSBKGDSM.SHP"]
    } else {
        ["FSALG.SHP", "FSSLG.SHP", "FSBKGDLG.SHP"]
    }
}

pub const CAMPAIGN_ART_PALETTES: [&str; 3] = ["FSALG.PAL", "FSSLG.PAL", "FSBKGDLG.PAL"];

pub struct AresEmblemArt<'a> {
    pub image: &'a str,
    pub palette: &'a str,
}

pub fn build_campaign_shell_art(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    assets: &AssetManager,
    small: bool,
    slider: (u32, u32),
    ares: Option<[Option<AresEmblemArt<'_>>; 4]>,
    wide: bool,
) -> Option<CampaignShellArt> {
    if let Some(emblems) = ares {
        let background_pal = load_palette(assets, CAMPAIGN_ART_PALETTES[2])?;
        let mut art = ChromeArt::new(assets, "campaign shell");

        for (slot, emblem) in emblems.iter().enumerate() {
            let Some(emblem) = emblem else {
                continue;
            };
            let own = (!emblem.palette.is_empty())
                .then(|| read_palette(assets, emblem.palette).ok())
                .flatten();
            if let Some(palette) = own.or_else(|| load_palette(assets, "SHELL.PAL")) {
                art.shp_run(emblem.image, &palette, &format!("emblem{slot}"), usize::MAX);
            }
        }
        let background = campaign_art_names(small)[2];
        return finish_campaign_shell_art(
            gpu,
            batch,
            assets,
            art,
            background,
            &background_pal,
            slider,
            wide,
        );
    }
    let [allied_pal, soviet_pal, background_pal] = if crate::util::ra2_launch::enabled() {

        let campaign = load_palette(assets, "FSSCRN.PAL");
        log::debug!(
            "RA2 campaign art: FSSCRN.PAL available={}",
            campaign.is_some()
        );
        [campaign.clone(), campaign.clone(), campaign]
    } else {
        CAMPAIGN_ART_PALETTES.map(|name| load_palette(assets, name))
    };
    let [allied, soviet, background] = campaign_art_names(small);
    let allied_pal = allied_pal?;
    let soviet_pal = soviet_pal?;
    let background_pal = background_pal?;
    let mut art = ChromeArt::new(assets, "campaign shell");
    art.shp_run(allied, &allied_pal, "emblem0", usize::MAX);
    art.shp_run(soviet, &soviet_pal, "emblem1", usize::MAX);

    if crate::util::ra2_launch::enabled() {
        let bootcamp_shape = if small { "FSBCSM.SHP" } else { "FSBCLG.SHP" };
        art.shp_run(bootcamp_shape, &allied_pal, "emblem2", usize::MAX);
    }
    finish_campaign_shell_art(
        gpu,
        batch,
        assets,
        art,
        background,
        &background_pal,
        slider,
        wide,
    )
}

#[allow(clippy::too_many_arguments)]
fn finish_campaign_shell_art(
    gpu: &GpuContext,
    batch: &BatchRenderer,
    assets: &AssetManager,
    mut art: ChromeArt<'_>,
    background: &str,
    background_pal: &Palette,
    slider: (u32, u32),
    wide: bool,
) -> Option<CampaignShellArt> {
    let mut wide_background = None;
    if let Some(piece) = shp_file_piece(assets, background, "background", background_pal, 0) {
        wide_background = wide.then(|| MovieBackdrop::still(gpu, batch, &piece));
        art.push(blended_black(&piece, "background:dark".into(), 0));
        art.push(piece);
    }
    art.pcx(["TRAKGRIP.PCX"], false, Need::Silent);
    let (width, height, rgba) =
        crate::render::skirmish_shell_chrome::trackbar_frame_rgba(slider.0, slider.1, 0);
    art.push(ChromePiece {
        label: "slider:frame".into(),
        width,
        height,
        rgba,
    });
    let (texture, labels) = art.pack(gpu, batch, ATLAS_NAME)?;
    Some(CampaignShellArt {
        texture,
        emblems: std::array::from_fn(|slot| labels.run(&format!("emblem{slot}"))),
        wide_background,
        background: labels.get("background"),
        background_dark: labels.get("background:dark"),
        slider_thumb: labels.get("trakgrip.pcx"),
        slider_frame: labels.get("slider:frame"),
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn mandatory_button_loader_preserves_failure_details_and_palette_fallback() {
        let root = std::env::temp_dir().join(format!("jim-menu-buttons-{}", std::process::id()));
        std::fs::create_dir(&root).unwrap();
        let load = || load_main_menu_button_frames(&AssetManager::from_loose_root_for_test(&root));
        let missing_palettes = format!("{:#}", load().err().expect("palettes are absent"));
        assert!(
            missing_palettes.contains("SDBTNANM.PAL"),
            "{missing_palettes}"
        );
        assert!(
            missing_palettes.contains("SHELL2.PAL"),
            "{missing_palettes}"
        );

        std::fs::write(root.join("SDBTNANM.PAL"), b"bad").unwrap();
        let corrupt_palette = format!("{:#}", load().err().expect("palette is malformed"));
        assert!(
            corrupt_palette.contains("SDBTNANM.PAL"),
            "{corrupt_palette}"
        );
        assert!(corrupt_palette.contains("768"), "{corrupt_palette}");

        std::fs::write(root.join("SHELL2.PAL"), [0u8; 768]).unwrap();
        let missing_shape = format!("{:#}", load().err().expect("button shape is absent"));
        assert!(missing_shape.contains("SDBTNANM.SHP"), "{missing_shape}");
        assert!(missing_shape.contains("missing"), "{missing_shape}");

        std::fs::write(root.join("SDBTNANM.SHP"), b"bad").unwrap();
        let corrupt_shape = format!("{:#}", load().err().expect("button shape is malformed"));
        assert!(corrupt_shape.contains("SDBTNANM.SHP"), "{corrupt_shape}");
        assert!(corrupt_shape.contains("3 bytes"), "{corrupt_shape}");

        let mut shp = vec![0u8; 8 + 4 * 24];
        shp[2..4].copy_from_slice(&1u16.to_le_bytes());
        shp[4..6].copy_from_slice(&1u16.to_le_bytes());
        shp[6..8].copy_from_slice(&4u16.to_le_bytes());
        std::fs::write(root.join("SDBTNANM.SHP"), &shp).unwrap();
        let short_shape = format!("{:#}", load().err().expect("pressed state is absent"));
        assert!(
            short_shape.contains("SDBTNANM.SHP has 4 frames"),
            "{short_shape}"
        );

        shp.resize(8 + 5 * 24, 0);
        shp[6..8].copy_from_slice(&5u16.to_le_bytes());
        std::fs::write(root.join("SDBTNANM.SHP"), &shp).unwrap();
        let frames = load().expect("five states and fallback palette are sufficient");
        assert_eq!(frames.len(), 5, "extra reveal frames remain optional");
        assert_eq!(frames[4].label, "sdbtnanm.shp:wave#4");
        std::fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn menu_buttons_try_a_compatible_mod_shape_before_stock() {
        use crate::assets::asset_manager::MediaArchiveMode;
        use crate::assets::asset_manager::test_support::{TestDirectory, audio_test_install};

        let shape = |count: u16| {
            let mut bytes = vec![0u8; 8 + usize::from(count) * 24];
            bytes[2..4].copy_from_slice(&1u16.to_le_bytes());
            bytes[4..6].copy_from_slice(&1u16.to_le_bytes());
            bytes[6..8].copy_from_slice(&count.to_le_bytes());
            bytes
        };
        let install = audio_test_install("shell-button-install");
        let mod_dir = TestDirectory::new("shell-button-mod");
        install.write_mix("langmd.mix", "SDBTNANM.SHP", &shape(5));
        mod_dir.write_mix("expandmd99.mix", "SDBTNANM.SHP", &shape(4));
        mod_dir.write_mix("expandmd98.mix", "SDBTNANM.SHP", &shape(6));
        std::fs::write(install.path().join("SDBTNANM.PAL"), [0u8; 768]).unwrap();
        let assets = AssetManager::with_mod(
            install.path(),
            Some(mod_dir.path()),
            MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();

        let frames = load_main_menu_button_frames(&assets).unwrap();
        assert_eq!(frames.len(), 6);
    }

    #[test]
    fn list_darkening_removes_one_rgb565_unit_and_saturates() {
        let texels = [
            8, 4, 8, 255,
            0, 0, 0, 255,
            255, 255, 255, 7,
            15, 7, 23, 255,
        ];
        let dark = blend_black_rgb565(&texels, 0);
        assert_eq!(&dark[0..4], &[0, 0, 0, 255]);
        assert_eq!(&dark[4..8], &[0, 0, 0, 255]);
        assert_eq!(&dark[8..12], &[240, 248, 240, 7]);
        assert_eq!(&dark[12..16], &[0, 0, 8, 255]);

        for (before, after) in texels
            .as_chunks::<4>()
            .0
            .iter()
            .zip(dark.as_chunks::<4>().0)
        {
            assert_eq!(after[0] >> 3, (before[0] >> 3).saturating_sub(1));
            assert_eq!(after[1] >> 2, (before[1] >> 2).saturating_sub(1));
            assert_eq!(after[2] >> 3, (before[2] >> 3).saturating_sub(1));
        }
    }
}
