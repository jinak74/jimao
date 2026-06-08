use std::collections::BTreeMap;

use crate::map::lighting::{PointLight, point_light_from_object};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::intern::StringInterner;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::scenario_session::{ScenarioLightingProfile, ScenarioLightingState};
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::psychic_dominator::PsychicDominatorState;
use crate::sim::world::Simulation;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum PaletteUpdate {
    Preserve,
    RestoreNormal,
    Normal([i32; 3]),
    Alternate([i32; 3]),
}

impl PaletteUpdate {
    pub fn from_scenario(state: &ScenarioLightingState) -> Self {
        state
            .alternate_rgb()
            .map_or(Self::RestoreNormal, Self::Alternate)
    }
}

#[derive(Debug, Clone)]
pub enum LightingEvent {

    RetainAnimIntensity {
        anim: u64,
        cell: Option<(u16, u16)>,
    },
    Building {
        id: u64,
        source: Option<PointLight>,
    },
    Radiation {
        center: (u16, u16),
        source: Option<PointLight>,
    },

    CellLevels {
        cells: Vec<((u16, u16), u8)>,
    },

    Global {
        state: ScenarioLightingState,
        cell_profile: ScenarioLightingProfile,
        palette: PaletteUpdate,
        constructor_rgb: Option<[i32; 3]>,
    },

    RelightProfile {
        cell_profile: ScenarioLightingProfile,
        constructor_rgb: Option<[i32; 3]>,
    },
}

#[derive(Debug, Clone, Default)]
pub struct LightingSources {
    buildings: BTreeMap<u64, PointLight>,
    pending: Vec<LightingEvent>,
}

impl LightingSources {

    pub fn buildings(&self) -> &BTreeMap<u64, PointLight> {
        &self.buildings
    }

    pub fn pending(&self) -> &[LightingEvent] {
        &self.pending
    }

    pub(crate) fn publish(&mut self, event: LightingEvent) {
        self.pending.push(event);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn publish_for_test(&mut self, event: LightingEvent) {
        self.publish(event);
    }

    pub fn discard_pending(&mut self) {
        self.pending.clear();
    }

    pub fn set_building_light_active(&mut self, id: u64, active: bool) {
        let Some(source) = self.buildings.get_mut(&id) else {
            return;
        };
        if source.active == active {
            return;
        }
        source.active = active;
        let source = source.clone();
        self.pending.push(LightingEvent::Building {
            id,
            source: Some(source),
        });
    }

    pub fn destroy_building_light(&mut self, id: u64) {
        if self.buildings.remove(&id).is_some() {
            self.pending
                .push(LightingEvent::Building { id, source: None });
        }
    }

    pub fn take_pending(&mut self) -> Vec<LightingEvent> {
        std::mem::take(&mut self.pending)
    }
}

pub(crate) fn publish_cell_lighting_levels(
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    cells: impl IntoIterator<Item = (u16, u16)>,
) {
    let Some(terrain) = resolved_terrain else {
        return;
    };
    let cells = cells
        .into_iter()
        .filter_map(|coord| {
            terrain
                .cell(coord.0, coord.1)
                .map(|cell| (coord, cell.level))
        })
        .collect();
    lighting_sources.publish(LightingEvent::CellLevels { cells });
}

impl Simulation {

