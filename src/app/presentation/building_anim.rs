use crate::app::frontend::state::FrontendState;
use crate::app::input::commands::preferred_local_owner_name;
use crate::app::match_runtime::state::MatchState;
use crate::app::persistence::PersistenceState;
use crate::app::presentation::state::MatchPresentationState;
use crate::app::process_assets::ProcessAssets;
use crate::app::renderer_state::RendererState;
use crate::app::state::PlatformState;
use crate::audio::sfx::SfxPlayer;
use crate::sim::production;
use crate::ui::game_screen::GameScreen;

pub(crate) fn sound_listener(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    persistence: &PersistenceState,
) -> crate::audio::sfx::SpatialListener {
    let (tactical_width, tactical_height) = crate::app::input::camera::tactical_viewport_size(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );

    let origin = crate::app::input::camera::tactical_origin_world(
        platform,
        renderer,
        screen,
        match_state,
        persistence,
    );
    crate::audio::sfx::SpatialListener {
        tactical_width: tactical_width as i32,
        tactical_height: tactical_height as i32,
        origin_x: match_state.input.camera_x + origin.0,
        origin_y: match_state.input.camera_y + origin.1,
        zoom: match_state.input.zoom_level,
    }
}

pub(crate) fn refresh_coordinate_sound_gains(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    let listener = sound_listener(platform, renderer, screen, match_state, persistence);
    let sim = match_state
        .sim_runtime
        .presentation()
        .map(|runtime| runtime.simulation.client_world());
    let local_owner = preferred_local_owner_name(match_state);
    let Some(catalog) = process_assets.audio_catalog() else {
        return;
    };
    let spatial =
        SoundSpatialContext::new(catalog.sounds(), &listener, sim, local_owner.as_deref());
    if let Some(sfx) = sfx_player.as_mut() {
        sfx.refresh_coordinate_sound_gains(|key, source| spatial.gain_for(key, Some(source)));
    }
}

fn shroud_cell_silences(
    fog: &crate::sim::vision::FogState,
    owner: crate::sim::intern::InternedId,
    rx: u16,
    ry: u16,
) -> bool {
    (rx, ry) == (0, 0) || !fog.has_ground_bits(owner, rx, ry)
}

pub(crate) struct SoundPlaybackInputs<'a> {
    pub(crate) assets: &'a crate::assets::asset_manager::AssetManager,
    pub(crate) catalog: &'a crate::app::process_assets::ProcessAudioCatalog,
    pub(crate) listener: crate::audio::sfx::SpatialListener,
}

struct SoundSpatialContext<'a> {
    registry: &'a crate::rules::sound_ini::SoundRegistry,
    listener: &'a crate::audio::sfx::SpatialListener,
    sim: Option<crate::sim::world::ClientWorld<'a>>,
    local_owner_id: Option<crate::sim::intern::InternedId>,
}

impl<'a> SoundSpatialContext<'a> {
    fn new(
        registry: &'a crate::rules::sound_ini::SoundRegistry,
        listener: &'a crate::audio::sfx::SpatialListener,
        sim: Option<crate::sim::world::ClientWorld<'a>>,
        local_owner: Option<&str>,
    ) -> Self {
        Self {
            registry,
            listener,
            sim,
            local_owner_id: local_owner
                .and_then(|name| sim.and_then(|sim| sim.interner().get(name))),
        }
    }

    fn shrouded(&self, rx: u16, ry: u16) -> bool {
        match (self.sim, self.local_owner_id) {
            (Some(sim), Some(owner)) => shroud_cell_silences(sim.fog(), owner, rx, ry),
            _ => false,
        }
    }

    fn gain_for(
        &self,
        sound_id: &str,
        source: Option<crate::audio::events::SoundSource>,
    ) -> Option<crate::audio::sfx::SpatialGain> {
        use crate::audio::sfx::{SpatialGain, SpatialSource, spatial_gain};

        let Some(source) = source else {
            return Some(SpatialGain::CENTRED_FULL);
        };
        let facts = self.registry.get(sound_id).map_or_else(
            || SpatialSource::from_registry_defaults(self.registry),
            SpatialSource::from_entry,
        );
        let (rx, ry) = source.cell();
        spatial_gain(
            facts,
            source.screen_x,
            source.screen_y,
            self.listener,
            self.shrouded(rx, ry),
        )
    }
}

