use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimId;
use crate::sim::anim_class::AnimStore;
use crate::sim::anim_class::anim_stage_and_frames;
use crate::sim::capture_manager::can_be_perma_mind_controlled;
use crate::sim::cell_kernel::nearest_cell_object;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::light_sources::LightingSources;
use crate::sim::light_sources::publish_relight_profile;
use crate::sim::light_sources::update_lighting;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::CellObjectMember;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::superweapon::lightning_storm::LightningStorm;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::next_cell_object;
use crate::sim::world::{SimSoundEvent, Simulation};
use crate::util::native_x87::{NativeF64Bits, X87Chop53, X87Ordering};

const FIRST_ANIM_LIFT: i32 = 750;

const ENDING_FRAMES: i32 = 10;

const LAST_FRAMES: i32 = 1;

const MAX_CAPTURE_BAND: i32 = 10;

const PERCENT_SCALE: NativeF64Bits = NativeF64Bits::from_bits(0x3f84_7ae1_47ae_147b);

const START_FADE_FRAMES: i32 = 1;

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
enum Status {

    #[default]
    Idle,

    Started,

    Rising,

    Struck,

    Ending,

    FadingBack,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct PsychicDominatorState {

    status: Status,

    cell: (i16, i16),

    owner: Option<InternedId>,

    anim: Option<AnimId>,

    #[serde(default)]
    ares_super: Option<InternedId>,

    #[serde(default)]
    ares_deferment: i32,
    #[serde(default)]
    ares_machine: bool,

    #[serde(default)]
    ares_light: Option<crate::rules::superweapon_type::AresSuperWeaponLighting>,
}

impl std::hash::Hash for PsychicDominatorState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.status.hash(state);
        self.cell.hash(state);
        self.owner.hash(state);
        self.anim.hash(state);
        if self.ares_super.is_some()
            || self.ares_deferment != 0
            || self.ares_machine
            || self.ares_light.is_some()
        {
            b"ares-psychic-dominator-v1".hash(state);
            self.ares_super.hash(state);
            self.ares_deferment.hash(state);
            self.ares_machine.hash(state);
            self.ares_light.hash(state);
        }
    }
}

impl PsychicDominatorState {

    pub(crate) fn ares_light(
        &self,
    ) -> Option<crate::rules::superweapon_type::AresSuperWeaponLighting> {
        self.ares_super.and(self.ares_light)
    }
}

pub(crate) fn active(
    psychic_dominator: &crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
) -> bool {
    psychic_dominator.status != Status::Idle
}

pub(crate) fn tints_scenario(
    psychic_dominator: &crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
) -> bool {
    !matches!(psychic_dominator.status, Status::Idle | Status::FadingBack)
}

pub(super) fn launch(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    super_weapons: &SuperWeapons,
    lightning_storm: &LightningStorm,
    psychic_dominator: &mut crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    (rx, ry): (u16, u16),
) -> bool {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return false;
    }
    sounds.emit(SimSoundEvent::RadarEvent {
        radar: RadarEventRequest::new(RadarEventType::ImpactSilent, rx, ry),
    });
    start(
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
        lighting_sources,
        projectiles,
        waves,
        resolved_terrain,
        shared_cell_dummy,
        overlay_grid,
        smudge_grid_slot,
        dirty_cells,
        lightning_storm,
        psychic_dominator,
        alpha_shapes,
        rules,
        owner,
        (rx as i16, ry as i16),
    );

    let ground = crate::sim::projectile::cell_ground_coord(resolved_terrain.as_ref(), rx, ry);
    sounds.emit(SimSoundEvent::SuperWeaponLaunched {
        owner,
        sw_type,
        world: ground.into(),
    });
    true
}

