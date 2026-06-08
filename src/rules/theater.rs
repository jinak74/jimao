use crate::assets::asset_manager::AssetManager;
use crate::rules::object_image::ImageTheater;

pub const JIM_THEATER_KEYS: &[&str] = &["PictureFileName"];

pub(crate) struct TheaterDef {

    pub(crate) control_name: &'static str,

    radar_brightness: f32,

    pub(crate) extension: &'static str,

    pub(crate) iso_palette_name: &'static str,
    pub(crate) unit_palette_name: &'static str,
    pub(crate) theater_palette_name: &'static str,

    pub(crate) mix_archives: &'static [&'static str],
}

pub(crate) const THEATER_DEFS: &[(&str, TheaterDef)] = &[
    (
        "TEMPERATE",
        TheaterDef {
            control_name: "temperat",
            radar_brightness: 1.0,
            extension: "tem",
            iso_palette_name: "isotem.pal",
            unit_palette_name: "unittem.pal",
            theater_palette_name: "temperat.pal",
            mix_archives: &["temperat.mix", "tem.mix", "isotemmd.mix", "isotemp.mix"],
        },
    ),
    (
        "SNOW",
        TheaterDef {
            control_name: "snow",
            radar_brightness: 0.8,
            extension: "sno",
            iso_palette_name: "isosno.pal",
            unit_palette_name: "unitsno.pal",
            theater_palette_name: "snow.pal",
            mix_archives: &[
                "snowmd.mix",
                "snow.mix",
                "sno.mix",
                "isosnomd.mix",
                "isosnow.mix",
            ],
        },
    ),
    (
        "URBAN",
        TheaterDef {
            control_name: "urban",
            radar_brightness: 1.0,
            extension: "urb",
            iso_palette_name: "isourb.pal",
            unit_palette_name: "uniturb.pal",
            theater_palette_name: "urban.pal",
            mix_archives: &["urban.mix", "urb.mix", "isourbmd.mix", "isourb.mix"],
        },
    ),
    (
        "LUNAR",
        TheaterDef {
            control_name: "lunar",
            radar_brightness: 1.0,
            extension: "lun",
            iso_palette_name: "isolun.pal",
            unit_palette_name: "unitlun.pal",
            theater_palette_name: "lunar.pal",
            mix_archives: &["lunar.mix", "lun.mix", "isolunmd.mix", "isolun.mix"],
        },
    ),
    (
        "DESERT",
        TheaterDef {
            control_name: "desert",
            radar_brightness: 1.0,
            extension: "des",
            iso_palette_name: "isodes.pal",
            unit_palette_name: "unitdes.pal",
            theater_palette_name: "desert.pal",
            mix_archives: &["desert.mix", "des.mix", "isodesmd.mix", "isodes.mix"],
        },
    ),
    (
        "NEWURBAN",
        TheaterDef {
            control_name: "urbann",
            radar_brightness: 1.0,
            extension: "ubn",
            iso_palette_name: "isoubn.pal",
            unit_palette_name: "unitubn.pal",
            theater_palette_name: "urbann.pal",
            mix_archives: &["urbann.mix", "ubn.mix", "isoubnmd.mix", "isoubn.mix"],
        },
    ),
];

pub fn theater_extension(name: &str) -> Option<&'static str> {
    theater_def(name).map(|def| def.extension)
}

pub fn theater_names_and_extensions() -> impl Iterator<Item = (&'static str, &'static str)> {
    THEATER_DEFS
        .iter()
        .map(|(name, def)| (*name, def.extension))
}

pub fn theater_radar_brightness(name: &str) -> f32 {
    theater_def(name).map_or(1.0, |def| def.radar_brightness)
}

pub(crate) fn theater_def(name: &str) -> Option<&'static TheaterDef> {
    let theater = ImageTheater::from_name(name);
    THEATER_DEFS
        .iter()
        .find(|(identifier, _)| ImageTheater::from_name(identifier) == theater)
        .map(|(_, def)| def)
}

pub(crate) fn theater_ini_name(asset_manager: &AssetManager, control_name: &str) -> String {
    let selected = asset_manager.ini_roots().theater_ini(control_name);
    if asset_manager.installed_file(&selected).is_some() {
        return selected;
    }
    crate::util::ini_roots::IniRoots::default().theater_ini(control_name)
}

pub fn theater_ini_names(asset_manager: &AssetManager) -> Vec<String> {
    THEATER_DEFS
        .iter()
        .map(|(_, def)| theater_ini_name(asset_manager, def.control_name))
        .collect()
}