impl SoundPlaybackInputs<'_> {
    fn spatial_context<'s>(
        &'s self,
        sim: Option<crate::sim::world::ClientWorld<'s>>,
        local_owner: Option<&str>,
    ) -> SoundSpatialContext<'s> {
        SoundSpatialContext::new(self.catalog.sounds(), &self.listener, sim, local_owner)
    }

    pub(crate) fn update_looping_sound(
        &self,
        sfx: &mut crate::audio::sfx::SfxPlayer,
        sim: crate::sim::world::ClientWorld<'_>,
        local_owner: Option<&str>,
        owner: u64,
        world: crate::sim::anim_class::AnimWorldCoord,
    ) {
        let Some(sound) = sfx.handle_sound_id(owner) else {
            return;
        };
        let source = crate::app::match_runtime::sound_dispatch::anim_world_sound_source(world);
        let gain = self
            .spatial_context(Some(sim), local_owner)
            .gain_for(sound, Some(source));
        sfx.update_looping_sound(owner, gain, self.catalog.sounds());
    }

    pub(crate) fn consume(
        &self,
        sfx: &mut crate::audio::sfx::SfxPlayer,
        events: &[crate::audio::events::GameSoundEvent],
        sim: Option<crate::sim::world::ClientWorld<'_>>,
        names: Option<&crate::rules::ruleset::SoundNames>,
        local_owner: Option<&str>,
    ) {
        use crate::audio::events::GameSoundEvent;
        use crate::audio::sfx::SpatialGain;

        let registry = self.catalog.sounds();
        let audio_indices = self.catalog.index();
        let eva_registry = self.catalog.eva();
        let assets = self.assets;
        let spatial = self.spatial_context(sim, local_owner);
        let gain_for = |sound_id: &str, source| spatial.gain_for(sound_id, source);

        let play_voc = |sfx: &mut crate::audio::sfx::SfxPlayer,
                        sound_id: &str,
                        source: Option<crate::audio::events::SoundSource>| {
            if registry.get(sound_id).is_some()
                && let Some(gain) = gain_for(sound_id, source)
            {
                sfx.play_registered_sound_spatial(sound_id, gain, registry);
            }
        };
        for event in events {
            let resolved;
            let event = if matches!(event, GameSoundEvent::TriggerAudio { .. }) {
                let Some(value) = event.resolve_trigger_audio(registry, eva_registry) else {
                    continue;
                };
                resolved = value;
                &resolved
            } else {
                event
            };

            let sound_id = event.sound_id(names);
            match event {
                GameSoundEvent::TriggerAudio { .. } => continue,
                GameSoundEvent::UnitVoiceVisit { owner } => sfx.visit_unit_voice(*owner, registry),
                GameSoundEvent::UnitVoiceDestroyed { owner } => sfx.destroy_unit_voice(*owner),
                GameSoundEvent::UnitVoiceMoved { from, to } => sfx.move_unit_voice(*from, *to),

                GameSoundEvent::UnitSelected { speaker_id, .. }
                | GameSoundEvent::UnitMoveOrder { speaker_id, .. }
                | GameSoundEvent::UnitAttackOrder { speaker_id, .. }
                | GameSoundEvent::UnitVoiceRequested { speaker_id, .. } => {
                    sfx.queue_unit_voice(*speaker_id, sound_id);
                }

                GameSoundEvent::Eva {
                    event: eva_event,
                    type_override,
                } => {
                    let _ = sfx.play_eva(
                        eva_event,
                        *type_override,
                        eva_registry,
                        assets,
                        audio_indices,
                    );
                }
                GameSoundEvent::TriggerEva { index } => {
                    let _ = sfx.queue_eva(
                        *index,
                        Some(crate::rules::sound_ini::EvaType::Interrupt),
                        None,
                        eva_registry,
                        assets,
                        audio_indices,
                    );
                }
                GameSoundEvent::VocIndex { index } => {
                    if let Some(entry) = registry.entry_by_index(*index) {
                        play_voc(sfx, &entry.id, None);
                    }
                }
                GameSoundEvent::EvaRemove { event: eva_event } => {
                    sfx.remove_eva(eva_event, eva_registry);
                }

                GameSoundEvent::UiSound { .. } => {
                    sfx.play_sound(sound_id, registry);
                }

                GameSoundEvent::CreditTick { .. } => {
                    sfx.play_sound_with_volume(sound_id, 0.5, registry);
                }
                GameSoundEvent::AnimationStarted {
                    anim_id, source, ..
                } => match gain_for(sound_id, *source) {
                    Some(gain) => {
                        sfx.play_animation_sound_spatial(*anim_id, sound_id, gain, registry);
                    }
                    None => sfx.bind_inaudible_animation_sound(*anim_id, sound_id, registry),
                },
                GameSoundEvent::AnimationReleased { anim_id } => {
                    sfx.release_animation_sound(*anim_id);
                }
                GameSoundEvent::AnimationDetached { anim_id } => {
                    sfx.detach_animation_sound(*anim_id);
                }
                GameSoundEvent::AnimationStopped {
                    anim_id, source, ..
                } => {
                    sfx.stop_animation_sound(*anim_id);
                    if !sound_id.is_empty()
                        && let Some(gain) = gain_for(sound_id, *source)
                    {
                        sfx.play_sound_spatial(sound_id, gain, registry);
                    }
                }
                GameSoundEvent::CloakSound { source, .. }
                | GameSoundEvent::WallCrushed { source, .. }
                | GameSoundEvent::VocAt { source, .. } => {
                    play_voc(sfx, sound_id, *source);
                }
                GameSoundEvent::VocAtCoord {
                    coordinate,
                    flags,
                    source,
                    ..
                } => {
                    sfx.play_sound_at_coord(
                        sound_id,
                        *coordinate,
                        *flags,
                        *source,
                        gain_for(sound_id, Some(*source)),
                        registry,
                    );
                }
                GameSoundEvent::VocStopAtCoord { coordinate, flags } => {
                    sfx.stop_sound_at_coord(*coordinate, *flags);
                }
                GameSoundEvent::BaseUnderAttackSfx { .. } => {

                    if registry.get(sound_id).is_none() {
                        continue;
                    }
                    sfx.play_registered_sound_spatial(
                        sound_id,
                        SpatialGain::CENTRED_FULL,
                        registry,
                    );
                }
                GameSoundEvent::SuperWeaponActivated {
                    source, eva_event, ..
                } => {

                    if !sound_id.is_empty() && registry.get(sound_id).is_some() {
                        match source {

                            Some(source) => {
                                if let Some(gain) = gain_for(sound_id, Some(*source)) {
                                    let _ =
                                        sfx.play_registered_sound_spatial(sound_id, gain, registry);
                                }
                            }

                            None => {
                                let _ = sfx.play_registered_sound_spatial(
                                    sound_id,
                                    SpatialGain::CENTRED_FULL,
                                    registry,
                                );
                            }
                        }
                    }

                    if let Some(eva_event) = eva_event.as_deref().filter(|s| !s.is_empty()) {
                        let _ = sfx.play_eva(eva_event, None, eva_registry, assets, audio_indices);
                    }
                }
                GameSoundEvent::BridgeRepaired {
                    source, eva_event, ..
                } => {
                    if !sound_id.is_empty()
                        && let Some(gain) = gain_for(sound_id, *source)
                    {
                        sfx.play_sound_spatial(sound_id, gain, registry);
                    }
                    if let Some(eva_event) = eva_event.as_deref().filter(|s| !s.is_empty()) {
                        let _ = sfx.play_eva(eva_event, None, eva_registry, assets, audio_indices);
                    }
                }

                _ => {
                    if let Some(gain) = gain_for(sound_id, event.source()) {
                        sfx.play_sound_spatial(sound_id, gain, registry);
                    }
                }
            }
        }
    }
}

