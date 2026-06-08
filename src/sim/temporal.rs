use serde::{Deserialize, Serialize};

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::rules::warhead_type::WarheadType;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::anim_owner_coords;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::combat::building_death_announcement;
use crate::sim::combat::gattling::gattling_update;
use crate::sim::combat::in_range::assign_target_fire_teardown;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
use crate::sim::movement::assign_null_destination;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::production::unit_in_contact_war_factory;
use crate::sim::projectile::ProjectileStore;
use crate::sim::radar_jammer::remove_radar_jammer;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::AresChronoWarps;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::cost_of;
use crate::sim::world::dispatch_unit_lost_events;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::notify_house_under_attack;
use crate::sim::world::object_deselect;
use crate::sim::world::submit_under_attack_warning;
use crate::sim::world::{FrameEffects, Simulation, UninitContext};

const CHAIN_DEPTH_LIMIT: i32 = 0x32;

const TEMPORAL_ANIM_DRAW_FLAGS: u32 = 0x600;

const SPARKLE_PERIOD_FRAMES: i32 = 24;

const SPARKLE_OFFSET_LEPTONS: i32 = 0x78;

pub(crate) const PORT_ANIM_Z_ADJUST: i32 = -200;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemporalLink {

    target: Option<u64>,

    prev: Option<u64>,

    next: Option<u64>,

    warp_remaining: i32,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TemporalState {

    link: Option<Box<TemporalLink>>,

    head: Option<u64>,
}

impl TemporalState {

    pub fn is_warped(&self) -> bool {
        self.head.is_some()
    }

    pub fn chain_head(&self) -> Option<u64> {
        self.head
    }

    pub fn is_warping_someone(&self) -> bool {
        self.warp_target().is_some()
    }

    pub fn warp_target(&self) -> Option<u64> {
        self.link.as_ref().and_then(|link| link.target)
    }

    pub fn has_link(&self) -> bool {
        self.link.is_some()
    }

    pub fn warp_remaining(&self) -> Option<i32> {
        self.link.as_ref().map(|link| link.warp_remaining)
    }

    pub(crate) fn references(&self) -> impl Iterator<Item = u64> + '_ {
        self.head.into_iter().chain(
            self.link
                .iter()
                .flat_map(|link| link.target.into_iter().chain(link.prev).chain(link.next)),
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn warped_by_for_test(head: u64) -> Self {
        Self {
            link: None,
            head: Some(head),
        }
    }
}

impl GameEntity {

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_temporal_for_test(&mut self, state: TemporalState) {
        let _ = self.note_names();
        self.temporal = state;
        self.set_warped_out(self.temporal.is_warped());
        self.set_building_online_for_test(!self.temporal.is_warped());
    }

    pub fn ai_frozen(&self) -> bool {
        self.is_warped_out()
            || (matches!(
                self.category(),
                EntityCategory::Unit | EntityCategory::Aircraft
            ) && self.temporal.chain_head().is_some()
                && self.is_warping_in())
    }

    pub(crate) fn needs_warp_ai(&self) -> bool {
        self.temporal.chain_head().is_some() || self.is_warped_out() || self.is_warping_in()
    }

    pub fn is_warping_in(&self) -> bool {
        self.teleport_state()
            .is_some_and(|teleport| teleport.warp_in_active())
            || self.chrono_warp().is_some_and(|warp| warp.warping_in())
    }
}

pub(crate) fn init_temporal(object_type: &ObjectType, rules: &RuleSet) -> TemporalState {
    let temporal = crate::sim::combat::combat_weapon::weapon_for_index(object_type, 0, 0)
        .and_then(|record| record.weapon_id)
        .and_then(|weapon_name| rules.weapon(weapon_name))
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_some_and(|warhead| warhead.temporal);
    TemporalState {
        link: temporal.then(Box::<TemporalLink>::default),
        head: None,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum TemporalShotTarget {

    None,

    Cell,

    Object(u64),
}

impl Simulation {
    fn temporal_link(substrate: &ObjectSubstrate, attacker: u64) -> Option<&TemporalLink> {
        substrate
            .entities
            .get(attacker)
            .and_then(|entity| entity.temporal.link.as_deref())
    }

    pub(crate) fn temporal_detonation(
        &mut self,
        firer: u64,
        target: TemporalShotTarget,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if !self.substrate.entities.contains(firer) {
            return;
        }
        let victim = match target {
            TemporalShotTarget::None => return,
            TemporalShotTarget::Cell => None,
            TemporalShotTarget::Object(id) => {
                let Some(entity) = self.substrate.entities.get(id) else {
                    return;
                };
                let foot = matches!(
                    entity.category(),
                    EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
                );
                if foot {
                    use crate::sim::world::display_layers::DisplayLayer;
                    let layer = crate::sim::world::entity_layer(
                        entity,
                        self.resolved_terrain.as_ref(),
                        Some((rules, &self.interner)),
                    );

                    let warpable_layer = layer == DisplayLayer::GROUND
                        || rules.ares()
                            && (layer == DisplayLayer::AIR || layer == DisplayLayer::TOP);
                    if !warpable_layer {
                        return;
                    }
                }
                match entity.bunker.link().installed_in() {
                    Some(bunker) if entity.category() == EntityCategory::Unit => {

                        let requested = Some(crate::sim::combat::TargetKind::Entity(bunker));
                        let stored = crate::sim::mission::concrete_effects::assign_target_stored(
                            &self.substrate.entities,
                            self.terrain_objects.objects(),
                            firer,
                            requested,
                            Some((rules, &self.interner)),
                        );
                        if let Some(firer_entity) = self.substrate.entities.get_mut(firer)
                            && crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                                firer_entity,
                                requested,
                                stored,
                                rules.ares_form(),
                                rules.npatch_fixes(),
                            )
                        {
                            assign_target_fire_teardown(&self.substrate.occupancy, &mut self.substrate.entities, &self.interner, &self.terrain_objects, &self.house_alliances, self.resolved_terrain.as_ref(), self.overlay_grid.as_ref(), self.session.binary_frame(), firer, rules, registry);
                        }

                        Some(bunker)
                    }
                    _ => Some(id),
                }
            }
        };
        if Self::temporal_link(&self.substrate, firer).is_none() {
            return;
        }
        self.temporal_initiate_warp(firer, victim, rules, registry, effects);
    }

    fn temporal_free_target(
        &mut self,
        target: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        if self
            .substrate
            .entities
            .get(target)
            .is_some_and(|entity| entity.spawn_manager().is_some())
        {
            crate::sim::spawn_manager::kill_all_spawns_with_context(
                self,
                target,
                UninitContext::new(rules).with_effects(effects),
            );
        }
        if self
            .substrate
            .entities
            .get(target)
            .is_some_and(|entity| entity.capture_manager().is_some())
        {
            self.free_all_captures(target, rules, registry, effects);
        }
    }

    pub(crate) fn temporal_initiate_warp(
        &mut self,
        attacker: u64,
        target: Option<u64>,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();

        if !ares && let Some(target) = target {
            self.temporal_free_target(target, rules, registry, effects);
        }

        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            attacker,
            ares,
        );
        let Some(target) = target else {
            return;
        };
        if !can_warp_target(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.ares_chrono_warps,
            self.session.binary_frame(),
            target,
            rules,
        ) {
            return;
        }

        if ares {
            self.temporal_free_target(target, rules, registry, effects);
            self.substrate.ares_prism_remove_from_network(target, true);
        }

        if self
            .substrate
            .entities
            .get(attacker)
            .is_none_or(|entity| entity.temporal.head.is_some())
        {
            return;
        }
        let Some((existing_head, strength)) = self.substrate.entities.get(target).map(|entity| {
            (
                entity.temporal.head,
                self.object_type(entity.type_ref(), rules)
                    .map_or(0, |object| object.strength),
            )
        }) else {
            return;
        };
        if let Some(link) = self.substrate.temporal_link_mut(attacker) {
            link.target = Some(target);
        }
        match existing_head {
            None => {

                let warp = strength.wrapping_mul(10);
                let warp = if ares {
                    ares_health_factor_warp(
                        &self.substrate.entities,
                        &self.interner,
                        attacker,
                        target,
                        strength,
                        warp,
                        rules,
                    )
                } else {
                    warp
                };
                self.substrate.set_temporal_head(target, attacker);
                if let Some(link) = self.substrate.temporal_link_mut(attacker) {
                    link.warp_remaining = warp;
                }
                temporal_warp_start_notice(
                    &self.substrate.entities,
                    &mut self.substrate.call_follow_ups,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    &self.super_weapons,
                    target,
                    rules,
                    effects,
                );

                self.apply_call_follow_ups(rules, effects);
            }
            Some(head) => {

                let head_next =
                    Self::temporal_link(&self.substrate, head).and_then(|link| link.next);
                if let Some(link) = self.substrate.temporal_link_mut(attacker) {
                    link.prev = Some(head);
                    link.next = head_next;
                }
                if let Some(link) = self.substrate.temporal_link_mut(head) {
                    link.next = Some(attacker);
                }
                if let Some(next) = head_next
                    && let Some(link) = self.substrate.temporal_link_mut(next)
                {
                    link.prev = Some(attacker);
                }
            }
        }

        if let Some(entity) = self.substrate.entities.get_mut(target) {
            entity.set_warped_out(true);
        }

        if self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| self.object_type(entity.type_ref(), rules))
            .is_some_and(|object| object.is_gattling)
        {
            gattling_update(
                &mut self.substrate.entities,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.sound_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                &self.super_weapons,
                target,
                rules,
                1,
                effects,
            );
        }

        if let Some(owner) = self.substrate.entities.get(target).and_then(|entity| {
            (entity.category() == EntityCategory::Structure).then_some(entity.owner())
        }) {
            Self::invalidate_house_power(&self.houses, &mut self.power_states, owner, false);
            self.substrate
                .set_building_online_for_temporal(target, false, ares);
            self.houses.request_house_tech_tree_recheck(owner);
        }

        Self::temporal_release_if_warping(
            &mut self.substrate,
            &mut self.houses,
            &mut self.power_states,
            target,
            ares,
        );

        if self.session.current_house().is_some() {
            object_deselect(
                &mut self.substrate.entities,
                &mut self.lifecycle_outputs,
                target,
            );
        }
    }
}

fn temporal_warp_start_notice(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    super_weapons: &SuperWeapons,
    target: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(entity) = entities.get(target) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let notify_house = match entity.category() {
        EntityCategory::Unit if object.harvester => false,
        EntityCategory::Structure if !object.insignificant && !object.is_1x1_with_undeploy() => {

            true
        }
        _ => return,
    };

    let Some((rx, ry, _, _)) = crate::sim::combat::resolve_target_coords(
        &crate::sim::combat::TargetKind::Entity(target),
        entities,
        terrain_objects,
        terrain,
    ) else {
        return;
    };
    let event = crate::sim::combat::UnderAttackEvent {
        rx,
        ry,
        owner: entity.owner(),
        victim_type: entity.type_ref(),
        own_alert: true,
        line: if notify_house {
            crate::sim::combat::UnderAttackLine::House { allies: true }
        } else {
            crate::sim::combat::UnderAttackLine::OreMiner
        },
    };
    if notify_house {
        notify_house_under_attack(
            entities,
            call_follow_ups,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            terrain,
            super_weapons,
            event,
            rules,
            effects,
        );
        return;
    }

    submit_under_attack_warning(
        entities,
        interner,
        session,
        fog,
        alliances,
        &mut *sounds,
        houses,
        terrain,
        super_weapons,
        event,
        rules,
        effects,
    );
}

fn can_warp_target(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    ares_chrono_warps: &AresChronoWarps,
    binary_frame: u32,
    target: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(target) else {
        return false;
    };

    let object = interner.object_type(entity.type_ref(), rules);
    let unwarpable = object.is_none_or(|object| {
        !object.warpable
            || (rules.ares_form()
                && object
                    .promotion_abilities()
                    .is_some_and(|abilities| abilities.unwarpable(entity.veterancy.raw())))
    });
    if unwarpable {
        return false;
    }
    if crate::sim::superweapon::invulnerability::is_invulnerable(
        entity.invulnerability.as_ref(),
        binary_frame,
    ) {
        return false;
    }
    if rules.ares_form() {
        if ares_chrono_warps.about_to_chronoshift(target) {
            return false;
        }
        let naval_factory = entity
            .seldom
            .radio_contacts
            .slot(0)
            .and_then(|contact| entities.get(contact))
            .and_then(|factory| interner.object_type(factory.type_ref(), rules))
            .is_some_and(|factory| factory.naval);
        if naval_factory {
            return true;
        }
    }
    !unit_in_contact_war_factory(occupancy, entities, interner, target, rules)
}

impl Simulation {

    fn temporal_update_head(
        &mut self,
        head: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {

        let Some(link) = Self::temporal_link(&self.substrate, head).copied() else {
            return;
        };

        if let Some(target) = link.target
            && link.prev.is_some()
            && self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.temporal.head == Some(head))
        {
            self.substrate.clear_temporal_target(target);
            temporal_clear_linked_list(&mut self.substrate, head, rules, effects);
            self.apply_call_follow_ups(rules, effects);
            return;
        }

        if let Some(target) = link.target
            && in_open_transport(&self.substrate.entities, head)
            && let (Some(owner), Some(victim)) = (
                anim_owner_coords(
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    head,
                ),
                anim_owner_coords(
                    &self.substrate.entities,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    target,
                ),
            )
        {
            let distance = crate::util::native_x87::distance_3d_leptons(
                [victim.x, victim.y, victim.z],
                [owner.x, owner.y, owner.z],
            );
            if distance
                > rules
                    .combat_damage
                    .open_topped_warp_distance
                    .wrapping_mul(256)
            {
                Self::temporal_let_go(
                    &mut self.substrate,
                    &mut self.houses,
                    &mut self.power_states,
                    head,
                    rules.ares_form(),
                );
                return;
            }
        }

        if rules.ares_form()
            && let Some(target) = link.target
        {
            remove_radar_jammer(&mut self.substrate.entities, &mut self.power_states, target);
        }

        let chain = link.next.map_or(0, |next| {
            temporal_chain_damage(&self.substrate, &self.interner, next, 1, rules)
        });
        let damage = temporal_owner_damage(&self.substrate.entities, &self.interner, head, rules);
        let remaining = link.warp_remaining.wrapping_sub(damage.wrapping_add(chain));
        if let Some(stored) = self.substrate.temporal_link_mut(head) {
            stored.warp_remaining = remaining;
        }

        #[cfg(feature = "phobos")]
        if let Some(target) = link.target {
            crate::sim::shield::enter_temporal(
                &mut self.substrate,
                target,
                self.session.binary_frame() as i32,
            );
        }
        if remaining > 0 {
            return;
        }
        self.temporal_erase(head, link.target, rules, registry, effects);
    }
}

fn temporal_chain_damage(
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    attacker: u64,
    depth: i32,
    rules: &RuleSet,
) -> i32 {
    let rest = match Simulation::temporal_link(substrate, attacker).and_then(|link| link.next) {
        Some(next) if depth <= CHAIN_DEPTH_LIMIT => {
            temporal_chain_damage(substrate, interner, next, depth.wrapping_add(1), rules)
        }
        _ => 0,
    };
    temporal_owner_damage(&substrate.entities, interner, attacker, rules).wrapping_add(rest)
}

fn temporal_owner_damage(
    entities: &EntityStore,
    interner: &StringInterner,
    attacker: u64,
    rules: &RuleSet,
) -> i32 {
    let Some(entity) = entities.get(attacker) else {
        return 0;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    let facts = crate::sim::combat::combat_weapon::attacker_facts(entity, object);
    let index = crate::sim::combat::combat_weapon::what_weapon_should_i_use(
        rules,
        object,
        &facts,
        None,
        |index| {
            crate::sim::combat::combat_weapon::get_weapon(
                entity, object, index, entities, rules, interner,
            )
        },
    );
    crate::sim::combat::combat_weapon::get_weapon(entity, object, index, entities, rules, interner)
        .map_or(0, |weapon| weapon.damage)
}

fn in_open_transport(entities: &EntityStore, attacker: u64) -> bool {
    entities
        .get(attacker)
        .is_some_and(|entity| entity.passenger_role().in_open_transport())
}

impl Simulation {

    fn temporal_erase(
        &mut self,
        head: u64,
        target: Option<u64>,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        let Some(target) = target.filter(|&target| self.substrate.entities.contains(target)) else {

            self.substrate.temporal_clear_fields(head);
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate.temporal_clear_fields(head);
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        };

        let warp_combat = if ares {
            ares_warp_warhead(&self.substrate.entities, &self.interner, head, rules)
                .and_then(WarheadType::ares_combat)
        } else {
            None
        };
        let warp_away = match warp_combat {
            Some(combat) => combat.temporal_warp_away(&rules.general.warp_away.name),
            None => Some(rules.general.warp_away.name.as_str()),
        };
        if let Some(entity) = self.substrate.entities.get(target)
            && let Some(warp_away) = warp_away
        {
            let location = location_coord(entity);
            spawn_once_anim(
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
                warp_away,
                location,
                None,
                rules,
            );
        }

        let unit_lost_suppressed = if ares {
            warp_combat.is_some_and(|combat| combat.unit_lost_suppress())
        } else {

            if !rules.npatch_fixes() {
                temporal_veterancy(
                    &mut self.substrate.entities,
                    &self.interner,
                    &self.houses,
                    head,
                    target,
                    rules,
                );
            }
            false
        };
        let Some(category) = self
            .substrate
            .entities
            .get(target)
            .map(|entity| entity.category())
        else {
            return;
        };
        if category == EntityCategory::Structure {

            if ares {
                self.ares_kill_tunnel_feet_if_last(
                    target,
                    Some(head),
                    UninitContext::new(rules).with_effects(effects),
                );
            }

            if self
                .substrate
                .entities
                .get(target)
                .is_some_and(|entity| entity.passenger_role().occupants().count() > 0)
            {
                crate::sim::passenger::garrison_eject::kill_building_occupants(
                    self,
                    target,
                    None,
                    UninitContext::new(rules).with_effects(effects),
                );
            }

            self.scalar_delete_building_cargo(
                target,
                UninitContext::new(rules).with_effects(effects),
                1,
            );

            crate::sim::docking::bunker_link::release_sell_destroy(
                self.playfield_bounds(),
                self.playfield_size_height(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &self.houses,
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_tunnels,
                self.session.binary_frame(),
                target,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }

        if let Some(bunker) = self
            .substrate
            .entities
            .get(target)
            .and_then(|entity| entity.bunker.link().installed_in())
            && self
                .substrate
                .entities
                .get(bunker)
                .is_some_and(|building| building.category() == EntityCategory::Structure)
        {
            crate::sim::docking::bunker_link::clear_bunker(self, bunker, rules);
        }

        self.free_slaves(target, Some(head), None, rules, registry, effects);

        if ares
            && let Some(weapon) =
                ares_warp_weapon(&self.substrate.entities, &self.interner, head, rules)
            && weapon.ares_abductor.temporal
            && self.ares_conduct_abduction(head, target, weapon, rules, registry, effects)
        {
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            self.substrate.temporal_clear_fields(head);
            temporal_owner_idle(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                head,
            );
            self.apply_call_follow_ups(rules, effects);
            return;
        }
        if category == EntityCategory::Structure {

            building_death_announcement(
                &self.substrate.entities,
                &self.substrate.voxel_anims,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.trigger_effects,
                &mut self.sound_events,
                &self.houses,
                self.resolved_terrain.as_ref(),
                target,
                true,
                unit_lost_suppressed,
                rules,
            );
        } else if !unit_lost_suppressed
            && let Some(entity) = self.substrate.entities.get(target)
            && let Some(object) = self.object_type(entity.type_ref(), rules)
            && let Some(event) = crate::sim::combat::death_announcement_event(
                object,
                entity.type_ref(),
                category,
                entity.position.rx(),
                entity.position.ry(),
                entity.owner(),
                ares,
            )
        {

            dispatch_unit_lost_events(
                &mut self.interner,
                &self.session,
                &mut self.sound_events,
                &self.houses,
                &[event],
            );
        }

        self.record_the_kill(
            target,
            crate::sim::combat::KillSource::Techno(Some(head)),
            crate::sim::combat::KillCallback::Terminal,
            UninitContext::new(rules).with_effects(effects),
        );
        let target_owner = self.substrate.entities.get(target).map(GameEntity::owner);

        self.uninit_with_context(target, UninitContext::new(rules).with_effects(effects));

        if category == EntityCategory::Structure
            && let Some(owner) = target_owner
        {
            self.houses.request_house_tech_tree_recheck(owner);
        }

        temporal_owner_idle(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            head,
        );
        self.apply_call_follow_ups(rules, effects);
        self.substrate.temporal_clear_fields(head);
        temporal_owner_idle(
            &self.substrate.entities,
            &mut self.substrate.call_follow_ups,
            head,
        );
        self.apply_call_follow_ups(rules, effects);
    }
}

fn ares_warp_warhead<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &'r RuleSet,
) -> Option<&'r WarheadType> {
    rules.warhead(
        ares_warp_weapon(entities, interner, owner, rules)?
            .warhead
            .as_deref()?,
    )
}

fn ares_warp_weapon<'r>(
    entities: &EntityStore,
    interner: &StringInterner,
    owner: u64,
    rules: &'r RuleSet,
) -> Option<&'r crate::rules::weapon_type::WeaponType> {
    let entity = entities.get(owner)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let count = if object.turret_count > 0 {
        object.weapon_count.max(0) as usize
    } else {
        2
    };
    let temporal = |weapon: Option<&str>| {
        weapon
            .and_then(|weapon| rules.weapon(weapon))
            .and_then(|weapon| weapon.warhead.as_deref())
            .and_then(|warhead| rules.warhead(warhead))
            .is_some_and(|warhead| warhead.temporal)
    };
    let slot = (0..count)
        .find(|&slot| temporal(object.weapon_at(slot)) || temporal(object.elite_weapon_at(slot)))
        .unwrap_or(0);
    crate::sim::combat::combat_weapon::get_weapon(
        entity,
        object,
        slot as i32,
        entities,
        rules,
        interner,
    )
}

