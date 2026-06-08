use crate::map::entities::EntityCategory;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::intern::StringInterner;
use crate::sim::world::CallFollowUps;
use crate::sim::world::entity_object_type;
use crate::sim::world::{CallFollowUp, FrameEffects, Simulation, UninitContext};

#[derive(
    Debug, Clone, Copy, Default, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize,
)]
pub(crate) struct InitialPayloadState {
    created: bool,
}

impl InitialPayloadState {

    pub(crate) fn mark_created(&mut self) {
        self.created = true;
    }

    fn take(&mut self) -> bool {
        !std::mem::replace(&mut self.created, true)
    }

    pub(crate) fn hash_state(&self, category: EntityCategory, hasher: &mut impl std::hash::Hasher) {
        if self.created && category != EntityCategory::Infantry {
            std::hash::Hash::hash(b"ares-initial-payload-created-v1", hasher);
        }
    }
}

impl Simulation {

    pub(crate) fn create_ares_initial_payload(
        &mut self,
        id: u64,
        rules: &RuleSet,
        effects: &mut FrameEffects<'_>,
    ) {

        let Some(object) = self
            .substrate
            .entities
            .get(id)
            .and_then(|entity| entity_object_type(&self.interner, entity, rules))
        else {
            return;
        };
        if !self
            .substrate
            .entities
            .get_mut(id)
            .is_some_and(|entity| entity.seldom.ares.ares_initial_payload.take())
        {
            return;
        }
        let Some(entity) = self.substrate.entities.get(id) else {
            return;
        };
        let (types, nums) = object.techno_combat().initial_payload();
        if types.is_empty() {
            return;
        }
        let building = entity.category() == EntityCategory::Structure;
        let occupiable = building && object.can_be_occupied;
        let mut free_slots = if occupiable {
            (object.max_number_occupants as i32)
                .wrapping_sub(entity.passenger_role().occupants().count())
        } else {
            object
                .passengers
                .wrapping_sub(entity.passenger_role().passenger_count() as i32)
        };
        let infantry_absorb = object.infantry_absorb;
        let extra_power = object.extra_power.output() > 0;
        let open_topped = object.open_topped;
        let owner = entity.owner();
        let location = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let mut context = UninitContext::new(rules).with_effects(effects);
        for (index, reference) in types.iter().enumerate() {
            if matches!(
                reference.category,
                ObjectCategory::Building | ObjectCategory::Aircraft
            ) || (building && reference.category != ObjectCategory::Infantry)
            {
                continue;
            }
            let Some(payload_type) = rules.object_in_category(reference.category, &reference.id)
            else {
                continue;
            };
            let num = nums.get(index).or(nums.last()).copied().unwrap_or(1);
            let count = num.min(free_slots);
            free_slots = free_slots.wrapping_sub(count);
            for _ in 0..count {
                let Some(payload) = self.construct_resolved_object_limbo_at_height(
                    payload_type,
                    owner,
                    0,
                    0,
                    0,
                    0,
                    rules,
                    context.effects(),
                ) else {
                    continue;
                };

                if occupiable {
                    self.substrate.attach_garrison_occupant(id, payload);
                    refresh_spatial_threat(
                        &mut self.substrate,
                        &self.interner,
                        &self.house_alliances,
                        &mut self.houses,
                        self.resolved_terrain.as_ref(),
                        id,
                        rules,
                        None,
                    );
                } else if building {
                    if infantry_absorb {
                        self.substrate.set_infantry_absorber_entry(payload, true);
                        Simulation::account_infantry_absorber_entry(
                            &mut self.substrate,
                            &mut self.houses,
                            payload,
                        );
                        if extra_power {
                            Simulation::invalidate_house_power(
                                &self.houses,
                                &mut self.power_states,
                                owner,
                                false,
                            );
                        }
                    } else {
                        let _ = crate::sim::radio::transmit_object_message(
                            &mut self.substrate,
                            &self.interner,
                            &self.house_alliances,
                            &self.houses,
                            &self.ares_tunnels,
                            &self.terrain_objects,
                            self.resolved_terrain.as_ref(),
                            self.session.binary_frame(),
                            &mut self.lifecycle_test_events,
                            payload,
                            id,
                            crate::sim::radio::RadioMessage::Hello,
                            crate::sim::radio::RadioPayload::default(),
                            rules,
                        );
                    }

                    let _ = self.add_cargo_members(
                        id,
                        &[(payload, payload_type.size)],
                        context.reborrow(),
                    );
                    if let Some(passenger) = self.substrate.entities.get_mut(payload) {

                        passenger.navigation.stop_moving();
                    }
                } else {
                    crate::sim::movement::ground_pose::foot_set_location(
                        &mut self.substrate.entities,
                        payload,
                        location,
                        rules,
                        &self.interner,
                    );
                    let _ = self.ares_abduct_into_hold(
                        payload,
                        id,
                        payload_type.size,
                        open_topped,
                        false,
                        context.reborrow(),
                    );
                }
            }
            if building
                && self
                    .substrate
                    .entities
                    .get(id)
                    .is_some_and(|holder| !holder.passenger_role().occupants().is_empty())
            {
                refresh_spatial_threat(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &mut self.houses,
                    self.resolved_terrain.as_ref(),
                    id,
                    rules,
                    None,
                );
            }
        }
    }
}

pub(crate) fn ares_kick_out_hospital_armory(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    rules: &RuleSet,
) {
    if !entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.hospital || object.armory())
    {
        return;
    }
    call_follow_ups.push(CallFollowUp::HospitalExit {
        building: id,
        promote: false,
    });
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_transports_tests.rs"]
mod tests;
