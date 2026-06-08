use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_targeting::HouseMask;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::gated::LifecycleTestEvents;

pub(super) fn on_launch(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    alliances: &HouseAlliances,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &mut Houses,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    typ: InternedId,
    cell: (u16, u16),
) {
    use crate::rules::superweapon_type::AresSuperWeaponFlags as F;
    let Some(fired) = rules.super_weapon(interner.resolve(typ)) else {
        return;
    };

    let flags = fired.kind.ares_flags();
    let data = super::ares_launch_data_type(&*interner, &*houses, super_weapons, rules, owner, typ);
    let Some(sw) = rules.super_weapon(interner.resolve(data)) else {
        return;
    };
    let presentation = &sw.presentation;
    let mut coord = super::deck_coords(resolved_terrain.as_ref(), cell);

    let animation = match &presentation.animation {
        _ if flags.has(F::NO_ANIM) => None,
        Some(animation) => animation.clone(),
        None if sw.kind.ares_handler_kind()
            == crate::rules::superweapon_type::SuperWeaponKind::Protect =>
        {
            Some(rules.general.iron_curtain_invoke_anim.clone())
        }

        None if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::GeneticConverter => {
            Some(rules.general.ion_blast_anim.clone())
        }
        None => None,
    };
    if let Some(name) = &animation {
        coord[2] = coord[2].wrapping_add(presentation.height);
        if let Some(anim) = super::spawn_super_anim(
            object_placement_scope_depth,
            substrate,
            interner,
            terrain_objects,
            ore_growth_config,
            ore_growth_state,
            session,
            rng,
            native_unique_ids_slot,
            lifecycle_test_events,
            sounds,
            projectiles,
            waves,
            resolved_terrain,
            shared_cell_dummy,
            overlay_grid,
            smudge_grid_slot,
            dirty_cells,
            alpha_shapes,
            rules,
            name,
            coord,
        ) {
            hide_from_unaffected_viewers(
                &mut *substrate,
                &*interner,
                alliances,
                &mut *houses,
                anim,
                owner,
                presentation.visibility,
            );
        }
    }

    let sound = match &presentation.sound {
        Some(sound) => sound.as_deref(),

        None if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::PsychicReveal => {
            rules.general.psychic_reveal_activate_sound.as_deref()
        }
        None if sw.kind == crate::rules::superweapon_type::SuperWeaponKind::GeneticConverter => {
            rules.general.genetic_mutator_activate_sound.as_deref()
        }
        None => None,
    };
    if !flags.has(F::NO_SOUND)
        && let Some(sound) = sound
    {
        sounds.emit(SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound),
            coordinate: DriveCoord {
                x: coord[0],
                y: coord[1],
                z: coord[2],
            },
            flags: 0,
        });
    }

    if !flags.has(F::NO_EVENT)
        && rules
            .super_weapon_metadata(&sw.id)
            .is_some_and(|metadata| metadata.launch().radar_event())
    {
        sounds.emit(SimSoundEvent::RadarEvent {
            radar: crate::sim::radar::RadarEventRequest::new(
                crate::sim::radar::RadarEventType::ImpactSilent,
                cell.0,
                cell.1,
            ),
        });
    }

    if !(flags.has(F::NO_MESSAGE) && flags.has(F::NO_CLEANUP)) {
        sounds.emit(SimSoundEvent::AresSuperWeaponFinished {
            owner,
            sw_type: data,
            message: !flags.has(F::NO_MESSAGE),
        });
    }
}

pub fn ares_timer_visible(
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    rules: &RuleSet,
    view: super::SuperTimerView,
) -> bool {
    let Some(sw) = rules.super_weapon(interner.resolve(view.sw_type())) else {
        return true;
    };
    let relation = match session.current_house() {
        Some(player) if session.is_observer_house(player) => HouseMask::ALLIES,
        Some(player) => ares_house_relation(interner, alliances, view.owner(), player),
        None => HouseMask::ENEMIES,
    };
    sw.presentation.timer_visibility.intersects(relation)
}

pub(super) fn hide_from_unaffected_viewers(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    houses: &mut Houses,
    anim: crate::sim::anim_class::AnimId,
    owner: InternedId,
    mask: HouseMask,
) {
    if mask == HouseMask::ALL || mask == HouseMask::NONE {
        substrate.set_anim_hidden(anim, mask == HouseMask::NONE);
        return;
    }
    let viewers = houses
        .order()
        .iter()
        .copied()
        .map(|viewer| {
            (
                viewer,
                !mask.intersects(ares_house_relation(interner, alliances, owner, viewer)),
            )
        })
        .collect();
    substrate.set_anim_viewer_hidden(anim, viewers, !mask.intersects(HouseMask::ENEMIES));
}
