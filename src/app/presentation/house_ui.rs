use crate::app::frontend::state::FrontendState;
use crate::app::match_runtime::state::MatchState;
use crate::app::process_assets::ProcessAssets;
use crate::assets::csf_file::CsfFile;
use crate::map::houses::HouseColorMap;
use crate::rules::color_scheme::ColorSchemeEntry;
use crate::sim::intern::InternedId;
use crate::sim::world::Simulation;

pub(crate) struct HouseUiSources<'a> {

    pub csf: Option<&'a crate::assets::csf_file::CsfFile>,

    pub computer: &'a str,
    pub schemes: &'a [ColorSchemeEntry],
    pub colors: &'a HouseColorMap,
}

impl<'a> HouseUiSources<'a> {

    pub(crate) fn from_state(
        frontend: &'a FrontendState,
        match_state: &'a MatchState,
        csf: &'a Option<CsfFile>,
        computer: &'a str,
    ) -> Self {
        Self {
            csf: csf.as_ref(),
            computer,
            schemes: crate::app::state::active_rules(frontend, match_state)
                .map_or(&[][..], |rules| rules.color_schemes.as_slice()),
            colors: &match_state.match_presentation.house_color_map,
        }
    }

    pub(crate) fn ui_name(
        &self,
        sim: &Simulation,
        owner: InternedId,
        country: Option<InternedId>,
        country_name: impl Fn(InternedId) -> Option<String>,
    ) -> String {
        use crate::sim::house_state::HouseUiName;
        let type_name = || {
            country
                .and_then(&country_name)
                .unwrap_or_else(|| sim.interner().resolve(owner).to_string())
        };
        match sim.houses().get(&owner).map(|house| house.ui_name()) {
            Some(HouseUiName::Handle(handle)) => handle.clone(),
            Some(HouseUiName::Computer) => self.computer.to_string(),

            Some(HouseUiName::Csf(key)) => HouseUiName::bounded(
                &self
                    .csf
                    .map_or_else(|| key.clone(), |csf| csf.text(key).into_owned()),
            ),
            Some(HouseUiName::TypeName) | None => type_name(),
        }
    }

    pub(crate) fn text_rgb(&self, sim: &Simulation, owner: InternedId) -> [u8; 3] {
        let color = self
            .colors
            .get(sim.interner().resolve(owner))
            .copied()
            .unwrap_or(crate::rules::house_colors::NO_REMAP);
        crate::rules::house_colors::house_text_rgb(self.schemes, color)
    }

    pub(crate) fn named_scheme_rgb(&self, name: &str) -> Option<[u8; 3]> {
        let entry = crate::rules::color_scheme::scheme_entry_by_name(self.schemes, name)?;
        Some(crate::rules::house_colors::house_text_rgb(
            self.schemes,
            crate::rules::house_colors::HouseColorIndex(u8::try_from(entry).ok()?),
        ))
    }
}

pub(crate) fn house_ui_name(
    frontend: &FrontendState,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    owner: InternedId,
) -> Option<String> {
    let sim = &match_state.sim_runtime.presentation()?.simulation;
    let country = sim.houses().get(&owner)?.country();
    let computer = process_assets.csf_text("TXT_COMPUTER");
    Some(
        HouseUiSources::from_state(frontend, match_state, &process_assets.csf, &computer).ui_name(
            sim,
            owner,
            country,
            |country| {
                country_display_name(frontend, match_state, &process_assets.csf, sim, country)
            },
        ),
    )
}

pub(crate) fn country_display_name(
    frontend: &FrontendState,
    match_state: &MatchState,
    csf: &Option<CsfFile>,
    sim: &Simulation,
    country: InternedId,
) -> Option<String> {
    let country = sim.interner().resolve(country);
    let (ui_key, plain) = crate::app::state::active_rules(frontend, match_state)
        .map(|rules| rules.country_display_name_sources(country))
        .unwrap_or((None, None));
    let localized = ui_key
        .zip(csf.as_ref())
        .map(|(key, csf)| csf.text(key).into_owned())
        .filter(|text| Some(text.as_str()) != ui_key);
    localized.or_else(|| plain.map(str::to_string))
}