fn start(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &mut ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    lighting_sources: &mut LightingSources,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    lightning_storm: &LightningStorm,
    psychic_dominator: &mut crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    owner: InternedId,
    cell: (i16, i16),
) {
    let general = &rules.general;
    if general.dominator_first_anim.trim().is_empty()
        || general.dominator_second_anim.trim().is_empty()
    {
        return;
    }
    psychic_dominator.owner = Some(owner);
    psychic_dominator.cell = cell;
    let crate::sim::projectile::ProjectileCoord { x, y, z } =
        crate::sim::projectile::cell_ground_coord(
            resolved_terrain.as_ref(),
            cell.0 as u16,
            cell.1 as u16,
        );
    let anim = super::spawn_super_anim(
        object_placement_scope_depth,
        substrate,
        interner,
        terrain_objects,
        ore_growth_config,
        ore_growth_state,
        &*session,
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
        &general.dominator_first_anim,
        [x, y, z.wrapping_add(FIRST_ANIM_LIFT)],
    );
    psychic_dominator.anim = anim;
    psychic_dominator.status = Status::Started;
    let frame = session.binary_frame() as i32;
    session
        .lighting_mut()
        .restart_transition_timer(frame, START_FADE_FRAMES);
    update_lighting(
        &mut *session,
        &mut *lighting_sources,
        lightning_storm,
        &*psychic_dominator,
    );
}

