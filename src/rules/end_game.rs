use std::collections::{BTreeMap, BTreeSet};

use crate::rules::ini_parser::{IniFile, IniSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EndGameKind {
    Victory,
    Defeat,
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EndGameDef {

    pub name: String,

    pub countries: Option<BTreeSet<String>>,

    pub victory_music: Option<String>,

    pub defeat_music: Option<String>,

    pub victory_art: Option<String>,
    pub victory_palette: Option<String>,

    pub defeat_art: Option<String>,
    pub defeat_palette: Option<String>,

    pub score_victory_music: Option<String>,

    pub score_defeat_music: Option<String>,

    pub score_victory_art: Option<String>,
    pub score_victory_palette: Option<String>,

    pub score_defeat_art: Option<String>,
    pub score_defeat_palette: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct EndGameArt {

    pub shape: String,

    pub palette: Option<String>,
}

impl EndGameDef {

    pub fn admits(&self, country: &str) -> bool {
        self.countries
            .as_ref()
            .is_none_or(|countries| countries.contains(&country.to_ascii_uppercase()))
    }

    pub fn banner_music(&self, kind: EndGameKind) -> Option<&str> {
        match kind {
            EndGameKind::Victory => self.victory_music.as_deref(),
            EndGameKind::Defeat => self.defeat_music.as_deref(),
        }
    }

    pub fn banner_art(&self, kind: EndGameKind) -> Option<EndGameArt> {
        let (shape, palette) = match kind {
            EndGameKind::Victory => (&self.victory_art, &self.victory_palette),
            EndGameKind::Defeat => (&self.defeat_art, &self.defeat_palette),
        };
        Some(EndGameArt {
            shape: shape.clone()?,
            palette: palette.clone(),
        })
    }

    pub fn score_music(&self, kind: EndGameKind) -> Option<&str> {
        match kind {
            EndGameKind::Victory => self.score_victory_music.as_deref(),
            EndGameKind::Defeat => self.score_defeat_music.as_deref(),
        }
    }

    pub fn score_art(&self, kind: EndGameKind) -> Option<EndGameArt> {
        let (shape, palette) = match kind {
            EndGameKind::Victory => (&self.score_victory_art, &self.score_victory_palette),
            EndGameKind::Defeat => (&self.score_defeat_art, &self.score_defeat_palette),
        };
        Some(EndGameArt {
            shape: shape.clone()?,
            palette: palette.clone(),
        })
    }

    pub fn covers(&self, kind: EndGameKind) -> bool {
        self.banner_music(kind).is_some()
            || self.banner_art(kind).is_some()
            || self.score_music(kind).is_some()
            || self.score_art(kind).is_some()
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct EndGameCatalog {
    definitions: Vec<EndGameDef>,
}

impl EndGameCatalog {

    pub fn is_empty(&self) -> bool {
        self.definitions.is_empty()
    }

    pub fn len(&self) -> usize {
        self.definitions.len()
    }

    pub fn for_country(&self, country: &str) -> Option<&EndGameDef> {
        self.definitions
            .iter()
            .find(|definition| definition.admits(country))
    }

    pub fn presentation(
        &self,
        country: &str,
        kind: EndGameKind,
    ) -> Option<EndGamePresentation<'_>> {
        let definition = self
            .definitions
            .iter()
            .find(|definition| definition.admits(country) && definition.covers(kind))?;
        Some(EndGamePresentation {
            def: definition,
            kind,
        })
    }

    fn push(&mut self, definition: EndGameDef) {
        self.definitions.push(definition);
    }
}

#[derive(Debug, Clone, Copy)]
pub struct EndGamePresentation<'a> {
    def: &'a EndGameDef,
    kind: EndGameKind,
}

impl EndGamePresentation<'_> {

    pub fn banner_music(&self) -> Option<&str> {
        self.def.banner_music(self.kind)
    }

    pub fn banner_art(&self) -> Option<EndGameArt> {
        self.def.banner_art(self.kind)
    }

    pub fn score_music(&self) -> Option<&str> {
        self.def.score_music(self.kind)
    }

    pub fn score_art(&self) -> Option<EndGameArt> {
        self.def.score_art(self.kind)
    }
}

pub(crate) fn parse_end_game_screens(ini: &IniFile, ids: &[String]) -> EndGameCatalog {
    let mut catalog = EndGameCatalog::default();
    for id in ids {
        let Some(section) = ini.section(id) else {
            log::warn!("[EndGameScreens] names {id}, but that section is missing");
            continue;
        };
        catalog.push(parse_end_game_def(id, section));
    }
    if !catalog.is_empty() {

        let mut seen: BTreeMap<String, &str> = BTreeMap::new();
        for definition in &catalog.definitions {
            for country in definition.countries.iter().flatten() {
                if let Some(first) = seen.insert(country.clone(), definition.name.as_str()) {
                    log::warn!(
                        "[EndGameScreens] {country} is listed by both {first} and {}; \
                         {first} wins",
                        definition.name
                    );
                }
            }
        }
        let bound = catalog
            .definitions
            .iter()
            .filter(|definition| definition.countries.is_some())
            .count();
        log::info!(
            "EndGameScreens: {} loaded ({bound} with Country=, {} any country)",
            catalog.len(),
            catalog.len().saturating_sub(bound)
        );
    }
    catalog
}

fn parse_end_game_def(id: &str, section: &IniSection) -> EndGameDef {
    let countries = section.read_name("Country", 1024).and_then(|list| {
        let mut keys = BTreeSet::new();
        for token in list.split([',', ' ']).filter(|token| !token.is_empty()) {
            if token == "*" || token.eq_ignore_ascii_case("all") {
                return None;
            }
            keys.insert(token.to_ascii_uppercase());
        }
        (!keys.is_empty()).then_some(keys)
    });
    let victory_art = section.read_name("VictoryArt", 260).map(str::to_owned);
    let defeat_art = section.read_name("DefeatArt", 260).map(str::to_owned);
    let score_victory_art = section.read_name("ScoreVictoryArt", 260).map(str::to_owned);
    let score_defeat_art = section.read_name("ScoreDefeatArt", 260).map(str::to_owned);

    for (name, art, palette) in [
        ("Victory", victory_art.as_deref(), "VictoryPalette"),
        ("Defeat", defeat_art.as_deref(), "DefeatPalette"),
        (
            "ScoreVictory",
            score_victory_art.as_deref(),
            "ScoreVictoryPalette",
        ),
        (
            "ScoreDefeat",
            score_defeat_art.as_deref(),
            "ScoreDefeatPalette",
        ),
    ] {
        if art.is_none() && section.read_name(palette, 260).is_some() {
            log::warn!("[{id}] {palette}= is ignored without {name}Art=");
        }
    }
    EndGameDef {
        name: id.to_owned(),
        countries,
        victory_music: read_music(section, id, "VictoryMusic", "VictoryTheme"),
        defeat_music: read_music(section, id, "DefeatMusic", "DefeatTheme"),
        victory_palette: section.read_name("VictoryPalette", 260).map(str::to_owned),
        defeat_palette: section.read_name("DefeatPalette", 260).map(str::to_owned),
        victory_art,
        defeat_art,
        score_victory_music: read_music(section, id, "ScoreVictoryMusic", "ScoreVictoryTheme"),
        score_defeat_music: read_music(section, id, "ScoreDefeatMusic", "ScoreDefeatTheme"),
        score_victory_palette: section
            .read_name("ScoreVictoryPalette", 260)
            .map(str::to_owned),
        score_defeat_palette: section
            .read_name("ScoreDefeatPalette", 260)
            .map(str::to_owned),
        score_victory_art,
        score_defeat_art,
    }
}

fn read_music(section: &IniSection, id: &str, key: &str, legacy: &str) -> Option<String> {
    if let Some(value) = section.read_name(key, 128) {
        return Some(value.to_owned());
    }
    let value = section.read_name(legacy, 128)?;
    log::warn!("[{id}] {legacy}= names music, not a picture; the key is now {key}=");
    Some(value.to_owned())
}

#[cfg(all(test, tests_rules_a_n))]
mod tests {
    use super::*;

    const RULES: &str = "\
[EndGameScreens]
0=AmericansEnd
1=AlliesEnd
2=EveryEnd

[AmericansEnd]
Country=Americans
VictoryMusic=US_WIN
VictoryArt=USWIN.SHP
VictoryPalette=USWIN.PAL

[AlliesEnd]
Country=British,French,Germans,Alliance
VictoryMusic=ALLY_WIN
DefeatMusic=ALLY_LOSE
DefeatArt=ALLYLOSE.SHP

[EveryEnd]
VictoryMusic=EVERY_WIN
";

    fn rules_catalog(text: &str) -> EndGameCatalog {
        let ini = IniFile::from_str(text);
        let ids = ini
            .section("EndGameScreens")
            .map(|section| {
                section
                    .registry_ids()
                    .into_iter()
                    .filter(|value| !value.is_empty())
                    .map(str::to_owned)
                    .collect::<Vec<_>>()
            })
            .unwrap_or_default();
        parse_end_game_screens(&ini, &ids)
    }

    #[test]
    fn the_first_matching_country_wins() {
        let catalog = rules_catalog(RULES);
        let victory = |country: &str| {
            catalog
                .presentation(country, EndGameKind::Victory)
                .and_then(|presentation| presentation.banner_music().map(str::to_owned))
        };
        assert_eq!(victory("Americans").as_deref(), Some("US_WIN"));
        assert_eq!(victory("British").as_deref(), Some("ALLY_WIN"));
        assert_eq!(victory("Russians").as_deref(), Some("EVERY_WIN"));
    }

    #[test]
    fn the_country_key_is_case_insensitive() {
        let catalog = rules_catalog(RULES);
        assert_eq!(
            catalog
                .presentation("AMERICANS", EndGameKind::Victory)
                .and_then(|presentation| presentation.banner_music().map(str::to_owned))
                .as_deref(),
            Some("US_WIN")
        );
    }

    #[test]
    fn an_outcome_a_narrow_entry_does_not_configure_falls_through() {
        let with_loss = RULES.replace(
            "VictoryMusic=EVERY_WIN",
            "VictoryMusic=EVERY_WIN\nDefeatMusic=EVERY_LOSE",
        );
        let catalog = rules_catalog(&with_loss);

        let defeat = catalog
            .presentation("Americans", EndGameKind::Defeat)
            .expect("the catch-all covers a loss");
        assert_eq!(defeat.banner_music(), Some("EVERY_LOSE"));
        assert!(defeat.banner_art().is_none());

        let allied = catalog
            .presentation("British", EndGameKind::Defeat)
            .expect("British has its own entry");
        assert_eq!(allied.banner_music(), Some("ALLY_LOSE"));
        assert_eq!(
            allied.banner_art(),
            Some(EndGameArt {
                shape: "ALLYLOSE.SHP".into(),
                palette: None,
            }),
            "a palette is optional: the side's own stays"
        );

        assert!(
            rules_catalog(RULES)
                .presentation("Americans", EndGameKind::Defeat)
                .is_none()
        );
    }

    #[test]
    fn an_absent_country_list_covers_every_country() {
        let catalog = rules_catalog(
            "\
[EndGameScreens]
0=All
[All]
VictoryMusic=WIN
",
        );
        assert_eq!(catalog.len(), 1);
        assert!(
            catalog
                .presentation("Arabians", EndGameKind::Victory)
                .is_some()
        );
        assert!(rules_catalog("").is_empty());
        assert!(
            rules_catalog("")
                .presentation("Americans", EndGameKind::Victory)
                .is_none(),
            "no catalog leaves the retail page alone"
        );
    }

    #[test]
    fn a_star_country_list_is_no_restriction() {
        let catalog = rules_catalog(
            "\
[EndGameScreens]
0=All
[All]
Country=*
VictoryMusic=WIN
",
        );
        assert!(catalog.for_country("anything").is_some());
    }

    #[test]
    fn the_old_theme_spelling_still_names_music() {
        let catalog = rules_catalog(
            "\
[EndGameScreens]
0=All
[All]
VictoryTheme=OLD_WIN
DefeatMusic=NEW_LOSE
DefeatTheme=OLD_LOSE
",
        );
        let victory = catalog
            .presentation("Americans", EndGameKind::Victory)
            .expect("the old key answers");
        assert_eq!(victory.banner_music(), Some("OLD_WIN"));
        let defeat = catalog
            .presentation("Americans", EndGameKind::Defeat)
            .expect("the new key answers");
        assert_eq!(
            defeat.banner_music(),
            Some("NEW_LOSE"),
            "DefeatMusic= outranks the old DefeatTheme= in the same section"
        );
    }

    #[test]
    fn the_score_page_does_not_borrow_the_banner_picture() {
        let catalog = rules_catalog(
            "\
[EndGameScreens]
0=All
[All]
VictoryMusic=BANNER_WIN
VictoryArt=ENDAWIN.SHP
VictoryPalette=ENDAWIN.PAL
",
        );
        let victory = catalog
            .presentation("Americans", EndGameKind::Victory)
            .expect("the banner half covers this country");
        assert_eq!(victory.banner_music(), Some("BANNER_WIN"));
        assert_eq!(
            victory.banner_art(),
            Some(EndGameArt {
                shape: "ENDAWIN.SHP".into(),
                palette: Some("ENDAWIN.PAL".into()),
            })
        );
        assert!(
            victory.score_music().is_none() && victory.score_art().is_none(),
            "an entry with only the banner half keeps the retail score page"
        );
    }

    #[test]
    fn a_section_may_name_a_banner_and_a_score_page_at_once() {
        let catalog = rules_catalog(
            "\
[EndGameScreens]
0=All
[All]
VictoryArt=ENDAWIN.SHP
VictoryMusic=BANNER_WIN
ScoreVictoryArt=SCOREWIN.SHP
ScoreVictoryPalette=SCOREWIN.PAL
ScoreVictoryMusic=SCORE_WIN
",
        );
        let victory = catalog
            .presentation("Americans", EndGameKind::Victory)
            .expect("both halves cover this country");
        assert_eq!(
            victory.banner_art().map(|art| art.shape),
            Some("ENDAWIN.SHP".into())
        );
        assert_eq!(
            victory.score_art(),
            Some(EndGameArt {
                shape: "SCOREWIN.SHP".into(),
                palette: Some("SCOREWIN.PAL".into()),
            })
        );
        assert_eq!(victory.banner_music(), Some("BANNER_WIN"));
        assert_eq!(victory.score_music(), Some("SCORE_WIN"));
    }

    #[test]
    fn the_score_theme_reads_its_own_keys_only() {
        let catalog = rules_catalog(
            "\
[EndGameScreens]
0=All
[All]
ScoreVictoryTheme=OLD_SCORE_WIN
",
        );
        let victory = catalog
            .presentation("Americans", EndGameKind::Victory)
            .expect("the old score spelling answers");
        assert_eq!(victory.score_music(), Some("OLD_SCORE_WIN"));
        assert!(
            victory.banner_music().is_none(),
            "the score theme is not the banner theme"
        );
    }
}
