use super::{SimSoundEvent, Simulation, UninitContext};
use crate::map::entities::EntityCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::foot_set_location_marked;
use crate::sim::movement::ground_pose::{ground_surface_z_at, position_world_coord};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::sim_combat_commit::dispatch_unit_lost_events;

pub(crate) enum LivingSinkTrigger {
    PostWarpValidation,
    ParasiteCull,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct SinkingState {
    active: bool,
    sound_edge_seen: bool,

    ice: bool,
}

impl std::hash::Hash for SinkingState {
    fn hash<H: std::hash::Hasher>(&self, state: &mut H) {
        self.active.hash(state);
        self.sound_edge_seen.hash(state);
        if self.ice {
            self.ice.hash(state);
        }
    }
}

impl SinkingState {
    pub fn is_active(self) -> bool {
        self.active
    }

    pub(crate) fn is_default(self) -> bool {
        self == Self::default()
    }

    #[cfg(any(test, feature = "test-support"))]
    fn sound_edge_seen(self) -> bool {
        self.sound_edge_seen
    }

    #[cfg(test)]
    pub(crate) fn is_ice(self) -> bool {
        self.ice
    }
}

impl Simulation {

    #[cfg(any(test, feature = "test-support"))]
    pub fn begin_ship_sinking(&mut self, id: u64) {
        begin_ship_sinking(
            &mut self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            id,
        )
    }
}

pub fn begin_ship_sinking(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    entity.health.set(1);
    entity.lifecycle.restore_alive();
    entity.sinking.active = true;

    call_follow_ups.push(CallFollowUp::Stun { id });
}

pub(crate) fn begin_living_ship_sinking(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    id: u64,
    trigger: LivingSinkTrigger,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    entity.sinking.active = true;

    if matches!(trigger, LivingSinkTrigger::ParasiteCull) {
        let announcement = entities.get(id).and_then(|entity| {
            crate::sim::combat::death_announcement_event(
                interner.object_type(entity.type_ref(), rules)?,
                entity.type_ref(),
                entity.category(),
                entity.position.rx(),
                entity.position.ry(),
                entity.owner(),
                rules.ares_form(),
            )
        });
        if let Some(event) = announcement {
            dispatch_unit_lost_events(&mut *interner, session, &mut *sounds, houses, &[event]);
        }
    }
    call_follow_ups.push(CallFollowUp::Stun { id });
}

pub(crate) fn begin_ice_sinking(
    entities: &mut EntityStore,
    call_follow_ups: &mut CallFollowUps,
    id: u64,
) {
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    entity.sinking.active = true;
    entity.sinking.ice = true;
    call_follow_ups.push(CallFollowUp::Stun { id });
}

impl Simulation {

    pub(crate) fn sinking_edge_sounds(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        let state = entity.sinking;
        if state.active == state.sound_edge_seen {
            return;
        }
        if state.ice {

        } else if state.active {
            let object = interner.object_type(entity.type_ref(), rules);
            let voice = object.and_then(|object| object.voice_sinking.as_deref());
            let sound = object
                .and_then(|object| object.sinking_sound.as_deref())
                .or(rules.general.sinking_sound.as_deref());
            let coord = position_world_coord(&entity.position);
            if let Some(sound_id) = voice {
                sound_events.emit(SimSoundEvent::VocAt {
                    sound_id: rules.sound_name(sound_id),
                    audible_to: None,
                    rx: entity.position.rx(),
                    ry: entity.position.ry(),
                    sub_x: entity.position.sub_x(),
                    sub_y: entity.position.sub_y(),
                    world_z_leptons: coord.z,
                });
            }
            if let Some(sound) = sound {
                sound_events.emit(SimSoundEvent::AnimationStarted {
                    anim_id: id,
                    sound_id: rules.sound_name(sound),
                    world: AnimWorldCoord {
                        x: coord.x,
                        y: coord.y,
                        z: coord.z,
                    },
                });
            }
        } else if !entity.move_sound.is_active() {
            sound_events.emit(SimSoundEvent::ObjectSoundReleased { owner: id });
        }
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.sinking.sound_edge_seen = state.active;
        }
    }