pub(crate) fn update_power_bar_anim(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    persistence: &PersistenceState,
    wall_ms: u64,
    visits: u64,
) {
    let owner_name = preferred_local_owner_name(match_state);
    let bar_height_px = power_bar_budget_px(
        platform,
        renderer,
        screen,
        &match_state.match_presentation,
        persistence,
    );

    match_state.sim_runtime.ensure_frame();

    let anim = &mut match_state.match_presentation.power_bar_anim;
    match (
        match_state.sim_runtime.presentation(),
        match_state.sim_runtime.frame(),
        owner_name.as_deref(),
    ) {
        (Some(runtime), Some(frame), Some(owner)) => {
            let sim = &runtime.simulation;
            let rules = &runtime.resources.rules;
            let theoretical_total = || frame.scene.ui.theoretical_power();
            anim.fit_strip(bar_height_px, theoretical_total);
            let (produced, drained) = production::power_balance_for_owner(sim, rules, owner);
            for _ in 0..visits {
                anim.update(produced, drained, theoretical_total, wall_ms);
                if !anim.in_motion() {
                    break;
                }
            }
        }
        _ => {
            anim.fit_strip(bar_height_px, || 0);
            for _ in 0..visits {
                anim.update(0, 0, || 0, wall_ms);
                if !anim.in_motion() {
                    break;
                }
            }
        }
    }
}