    pub fn take_lighting_events(&mut self) -> Vec<LightingEvent> {
        self.lighting_sources.take_pending()
    }
}

pub(crate) fn retain_anim_cell_light(
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    anim: u64,
    cell: Option<(u16, u16)>,
) {
    lighting_sources.publish(LightingEvent::RetainAnimIntensity { anim, cell });
}

impl Simulation {
    #[cfg(any(test, feature = "test-support"))]
    pub fn rebuild_lighting_sources_for_test(&mut self, rules: &RuleSet) {
        rebuild_lighting_sources_for_test(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &mut self.lighting_sources,
            rules,
        )
    }
}

#[cfg(any(test, feature = "test-support"))]
pub fn rebuild_lighting_sources_for_test(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    rules: &RuleSet,
) {
    rebuild_lighting_sources_after_load(entities, interner, session, lighting_sources, rules);
}

pub(crate) fn rebuild_lighting_sources_after_load(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    rules: &RuleSet,
) {
    *lighting_sources = LightingSources::default();
    let uses_local_shroud = session.uses_local_player_shroud();
    let ids: Vec<_> = entities
        .values()
        .filter(|entity| {
            entity.lifecycle.object_alive()
                && !entity.lifecycle.in_limbo()
                && entity.lifecycle.cell_marked()
                && !entity.death.is_dying()
                && entity.health.current() > 0
                && (uses_local_shroud || entity.building_art.actually_placed())
        })
        .map(|entity| entity.stable_id())
        .collect();
    for id in ids {
        light_building(entities, interner, lighting_sources, id, rules);

        if entities
            .get(id)
            .is_some_and(|entity| !entity.building_art.stuff_enabled())
        {
            lighting_sources.set_building_light_active(id, false);
        }
    }
    lighting_sources.pending.clear();
}

pub(crate) fn light_building(
    entities: &EntityStore,
    interner: &StringInterner,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    id: u64,
    rules: &RuleSet,
) {
    if lighting_sources.buildings.contains_key(&id) {
        lighting_sources.set_building_light_active(id, true);
        return;
    }
    let Some(entity) = entities.get(id) else {
        return;
    };
    if entity.category() != crate::map::entities::EntityCategory::Structure {
        return;
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let light = object.building_light();
    let Some(source) = point_light_from_object(
        crate::sim::movement::ground_pose::object_center_xy(entity),
        light.visibility_leptons(),
        light.intensity_units(),
        light.tint_units(),
    ) else {
        return;
    };
    lighting_sources.buildings.insert(id, source.clone());
    lighting_sources.pending.push(LightingEvent::Building {
        id,
        source: Some(source),
    });
}

impl Simulation {

    pub fn publish_global_lighting(&mut self, palette: PaletteUpdate) {
        publish_global_lighting(
            &self.session,
            &mut self.lighting_sources,
            &self.lightning_storm,
            &self.psychic_dominator,
            palette,
        )
    }
}

pub fn publish_global_lighting(
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
    palette: PaletteUpdate,
) {
    let cell_profile = lighting_cell_profile(session, lightning_storm, psychic_dominator);
    let constructor_rgb = palette_constructor_rgb(session, lightning_storm, psychic_dominator);
    lighting_sources.pending.push(LightingEvent::Global {
        state: *session.lighting(),
        cell_profile,
        palette,
        constructor_rgb,
    });
}

impl Simulation {

    pub fn publish_relight_profile(&mut self) {
        publish_relight_profile(
            &self.session,
            &mut self.lighting_sources,
            &self.lightning_storm,
            &self.psychic_dominator,
        )
    }
}

pub fn publish_relight_profile(
    session: &ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) {
    let cell_profile = lighting_cell_profile(session, lightning_storm, psychic_dominator);
    let constructor_rgb = palette_constructor_rgb(session, lightning_storm, psychic_dominator);
    lighting_sources
        .pending
        .push(LightingEvent::RelightProfile {
            cell_profile,
            constructor_rgb,
        });
}

impl Simulation {

    pub fn palette_constructor_rgb(&self) -> Option<[i32; 3]> {
        palette_constructor_rgb(
            &self.session,
            &self.lightning_storm,
            &self.psychic_dominator,
        )
    }
}

pub fn palette_constructor_rgb(
    session: &ScenarioSession,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) -> Option<[i32; 3]> {
    let profile = if crate::sim::superweapon::lightning_storm::raging(lightning_storm) {
        ScenarioLightingProfile::Ion
    } else if session.lighting().nuke_flash_fading_in() || session.chrono_screen().active() {
        ScenarioLightingProfile::Nuke
    } else if crate::sim::superweapon::psychic_dominator::active(psychic_dominator) {
        ScenarioLightingProfile::Dominator
    } else {
        return None;
    };
    Some(session.lighting().profile(profile).alternate_rgb())
}

impl Simulation {

    pub fn lighting_cell_profile(&self) -> ScenarioLightingProfile {
        lighting_cell_profile(
            &self.session,
            &self.lightning_storm,
            &self.psychic_dominator,
        )
    }
}

pub fn lighting_cell_profile(
    session: &ScenarioSession,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) -> ScenarioLightingProfile {
    if crate::sim::superweapon::lightning_storm::raging(lightning_storm) {
        ScenarioLightingProfile::Ion
    } else if crate::sim::superweapon::psychic_dominator::active(psychic_dominator) {
        ScenarioLightingProfile::Dominator
    } else if session.lighting().nuke_flash_fading_in() {
        ScenarioLightingProfile::Nuke
    } else {
        ScenarioLightingProfile::Normal
    }
}

pub(crate) fn update_lighting(
    session: &mut ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) {
    let profile = if session.lighting().nuke_flash_fading_in() || session.chrono_screen().active() {
        ScenarioLightingProfile::Nuke
    } else if crate::sim::superweapon::lightning_storm::raging(lightning_storm) {
        ScenarioLightingProfile::Ion
    } else if crate::sim::superweapon::psychic_dominator::tints_scenario(psychic_dominator) {
        ScenarioLightingProfile::Dominator
    } else {
        ScenarioLightingProfile::Normal
    };

    let light = match profile {
        ScenarioLightingProfile::Ion => lightning_storm.ares_light(),
        ScenarioLightingProfile::Dominator => psychic_dominator.ares_light(),
        _ => None,
    };
    session.lighting_mut().select_ares(profile, light);
    publish_global_lighting(
        &*session,
        lighting_sources,
        lightning_storm,
        psychic_dominator,
        PaletteUpdate::from_scenario(&session.lighting()),
    );
}

pub(crate) fn reinitialize_lighting_after_user_load(
    session: &mut ScenarioSession,
    lighting_sources: &mut crate::sim::light_sources::LightingSources,
    lightning_storm: &LightningStorm,
    psychic_dominator: &PsychicDominatorState,
) {
    debug_assert!(lighting_sources.pending().is_empty());
    update_lighting(
        session,
        lighting_sources,
        lightning_storm,
        psychic_dominator,
    );
    lighting_sources.discard_pending();
}