fn ares_health_factor_warp(
    entities: &EntityStore,
    interner: &StringInterner,
    attacker: u64,
    target: u64,
    strength: i32,
    warp: i32,
    rules: &RuleSet,
) -> i32 {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
    let Some(combat) =
        ares_warp_warhead(entities, interner, attacker, rules).and_then(WarheadType::ares_combat)
    else {
        return warp;
    };
    let health = entities
        .get(target)
        .map_or(0, |entity| entity.health.current());
    let one = || X87::load_f64(NativeF64Bits::ONE);
    let factor = X87::mul(
        X87::sub(
            one(),
            X87::div(X87::load_i32(health), X87::load_i32(strength)),
        ),
        X87::load_f64(combat.temporal_health_factor()),
    );
    let value = X87::add(
        X87::mul(factor, X87::load_f64(NativeF64Bits::from_bits(0))),
        X87::mul(X87::sub(one(), factor), X87::load_i32(warp)),
    );
    if X87::compare(value, one()) == MaskedX87Ordering::Greater {
        X87::ftol_i32_low_masked(value)
    } else {
        1
    }
}

fn temporal_veterancy(
    entities: &mut EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    attacker: u64,
    target: u64,
    rules: &RuleSet,
) {
    let (Some(attacker_entity), Some(target_entity)) =
        (entities.get(attacker), entities.get(target))
    else {
        return;
    };
    let (Some(owner_type), Some(target_type)) = (
        interner.object_type(attacker_entity.type_ref(), rules),
        interner.object_type(target_entity.type_ref(), rules),
    ) else {
        return;
    };
    if !owner_type.trainable {
        return;
    }
    let (owner_cost, target_cost) = (
        cost_of(interner, houses, attacker_entity.owner(), owner_type, rules),
        cost_of(interner, houses, target_entity.owner(), target_type, rules),
    );
    if let Some(attacker_entity) = entities.get_mut(attacker) {
        attacker_entity.veterancy.award_kill(
            owner_cost,
            target_cost,
            true,
            rules.general.veteran_ratio,
            rules.general.veteran_cap,
        );
    }
}

