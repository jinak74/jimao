#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ProductionBinding {
    pub palette: &'static str,

    pub rule: &'static str,

    pub site: &'static str,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum AssetMatch {

    Name(&'static str),

    Ext(&'static str),

    Any,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum ArchiveMatch {

    Leaf(&'static str),

    Any,
}

impl AssetMatch {

    fn score(self, name: &str, ext: &str) -> Option<u8> {
        match self {
            Self::Name(want) => (want == name).then_some(2),
            Self::Ext(want) => (!ext.is_empty() && want == ext).then_some(1),
            Self::Any => Some(0),
        }
    }
}

impl ArchiveMatch {
    fn score(self, leaf: &str) -> Option<u8> {
        match self {
            Self::Leaf(want) => (want == leaf).then_some(1),
            Self::Any => Some(0),
        }
    }
}

struct Rule {
    asset: AssetMatch,
    archive: ArchiveMatch,
    binding: ProductionBinding,
}

macro_rules! production_bindings {
    ($(
        $asset:expr, $archive:expr => $palette:expr, $rule:expr, $site:expr;
    )*) => {
        const RULES: &[Rule] = &[$(
            Rule {
                asset: $asset,
                archive: $archive,
                binding: ProductionBinding {
                    palette: $palette,
                    rule: $rule,
                    site: $site,
                },
            },
        )*];

        pub const BINDINGS: &[ProductionBinding] = &[$(
            ProductionBinding {
                palette: $palette,
                rule: $rule,
                site: $site,
            },
        )*];
    };
}

use ArchiveMatch::{Any as AnyArchive, Leaf};
use AssetMatch::{Any as AnyAsset, Ext, Name};

production_bindings! {

    Name("radar.shp"), Leaf("sidec01")
        => "sidebar.pal",
           "Allied sidebar radar art from sidec01.mix",
           "render/sidebar_chrome.rs:296";
    Name("radar.shp"), Leaf("sidec02")
        => "sidebar.pal",
           "Soviet sidebar radar art from sidec02.mix",
           "render/sidebar_chrome.rs:306";
    Name("radary.shp"), Leaf("sidec02md")
        => "radaryuri.pal",
           "Yuri sidebar radar art from sidec02md.mix",
           "render/sidebar_chrome.rs:316";

    Name("bkgdlg.shp"), AnyArchive
        => "sidebar.pal",
           "Allied/Soviet large sidebar background",
           "render/sidebar_chrome.rs:602";
    Name("bkgdmd.shp"), AnyArchive
        => "sidebar.pal",
           "Allied/Soviet medium sidebar background",
           "render/sidebar_chrome.rs:603";
    Name("bkgdsm.shp"), AnyArchive
        => "sidebar.pal",
           "Allied/Soviet small sidebar background",
           "render/sidebar_chrome.rs:604";
    Name("bkgdlgy.shp"), AnyArchive
        => "radaryuri.pal",
           "Yuri large sidebar background",
           "render/sidebar_chrome.rs:318";
    Name("bkgdmdy.shp"), AnyArchive
        => "radaryuri.pal",
           "Yuri medium sidebar background",
           "render/sidebar_chrome.rs:318";
    Name("bkgdsmy.shp"), AnyArchive
        => "radaryuri.pal",
           "Yuri small sidebar background",
           "render/sidebar_chrome.rs:318";

    Name("tabs.shp"), Leaf("sidec01")
        => "sidebar.pal",
           "Allied sidebar tab strip, theme palette",
           "render/sidebar_chrome.rs:526";
    Name("tabs.shp"), Leaf("sidec02")
        => "sidebar.pal",
           "Soviet sidebar tab strip, theme palette",
           "render/sidebar_chrome.rs:526";
    Name("tabs.shp"), Leaf("sidec02md")
        => "radaryuri.pal",
           "Yuri sidebar tab strip, theme palette",
           "render/sidebar_chrome.rs:526";
    Name("power.shp"), Leaf("sidec01")
        => "sidebar.pal",
           "Allied power bar frame, theme palette",
           "render/sidebar_chrome.rs:587";
    Name("power.shp"), Leaf("sidec02")
        => "sidebar.pal",
           "Soviet power bar frame, theme palette",
           "render/sidebar_chrome.rs:587";
    Name("power.shp"), Leaf("sidec02md")
        => "radaryuri.pal",
           "Yuri power bar frame, theme palette",
           "render/sidebar_chrome.rs:587";

    Name("side1.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar body panel, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:521";
    Name("side2.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar body panel, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:522";
    Name("side3.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar body panel, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:523";
    Name("tab00.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar tab button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:536";
    Name("tab01.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar tab button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:536";
    Name("tab02.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar tab button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:536";
    Name("tab03.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar tab button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:536";
    Name("repair.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar repair button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:552";
    Name("sell.shp"), AnyArchive
        => "sidebar.pal",
           "Sidebar sell button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:561";
    Name("r-up.shp"), AnyArchive
        => "sidebar.pal",
           "Build strip scroll-up button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:577";
    Name("r-dn.shp"), AnyArchive
        => "sidebar.pal",
           "Build strip scroll-down button, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:579";
    Name("powerp.shp"), AnyArchive
        => "sidebar.pal",
           "Power bar meter strip, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:592";
    Name("gclock2.shp"), AnyArchive
        => "sidebar.pal",
           "Production progress clock, generic SIDEBAR.PAL",
           "render/sidebar_chrome.rs:641";

    AnyAsset, Leaf("sidec01")
        => "sidebar.pal",
           "Any remaining Allied sidebar piece, theme palette",
           "render/sidebar_chrome.rs:631";
    AnyAsset, Leaf("sidec02")
        => "sidebar.pal",
           "Any remaining Soviet sidebar piece, theme palette",
           "render/sidebar_chrome.rs:631";
    AnyAsset, Leaf("sidec02md")
        => "radaryuri.pal",
           "Any remaining Yuri sidebar piece, theme palette",
           "render/sidebar_chrome.rs:631";

    AnyAsset, Leaf("cameo")
        => "cameo.pal",
           "Sidebar cameo art from cameo.mix",
           "app_init.rs:1259";
    AnyAsset, Leaf("cameomd")
        => "cameo.pal",
           "Sidebar cameo art from cameomd.mix",
           "app_init.rs:1259";

    Name("mouse.sha"), AnyArchive
        => "mousepal.pal",
           "Software cursor sprite sheet",
           "render/cursor_atlas.rs:350";

    Name("oregath.shp"), AnyArchive
        => "anim.pal",
           "Harvest overlay animation, effect palette",
           "render/sprite_atlas.rs:1343";

    Name("pips.shp"), AnyArchive
        => "palette.pal",
           "Health and occupant pips",
           "render/selection_overlay.rs:701";
    Name("pips2.shp"), AnyArchive
        => "palette.pal",
           "Tiberium cargo pips",
           "render/selection_overlay.rs:999";
    Name("pipbrd.shp"), AnyArchive
        => "palette.pal",
           "Health bar backing plate",
           "render/selection_overlay.rs:1095";

    Name("glssmd.shp"), AnyArchive
        => "glsmd.pal",
           "Startup splash, 640-wide client",
           "app/frontend/startup_splash.rs:219";
    Name("glslmd.shp"), AnyArchive
        => "glsmd.pal",
           "Startup splash, wider than 640",
           "app/frontend/startup_splash.rs:219";

    Name("sdtp.shp"), AnyArchive
        => "shell.pal",
           "Shell right-panel top cap",
           "render/main_menu_shell_chrome.rs:95";
    Name("sdbtm.shp"), AnyArchive
        => "shell.pal",
           "Shell right-panel bottom cap",
           "render/main_menu_shell_chrome.rs:96";
    Name("lwscrns.shp"), AnyArchive
        => "shell.pal",
           "Shell lower-side chrome, 640-wide",
           "render/main_menu_shell_chrome.rs:97";
    Name("lwscrnl.shp"), AnyArchive
        => "shell.pal",
           "Shell lower-side chrome, wide",
           "render/main_menu_shell_chrome.rs:98";
    Name("mnscrnl.shp"), AnyArchive
        => "shell.pal",
           "Shell parent background, wide",
           "render/main_menu_shell_chrome.rs:102";
    Name("sdmpbtn.shp"), AnyArchive
        => "shell.pal",
           "Skirmish shell multiplayer button",
           "render/skirmish_shell_chrome.rs:327";
    Name("startbut.shp"), AnyArchive
        => "shell.pal",
           "Skirmish start marker",
           "render/skirmish_shell_chrome.rs:390";
    Name("sdbtnbkgd.shp"), AnyArchive
        => "shell2.pal",
           "Shell right-panel tile",
           "render/main_menu_shell_chrome.rs:107";
    Name("sdbtnanm.shp"), AnyArchive
        => "sdbtnanm.pal",
           "Shell owner-draw button animation",
           "render/main_menu_shell_chrome.rs:76";
    Name("sidebttn.shp"), AnyArchive
        => "sidebar.pal",
           "In-game Options dialog buttons",
           "render/skirmish_shell_chrome.rs:273";
    Name("mnbttn.shp"), AnyArchive
        => "mainbttn.pal",
           "Validation modal button",
           "render/skirmish_shell_chrome.rs:293";
    Name("pudlgbgn.shp"), AnyArchive
        => "dialogn.pal",
           "Validation modal background",
           "render/skirmish_shell_chrome.rs:314";
    Name("mnscrnlcustomizebattle.shp"), AnyArchive
        => "mnscrnlcustomizebattle.pal",
           "Choose Map modal background",
           "render/skirmish_shell_chrome.rs:375";

    Name("progbarm.shp"), AnyArchive
        => "mpls.pal",
           "Loading screen progress bar",
           "render/loading_screen_chrome.rs:296";
    Name("ls640yuri.shp"), AnyArchive
        => "mpyls.pal",
           "Loading background, Yuri, 640-wide",
           "render/loading_screen_chrome.rs:156";
    Name("ls800yuri.shp"), AnyArchive
        => "mpyls.pal",
           "Loading background, Yuri, 800-wide",
           "render/loading_screen_chrome.rs:156";
    Name("ls640obs.shp"), AnyArchive
        => "mplsobs.pal",
           "Loading background, Observer, 640-wide",
           "render/loading_screen_chrome.rs:157";
    Name("ls800obs.shp"), AnyArchive
        => "mplsobs.pal",
           "Loading background, Observer, 800-wide",
           "render/loading_screen_chrome.rs:157";
    Name("ls640ustates.shp"), AnyArchive
        => "mplsu.pal",
           "Loading background, Americans, 640-wide",
           "render/loading_screen_chrome.rs:158";
    Name("ls800ustates.shp"), AnyArchive
        => "mplsu.pal",
           "Loading background, Americans, 800-wide",
           "render/loading_screen_chrome.rs:158";
    Name("ls640russia.shp"), AnyArchive
        => "mplsr.pal",
           "Loading background, Russians, 640-wide",
           "render/loading_screen_chrome.rs:159";
    Name("ls800russia.shp"), AnyArchive
        => "mplsr.pal",
           "Loading background, Russians, 800-wide",
           "render/loading_screen_chrome.rs:159";
    Name("ls640libya.shp"), AnyArchive
        => "mplsl.pal",
           "Loading background, Africans, 640-wide",
           "render/loading_screen_chrome.rs:160";
    Name("ls800libya.shp"), AnyArchive
        => "mplsl.pal",
           "Loading background, Africans, 800-wide",
           "render/loading_screen_chrome.rs:160";
    Name("ls640korea.shp"), AnyArchive
        => "mplsk.pal",
           "Loading background, Alliance, 640-wide",
           "render/loading_screen_chrome.rs:161";
    Name("ls800korea.shp"), AnyArchive
        => "mplsk.pal",
           "Loading background, Alliance, 800-wide",
           "render/loading_screen_chrome.rs:161";
    Name("ls640iraq.shp"), AnyArchive
        => "mplsi.pal",
           "Loading background, Arabs, 640-wide",
           "render/loading_screen_chrome.rs:162";
    Name("ls800iraq.shp"), AnyArchive
        => "mplsi.pal",
           "Loading background, Arabs, 800-wide",
           "render/loading_screen_chrome.rs:162";
    Name("ls640germany.shp"), AnyArchive
        => "mplsg.pal",
           "Loading background, Germans, 640-wide",
           "render/loading_screen_chrome.rs:163";
    Name("ls800germany.shp"), AnyArchive
        => "mplsg.pal",
           "Loading background, Germans, 800-wide",
           "render/loading_screen_chrome.rs:163";
    Name("ls640france.shp"), AnyArchive
        => "mplsf.pal",
           "Loading background, French, 640-wide",
           "render/loading_screen_chrome.rs:164";
    Name("ls800france.shp"), AnyArchive
        => "mplsf.pal",
           "Loading background, French, 800-wide",
           "render/loading_screen_chrome.rs:164";
    Name("ls640cuba.shp"), AnyArchive
        => "mplsc.pal",
           "Loading background, Confederation, 640-wide",
           "render/loading_screen_chrome.rs:165";
    Name("ls800cuba.shp"), AnyArchive
        => "mplsc.pal",
           "Loading background, Confederation, 800-wide",
           "render/loading_screen_chrome.rs:165";
    Name("ls640ukingdom.shp"), AnyArchive
        => "mplsuk.pal",
           "Loading background, British, 640-wide",
           "render/loading_screen_chrome.rs:166";
    Name("ls800ukingdom.shp"), AnyArchive
        => "mplsuk.pal",
           "Loading background, British, 800-wide",
           "render/loading_screen_chrome.rs:166";

    Ext("tem"), AnyArchive
        => "isotem.pal",
           "Temperate terrain tiles",
           "map/theater.rs:78";
    Ext("sno"), AnyArchive
        => "isosno.pal",
           "Snow terrain tiles",
           "map/theater.rs:89";
    Ext("urb"), AnyArchive
        => "isourb.pal",
           "Urban terrain tiles",
           "map/theater.rs:106";
    Ext("lun"), AnyArchive
        => "isolun.pal",
           "Lunar terrain tiles",
           "map/theater.rs:117";
    Ext("des"), AnyArchive
        => "isodes.pal",
           "Desert terrain tiles",
           "map/theater.rs:128";
    Ext("ubn"), AnyArchive
        => "isoubn.pal",
           "New Urban terrain tiles",
           "map/theater.rs:139";
}

pub fn binding_for(asset_name: &str, source_archive: &str) -> Option<&'static ProductionBinding> {
    let name = asset_name.trim().to_ascii_lowercase();
    if name.is_empty() {
        return None;
    }
    let ext = name.rsplit_once('.').map(|(_, ext)| ext).unwrap_or("");
    let archive_lower = source_archive.to_ascii_lowercase();
    let leaf = super::palette::archive_basename(&archive_lower);

    let mut best: Option<(u8, &'static Rule)> = None;
    for rule in RULES {
        let Some(asset_score) = rule.asset.score(&name, ext) else {
            continue;
        };
        let Some(archive_score) = rule.archive.score(leaf) else {
            continue;
        };
        let score = asset_score * 2 + archive_score;
        if best.is_none_or(|(best_score, _)| score > best_score) {
            best = Some((score, rule));
        }
    }
    best.map(|(_, rule)| &rule.binding)
}

#[cfg(all(test, tests_asset_tools))]
mod tests {
    use super::*;

    fn palette_for(asset: &str, archive: &str) -> Option<&'static str> {
        binding_for(asset, archive).map(|binding| binding.palette)
    }

    #[test]
    fn leaf_reduction_is_applied_before_matching() {

        assert_eq!(
            palette_for("radary.shp", "ra2md.mix -> sidec02md.mix"),
            Some("radaryuri.pal")
        );
        assert_eq!(
            palette_for("radary.shp", "SIDEC02MD.MIX"),
            Some("radaryuri.pal")
        );
    }

    #[test]
    fn exact_name_and_archive_beats_archive_wide_rule() {

        assert_eq!(
            palette_for("tabs.shp", "sidec02md.mix"),
            Some("radaryuri.pal")
        );
        assert_eq!(palette_for("tabs.shp", "sidec01.mix"), Some("sidebar.pal"));
    }

    #[test]
    fn name_in_any_archive_beats_archive_wide_rule() {

        assert_eq!(
            palette_for("gclock2.shp", "sidec02md.mix"),
            Some("sidebar.pal")
        );
        assert_eq!(
            palette_for("side1.shp", "sidec02md.mix"),
            Some("sidebar.pal")
        );
    }

    #[test]
    fn archive_wide_rule_catches_unnamed_pieces() {
        assert_eq!(
            palette_for("someunknownpiece.shp", "sidec02md.mix"),
            Some("radaryuri.pal")
        );
        assert_eq!(
            palette_for("someunknownpiece.shp", "sidec01.mix"),
            Some("sidebar.pal")
        );
    }

    #[test]
    fn extension_rule_claims_theater_tiles() {
        assert_eq!(
            palette_for("clat01.tem", "isotemmd.mix"),
            Some("isotem.pal")
        );
        assert_eq!(
            palette_for("clat01.sno", "isosnomd.mix"),
            Some("isosno.pal")
        );
        assert_eq!(
            palette_for("clat01.ubn", "isoubnmd.mix"),
            Some("isoubn.pal")
        );
    }

    #[test]
    fn unclaimed_assets_return_none() {

        assert_eq!(palette_for("harv.shp", "conquer.mix"), None);
        assert_eq!(palette_for("gi.shp", "ra2md.mix -> conqmd.mix"), None);

        assert_eq!(palette_for("mmpb.shp", "ra2md.mix"), None);
        assert_eq!(palette_for("mnscrns.shp", "ra2md.mix"), None);

        assert_eq!(palette_for("", "sidec01.mix"), None);
        assert_eq!(palette_for("   ", "sidec01.mix"), None);
    }

    #[test]
    fn every_binding_cites_a_code_line() {
        for binding in BINDINGS {
            let (path, line) = binding
                .site
                .rsplit_once(':')
                .unwrap_or_else(|| panic!("site {:?} has no ':line' suffix", binding.site));
            assert!(
                path.ends_with(".rs"),
                "site {:?} does not name a Rust file",
                binding.site
            );
            assert!(
                !line.is_empty() && line.chars().all(|c| c.is_ascii_digit()),
                "site {:?} does not end in a line number",
                binding.site
            );
            assert!(
                !binding.rule.is_empty(),
                "binding for {} has no rule text",
                binding.palette
            );
        }
    }

    #[test]
    fn palette_names_are_lowercase_pal_files() {
        for binding in BINDINGS {
            assert!(
                binding.palette.ends_with(".pal"),
                "binding {} names {:?}, which is not a .pal",
                binding.site,
                binding.palette
            );
            assert_eq!(
                binding.palette,
                binding.palette.to_ascii_lowercase(),
                "palette names are stored lowercase for lookup"
            );
        }
    }

    #[test]
    fn public_table_and_matcher_table_agree() {
        assert_eq!(BINDINGS.len(), RULES.len());
        for (binding, rule) in BINDINGS.iter().zip(RULES) {
            assert_eq!(*binding, rule.binding);
        }
    }
}
