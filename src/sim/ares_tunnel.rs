use crate::map::entities::EntityCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::team_script_vm::leave_team;
use crate::sim::world::{
    ConcealOutcome, FrameEffects, PlacementEvidence, RevealRequest, SimSoundEvent, Simulation,
    UninitContext,
};

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct TunnelNetwork {
    house: InternedId,
    tunnel: usize,
    members: Vec<u64>,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct AresTunnels {
    networks: Vec<TunnelNetwork>,
}

impl AresTunnels {

    pub(crate) fn members(&self, house: InternedId, tunnel: usize) -> &[u64] {
        self.networks
            .iter()
            .find(|network| network.house == house && network.tunnel == tunnel)
            .map_or(&[], |network| &network.members)
    }

    fn network_mut(&mut self, house: InternedId, tunnel: usize) -> &mut Vec<u64> {
        let index = match self
            .networks
            .iter()
            .position(|network| network.house == house && network.tunnel == tunnel)
        {
            Some(index) => index,
            None => {
                self.networks.push(TunnelNetwork {
                    house,
                    tunnel,
                    members: Vec::new(),
                });
                self.networks.len() - 1
            }
        };
        &mut self.networks[index].members
    }

    fn push(&mut self, house: InternedId, tunnel: usize, foot: u64) {
        self.network_mut(house, tunnel).push(foot);
    }

    pub(crate) fn pop(&mut self, house: InternedId, tunnel: usize) -> Option<u64> {
        self.network_mut(house, tunnel).pop()
    }

    pub(crate) fn forget(&mut self, foot: u64) {
        for network in &mut self.networks {
            if let Some(index) = network.members.iter().position(|&member| member == foot) {
                network.members.remove(index);
            }
        }
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        let mut held = self
            .networks
            .iter()
            .filter(|network| !network.members.is_empty())
            .peekable();
        if held.peek().is_some() {
            std::hash::Hash::hash(b"ares-tunnels-v1", hasher);
            for network in held {
                std::hash::Hash::hash(network, hasher);
            }
        }
    }
}

pub(crate) fn ares_tunnel_type(
    entities: &EntityStore,
    interner: &StringInterner,
    building: u64,
    rules: &RuleSet,
) -> Option<usize> {
    let entity = entities.get(building)?;
    if entity.category() != EntityCategory::Structure {
        return None;
    }
    let tunnel = interner
        .object_type(entity.type_ref(), rules)?
        .building_type_ext()
        .tunnel?;
    rules
        .ares_building_globals()
        .tunnel_max_cap(tunnel)
        .map(|_| tunnel)
}

pub(crate) fn ares_tunnel_has_room(
    ares_tunnels: &crate::sim::ares_tunnel::AresTunnels,
    house: InternedId,
    tunnel: usize,
    rules: &RuleSet,
) -> bool {
    let max_cap = rules
        .ares_building_globals()
        .tunnel_max_cap(tunnel)
        .unwrap_or(0);
    (max_cap as u32) >= ares_tunnels.members(house, tunnel).len() as u32 + 1
}

impl Simulation {

    pub fn ares_tunnel_offers_unload(&self, building: u64, rules: &RuleSet) -> bool {
        ares_tunnel_offers_unload(
            &self.substrate.entities,
            &self.interner,
            &self.ares_tunnels,
            building,
            rules,
        )
    }
}

pub fn ares_tunnel_offers_unload(
    entities: &EntityStore,
    interner: &StringInterner,
    ares_tunnels: &crate::sim::ares_tunnel::AresTunnels,
    building: u64,
    rules: &RuleSet,
) -> bool {
    let Some(tunnel) = ares_tunnel_type(entities, interner, building, rules) else {
        return false;
    };
    entities
        .get(building)
        .is_some_and(|entity| !ares_tunnels.members(entity.owner(), tunnel).is_empty())
}

impl Simulation {

    pub fn ares_tunnel_pip_contents(
        &self,
        building: u64,
        rules: &RuleSet,
    ) -> Option<(i32, &[u64])> {
        ares_tunnel_pip_contents(
            &self.substrate.entities,
            &self.interner,
            &self.ares_tunnels,
            building,
            rules,
        )
    }
}

pub fn ares_tunnel_pip_contents<'w>(
    entities: &'w EntityStore,
    interner: &'w StringInterner,
    ares_tunnels: &'w crate::sim::ares_tunnel::AresTunnels,
    building: u64,
    rules: &RuleSet,
) -> Option<(i32, &'w [u64])> {
    let tunnel = ares_tunnel_type(entities, interner, building, rules)?;
    let owner = entities.get(building)?.owner();
    let max_cap = rules.ares_building_globals().tunnel_max_cap(tunnel)?;
    Some((max_cap, ares_tunnels.members(owner, tunnel)))
}

impl Simulation {

    pub(crate) fn ares_can_enter_tunnel(
        &mut self,
        foot: u64,
        building: u64,
        house: InternedId,
        tunnel: usize,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        if crate::sim::radio::transmit_object_message(
            &mut self.substrate,
            &self.interner,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            self.session.binary_frame(),
            &mut self.lifecycle_test_events,
            foot,
            building,
            crate::sim::radio::RadioMessage::CanEnter,
            crate::sim::radio::RadioPayload::default(),
            rules,
        ) != crate::sim::radio::RadioResponse::Roger
        {
            return false;
        }
        self.ares_enter_tunnel(foot, building, house, tunnel, rules, registry, effects)
    }