fn temporal_owner_idle(entities: &EntityStore, call_follow_ups: &mut CallFollowUps, attacker: u64) {
    #[cfg(any(test, feature = "test-support"))]
    IDLE_TRACE.with(|trace| trace.borrow_mut().push(attacker));
    if entities.get(attacker).is_some_and(|entity| {
        matches!(
            entity.category(),
            EntityCategory::Unit | EntityCategory::Infantry
        )
    }) {
        call_follow_ups.idle(attacker);
    }
}

impl Simulation {

    pub(crate) fn temporal_release_if_warping(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        power_states: &mut PowerStates,
        attacker: u64,
        ares: bool,
    ) {
        if substrate
            .entities
            .get(attacker)
            .is_some_and(|entity| entity.temporal.is_warping_someone())
        {
            Self::temporal_let_go(substrate, houses, power_states, attacker, ares);
        }
    }

    pub(crate) fn temporal_let_go(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        power_states: &mut PowerStates,
        attacker: u64,
        ares: bool,
    ) {

        let Some(link) = Self::temporal_link(substrate, attacker).copied() else {
            return;
        };
        match link.prev {
            None => {
                if let Some(next) = link.next {
                    if let Some(target) = link.target {
                        substrate.set_temporal_head(target, next);
                    }
                    if let Some(next_link) = substrate.temporal_link_mut(next) {
                        next_link.prev = None;
                        next_link.warp_remaining = link.warp_remaining;
                    }
                } else if let Some(target) = link.target {
                    substrate.clear_temporal_target(target);
                    substrate.set_building_online_for_temporal(target, true, ares);
                    if let Some(owner) = substrate.entities.get(target).and_then(|entity| {
                        (entity.category() == EntityCategory::Structure).then_some(entity.owner())
                    }) {
                        Self::invalidate_house_power(&*houses, power_states, owner, false);
                        houses.request_house_tech_tree_recheck(owner);
                    }
                }
            }
            Some(prev) => {
                if let Some(next) = link.next
                    && let Some(next_link) = substrate.temporal_link_mut(next)
                {
                    next_link.prev = Some(prev);
                }
                if let Some(prev_link) = substrate.temporal_link_mut(prev) {
                    prev_link.next = link.next;
                }
            }
        }
        substrate.temporal_clear_fields(attacker);
    }
}