pub(crate) fn power_bar_budget_px(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    presentation: &MatchPresentationState,
    persistence: &PersistenceState,
) -> i32 {
    let layout = crate::app::presentation::sidebar_render::current_sidebar_layout(
        platform,
        renderer,
        screen,
        presentation,
        persistence,
    );

    layout.cameo_grid_height() as i32 + 3
}

fn radar_availability_sound(
    rules: &crate::rules::ruleset::RuleSet,
    cue: crate::render::radar::anim::RadarAvailabilityCue,
) -> Option<crate::audio::events::GameSoundEvent> {
    use crate::render::radar::anim::RadarAvailabilityCue;
    let sound = match cue {
        RadarAvailabilityCue::On => &rules.general.radar_on,
        RadarAvailabilityCue::Off => &rules.general.radar_off,
    };
    sound
        .as_deref()
        .map(|sound_id| crate::audio::events::GameSoundEvent::VocAt {
            sound_id: rules.sound_name(sound_id),
            source: None,
        })
}

pub(crate) fn local_has_radar(frontend: &FrontendState, match_state: &MatchState) -> bool {
    match (
        match_state
            .sim_runtime
            .presentation()
            .map(|rt| &rt.simulation),
        crate::app::state::active_rules(frontend, match_state),
        preferred_local_owner_name(match_state).as_deref(),
    ) {
        (Some(sim), Some(rules), Some(owner)) => {
            crate::sim::radar::has_radar_for_owner(sim, rules, owner)
        }
        _ => false,
    }
}

pub(crate) fn set_tactical_radar(
    has_radar: &mut bool,
    radar_anim: Option<&mut crate::render::radar::anim::RadarAnimState>,
    sfx: Option<&mut crate::audio::sfx::SfxPlayer>,
    rules: &crate::rules::ruleset::RuleSet,
    available: bool,
) -> Option<crate::audio::events::GameSoundEvent> {
    *has_radar = available;
    let cue = radar_anim?.set_has_radar(available)?;
    if let Some(sfx) = sfx {
        crate::app::radar_movie::end_radar_sound_loop_with(sfx);
    }
    radar_availability_sound(rules, cue)
}

pub(crate) fn set_local_tactical_radar(
    match_state: &mut MatchState,
    sfx_player: &mut Option<SfxPlayer>,
    available: bool,
) {
    let Some(rt) = match_state.sim_runtime.runtime() else {
        return;
    };
    let presentation = &mut match_state.match_presentation;
    if let Some(sound) = set_tactical_radar(
        &mut presentation.has_radar,
        presentation.radar_anim.as_mut(),
        sfx_player.as_mut(),
        &rt.resources.rules,
        available,
    ) {
        match_state.match_audio.sound_events.push(sound);
    }
}

pub(crate) fn drain_sound_events(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    drain_sound_events_inner(
        platform,
        renderer,
        screen,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        true,
    );
}

pub(crate) fn drain_pending_sound_events(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
) {
    drain_sound_events_inner(
        platform,
        renderer,
        screen,
        match_state,
        process_assets,
        sfx_player,
        persistence,
        false,
    );
}