    fn ares_enter_tunnel(
        &mut self,
        foot: u64,
        building: u64,
        house: InternedId,
        tunnel: usize,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(category) = self.substrate.entities.get_mut(foot).map(|entity| {
            entity.set_archive_target(None);
            entity.mission.clear_ai_counter();
            entity.gattling.set_value(0);
            entity.gattling.set_stage(0);
            entity.category()
        }) else {
            return false;
        };
        if let Some(controller) = self
            .substrate
            .entities
            .get(foot)
            .and_then(|entity| entity.seldom.mind_control.controller())
        {
            self.free_unit(controller, foot, rules, registry, effects);
        }
        let sound = self.substrate.entities.get(building).and_then(|entity| {
            let sound = self
                .object_type(entity.type_ref(), rules)?
                .enter_transport_sound
                .as_deref()
                .map(|name| rules.sound_name(name))?;
            let coords = crate::sim::movement::ground_pose::object_get_coords(
                entity,
                self.resolved_terrain.as_ref(),
            );
            Some((sound, coords))
        });
        if let Some((sound, coords)) = sound {
            self.sound_events.emit(SimSoundEvent::voc_at_world_coord(
                sound,
                crate::sim::anim_class::AnimWorldCoord {
                    x: coords.x,
                    y: coords.y,
                    z: coords.z,
                },
            ));
        }
        let context = UninitContext::new(rules).with_effects(effects);
        if self.techno_limbo_with_context(foot, context) != ConcealOutcome::Concealed {
            return false;
        }
        if let Some(entity) = self.substrate.entities.get_mut(foot) {
            entity.on_bridge.store(false);
            if category == EntityCategory::Unit {

                entity.navigation.stop_moving();
            }
        }
        self.ares_tunnels.push(house, tunnel, foot);
        true
    }
}

fn ares_is_last_tunnel_entrance(
    entities: &EntityStore,
    interner: &StringInterner,
    houses: &Houses,
    building: u64,
    tunnel: usize,
    rules: &RuleSet,
) -> bool {
    let Some(owner) = entities.get(building).map(|entity| entity.owner()) else {
        return true;
    };
    let Some(buildings) = houses
        .get(&owner)
        .map(|state| state.base_projection().buildings())
    else {
        return true;
    };
    !buildings.iter().any(|&other| {
        other != building
            && entities.get(other).is_some_and(|entity| {
                entity.is_alive()
                    && !entity.in_limbo()
                    && !matches!(
                        entity.mission.current().known(),
                        Some(MissionType::Construction | MissionType::Selling)
                    )
            })
            && ares_tunnel_type(entities, interner, other, rules) == Some(tunnel)
    })
}

impl Simulation {

    pub(crate) fn ares_kill_tunnel_feet_if_last(
        &mut self,
        building: u64,
        killer: Option<u64>,
        mut context: UninitContext<'_>,
    ) {
        let rules = context.rules();
        let Some(tunnel) =
            ares_tunnel_type(&self.substrate.entities, &self.interner, building, rules)
        else {
            return;
        };
        let Some(owner) = self
            .substrate
            .entities
            .get(building)
            .map(|entity| entity.owner())
        else {
            return;
        };
        if self.ares_tunnels.members(owner, tunnel).is_empty()
            || !ares_is_last_tunnel_entrance(
                &self.substrate.entities,
                &self.interner,
                &self.houses,
                building,
                tunnel,
                rules,
            )
        {
            return;
        }
        while let Some(foot) = self.ares_tunnels.pop(owner, tunnel) {
            leave_team(
                self.object_placement_scope_depth(),
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.session,
                &mut self.team_script_vm,
                &self.houses,
                &mut self.trigger_runtime,
                foot,
                false,
            );
            self.apply_call_follow_ups(rules, context.effects());
            self.record_kill_and_uninit(foot, killer, context.reborrow());
        }
    }

    pub(crate) fn ares_sell_tunnel(
        &mut self,
        building: u64,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(tunnel) =
            ares_tunnel_type(&self.substrate.entities, &self.interner, building, rules)
        else {
            return;
        };
        let now = self.session.binary_frame();
        let Some((owner, cell, z, facing, on_bridge)) =
            self.substrate.entities.get(building).map(|entity| {
                (
                    entity.owner(),
                    (entity.position.rx(), entity.position.ry()),
                    entity.position.z(),
                    crate::util::direction_tables::round_facing16_to_8(
                        entity.body_facing_current(now),
                    ),
                    entity.on_bridge(),
                )
            })
        else {
            return;
        };
        if !ares_is_last_tunnel_entrance(
            &self.substrate.entities,
            &self.interner,
            &self.houses,
            building,
            tunnel,
            rules,
        ) {
            return;
        }
        while let Some(&foot) = self.ares_tunnels.members(owner, tunnel).last() {
            if let Some(entity) = self.substrate.entities.get_mut(foot) {
                entity.on_bridge.store(on_bridge);
            }
            let position = crate::sim::passenger::exit_cell_position(
                &self.substrate.entities,
                foot,
                cell.0,
                cell.1,
                z,
            );
            let _ = self.try_reveal_entity_with_context(
                foot,
                RevealRequest {
                    position,
                    placement: PlacementEvidence::MarkSucceeded,
                    logic_eligible: true,
                },
                UninitContext::new(rules)
                    .with_effects(effects)
                    .with_unlimbo_facing(Some(facing)),
            );
            let _ = self.scatter(
                foot,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            );
            self.ares_tunnels.pop(owner, tunnel);
        }
    }
}

#[cfg(all(test, tests_sim_a_b))]
#[path = "ares_tunnel_tests.rs"]
mod tests;