pub(crate) fn temporal_clear_linked_list(
    substrate: &mut ObjectSubstrate,
    attacker: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {

    let Some(target) =
        Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.target)
    else {
        return;
    };
    substrate.clear_temporal_target(target);

    if let Some(stored) = substrate.temporal_link_mut(attacker) {
        stored.target = None;
    }
    if let Some(next) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.next)
    {
        if let Some(next_link) = substrate.temporal_link_mut(next)
            && next_link.prev == Some(attacker)
        {
            next_link.prev = None;
        }
        temporal_clear_linked_list(substrate, next, rules, effects);
    }

    if let Some(prev) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.prev)
    {
        if let Some(prev_link) = substrate.temporal_link_mut(prev)
            && prev_link.next == Some(attacker)
        {
            prev_link.next = None;
        }
        temporal_clear_linked_list(substrate, prev, rules, effects);
    }
    substrate.temporal_clear_fields(attacker);

    temporal_owner_idle(
        &substrate.entities,
        &mut substrate.call_follow_ups,
        attacker,
    );
}

pub(crate) fn temporal_release_chain_no_idle(
    substrate: &mut ObjectSubstrate,
    attacker: u64,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    let Some(target) = Simulation::temporal_link(&*substrate, attacker).map(|link| link.target)
    else {
        return;
    };
    if let Some(target) = target {

        substrate.clear_temporal_target(target);
        if let Some(stored) = substrate.temporal_link_mut(attacker) {
            stored.target = None;
        }
    }
    if let Some(next) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.next)
    {
        if let Some(next_link) = substrate.temporal_link_mut(next)
            && next_link.prev == Some(attacker)
        {
            next_link.prev = None;
        }
        temporal_clear_linked_list(substrate, next, rules, effects);
    }
    if let Some(prev) = Simulation::temporal_link(&*substrate, attacker).and_then(|link| link.prev)
    {
        if let Some(prev_link) = substrate.temporal_link_mut(prev)
            && prev_link.next == Some(attacker)
        {
            prev_link.next = None;
        }
        temporal_clear_linked_list(substrate, prev, rules, effects);
    }
    substrate.temporal_clear_fields(attacker);
}