fn drain_sound_events_inner(
    platform: &PlatformState,
    renderer: &RendererState,
    screen: &GameScreen,
    match_state: &mut MatchState,
    process_assets: &ProcessAssets,
    sfx_player: &mut Option<SfxPlayer>,
    persistence: &PersistenceState,
    redrive_owners: bool,
) {
    use crate::audio::sfx::{SpatialSource, spatial_gain};

    let events = match_state.match_audio.sound_events.drain();
    let listener = sound_listener(platform, renderer, screen, match_state, persistence);
    let local_owner = preferred_local_owner_name(match_state);

    match_state.sim_runtime.ensure_frame();
    let runtime = match_state.sim_runtime.presentation();
    let sim = runtime.map(|rt| rt.simulation.client_world());

    let names = runtime.map(|rt| rt.resources.rules.sound_names());
    let frame = match_state.sim_runtime.frame();
    let (Some(sfx), Some(assets), Some(catalog)) = (
        sfx_player,
        process_assets.manager(),
        process_assets.audio_catalog(),
    ) else {
        return;
    };
    let registry = catalog.sounds();

    let inputs = SoundPlaybackInputs {
        assets,
        catalog,
        listener,
    };
    inputs.consume(sfx, &events, sim, names, local_owner.as_deref());
    let spatial = inputs.spatial_context(sim, local_owner.as_deref());
    let shrouded = |rx, ry| spatial.shrouded(rx, ry);

    if let Some(frame) = frame {
        for tick in frame.scene.ui.bomb_ticks() {
            let owner = tick.owner;
            if sfx.loop_handle_sound_id(owner).is_some() {
                continue;
            }
            let Some(sound_id) = tick
                .sound
                .as_deref()
                .filter(|sound_id| registry.get(sound_id).is_some())
            else {
                continue;
            };
            let Some(world) = tick.coord else {
                continue;
            };
            let (rx, ry, sub_x, sub_y, _) = world.to_cell_sub_z();
            let (screen_x, screen_y) =
                crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
            let facts = registry.get(sound_id).map_or_else(
                || SpatialSource::from_registry_defaults(registry),
                SpatialSource::from_entry,
            );
            if let Some(gain) = spatial_gain(facts, screen_x, screen_y, &listener, shrouded(rx, ry))
            {
                sfx.play_animation_sound_spatial(owner, sound_id, gain, registry);
            }
        }
    }

    if !redrive_owners {
        return;
    }

    for owner in sfx.looping_owners() {
        let Some(frame) = frame else {
            sfx.stop_animation_sound(owner);
            continue;
        };

        if crate::sim::world::turret_rotate_sound_techno(owner).is_some() {
            continue;
        }

        if let Some(object) = crate::sim::world::object_sound_object(owner) {
            if !frame.sound_object_stands(object) {
                sfx.stop_animation_sound(owner);
            }
            continue;
        }

        if crate::sim::world::working_sound_building(owner).is_some() {
            continue;
        }

        if crate::sim::combat::gattling::gattling_sound_techno(owner).is_some()
            || frame.object(owner).is_some_and(|entity| {
                use crate::map::entities::EntityCategory::{Aircraft, Infantry, Unit};
                matches!(entity.category(), Unit | Infantry | Aircraft)
            })
        {
            continue;
        }
        let Some(world) = frame
            .scene
            .ui
            .sound_owner_coord(owner)
            .or_else(|| frame.anim_coord(owner))
        else {

            sfx.stop_animation_sound(owner);
            continue;
        };
        let (rx, ry, sub_x, sub_y, _) = world.to_cell_sub_z();
        let (screen_x, screen_y) =
            crate::util::lepton::lepton_to_screen_exact_z(rx, ry, sub_x, sub_y, world.z);
        let facts = registry_facts_for_owner(registry, sfx, owner);
        let gain = facts
            .and_then(|facts| spatial_gain(facts, screen_x, screen_y, &listener, shrouded(rx, ry)));
        sfx.update_looping_sound(owner, gain, registry);
    }
}

fn registry_facts_for_owner(
    registry: &crate::rules::sound_ini::SoundRegistry,
    sfx: &crate::audio::sfx::SfxPlayer,
    owner: u64,
) -> Option<crate::audio::sfx::SpatialSource> {
    let key = sfx.handle_sound_id(owner)?;
    Some(registry.get(key).map_or_else(
        || crate::audio::sfx::SpatialSource::from_registry_defaults(registry),
        crate::audio::sfx::SpatialSource::from_entry,
    ))
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

    #[test]
    fn shroud_cues_follow_the_cell_ground_bits() {
        let owner = crate::sim::intern::test_intern("Americans");
        let mut fog = crate::sim::vision::FogState::new(32, 32);
        assert!(shroud_cell_silences(&fog, owner, 5, 5));
        fog.set_ground_bits_for_test(owner, 5, 5, 0x10);
        assert!(!shroud_cell_silences(&fog, owner, 5, 5));
        fog.set_ground_bits_for_test(owner, 0, 0, 0x18);
        assert!(shroud_cell_silences(&fog, owner, 0, 0));
    }
}