    pub(crate) fn tick_ship_sinking(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        if !matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Aircraft
        ) || !entity.sinking.active
        {
            return false;
        }
        if entity.sinking.ice {
            return self.tick_ice_sinking(id, rules, registry, frame_effects);
        }
        let mut coord = position_world_coord(&entity.position);
        let floor = ground_surface_z_at(
            [coord.x, coord.y],
            entity.on_bridge(),
            self.resolved_terrain.as_ref(),
            None,
        )
        .unwrap_or(0);
        coord.z = coord.z.wrapping_sub(5);

        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            coord,
            rules,
            registry,
        );
        if coord.z.wrapping_sub(floor) < -400 {

            self.record_the_kill(
                id,
                crate::sim::combat::KillSource::Techno(None),
                crate::sim::combat::KillCallback::Terminal,
                UninitContext::new(rules).with_effects(frame_effects),
            );
            self.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
            self.sound_events
                .emit(SimSoundEvent::ObjectSoundReleased { owner: id });
            return true;
        }
        if self.session.binary_frame() & 3 == 0 {

            let y = self.scenario_rng.next_range_i32_inclusive(-170, 170);
            let x = self.scenario_rng.next_range_i32_inclusive(-170, 170);
            let wake = AnimWorldCoord {
                x: coord.x.wrapping_add(x),
                y: coord.y.wrapping_add(y),
                z: floor,
            };
            let type_id = self.interner.intern(&rules.general.wake.name);
            let (rx, ry, sub_x, sub_y, z) = wake.to_cell_sub_z();
            let descriptor = AnimClassSpawnDescriptor {
                draw_flags: 0x600,
                ..AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
            };
            if let Err(error) = spawn_anim_at_world(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                descriptor,
                wake,
            ) {
                log::debug!(
                    "sinking wake [{}] did not construct: {error}",
                    rules.general.wake.name
                );
            }
        }
        false
    }

    fn tick_ice_sinking(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        const DRIFT: [(i32, i32); 8] = [
            (0, -1),
            (1, -1),
            (1, 0),
            (1, 1),
            (0, 1),
            (-1, 1),
            (-1, 0),
            (0, 0),
        ];
        let Some(entity) = self.substrate.entities.get(id) else {
            return false;
        };
        let facing = entity.body_facing_current(self.session.binary_frame());
        let (dx, dy) = DRIFT[super::ice::facing_eighth(facing)];
        let on_bridge = entity.on_bridge();
        let mut coord = position_world_coord(&entity.position);
        coord.x = coord.x.wrapping_add(3 * dx);
        coord.y = coord.y.wrapping_add(3 * dy);
        coord.z = coord.z.wrapping_sub(9);
        foot_set_location_marked(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &mut self.substrate,
            &self.interner,
            &self.session,
            &self.fog,
            &mut self.lifecycle_test_events,
            &mut self.houses,
            &mut self.zone_grid,
            &mut self.path_grid,
            &self.structure_navigation_cells,
            &mut self.resolved_terrain,
            &mut self.overlay_grid,
            &mut self.power_states,
            &self.trigger_runtime,
            id,
            coord,
            rules,
            registry,
        );
        let floor = ground_surface_z_at(
            [coord.x, coord.y],
            on_bridge,
            self.resolved_terrain.as_ref(),
            None,
        )
        .unwrap_or(0);
        if coord.z.wrapping_sub(floor) >= -400 {
            return false;
        }
        self.record_the_kill(
            id,
            crate::sim::combat::KillSource::Techno(None),
            crate::sim::combat::KillCallback::Terminal,
            UninitContext::new(rules).with_effects(frame_effects),
        );
        self.uninit_with_context(id, UninitContext::new(rules).with_effects(frame_effects));
        self.sound_events
            .emit(SimSoundEvent::ObjectSoundReleased { owner: id });
        true
    }
}

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "sinking_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_world_p_s))]
#[path = "aircraft_sinking_tests.rs"]
mod aircraft_tests;