pub(crate) fn temporal_pointer_expired(
    substrate: &mut ObjectSubstrate,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    listener: u64,
    expired: u64,
    rules: &RuleSet,
) {
    let Some(target) = Simulation::temporal_link(&*substrate, listener).map(|link| link.target)
    else {
        return;
    };
    if expired == listener {
        Simulation::temporal_let_go(
            &mut *substrate,
            &mut *houses,
            &mut *power_states,
            listener,
            rules.ares_form(),
        );
    } else if target == Some(expired) {
        substrate.temporal_clear_fields(listener);
        temporal_owner_idle(
            &substrate.entities,
            &mut substrate.call_follow_ups,
            listener,
        );
    }
}

impl Simulation {

    pub(crate) fn temporal_remove_gunner(
        substrate: &mut ObjectSubstrate,
        houses: &mut Houses,
        power_states: &mut PowerStates,
        ifv: u64,
        gunner: u64,
        ares: bool,
    ) -> bool {
        if !substrate.temporal_move_link(ifv, gunner) {
            return false;
        }
        Self::temporal_release_if_warping(substrate, houses, power_states, gunner, ares);
        true
    }

    pub(crate) fn spawn_once_anim(
        &mut self,
        anim_name: &str,
        coord: AnimWorldCoord,
        z_adjust: Option<i32>,
        rules: &RuleSet,
    ) {
        spawn_once_anim(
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
            anim_name,
            coord,
            z_adjust,
            rules,
        )
    }
}

