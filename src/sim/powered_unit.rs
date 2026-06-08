use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::building_power::ares_update_factory_queues;
use crate::sim::entity_store::{DescendingIds, EntityStore};
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::foot_stop_driver;
use crate::sim::movement::ground_pose::object_location;
use crate::sim::movement::locomotion::power::locomotor_power_off;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::particles::spawn::spawn_particle_system;
use crate::sim::powered_by::ares_is_powered;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::entity_object_type;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::sim::world::lifecycle::object_placement_scope_active;
use crate::sim::world::object_deselect;
use crate::sim::world::techno_select;
use crate::sim::world::{FrameEffects, SimSoundEvent, Simulation};

pub(crate) const EVA_ROBOT_TANKS_OFFLINE: &str = "EVA_RobotTanksOffline";

pub(crate) const EVA_ROBOT_TANKS_BACK_ONLINE: &str = "EVA_RobotTanksBackOnline";

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct PoweredCenter {
    counted: bool,
}

impl PoweredCenter {

    pub(crate) const fn is_counted(self) -> bool {
        self.counted
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, counted: bool) {
        self.counted = counted;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub struct Deactivation {
    offline: bool,
}

impl Deactivation {

    pub const fn is_offline(self) -> bool {
        self.offline
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_for_test(&mut self, offline: bool) {
        self.offline = offline;
    }
}

impl Simulation {

    pub(crate) fn powered_center_edge(
        &mut self,
        id: u64,
        operational: bool,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(building) = self.substrate.entities.get(id) else {
            return;
        };
        let Some(powers_unit) = self
            .object_type(building.type_ref(), rules)
            .and_then(|object| object.powers_unit.as_deref())
        else {
            return;
        };
        if building.building.building_powered_center.is_counted() == operational {
            return;
        }
        let owner = building.owner();
        self.substrate
            .entities
            .get_mut(id)
            .expect("same building")
            .building
            .building_powered_center
            .counted = operational;
        if operational {
            self.house_gained_powered_center(owner, powers_unit, rules, effects);
        } else {
            self.house_lost_powered_center(owner, Some(powers_unit), rules, effects);
        }
    }

    pub(super) fn powered_center_removed(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(building) = self.substrate.entities.get(id) else {
            return;
        };
        if building.category() != EntityCategory::Structure
            || !building.building.building_powered_center.is_counted()
        {
            return;
        }
        let owner = building.owner();
        let unit_type = self
            .object_type(building.type_ref(), rules)
            .and_then(|object| object.powers_unit.as_deref());
        self.substrate
            .entities
            .get_mut(id)
            .expect("same building")
            .building
            .building_powered_center
            .counted = false;
        self.house_lost_powered_center(owner, unit_type, rules, effects);
    }

    fn house_gained_powered_center(
        &mut self,
        owner: InternedId,
        unit_type: &str,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        if house.gain_powered_center() != 1 {
            return;
        }
        let mut units = PoweredUnits::new(owner, unit_type);
        let mut matched = false;
        while let Some(id) = units.next(&self.substrate.entities, &self.interner) {
            self.techno_reactivate(id, rules, effects);
            matched = true;
        }
        if matched {
            self.sound_events.emit(SimSoundEvent::HouseEva {
                owner,
                event: EVA_ROBOT_TANKS_BACK_ONLINE,
            });
        }
    }

    fn house_lost_powered_center(
        &mut self,
        owner: InternedId,
        unit_type: Option<&str>,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(house) = self.houses.get_mut(&owner) else {
            return;
        };
        if house.lose_powered_center() != 0 {
            return;
        }
        let Some(unit_type) = unit_type else {
            return;
        };
        let mut units = PoweredUnits::new(owner, unit_type);
        let mut matched = false;
        while let Some(id) = units.next(&self.substrate.entities, &self.interner) {
            self.techno_deactivate(id, rules, effects);
            matched = true;
        }
        if matched {
            self.sound_events.emit(SimSoundEvent::HouseEva {
                owner,
                event: EVA_ROBOT_TANKS_OFFLINE,
            });
        }
    }

    #[cfg(test)]
    pub(crate) fn has_powered_center(&self, owner: InternedId) -> bool {
        has_powered_center(&self.houses, owner)
    }
}

struct PoweredUnits<'t> {
    units: DescendingIds,
    owner: InternedId,
    unit_type: &'t str,
}

impl<'t> PoweredUnits<'t> {
    fn new(owner: InternedId, unit_type: &'t str) -> Self {
        Self {
            units: EntityStore::descending_ids(|category| category == EntityCategory::Unit),
            owner,
            unit_type,
        }
    }

    fn next(&mut self, entities: &EntityStore, interner: &StringInterner) -> Option<u64> {
        while let Some(id) = self.units.next(entities) {
            let Some(entity) = entities.get(id) else {
                continue;
            };
            if entity.owner() == self.owner
                && interner
                    .resolve(entity.type_ref())
                    .eq_ignore_ascii_case(self.unit_type)
                && !entity.lifecycle.in_limbo()
            {
                return Some(id);
            }
        }
        None
    }
}

pub(crate) fn has_powered_center(houses: &Houses, owner: InternedId) -> bool {
    houses
        .get(&owner)
        .is_some_and(|house| house.has_powered_center())
}

impl Simulation {

    pub(crate) fn techno_deactivate(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if entity.seldom.tether.partner().is_some()
            && let Some(contact) = entity.seldom.radio_contacts.slot(0)
            && self.substrate.occupancy.first_building_on_layer(
                entity.position.rx(),
                entity.position.ry(),
                MovementLayer::Ground,
            ) == Some(contact)
        {
            return;
        }
        let foot = entity.category().is_foot();
        let was_offline = entity.deactivated.is_offline();
        self.reset_orders_to_guard(id, rules, effects);
        self.apply_call_follow_ups(rules, effects);
        object_deselect(
            &mut self.substrate.entities,
            &mut self.lifecycle_outputs,
            id,
        );
        if foot {
            locomotor_power_off(
                self.playfield_bounds(),
                self.playfield_size_height(),
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &self.interner,
                &self.terrain_objects,
                &self.session,
                &mut self.scenario_rng,
                &mut self.lifecycle_test_events,
                &self.team_script_vm,
                &self.houses,
                self.zone_grid.as_ref(),
                self.path_grid.as_deref(),
                &self.resolved_terrain,
                self.overlay_grid.as_ref(),
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
        let quiet = ares_activation_sound_mutex(self.object_placement_scope_depth(), rules);
        Self::latch_deactivated(
            &self.interner,
            &mut self.substrate,
            &mut self.sound_events,
            id,
            true,
            quiet,
            rules,
        );
        if ares && !was_offline {

            self.destroy_spotlight_for_parent(
                id,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );

            ares_update_factory_queues(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }

    pub(crate) fn ares_deactivate_with_reselection(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let selected = entity.seldom.selection.is_selected();
        let focus =
            (entity.category() == EntityCategory::Structure).then(|| entity.archive_target());
        self.techno_deactivate(id, rules, effects);
        if selected {
            let mut silent = effects.without_selection_voice();
            let context = crate::sim::world::UninitContext::new(rules).with_effects(&mut silent);
            techno_select(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                id,
                context,
            );
            self.apply_call_follow_ups(rules, &mut silent);
        }
        if let Some(focus) = focus
            && let Some(entity) = self.substrate.entities.get_mut(id)
        {
            entity.set_archive_target(focus);
        }
    }
}

fn ares_activation_sound_mutex(object_placement_scope_depth: u32, rules: &RuleSet) -> bool {
    rules.ares() && object_placement_scope_active(object_placement_scope_depth)
}

pub(crate) fn update_ares_operator_operability(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    id: u64,
    rules: &RuleSet,
) {
    let (offline, powered, operated) = {
        let Some(actor) = entities.get(id) else {
            return;
        };
        if !actor.category().is_foot()
            || entity_object_type(interner, actor, rules).is_none_or(|kind| {
                matches!(
                    kind.driver_rules().operator(),
                    crate::rules::ares_driver::OperatorRequirement::None
                )
            })
        {
            return;
        }
        let Some(terrain) = resolved_terrain else {
            return;
        };
        let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
        let cell = crate::sim::movement::ground_pose::query_object_cell(
            &cells,
            crate::sim::movement::ground_pose::object_location(actor, Some(terrain)),
        );
        let (rx, ry) = cells.coord(cell);

        if u16::try_from(rx)
            .ok()
            .zip(u16::try_from(ry).ok())
            .is_some_and(|(rx, ry)| {
                occupancy
                    .first_building_on_layer(rx, ry, MovementLayer::Ground)
                    .is_some()
            })
        {
            return;
        }
        let Some(powered) = crate::sim::movement::motion_query::is_powered(actor, Some(&cells))
        else {
            return;
        };
        (
            actor.deactivated.is_offline(),
            powered,
            ares_is_operated(entities, interner, id, rules),
        )
    };

    if !operated {
        if !offline {
            call_follow_ups.push(CallFollowUp::Deactivate { id });
        }
    } else if powered == offline || offline {

        call_follow_ups.push(CallFollowUp::Reactivate { id });
    }
}

impl Simulation {

    pub(crate) fn stop_ares_deactivated_unit_driving(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        if !entity.deactivated.is_offline()
            || entity.category() != EntityCategory::Unit
            || entity.navigation.nav_com().is_none()
            || entity.lift.source().is_some()
            || crate::sim::movement::motion_query::is_moving(entity) != Some(true)
        {
            return;
        }
        if let Err(cause) = self.assign_destination_represented(id, None, rules, effects) {
            log::warn!("Deactivated unit {id} destination: {cause}");
        }
        let answer = foot_stop_driver(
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
            &self.trigger_runtime,
            id,
            rules,
        );
        if let Err(cause) = answer {
            log::warn!("Deactivated unit {id} driver: {cause}");
        }
    }

    pub(crate) fn techno_reactivate(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {
        let ares = rules.ares_form();
        let Some(foot) = self
            .substrate
            .entities
            .get(id)
            .map(|entity| entity.category().is_foot())
        else {
            return;
        };

        if ares {
            let entity = self.substrate.entities.get(id).expect("same receiver");

            if entity.is_under_emp() {
                return;
            }

            if !ares_is_powered(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                id,
                rules,
            ) {
                return;
            }

            if !ares_is_operated(&self.substrate.entities, &self.interner, id, rules) {
                return;
            }
        }
        let was_offline = self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.deactivated.is_offline());
        self.reset_orders_to_guard(id, rules, effects);
        self.apply_call_follow_ups(rules, effects);
        if foot
            && let Some(locomotor) = self
                .substrate
                .entities
                .get_mut(id)
                .and_then(|entity| entity.locomotor.as_mut())
        {
            locomotor.power_on();
        }
        let quiet = ares_activation_sound_mutex(self.object_placement_scope_depth(), rules);
        Self::latch_deactivated(
            &self.interner,
            &mut self.substrate,
            &mut self.sound_events,
            id,
            false,
            quiet,
            rules,
        );
        if ares && was_offline {

            self.construct_spotlight(id, rules);

            ares_update_factory_queues(
                &self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                id,
                rules,
            );
            self.apply_call_follow_ups(rules, effects);
        }
    }

    fn latch_deactivated(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        sound_events: &mut FrameChannel<SimSoundEvent>,
        id: u64,
        deactivated: bool,
        quiet: bool,
        rules: &RuleSet,
    ) {
        let Some(entity) = substrate.entities.get(id) else {
            return;
        };
        if entity.deactivated.is_offline() != deactivated
            && !quiet
            && let Some(object) = interner.object_type(entity.type_ref(), rules)
            && let Some(sound) = if deactivated {
                object.deactivate_sound.as_deref()
            } else {
                object.activate_sound.as_deref()
            }
        {
            sound_events.emit(SimSoundEvent::voc_at(
                rules.sound_name(sound),
                &entity.position,
            ));
        }
        substrate
            .entities
            .get_mut(id)
            .expect("same object")
            .deactivated
            .offline = deactivated;
    }
}

pub(crate) fn powered_unit_arrival(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = entities.get(id) else {
        return;
    };
    if !interner
        .object_type(entity.type_ref(), rules)
        .is_some_and(|object| object.powered_unit)
        || has_powered_center(houses, entity.owner())
        || occupancy
            .first_building_on_layer(
                entity.position.rx(),
                entity.position.ry(),
                MovementLayer::Ground,
            )
            .is_some()
    {
        return;
    }

    call_follow_ups.push(CallFollowUp::Deactivate { id });
}

pub(crate) fn deactivated_unit_sparks(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
) {
    let Some(entity) = substrate.entities.get(id) else {
        return;
    };
    if !entity.deactivated.is_offline() {
        return;
    }
    let location = object_location(entity, terrain);
    let phase = (location.x / 10)
        .wrapping_add((location.y / 10) << 16)
        .wrapping_add(binary_frame as i32)
        .wrapping_add(entity.native_unique_id());
    if phase % 30 != 0 {
        return;
    }

    if rules.ares_form() && ares_is_powered(&substrate.entities, interner, houses, id, rules) {
        return;
    }
    let dy = rng.next_range_i32_inclusive(-100, 100);
    let dx = rng.next_range_i32_inclusive(-100, 100);
    let Some(system) = rules
        .combat_damage
        .default_spark_system
        .as_deref()
        .and_then(|name| rules.ps_type_id_by_name(name))
    else {
        return;
    };
    spawn_particle_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        system,
        glam::IVec3::new(
            location.x.wrapping_add(dx),
            location.y.wrapping_add(dy),
            location.z,
        ),
        None,
        None,
        glam::IVec3::ZERO,
        None,
        rules,
    );
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "powered_unit_tests.rs"]
mod tests;