pub(super) fn process(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {

    if rules.ares_form() {
        return ares_process(sim, rules, overlay_registry, frame_effects);
    }
    match sim.psychic_dominator.status {
        Status::Idle => {}
        Status::Started => sim.psychic_dominator.status = Status::Rising,
        Status::Rising => {
            let (stage, frames) = anim_progress(
                &sim.substrate.anims,
                &sim.interner,
                &sim.psychic_dominator,
                rules,
            );
            if fires(stage, frames, rules.general.dominator_fire_at_percentage) {
                sim.psychic_dominator.status = Status::Struck;
                return mind_control_area(sim, rules, overlay_registry, frame_effects);
            }
        }
        Status::Struck => {
            let (stage, frames) = anim_progress(
                &sim.substrate.anims,
                &sim.interner,
                &sim.psychic_dominator,
                rules,
            );
            if frames.wrapping_sub(stage) <= ENDING_FRAMES {
                sim.psychic_dominator.status = Status::Ending;
            }
        }
        Status::Ending => {
            let (stage, frames) = anim_progress(
                &sim.substrate.anims,
                &sim.interner,
                &sim.psychic_dominator,
                rules,
            );
            if frames.wrapping_sub(stage) <= LAST_FRAMES {
                let state = &mut sim.psychic_dominator;
                state.status = Status::FadingBack;
                state.cell = (0, 0);
                state.anim = None;
                update_lighting(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
        }
        Status::FadingBack => {

            let lighting = &sim.session.lighting();
            if lighting.current_ambient() == lighting.target_ambient() {
                sim.psychic_dominator.status = Status::Idle;

                publish_relight_profile(
                    &sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
        }
    }
    false
}

fn fires(stage: i32, frames: i32, percent: i32) -> bool {
    let Ok(ratio) = X87Chop53::div(X87Chop53::load_i32(stage), X87Chop53::load_i32(frames)) else {
        return stage >= 0;
    };
    let threshold = X87Chop53::mul(
        X87Chop53::load_i32(percent),
        X87Chop53::load_f64(PERCENT_SCALE).expect("finite constant"),
    );
    X87Chop53::compare(threshold, ratio) != X87Ordering::Greater
}

fn anim_progress(
    anims: &AnimStore,
    interner: &StringInterner,
    psychic_dominator: &crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
    rules: &RuleSet,
) -> (i32, i32) {
    psychic_dominator
        .anim
        .and_then(|anim| anim_stage_and_frames(anims, interner, anim, rules))
        .unwrap_or((0, 0))
}

fn mind_control_area(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let general = &rules.general;
    let centre = sim.psychic_dominator.cell;
    let ground = crate::sim::projectile::cell_ground_coord(
        sim.resolved_terrain.as_ref(),
        centre.0 as u16,
        centre.1 as u16,
    );
    let coords = [ground.x, ground.y, ground.z];
    sim.add_dominator_ion_blast(coords);
    sim.psychic_dominator.anim = super::spawn_super_anim(
        sim.object_placement_scope_depth(),
        &mut sim.substrate,
        &mut sim.interner,
        &mut sim.terrain_objects,
        &sim.ore_growth_config,
        &mut sim.ore_growth_state,
        &sim.session,
        &mut sim.scenario_rng,
        &mut sim.native_unique_ids,
        &mut sim.lifecycle_test_events,
        &mut sim.sound_events,
        &mut sim.projectiles,
        &mut sim.waves,
        &mut sim.resolved_terrain,
        &sim.shared_cell_dummy,
        &mut sim.overlay_grid,
        &mut sim.smudge_grid,
        &mut sim.dirty_cells,
        &mut sim.alpha_shapes,
        rules,
        &general.dominator_second_anim,
        coords,
    );

    let mut bridge_changed = false;
    if let Some(warhead) = rules.warhead(&general.dominator_warhead) {
        let warhead_id = sim.interner.intern(&general.dominator_warhead);

        let storm_house = if rules.npatch_fixes() {
            sim.psychic_dominator.owner
        } else {
            sim.lightning_storm.owner()
        };
        let [x, y, z] = coords;
        bridge_changed = crate::sim::combat::world_receiver::apply_area_damage(
            sim,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
            general.dominator_damage,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, storm_house, warhead_id),
            frame_effects,
        )
        .bridge_state_changed;
    }

    let Some(owner) = sim.psychic_dominator.owner else {
        return bridge_changed;
    };
    let band = general.dominator_capture_range.clamp(0, MAX_CAPTURE_BAND) as usize;
    let cells = crate::sim::combat::cell_spread::sweep(band);
    // At most one capture candidate seed per swept cell.
    let mut captured = Vec::with_capacity(cells.len());
    for &(dx, dy) in cells {
        let x = centre.0.wrapping_add(dx);
        let y = centre.1.wrapping_add(dy);

        let Some((cell, _)) = super::cell_grid::selected_cell_list(
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            x,
            y,
        ) else {
            continue;
        };
        let mut current = nearest_cell_object(
            &sim.substrate.occupancy,
            &sim.substrate.entities,
            cell,
            MovementLayer::Ground,
            None,
        );
        while let Some(id) = current {
            if can_be_perma_mind_controlled(
                &sim.substrate.entities,
                &sim.interner,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                id,
                rules,
            ) {
                sim.perma_capture(id, owner, rules, overlay_registry, frame_effects);
                captured.push(id);
            }

            current = match next_cell_object(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                CellObjectMember::Entity(id),
            ) {
                Some(CellObjectMember::Entity(next)) => Some(next),
                _ => None,
            };
        }
    }

    let human = sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(sim.session.rule_policy()));
    if !human {
        let frame = sim.session.binary_frame();
        let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
        for id in captured.into_iter().rev() {
            let _ = sim.mission_queue_exact(
                id,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt),
                0,
                frame,
                &readiness,
            );
        }
    }
    bridge_changed
}

#[cfg(any(test, feature = "test-support"))]
impl PsychicDominatorState {

    pub fn for_test(
        status: u8,
        cell: (i16, i16),
        owner: Option<InternedId>,
        anim: Option<AnimId>,
    ) -> Self {
        let status = match status {
            0 => Status::Idle,
            1 => Status::Started,
            2 => Status::Rising,
            3 => Status::Struck,
            4 => Status::Ending,
            5 => Status::FadingBack,
            other => panic!("status {other}"),
        };
        Self {
            status,
            cell,
            owner,
            anim,
            ..Self::default()
        }
    }

    pub(crate) fn status_number(&self) -> u8 {
        self.status as u8
    }

    pub(crate) fn cell(&self) -> (i16, i16) {
        self.cell
    }

    pub(crate) fn anim(&self) -> Option<AnimId> {
        self.anim
    }

    pub(crate) fn owner(&self) -> Option<InternedId> {
        self.owner
    }
}

#[cfg(any(test, feature = "test-support"))]
pub(crate) fn fires_for_test(stage: i32, frames: i32, percent: i32) -> bool {
    fires(stage, frames, percent)
}

pub(super) fn ares_launch(
    session: &ScenarioSession,
    lighting_sources: &mut LightingSources,
    super_weapons: &SuperWeapons,
    lightning_storm: &LightningStorm,
    psychic_dominator: &mut crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    (rx, ry): (u16, u16),
) {
    if !super::is_charged(super_weapons, owner, sw_type) {
        return;
    }
    let launch = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch());
    let deferment = launch.and_then(|launch| launch.deferment()).unwrap_or(0);
    let state = &mut *psychic_dominator;
    state.ares_light = launch.map(|launch| launch.lighting());
    state.ares_super = Some(sw_type);
    state.ares_deferment = deferment;
    state.ares_machine = true;
    state.status = Status::Started;
    state.owner = Some(owner);
    state.cell = (rx as i16, ry as i16);
    state.anim = None;

    publish_relight_profile(
        session,
        lighting_sources,
        lightning_storm,
        &*psychic_dominator,
    );
}

pub(super) fn ares_abort_fire(
    sounds: &mut FrameChannel<SimSoundEvent>,
    psychic_dominator: &crate::sim::superweapon::psychic_dominator::PsychicDominatorState,
    owner: InternedId,
    sw_type: InternedId,
) -> bool {
    if !active(psychic_dominator) {
        return false;
    }
    sounds.emit(SimSoundEvent::AresSuperWeaponAborted { owner, sw_type });
    true
}

fn ares_process(
    sim: &mut Simulation,
    rules: &RuleSet,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    if !sim.psychic_dominator.ares_machine {
        return false;
    }
    let state = &mut sim.psychic_dominator;
    if state.ares_deferment > 0 {
        state.ares_deferment -= 1;
        if state.ares_deferment != 0 {
            return false;
        }
    }
    let Some(sw) = state
        .ares_super
        .and_then(|typ| rules.super_weapon(sim.interner.resolve(typ)))
    else {
        return false;
    };
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return false;
    };
    let dominator = metadata.launch().dominator();
    let general = &rules.general;
    match sim.psychic_dominator.status {
        Status::Started => {
            let (rx, ry) = sim.psychic_dominator.cell;
            let ground = crate::sim::projectile::cell_ground_coord(
                sim.resolved_terrain.as_ref(),
                rx as u16,
                ry as u16,
            );
            let coords = [
                ground.x,
                ground.y,
                ground.z.wrapping_add(dominator.first_anim_height),
            ];
            let anim = match &dominator.first_anim {
                Some(anim) => anim.clone(),
                None => Some(general.dominator_first_anim.clone()),
            }
            .and_then(|name| {
                super::spawn_super_anim(
                    sim.object_placement_scope_depth(),
                    &mut sim.substrate,
                    &mut sim.interner,
                    &mut sim.terrain_objects,
                    &sim.ore_growth_config,
                    &mut sim.ore_growth_state,
                    &sim.session,
                    &mut sim.scenario_rng,
                    &mut sim.native_unique_ids,
                    &mut sim.lifecycle_test_events,
                    &mut sim.sound_events,
                    &mut sim.projectiles,
                    &mut sim.waves,
                    &mut sim.resolved_terrain,
                    &sim.shared_cell_dummy,
                    &mut sim.overlay_grid,
                    &mut sim.smudge_grid,
                    &mut sim.dirty_cells,
                    &mut sim.alpha_shapes,
                    rules,
                    &name,
                    coords,
                )
            });
            sim.psychic_dominator.anim = anim;
            let sound = match &sw.presentation.activation_sound {
                Some(sound) => sound.as_deref(),
                None => general.psychic_dominator_activate_sound.as_deref(),
            }
            .map(|sound| rules.sound_name(sound));
            if let Some(sound_id) = sound {
                sim.sound_events.emit(SimSoundEvent::VocAtCoord {
                    sound_id,
                    coordinate: crate::sim::components::DriveCoord {
                        x: coords[0],
                        y: coords[1],
                        z: coords[2],
                    },
                    flags: 0,
                });
            }
            if let (Some(owner), Some(sw_type)) = (
                sim.psychic_dominator.owner,
                sim.psychic_dominator.ares_super,
            ) {
                sim.sound_events
                    .emit(SimSoundEvent::AresSuperWeaponActivated { owner, sw_type });
            }
            sim.psychic_dominator.status = Status::Rising;
            let frame = sim.session.binary_frame() as i32;
            sim.session
                .lighting_mut()
                .restart_transition_timer(frame, START_FADE_FRAMES);
            update_lighting(
                &mut sim.session,
                &mut sim.lighting_sources,
                &sim.lightning_storm,
                &sim.psychic_dominator,
            );
        }
        Status::Rising => {
            if sim.psychic_dominator.anim.is_some() {
                let (stage, frames) = anim_progress(
                    &sim.substrate.anims,
                    &sim.interner,
                    &sim.psychic_dominator,
                    rules,
                );
                let percent = dominator
                    .fire_at_percentage
                    .unwrap_or(general.dominator_fire_at_percentage);
                if frames.wrapping_mul(percent) / 100 > stage {
                    return false;
                }
            }
            let changed = ares_fire(sim, rules, sw, overlay_registry, frame_effects);
            sim.psychic_dominator.status = Status::Struck;
            return changed;
        }
        Status::Struck => {
            let (stage, frames) = anim_progress(
                &sim.substrate.anims,
                &sim.interner,
                &sim.psychic_dominator,
                rules,
            );
            if sim.psychic_dominator.anim.is_none() || frames.wrapping_sub(stage) <= ENDING_FRAMES {
                sim.psychic_dominator.status = Status::Ending;
            }
        }
        Status::Ending => {
            let (stage, frames) = anim_progress(
                &sim.substrate.anims,
                &sim.interner,
                &sim.psychic_dominator,
                rules,
            );
            if sim.psychic_dominator.anim.is_none() || frames.wrapping_sub(stage) <= LAST_FRAMES {
                let state = &mut sim.psychic_dominator;
                state.status = Status::FadingBack;
                state.cell = (0, 0);
                state.anim = None;
                update_lighting(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
        }
        Status::FadingBack => {
            let lighting = sim.session.lighting();
            if lighting.current_ambient() == lighting.target_ambient() {
                let state = &mut sim.psychic_dominator;
                state.ares_super = None;
                state.status = Status::Idle;
                state.ares_machine = false;
                update_lighting(
                    &mut sim.session,
                    &mut sim.lighting_sources,
                    &sim.lightning_storm,
                    &sim.psychic_dominator,
                );
            }
        }
        Status::Idle => {}
    }
    false
}

fn ares_fire(
    sim: &mut Simulation,
    rules: &RuleSet,
    sw: &crate::rules::superweapon_type::SuperWeaponType,
    overlay_registry: Option<&OverlayTypeRegistry>,
    frame_effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return false;
    };
    let launch = metadata.launch();
    let targeting = metadata.targeting();
    let dominator = launch.dominator();
    let general = &rules.general;
    let owner = sim.psychic_dominator.owner;
    let centre = sim.psychic_dominator.cell;
    let ground = crate::sim::projectile::cell_ground_coord(
        sim.resolved_terrain.as_ref(),
        centre.0 as u16,
        centre.1 as u16,
    );
    let coords = [ground.x, ground.y, ground.z];
    if dominator.ripple {
        sim.add_dominator_ion_blast(coords);
    }
    if launch.radar_event() {
        sim.sound_events.emit(SimSoundEvent::RadarEvent {
            radar: RadarEventRequest::new(
                RadarEventType::ImpactSilent,
                centre.0 as u16,
                centre.1 as u16,
            ),
        });
    }
    sim.psychic_dominator.anim = None;
    let second = match &dominator.second_anim {
        Some(anim) => anim.as_deref(),
        None => Some(general.dominator_second_anim.as_str()),
    };
    if let Some(second) = second {
        let at = [
            coords[0],
            coords[1],
            coords[2].wrapping_add(dominator.second_anim_height),
        ];
        sim.psychic_dominator.anim = super::spawn_super_anim(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &mut sim.alpha_shapes,
            rules,
            second,
            at,
        );
    }
    let mut bridge_changed = false;
    let damage = launch.damage().unwrap_or(general.dominator_damage);
    let warhead = match launch.warhead() {
        Some(warhead) => warhead.map(str::to_owned),
        None => Some(general.dominator_warhead.clone()),
    };
    if damage > 0
        && let Some(name) = warhead
        && let Some(warhead) = rules.warhead(&name)
    {
        let [x, y, z] = coords;
        let warhead_id = sim.interner.intern(&name);
        bridge_changed = crate::sim::combat::world_receiver::apply_area_damage(
            sim,
            rules,
            overlay_registry,
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
            damage,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, owner, warhead_id),
            frame_effects,
        )
        .bridge_state_changed;
    }
    let Some(owner) = owner.filter(|_| dominator.capture) else {
        return bridge_changed;
    };
    let range = match launch.range() {
        (width, height) if width < 0.0 && height < 0 => (general.dominator_capture_range as f32, 0),
        range => range,
    };
    let ring = match &dominator.control_anim {
        Some(anim) => anim.as_deref(),
        None => rules.mind_control.perma_controlled_anim.as_deref(),
    };
    let frame = sim.session.binary_frame();
    let mut minions = Vec::new();
    for id in super::protect::area_technos_in_spread(
        &sim.substrate.occupancy,
        &sim.substrate.entities,
        &sim.terrain_objects,
        sim.resolved_terrain.as_ref(),
        range,
        (centre.0 as u16, centre.1 as u16),
    ) {
        let Some(entity) = sim.substrate.entities.get(id) else {
            continue;
        };
        let Some(object) = sim.object_type(entity.type_ref(), rules) else {
            continue;
        };
        let immune = object.immune_to_psionics
                || object
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.psionics_immune(entity.veterancy.raw()));
        let controlled = entity.seldom.mind_control.controller().is_some();
        if crate::sim::superweapon::invulnerability::is_invulnerable(
            entity.invulnerability.as_ref(),
            frame,
        ) || object.balloon_hover
            || crate::sim::movement::air_movement::is_high_flying(
                entity,
                sim.resolved_terrain.as_ref(),
                Some((rules, &sim.interner)),
            )
            || entity.driver_killed()
            || !targeting.affects_house().intersects(ares_house_relation(
                &sim.interner,
                &sim.house_alliances,
                owner,
                entity.owner(),
            ))
            || !super::protect::techno_affected(
                sim.resolved_terrain.as_ref(),
                entity,
                targeting.affects_target(),
            )
            || controlled && !dominator.capture_mind_controlled
            || entity.seldom.mind_control.permanent()
                && !controlled
                && !dominator.capture_perma_mind_controlled
            || immune && !dominator.capture_immune_to_psionics
        {
            continue;
        }
        let foot = entity.category() != crate::map::entities::EntityCategory::Structure;
        sim.ares_dominate(
            id,
            owner,
            dominator.permanent_capture,
            ring,
            rules,
            overlay_registry,
            frame_effects,
        );
        if foot {
            minions.push(id);
        }
    }
    let human = sim
        .houses
        .get(&owner)
        .is_some_and(|house| house.is_controlled_by_human(sim.session.rule_policy()));
    if !human {
        let readiness = crate::sim::mission::authority::LiveReadyInputProvider { rules };
        for id in minions {
            let _ = sim.mission_queue_exact(
                id,
                crate::sim::mission::MissionId::from_known(crate::sim::mission::MissionType::Hunt),
                0,
                frame,
                &readiness,
            );
        }
    }
    bridge_changed
}