pub(crate) fn spawn_once_anim(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    anim_name: &str,
    coord: AnimWorldCoord,
    z_adjust: Option<i32>,
    rules: &RuleSet,
) {
    if anim_name.is_empty() {
        return;
    }
    let type_id = interner.intern(anim_name);
    let (rx, ry, sub_x, sub_y, z) = coord.to_cell_sub_z();
    let descriptor = crate::sim::components::AnimClassSpawnDescriptor {
        delay: 0,
        loop_count: 1,
        draw_flags: TEMPORAL_ANIM_DRAW_FLAGS,
        z_adjust: 0,
        reverse: false,
        ..crate::sim::components::AnimClassSpawnDescriptor::new(type_id, rx, ry, sub_x, sub_y, z)
    };
    let anim = match spawn_anim_at_world(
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
        descriptor,
        coord,
    ) {
        Ok(anim) => anim,
        Err(error) => {
            log::debug!("anim [{anim_name}] did not construct: {error}");
            return;
        }
    };
    if let Some(z_adjust) = z_adjust {
        substrate.set_anim_z_adjust(anim, z_adjust);
    }
}

impl Simulation {

    pub(crate) fn temporal_ai_prologue(
        &mut self,
        id: u64,
        rules: &RuleSet,
        ctx: &mut crate::sim::world::ObjectAiCtx<'_>,
        bridge_state_changed: &mut bool,
    ) -> bool {
        let registry = ctx.overlay_registry;
        let Some((category, untouched)) = self
            .substrate
            .entities
            .get(id)
            .map(|entity| (entity.category(), !entity.needs_warp_ai()))
        else {
            return true;
        };

        if untouched {
            return false;
        }

        if category == EntityCategory::Infantry {
            warp_foot_sparkle(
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
                id,
                rules,
            );
        }
        if let Some(head) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity.temporal.head)
        {
            self.temporal_update_head(head, rules, registry, &mut ctx.effects);
        }
        if matches!(category, EntityCategory::Unit | EntityCategory::Aircraft) {
            warp_foot_sparkle(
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
                id,
                rules,
            );
        }
        if category != EntityCategory::Structure
            && self.substrate.entities.get(id).is_some_and(|entity| {
                entity.is_warping_in() || (entity.is_warped_out() && entity.chrono_warp_latch())
            })
        {
            if self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.active_chrono_warp().is_some())
            {
                match self.process_chrono_warp(id, rules, ctx) {
                    Ok(changed) => *bridge_state_changed |= changed,
                    Err(error) => log::warn!("chrono warp {id} prologue Process: {}", error.cause),
                }
            } else {

                self.process_teleport(id, rules, ctx);
            }
            if self
                .substrate
                .entities
                .get(id)
                .is_none_or(|entity| entity.death.is_dying() || !entity.lifecycle.object_alive())
            {
                return true;
            }
        }
        if !self
            .substrate
            .entities
            .get(id)
            .is_some_and(GameEntity::ai_frozen)
        {
            return false;
        }
        if category == EntityCategory::Structure {
            temporal_building_sparkle(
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
                id,
                rules,
            );
        }

        if self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.attack_target.target().is_some())
        {

            let _ = self.assign_target_represented(id, None, rules, &mut ctx.effects);
        }
        let clears_destination = category != EntityCategory::Structure
            && self
                .substrate
                .entities
                .get(id)
                .is_some_and(|entity| entity.navigation.nav_com().is_some());
        if clears_destination {
            assign_null_destination(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &self.terrain_objects,
                &self.session,
                &self.debug_tools,
                &mut self.scenario_rng,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                &self.path_grid,
                &self.resolved_terrain,
                &self.shared_cell_dummy,
                self.overlay_grid.as_ref(),
                &self.ares_firestorm,
                &self.ares_tunnels,
                &self.trigger_runtime,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, &mut ctx.effects);
        }
        true
    }
}

fn warp_foot_sparkle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if !(entity.is_warped_out() || entity.is_warping_in())
        || !sparkle_frame(session.binary_frame(), 0)
    {
        return;
    }
    let offset = if entity.category() == EntityCategory::Aircraft {
        0
    } else {
        SPARKLE_OFFSET_LEPTONS
    };
    let location = location_coord(entity);
    let coord = AnimWorldCoord {
        x: location.x.wrapping_add(offset),
        y: location.y.wrapping_add(offset),
        z: location.z,
    };
    spawn_once_anim(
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
        &rules.general.chrono_sparkle1.name,
        coord,
        None,
        rules,
    );
}

fn temporal_building_sparkle(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return;
    };
    let frame = session.binary_frame();
    let location = location_coord(entity);
    let name = &rules.general.chrono_sparkle1.name;
    let ports = object.max_number_occupants;
    if ports == 0 {
        if sparkle_frame(frame, 0) {
            spawn_once_anim(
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
                name,
                location,
                None,
                rules,
            );
        }
        return;
    }
    for port in 0..ports {
        if !sparkle_frame(frame, port) {
            continue;
        }
        if let Some(coord) =
            occupant_port_coord(&substrate.entities, &*interner, id, port as usize, rules)
        {
            spawn_once_anim(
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
                name,
                coord,
                Some(PORT_ANIM_Z_ADJUST),
                rules,
            );
        }
    }
}

pub(crate) fn occupant_port_coord(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    port: usize,
    rules: &RuleSet,
) -> Option<AnimWorldCoord> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let location = location_coord(entity);
    let (px, py) = rules
        .art()
        .get(&object.image)
        .or_else(|| rules.art().get(&object.id))
        .and_then(|art| art.muzzle_flash_positions.get(port).copied())
        .unwrap_or((0, 0));
    let (dx, dy) =
        crate::util::pixel_conversion::PixelConversionBounds::isometric_pixel_to_leptons(px, py);
    let (base, _) = crate::sim::movement::ground_pose::building_render_order_parts(
        crate::sim::components::DriveCoord {
            x: location.x,
            y: location.y,
            z: location.z,
        },
        false,
        false,
    );
    Some(AnimWorldCoord {
        x: base.x.wrapping_add(dx),
        y: base.y.wrapping_add(dy),
        z: base.z,
    })
}

impl crate::sim::world::ObjectSubstrate {

    fn temporal_link_mut(&mut self, attacker: u64) -> Option<&mut TemporalLink> {
        self.entities.get_mut(attacker).and_then(|entity| {
            let _ = entity.note_names();
            entity.temporal.link.as_deref_mut()
        })
    }

    fn set_temporal_head(&mut self, target: u64, head: u64) {
        if let Some(entity) = self.entities.get_mut(target) {
            entity.temporal.head = Some(head);
        }
    }

    fn clear_temporal_target(&mut self, target: u64) {
        if let Some(entity) = self.entities.get_mut(target) {
            entity.temporal.head = None;
            entity.set_warped_out(false);
        }
    }
    fn temporal_clear_fields(&mut self, attacker: u64) {
        if let Some(link) = self.temporal_link_mut(attacker) {
            link.target = None;
            link.next = None;
            link.prev = None;
        }
    }

    pub(crate) fn temporal_receive_gunner(&mut self, ifv: u64, gunner: u64) -> bool {
        self.temporal_move_link(gunner, ifv)
    }

    fn temporal_move_link(&mut self, from: u64, to: u64) -> bool {
        if !self.entities.contains(to) {
            return false;
        }
        let Some(link) = self
            .entities
            .get_mut(from)
            .and_then(|entity| entity.temporal.link.take())
        else {
            return false;
        };
        if let Some(target) = link.target
            && self
                .entities
                .get(target)
                .is_some_and(|entity| entity.temporal.head == Some(from))
        {
            self.set_temporal_head(target, to);
        }
        if let Some(prev) = link.prev
            && let Some(prev_link) = self.temporal_link_mut(prev)
        {
            prev_link.next = Some(to);
        }
        if let Some(next) = link.next
            && let Some(next_link) = self.temporal_link_mut(next)
        {
            next_link.prev = Some(to);
        }
        if let Some(entity) = self.entities.get_mut(to) {

            let _ = entity.note_names();
            entity.temporal.link = Some(link);
        }
        true
    }
}

#[cfg(any(test, feature = "test-support"))]
thread_local! {

    static IDLE_TRACE: std::cell::RefCell<Vec<u64>> = const { std::cell::RefCell::new(Vec::new()) };
}

#[cfg(any(test, feature = "test-support"))]
fn take_idle_trace() -> Vec<u64> {
    IDLE_TRACE.with(|trace| std::mem::take(&mut *trace.borrow_mut()))
}

fn sparkle_frame(frame: u32, phase: u32) -> bool {
    (frame as i32).wrapping_add(phase as i32) % SPARKLE_PERIOD_FRAMES == 0
}

fn location_coord(entity: &GameEntity) -> AnimWorldCoord {
    let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
    AnimWorldCoord {
        x: coord.x,
        y: coord.y,
        z: coord.z,
    }
}

#[cfg(all(test, tests_sim_t_z))]
#[path = "temporal_tests.rs"]
mod tests;

#[cfg(all(test, tests_sim_t_z))]
#[path = "temporal_cargo_disposal_tests.rs"]
mod cargo_disposal_tests;
