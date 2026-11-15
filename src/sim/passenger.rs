mod departure;
pub(crate) mod garrison_eject;
pub(crate) use departure::DepartureFailure;
#[cfg(any(test, feature = "test-support"))]
pub use departure::depart_cargo_head_at_for_test;
pub use departure::{
    DepartureRoute, depart_cargo_head, exit_cell_position, reveal_unloaded_passenger,
};


use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::ares_garrison::ares_occupier_entered;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::building_art::refresh_garrison_anims;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::front_vec::FrontVec;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::house_threat::refresh_spatial_threat;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::vision::FogState;
use crate::sim::world::CallFollowUp;
use crate::sim::world::CallFollowUps;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::TypeTechLevels;
use crate::sim::world::client_world;
use crate::sim::world::entity_object_type;
use crate::sim::world::house_is_human_player;
use crate::sim::world::{ConcealOutcome, FrameEffects, SimSoundEvent, Simulation, UninitContext};

#[derive(Debug, Clone, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PassengerCargo {

    passengers: FrontVec<u64>,

    #[serde(default)]
    passenger_sizes: FrontVec<f64>,

    capacity: u32,

    size_limit: f64,

    total_size: i32,

    #[serde(default)]
    carrier_relation: CarrierRelation,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
enum CarrierRelation {
    #[default]
    Outside,
    Inside {
        transport_id: u64,
        open_topped: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CarrierLink {
    transport_id: u64,

    open_topped: bool,
}

impl CarrierLink {
    pub(crate) const fn transport_id(self) -> u64 {
        self.transport_id
    }

    pub(crate) const fn open_topped(self) -> bool {
        self.open_topped
    }
}

impl PassengerCargo {
    pub fn new(capacity: u32, size_limit: f64) -> Self {
        Self {
            passengers: FrontVec::new(),
            passenger_sizes: FrontVec::new(),
            capacity,
            size_limit,
            total_size: 0,
            carrier_relation: CarrierRelation::Outside,
        }
    }

    pub fn count(&self) -> u32 {
        self.passengers.len() as u32
    }

    pub fn passengers(&self) -> &[u64] {
        self.passengers.as_slice()
    }

    pub(crate) fn passenger_sizes(&self) -> &[f64] {
        self.passenger_sizes.as_slice()
    }

    pub fn capacity(&self) -> u32 {
        self.capacity
    }

    #[cfg(test)]
    pub fn size_limit(&self) -> f64 {
        self.size_limit
    }

    pub fn total_size(&self) -> i32 {
        self.total_size
    }

    fn cargo_total_size(passenger_sizes: &[f64]) -> i32 {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits};

        let mut total = 0_i32;
        for &size in passenger_sizes {
            let sum = X87::add(
                X87::load_i32(total),
                X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
            );
            total = X87::ftol_i32_low_masked(sum);
        }
        total
    }

    pub fn size_fits_transport(total: i32, size: f64, capacity: i32, size_limit: f64) -> bool {
        Self::size_fits_capacity(total, size, capacity) && Self::size_within_limit(size, size_limit)
    }

    fn recompute_total_size(&mut self) {
        self.total_size = Self::cargo_total_size(self.passenger_sizes.as_slice());
    }

    pub(crate) fn recomputed_total_size(&self) -> i32 {
        Self::cargo_total_size(self.passenger_sizes.as_slice())
    }

    pub(crate) fn size_within_limit(size: f64, limit: f64) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

        matches!(
            X87::compare(
                X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
                X87::load_f64(NativeF64Bits::from_bits(limit.to_bits())),
            ),
            MaskedX87Ordering::Less | MaskedX87Ordering::Equal
        )
    }

    pub(crate) fn size_fits_capacity(cargo_total: i32, size: f64, capacity: i32) -> bool {
        use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

        let occupied = X87::add(
            X87::load_i32(cargo_total),
            X87::load_f64(NativeF64Bits::from_bits(size.to_bits())),
        );
        matches!(
            X87::compare(occupied, X87::load_i32(capacity)),
            MaskedX87Ordering::Less | MaskedX87Ordering::Equal
        )
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_passengers_for_test(&mut self, passengers: Vec<u64>) {
        self.passengers = FrontVec::from(passengers);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_passenger_sizes_for_test(&mut self, sizes: Vec<f64>) {
        self.passenger_sizes = FrontVec::from(sizes);
        self.recompute_total_size();
    }

    pub fn can_accept(&self, passenger_size: f64) -> bool {
        self.count() < self.capacity && Self::size_within_limit(passenger_size, self.size_limit)
    }

    pub fn board_forced_chain(&mut self, head_first: &[(u64, f64)]) {
        self.passengers
            .prepend(head_first.iter().map(|&(id, _)| id));
        self.passenger_sizes
            .prepend(head_first.iter().map(|&(_, size)| size));
        self.recompute_total_size();
    }

    pub fn disembark(&mut self, stable_id: u64) -> bool {
        if let Some(pos) = self
            .passengers
            .as_slice()
            .iter()
            .position(|&id| id == stable_id)
        {
            self.passengers.remove(pos);
            self.passenger_sizes.remove(pos);
            self.recompute_total_size();
            true
        } else {
            false
        }
    }

    pub(crate) fn unload_first(&mut self) -> Option<(u64, f64)> {
        let id = self.passengers.pop_front()?;
        let Some(passenger_size) = self.passenger_sizes.pop_front() else {
            self.passengers.push_front(id);
            return None;
        };
        self.recompute_total_size();
        Some((id, passenger_size))
    }

    pub fn is_empty(&self) -> bool {
        self.passengers.is_empty()
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn clear_contents(&mut self) {
        self.passengers.clear();
        self.passenger_sizes.clear();
        self.total_size = 0;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct BuildingOccupants {
    ids: FrontVec<u64>,
    fire_index: i32,
}

impl BuildingOccupants {

    pub fn count(&self) -> i32 {
        self.ids.len() as i32
    }
    pub fn ids(&self) -> &[u64] {
        self.ids.as_slice()
    }
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty()
    }
    pub fn fire_index(&self) -> i32 {
        self.fire_index
    }

    fn add(&mut self, id: u64) {
        self.ids.push(id);
    }

    pub(crate) fn advance_fire_index(&mut self) {
        let count = self.count();
        if count > 0 {
            self.fire_index = self.fire_index.wrapping_add(1) % count;
        }
    }

    fn reset_fire_index(&mut self) {
        self.fire_index = 0;
    }

    pub(crate) fn repair_fire_index(&mut self) {
        if self.fire_index >= self.count() {
            self.reset_fire_index();
        }
    }
    fn clear(&mut self) {
        self.ids.clear();
        self.reset_fire_index();
    }

    fn remove_head(&mut self) -> Option<u64> {
        self.ids.pop_front()
    }

    pub(crate) fn remove_expired(&mut self, id: u64) {
        if let Some(index) = self.ids.as_slice().iter().position(|&entry| entry == id) {
            self.ids.remove(index);
        }
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn add_for_test(&mut self, id: u64) {
        self.add(id);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_ids_for_test(&mut self, ids: Vec<u64>) {
        self.ids = FrontVec::from(ids);
    }
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_fire_index_for_test(&mut self, index: i32) {
        self.fire_index = index;
    }
}

impl ObjectSubstrate {

    pub(crate) fn attach_garrison_occupant(&mut self, building: u64, rider: u64) -> Option<i32> {
        if !self.entities.contains(rider) {
            return None;
        }
        self.append_garrison_member(building, rider)
    }

    fn append_garrison_member(&mut self, building: u64, rider: u64) -> Option<i32> {
        let occupants = &mut self
            .entities
            .get_mut(building)?
            .passenger_role_mut()
            .occupants;
        occupants.add(rider);
        let count = occupants.count();
        if let Some(rider) = self.entities.get_mut(rider) {
            rider
                .passenger_role_mut()
                .set_inside_transport(building, false);
        }
        Some(count)
    }

    pub(crate) fn transfer_garrison_head(&mut self, source: u64, target: u64) -> bool {
        if !self.entities.contains(target) {
            return false;
        }
        let Some(rider) = self
            .entities
            .get_mut(source)
            .and_then(|building| building.passenger_role_mut().occupants.remove_head())
        else {
            return false;
        };
        self.append_garrison_member(target, rider);
        true
    }
}

pub(crate) fn clear_all_in_open_transport(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
) {

    for index in 0.. {
        let Some(id) = entities
            .get(transport_id)
            .and_then(|transport| transport.passenger_role().cargo())
            .and_then(|cargo| cargo.passengers().get(index).copied())
        else {
            break;
        };
        if let Some(passenger) = entities.get_mut(id)
            && let Some(link) = passenger.passenger_role().carrier_link()
        {
            passenger
                .passenger_role_mut()
                .set_carrier_link(CarrierLink {
                    open_topped: false,
                    ..link
                });
        }
    }
}

impl Simulation {

    pub(crate) fn add_passenger_with_context(
        &mut self,
        carrier: u64,
        head_first: &[(u64, f64)],
        context: UninitContext<'_>,
    ) -> bool {
        self.add_passenger_voiced(carrier, head_first, true, context)
    }

    fn add_passenger_voiced(
        &mut self,
        carrier: u64,
        head_first: &[(u64, f64)],
        voices: bool,
        mut context: UninitContext<'_>,
    ) -> bool {
        if !self.add_cargo_passenger_chain(carrier, head_first, context.reborrow()) {
            return false;
        }
        let Some(&(head, _)) = head_first.first() else {
            return true;
        };
        let rules = context.rules();
        if voices
            && let Some(transport) = self.substrate.entities.get(carrier)
            && let Some(sound_id) = entity_object_type(&self.interner, transport, rules)
                .and_then(|object| object.enter_transport_sound.as_deref())
        {
            let coordinate =
                crate::sim::movement::ground_pose::position_world_coord(&transport.position);
            self.sound_events.emit(SimSoundEvent::VocAtCoord {
                sound_id: rules.sound_name(sound_id),
                coordinate,
                flags: 0,
            });
            context.effects().flush_sound(|| self.client_world(), rules);
        }
        if self
            .substrate
            .entities
            .get(carrier)
            .is_some_and(|transport| {
                transport.category().is_foot()
                    && transport.passenger_role().passenger_count() == 1
                    && entity_object_type(&self.interner, transport, rules)
                        .is_some_and(|object| object.gunner)
            })
        {
            receive_gunner(
                &self.interner,
                &self.session,
                &mut self.scenario_rng,
                &mut self.substrate,
                &self.houses,
                rules,
                carrier,
                head,
            );
        }

        true
    }

    pub(crate) fn ares_abduct_into_hold(
        &mut self,
        passenger: u64,
        carrier: u64,
        size: f64,
        rider: bool,
        voices: bool,
        mut context: UninitContext<'_>,
    ) -> bool {
        if let Some(entity) = self.substrate.entities.get_mut(passenger) {
            entity.passenger_role_mut().board_carrier(CarrierLink {
                transport_id: carrier,
                open_topped: rider,
            });
        }
        if rider {
            enter_open_topped(&mut self.substrate.call_follow_ups, passenger);
            self.apply_call_follow_ups(context.rules(), context.effects());
        }
        self.add_passenger_voiced(carrier, &[(passenger, size)], voices, context)
    }
}

fn mark_boarded_transport_passenger(
    substrate: &mut ObjectSubstrate,
    passenger: u64,
    carrier: u64,
    open_topped: bool,
) {
    if let Some(entity) = substrate.entities.get_mut(passenger) {
        entity.passenger_role_mut().board_carrier(CarrierLink {
            transport_id: carrier,
            open_topped,
        });
    }
    if open_topped {
        enter_open_topped(&mut substrate.call_follow_ups, passenger);
    }
}

fn debug_assert_rider_active(
    entities: &crate::sim::entity_store::EntityStore,
    pax_id: u64,
    open_topped: bool,
) {
    debug_assert!(
        !open_topped
            || entities
                .get(pax_id)
                .is_some_and(|rider| rider.seldom.in_logic_vector.is_member()),
        "accepted open-topped passenger remains active"
    );
}

fn enter_open_topped(call_follow_ups: &mut CallFollowUps, passenger: u64) {
    call_follow_ups.push(CallFollowUp::GuardOrders { id: passenger });
    call_follow_ups.push(CallFollowUp::OpenToppedLogic { id: passenger });
}

impl Simulation {

    pub(crate) fn add_cargo_passenger_chain(
        &mut self,
        transport_id: u64,
        head_first: &[(u64, f64)],
        context: UninitContext<'_>,
    ) -> bool {
        let Some(&(head, _)) = head_first.first() else {
            return true;
        };
        let _ = self.techno_limbo_with_context(head, context);
        let Some(transport) = self.substrate.entities.get_mut(transport_id) else {
            return false;
        };

        let cargo = transport.passenger_role_mut().ensure_hold();

        cargo.board_forced_chain(head_first);
        true
    }

    pub(crate) fn add_cargo_members(
        &mut self,
        transport_id: u64,
        head_first: &[(u64, f64)],
        context: UninitContext<'_>,
    ) -> bool {
        if !self.add_cargo_passenger_chain(transport_id, head_first, context) {
            return false;
        }
        for &(member, _) in head_first {
            if let Some(entity) = self.substrate.entities.get_mut(member) {
                entity
                    .passenger_role_mut()
                    .set_inside_transport(transport_id, false);
            }
        }
        true
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct PassengerRole {
    role: Role,
    #[serde(default)]
    occupants: BuildingOccupants,

    #[serde(default)]
    transporter: Option<u64>,
}

impl crate::util::sparse::SparseDefault for PassengerRole {
    fn sparse_default() -> &'static Self {
        static DEFAULT: std::sync::LazyLock<PassengerRole> =
            std::sync::LazyLock::new(PassengerRole::default);
        &DEFAULT
    }
}

#[derive(Debug, Clone, Default, PartialEq, serde::Serialize, serde::Deserialize)]
enum Role {

    #[default]
    None,

    Transport { cargo: Box<PassengerCargo> },

    Inside {
        transport_id: u64,

        open_topped: bool,
    },
}

impl PassengerRole {

    pub fn transport(cargo: PassengerCargo) -> Self {
        Self {
            role: Role::Transport {
                cargo: Box::new(cargo),
            },
            occupants: BuildingOccupants::default(),
            transporter: None,
        }
    }

    pub fn inside_transport(&self) -> Option<(u64, bool)> {
        self.carrier_link()
            .map(|link| (link.transport_id, link.open_topped))
    }

    pub(crate) fn transporter(&self) -> Option<u64> {
        self.transporter
    }

    pub(crate) fn clear_transporter(&mut self) {
        self.transporter = None;
    }

    pub(crate) fn install_hold(&mut self, capacity: u32, size_limit: f64) {
        let cargo = self.ensure_hold();
        cargo.capacity = capacity;
        cargo.size_limit = size_limit;
    }

    fn board_carrier(&mut self, link: CarrierLink) {
        self.set_carrier_link(link);
        self.transporter = Some(link.transport_id);
    }

    pub(crate) fn carrier_link(&self) -> Option<CarrierLink> {
        let (transport_id, open_topped) = match &self.role {
            Role::Inside {
                transport_id,
                open_topped,
            } => (*transport_id, *open_topped),
            Role::Transport { cargo } => match cargo.carrier_relation {
                CarrierRelation::Inside {
                    transport_id,
                    open_topped,
                } => (transport_id, open_topped),
                CarrierRelation::Outside => return None,
            },
            Role::None => return None,
        };
        Some(CarrierLink {
            transport_id,
            open_topped,
        })
    }

    pub(crate) fn set_carrier_link(&mut self, link: CarrierLink) {
        let CarrierLink {
            transport_id,
            open_topped,
        } = link;
        match &mut self.role {
            Role::Transport { cargo } => {
                cargo.carrier_relation = CarrierRelation::Inside {
                    transport_id,
                    open_topped,
                };
            }
            role => {
                *role = Role::Inside {
                    transport_id,
                    open_topped,
                }
            }
        }
    }

    pub(crate) fn set_inside_transport(&mut self, transport_id: u64, open_topped: bool) {
        self.set_carrier_link(CarrierLink {
            transport_id,
            open_topped,
        });
    }

    pub(crate) fn clear_carrier_relation(&mut self) {
        match &mut self.role {
            Role::Transport { cargo } => cargo.carrier_relation = CarrierRelation::Outside,
            role => *role = Role::None,
        }
    }

    pub fn occupants(&self) -> &BuildingOccupants {
        &self.occupants
    }

    pub(crate) fn occupants_mut(&mut self) -> &mut BuildingOccupants {
        &mut self.occupants
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_occupants_for_test(&mut self, ids: Vec<u64>, raw_fire_index: i32) {
        self.occupants.ids = FrontVec::from(ids);
        self.occupants.fire_index = raw_fire_index;
    }

    pub fn cargo(&self) -> Option<&PassengerCargo> {
        match &self.role {
            Role::Transport { cargo } => Some(cargo),
            _ => Option::None,
        }
    }

    pub fn passenger_count(&self) -> u32 {
        self.cargo().map_or(0, PassengerCargo::count)
    }

    pub(crate) fn ensure_hold(&mut self) -> &mut PassengerCargo {
        if !self.is_transport() {
            let carrier_relation = match self.role {
                Role::Inside {
                    transport_id,
                    open_topped,
                } => CarrierRelation::Inside {
                    transport_id,
                    open_topped,
                },
                Role::None | Role::Transport { .. } => CarrierRelation::Outside,
            };
            let mut cargo = PassengerCargo::new(0, 0.0);
            cargo.carrier_relation = carrier_relation;
            self.role = Role::Transport {
                cargo: Box::new(cargo),
            };
        }
        match &mut self.role {
            Role::Transport { cargo } => cargo,
            _ => unreachable!("the hold was made above"),
        }
    }

    pub fn cargo_mut(&mut self) -> Option<&mut PassengerCargo> {
        match &mut self.role {
            Role::Transport { cargo } => Some(cargo),
            _ => Option::None,
        }
    }

    pub fn inside_transport_id(&self) -> Option<u64> {
        self.inside_transport().map(|(id, _)| id)
    }

    pub fn open_transport_id(&self) -> Option<u64> {
        self.inside_transport()
            .and_then(|(id, open)| open.then_some(id))
    }

    pub fn in_open_transport(&self) -> bool {
        self.open_transport_id().is_some()
    }

    pub fn is_inside_transport(&self) -> bool {
        self.inside_transport().is_some()
    }

    pub fn is_transport(&self) -> bool {
        matches!(self.role, Role::Transport { .. })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_none(&self) -> bool {
        matches!(self.role, Role::None)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn inside_for_test(transport_id: u64, open_topped: bool) -> Self {
        Self {
            role: Role::Inside {
                transport_id,
                open_topped,
            },
            occupants: BuildingOccupants::default(),
            transporter: None,
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn boarded_for_test(transport_id: u64, open_topped: bool) -> Self {
        Self {
            transporter: Some(transport_id),
            ..Self::inside_for_test(transport_id, open_topped)
        }
    }
}

impl Simulation {

    pub fn can_enter_transport(
        &self,
        rules: &RuleSet,
        passenger_id: u64,
        transport_id: u64,
    ) -> bool {
        can_enter_transport(
            self.playfield_bounds(),
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.type_tech_levels,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            &self.ares_tunnels,
            rules,
            passenger_id,
            transport_id,
        )
    }
}

pub(crate) fn can_enter_transport(
    playfield_bounds: Option<PlayfieldBounds>,
    occupancy: &OccupancyGrid,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    ares_tunnels: &AresTunnels,
    rules: &RuleSet,
    passenger_id: u64,
    transport_id: u64,
) -> bool {
    let Some((passenger, transport, passenger_obj, transport_obj, cargo)) =
        garrison_parts(entities, interner, rules, passenger_id, transport_id)
    else {
        return false;
    };

    if !passenger.is_alive()
        || passenger.death.is_dying()
        || passenger.passenger_role().is_inside_transport()
        || !transport.is_alive()
        || transport.death.is_dying()
    {
        return false;
    }
    if transport_obj.can_be_occupied {
        return can_dock_occupier_garrison(
            passenger,
            transport,
            passenger_obj,
            transport_obj,
            cargo,
            rules,
            playfield_bounds,
            interner,
            type_tech_levels,
            alliances,
            houses,
            terrain,
        );
    }

    transport_obj.passengers > 0
        && crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            passenger.owner(),
            transport.owner(),
        )
        && crate::sim::radio::receive::can_load_query(
            occupancy,
            entities,
            interner,
            alliances,
            ares_tunnels,
            transport_id,
            passenger_id,
            rules,
        ) == crate::sim::radio::RadioResponse::Roger
}

impl Simulation {

    pub fn can_dock_occupier_garrison(
        &self,
        passenger: &GameEntity,
        building: &GameEntity,
        passenger_obj: &ObjectType,
        building_obj: &ObjectType,
        occupants: &BuildingOccupants,
        rules: &RuleSet,
    ) -> bool {
        can_dock_occupier_garrison(
            passenger,
            building,
            passenger_obj,
            building_obj,
            occupants,
            rules,
            self.playfield_bounds(),
            &self.interner,
            &self.type_tech_levels,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
        )
    }
}

pub(crate) fn can_dock_occupier_garrison(
    passenger: &GameEntity,
    building: &GameEntity,
    passenger_obj: &ObjectType,
    building_obj: &ObjectType,
    occupants: &BuildingOccupants,
    rules: &RuleSet,
    playfield_bounds: Option<PlayfieldBounds>,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    if !building_obj.can_be_occupied {
        return false;
    }
    if building.building_up() || building.building_down() {
        return false;
    }
    let coord = crate::sim::movement::ground_pose::object_get_coords(building, terrain);
    if !crate::sim::cell_rect::cell_is_in_playfield_leptons(
        (coord.x, coord.y, coord.z),
        playfield_bounds,
        terrain,
    ) {
        return false;
    }

    if building.is_warped_out() {
        return false;
    }
    if !passenger_obj.occupier {
        return assaulter_admitted(
            passenger,
            building,
            passenger_obj,
            building_obj,
            occupants,
            interner,
            alliances,
            rules.ares_form(),
        );
    }
    let passive = owner_is_multiplay_passive(building.owner(), houses);
    let red_health = is_at_or_below_red_hp(
        building.health.current(),
        building_obj.strength,
        rules.general.condition_red,
    );

    if rules.ares_form() {
        crate::sim::ares_garrison::occupier_admitted(
            type_tech_levels,
            passenger,
            building,
            passenger_obj,
            building_obj,
            occupants.count(),
            passive,
            red_health,
        )
    } else {
        let same_owner = passenger.owner() == building.owner();
        if !same_owner && !passive {
            return false;
        }
        if occupants.count() as u32 == building_obj.max_number_occupants {
            return false;
        }

        if red_health && !(rules.npatch_fixes() && same_owner) {
            return false;
        }

        !passenger.seldom.mind_control.is_mind_controlled()
    }
}

fn assaulter_admitted(
    passenger: &GameEntity,
    building: &GameEntity,
    passenger_obj: &ObjectType,
    building_obj: &ObjectType,
    occupants: &BuildingOccupants,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares: bool,
) -> bool {
    let assaultable = passenger_obj.assaulter
        && !crate::sim::combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            building.owner(),
            passenger.owner(),
        )
        && occupants.count() > 0;
    let assaultable = assaultable
        && (!ares || {
            let level = building_obj.techno_combat().assaulter_level();
            level >= 0 && level <= passenger_obj.techno_combat().assaulter_level()
        });
    assaultable
}

pub(crate) fn building_can_be_occupied_by(
    playfield_bounds: Option<PlayfieldBounds>,
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    type_tech_levels: &TypeTechLevels,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    building_id: u64,
    infantry_id: u64,
) -> bool {
    let Some((infantry, building, infantry_obj, building_obj, cargo)) =
        garrison_parts(entities, interner, rules, infantry_id, building_id)
    else {
        return false;
    };
    if infantry.category() != EntityCategory::Infantry {
        return false;
    }
    can_dock_occupier_garrison(
        infantry,
        building,
        infantry_obj,
        building_obj,
        cargo,
        rules,
        playfield_bounds,
        interner,
        type_tech_levels,
        alliances,
        houses,
        terrain,
    )
}

fn owner_is_multiplay_passive(owner: InternedId, houses: &crate::sim::houses::Houses) -> bool {
    houses
        .get(&owner)
        .is_some_and(|house| house.multiplay_passive())
}

fn garrison_parts<'a>(
    entities: &'a crate::sim::entity_store::EntityStore,
    interner: &'a StringInterner,
    rules: &'a RuleSet,
    passenger_id: u64,
    building_id: u64,
) -> Option<(
    &'a GameEntity,
    &'a GameEntity,
    &'a ObjectType,
    &'a ObjectType,
    &'a BuildingOccupants,
)> {
    let passenger = entities.get(passenger_id)?;
    let building = entities.get(building_id)?;
    Some((
        passenger,
        building,
        interner.object_type(passenger.type_ref(), rules)?,
        interner.object_type(building.type_ref(), rules)?,
        building.passenger_role().occupants(),
    ))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BoardingArm {

    InfantryBuilding,

    InfantryTransport,

    UnitAbsorber,

    UnitTransport,
}

impl BoardingArm {

    fn building(self) -> bool {
        matches!(self, Self::InfantryBuilding | Self::UnitAbsorber)
    }
}

pub(crate) fn board_passenger(
    sim: &mut Simulation,
    rules: &RuleSet,
    pax_id: u64,
    carrier_id: u64,
    arm: BoardingArm,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(pax_size) = sim.substrate.entities.get(pax_id).map(|pax| {
        sim.object_type(pax.type_ref(), rules)
            .map_or(1.0, |o| o.size)
    }) else {
        return false;
    };
    let Some(carrier) = sim
        .substrate
        .entities
        .get(carrier_id)
        .and_then(|carrier| Some((carrier.owner(), sim.object_type(carrier.type_ref(), rules)?)))
        .map(|(owner, object)| {
            (
                owner,
                object.open_topped,
                object.infantry_absorb,
                object.extra_power.output() > 0,
            )
        })
    else {
        return false;
    };
    let (carrier_owner, open_topped, infantry_absorb, extra_power) = carrier;

    let absorber_entry = arm == BoardingArm::InfantryBuilding && infantry_absorb;

    let bio_reactor_entry_sound = absorber_entry
        .then(|| rules.general.enter_bio_reactor_sound.as_deref())
        .flatten()
        .and_then(|sound_id| {
            sim.substrate.entities.get(pax_id).map(|passenger| {
                (
                    sound_id,
                    crate::sim::movement::ground_pose::object_get_coords(
                        passenger,
                        sim.resolved_terrain.as_ref(),
                    ),
                )
            })
        });
    if let Some(pax) = sim.substrate.entities.get_mut(pax_id) {

        if arm != BoardingArm::InfantryBuilding {
            pax.set_archive_target(None);
        }

        pax.mission.clear_ai_counter();
        pax.gattling.set_value(0);
        pax.gattling.set_stage(0);
    }

    if let Some(controller) = sim
        .substrate
        .entities
        .get(pax_id)
        .and_then(|pax| pax.seldom.mind_control.controller())
    {
        sim.free_unit(controller, pax_id, rules, registry, effects);
    }

    if absorber_entry {
        sim.substrate.set_infantry_absorber_entry(pax_id, true);
    }
    let mut context = UninitContext::new(rules).with_effects(effects);
    if sim.techno_limbo_with_context(pax_id, context.reborrow()) != ConcealOutcome::Concealed {
        if absorber_entry {
            sim.substrate.set_infantry_absorber_entry(pax_id, false);
        }
        return false;
    }
    if absorber_entry {
        Simulation::account_infantry_absorber_entry(&mut sim.substrate, &mut sim.houses, pax_id);
    }
    match arm {
        BoardingArm::InfantryBuilding if !infantry_absorb => {
            crate::sim::radio::transmit_object_message(
                &mut sim.substrate,
                &sim.interner,
                &sim.house_alliances,
                &sim.houses,
                &sim.ares_tunnels,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                sim.session.binary_frame(),
                &mut sim.lifecycle_test_events,
                pax_id,
                carrier_id,
                crate::sim::radio::RadioMessage::Hello,
                crate::sim::radio::RadioPayload::default(),
                rules,
            );
        }
        BoardingArm::InfantryBuilding if extra_power => {
            Simulation::invalidate_house_power(
                &sim.houses,
                &mut sim.power_states,
                carrier_owner,
                false,
            );
        }
        _ => {}
    }

    if arm != BoardingArm::InfantryBuilding
        && let Some(pax) = sim.substrate.entities.get_mut(pax_id)
    {
        pax.on_bridge.store(false);
    }

    let prior_transporter = sim
        .substrate
        .entities
        .get(pax_id)
        .and_then(|pax| pax.passenger_role().transporter());
    if arm == BoardingArm::InfantryTransport {
        mark_boarded_transport_passenger(&mut sim.substrate, pax_id, carrier_id, open_topped);
        sim.apply_call_follow_ups(rules, context.effects());
        debug_assert_rider_active(&sim.substrate.entities, pax_id, open_topped);
    }
    let boarded = if arm.building() {

        sim.add_cargo_members(carrier_id, &[(pax_id, pax_size)], context.reborrow())
    } else {
        sim.add_passenger_with_context(carrier_id, &[(pax_id, pax_size)], context.reborrow())
    };

    debug_assert!(boarded, "boarding admission changed during one transaction");
    if !boarded {

        if absorber_entry {
            Simulation::restore_absorbed_infantry_tracking(
                &mut sim.substrate,
                &mut sim.houses,
                pax_id,
            );
        }
        if arm == BoardingArm::InfantryTransport
            && let Some(passenger) = sim.substrate.entities.get_mut(pax_id)
        {
            let role = passenger.passenger_role_mut();
            role.clear_carrier_relation();
            role.transporter = prior_transporter;
        }
        let _ = sim.reveal_entity_with_context(pax_id, context);
        return false;
    }

    if arm == BoardingArm::InfantryBuilding
        && let Some(pax) = sim.substrate.entities.get_mut(pax_id)
    {
        pax.navigation.stop_moving();
    }
    if arm.building() {
        if arm == BoardingArm::UnitAbsorber && extra_power {
            Simulation::invalidate_house_power(
                &sim.houses,
                &mut sim.power_states,
                carrier_owner,
                false,
            );
        }
    }
    if let Some((sound_id, coordinate)) = bio_reactor_entry_sound {
        sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(sound_id),
            crate::sim::anim_class::AnimWorldCoord {
                x: coordinate.x,
                y: coordinate.y,
                z: coordinate.z,
            },
        ));
    }
    if arm == BoardingArm::UnitTransport {
        mark_boarded_transport_passenger(&mut sim.substrate, pax_id, carrier_id, open_topped);
        sim.apply_call_follow_ups(rules, effects);
        debug_assert_rider_active(&sim.substrate.entities, pax_id, open_topped);
        sim.open_topped_passengers_take_target(pax_id, None, rules, effects);
    }
    true
}

pub fn add_garrison_occupant(
    sim: &mut Simulation,
    rules: &RuleSet,
    pax_id: u64,
    building_id: u64,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> Result<bool, crate::sim::world::FrameAdvanceError> {
    let Some(pax) = sim.substrate.entities.get(pax_id) else {
        return Ok(false);
    };
    let owner = pax.owner();
    let world =
        crate::sim::movement::ground_pose::object_get_coords(pax, sim.resolved_terrain.as_ref())
            .into();
    let Some(object) = sim.object_type(pax.type_ref(), rules) else {
        return Ok(false);
    };
    let (occupier, assaulter) = (object.occupier, object.assaulter);
    if !sim
        .substrate
        .entities
        .get(building_id)
        .is_some_and(|building| building.category() == EntityCategory::Structure)
    {
        return Ok(false);
    }
    let context = UninitContext::new(rules).with_effects(effects);
    if !occupier {
        if assaulter {
            garrison_eject::kill_building_occupants(sim, building_id, Some(pax_id), context);
            sim.turn_away_from_building(pax_id, building_id, rules, registry, effects)?;
        }
        return Ok(false);
    }
    if sim.techno_limbo_with_context(pax_id, context) != ConcealOutcome::Concealed {
        return Ok(false);
    }
    let Some(count) = sim.substrate.attach_garrison_occupant(building_id, pax_id) else {
        return Ok(false);
    };

    if rules.ares_form() {
        ares_occupier_entered(
            &mut sim.substrate.entities,
            &mut sim.substrate.call_follow_ups,
            &mut sim.interner,
            &sim.type_tech_levels,
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            building_id,
            owner,
            rules,
        );
        sim.apply_call_follow_ups(rules, effects);
    }
    refresh_spatial_threat(
        &mut sim.substrate,
        &sim.interner,
        &sim.house_alliances,
        &mut sim.houses,
        sim.resolved_terrain.as_ref(),
        building_id,
        rules,
        None,
    );

    if count == 1 {
        let type_id = sim
            .substrate
            .entities
            .get(building_id)
            .map(|building| building.type_ref());
        let _ = Simulation::mark_entity_refresh(&sim.substrate, building_id);
        if let Some(type_id) = type_id {
            sim.sound_events
                .emit(SimSoundEvent::StructureGarrisoned { owner, type_id });
        }
        sim.sound_events
            .emit(SimSoundEvent::BuildingGarrisonedSfx { owner, world });
    }
    if sim.houses.get(&owner).is_some_and(|house| house.is_human())
        && let Some(pax) = sim.substrate.entities.get_mut(pax_id)
    {
        pax.seldom.building_entry.clear_occupy_seeks();
    }
    Ok(true)
}

fn receive_gunner(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    transport_id: u64,
    pax_id: u64,
) {
    let Some(transport) = substrate.entities.get(transport_id) else {
        return;
    };
    let Some(object) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };

    if transport.category() != crate::map::entities::EntityCategory::Unit || !object.gunner {
        return;
    }
    let Some(passenger) = substrate.entities.get(pax_id) else {
        return;
    };

    let donor_rearming = passenger
        .seldom
        .rearm_timer
        .remaining(session.binary_frame() as i32)
        != 0;
    if substrate.temporal_receive_gunner(transport_id, pax_id) {
        if let Some(transport) = substrate.entities.get_mut(transport_id) {
            transport.set_gunner_weapon(7, object, rules.ares());
        }
        if donor_rearming {
            rearm_transferred_gunner(
                interner,
                session,
                scenario_rng,
                substrate,
                houses,
                rules,
                transport_id,
                7,
            );
        }
    }
    let mode = substrate
        .entities
        .get(pax_id)
        .and_then(|passenger| interner.object_type(passenger.type_ref(), rules))
        .map_or(0, |passenger| passenger.ifv_mode);
    if let Some(transport) = substrate.entities.get_mut(transport_id) {
        transport.set_gunner_weapon(mode, object, rules.ares());
    }
}

pub(crate) fn pop_cargo_head(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
) -> Option<u64> {
    entities
        .get_mut(transport_id)
        .and_then(|entity| entity.passenger_role_mut().cargo_mut())
        .and_then(|cargo| cargo.unload_first())
        .map(|(id, _)| id)
}

pub(crate) fn remove_cargo_passenger(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    fog: &FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    power_states: &mut PowerStates,
    super_weapons: &SuperWeapons,
    transport_id: u64,
    passenger: Option<u64>,
    rules: &RuleSet,
    effects: &mut FrameEffects<'_>,
) {
    if let Some(id) = passenger
        && let Some(cargo) = substrate
            .entities
            .get_mut(transport_id)
            .and_then(|entity| entity.passenger_role_mut().cargo_mut())
    {
        cargo.disembark(id);
    }
    if passenger.is_some()
        && let Some(transport) = substrate.entities.get(transport_id)
        && let Some(sound_id) = entity_object_type(interner, transport, rules)
            .and_then(|kind| kind.leave_transport_sound.as_deref())
    {
        sounds.emit(crate::sim::world::SimSoundEvent::VocAtCoord {
            sound_id: rules.sound_name(sound_id),
            coordinate: crate::sim::movement::ground_pose::position_world_coord(
                &transport.position,
            ),
            flags: 0,
        });
        effects.flush_sound(
            || {
                client_world(
                    session,
                    interner,
                    &*houses,
                    alliances,
                    fog,
                    terrain,
                    &substrate.entities,
                    &*sounds,
                    super_weapons,
                )
            },
            rules,
        );
    }
    if substrate.entities.get(transport_id).is_some_and(|entity| {
        entity
            .passenger_role()
            .cargo()
            .is_some_and(|cargo| cargo.is_empty())
            && entity_object_type(interner, entity, rules).is_some_and(|kind| kind.gunner)
    }) {
        remove_gunner(
            &mut *substrate,
            interner,
            session,
            &mut *rng,
            &mut *houses,
            &mut *power_states,
            rules,
            transport_id,
            passenger,
        );
    }
}

pub(crate) fn remove_gunner(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    rng: &mut SimRng,
    houses: &mut Houses,
    power_states: &mut PowerStates,
    rules: &RuleSet,
    transport_id: u64,
    pax_id: Option<u64>,
) {
    let Some(transport) = substrate.entities.get(transport_id) else {
        return;
    };
    let Some(object) = interner.object_type(transport.type_ref(), rules) else {
        return;
    };

    if transport.category() != EntityCategory::Unit || !object.gunner {
        return;
    }

    let donor_rearming = transport
        .seldom
        .rearm_timer
        .remaining(session.binary_frame() as i32)
        != 0;
    if let Some(pax_id) = pax_id
        && Simulation::temporal_remove_gunner(
            &mut *substrate,
            &mut *houses,
            &mut *power_states,
            transport_id,
            pax_id,
            rules.ares_form(),
        )
        && donor_rearming
    {
        rearm_transferred_gunner(
            interner,
            session,
            &mut *rng,
            &mut *substrate,
            &*houses,
            rules,
            pax_id,
            0,
        );
    }
    if let Some(transport) = substrate.entities.get_mut(transport_id) {
        transport.set_gunner_weapon(0, object, rules.ares());
    }
}

fn rearm_transferred_gunner(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    substrate: &mut ObjectSubstrate,
    houses: &Houses,
    rules: &RuleSet,
    receiver: u64,
    slot: i32,
) {
    let Some(actor) = substrate.entities.get_mut(receiver) else {
        return;
    };
    let burst_index = actor.seldom.weapon_burst.advance();
    let actor = substrate.entities.get(receiver).unwrap();
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return;
    };
    let weapon = crate::sim::combat::combat_weapon::get_weapon(
        actor,
        object,
        slot,
        &substrate.entities,
        rules,
        interner,
    );

    let target = actor
        .attack_target
        .target()
        .unwrap_or(crate::sim::combat::TargetKind::Cell(
            actor.position.rx(),
            actor.position.ry(),
        ));
    let snapshot = crate::sim::combat::build_attacker_snapshot(actor, target, None);
    let live = actor.live_particles();
    let rof = crate::sim::combat::world_fire::snapshot_get_rof(
        scenario_rng,
        &*substrate,
        houses,
        rules,
        &snapshot,
        object,
        weapon,
        live,
        burst_index,
    );
    let frame = session.binary_frame() as i32;
    if let Some(actor) = substrate.entities.get_mut(receiver) {
        actor.seldom.rearm_timer.start(frame, rof);
    }
}

pub(crate) fn open_topped_riders_follow(
    entities: &mut crate::sim::entity_store::EntityStore,
    transport_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
) {
    let Some((count, position)) = entities.get(transport_id).and_then(|transport| {
        let count = transport
            .passenger_role()
            .cargo()
            .map(|cargo| cargo.passengers().len())
            .unwrap_or(0);
        if count == 0 {
            return None;
        }
        if !interner
            .object_type(transport.type_ref(), rules)
            .is_some_and(|object| object.open_topped)
        {
            return None;
        }
        Some((count, transport.position))
    }) else {
        return;
    };
    for index in 0..count {
        let Some(rider) = entities.get(transport_id).and_then(|transport| {
            transport
                .passenger_role()
                .cargo()
                .and_then(|cargo| cargo.passengers().get(index).copied())
        }) else {
            break;
        };
        if let Some(entity) = entities.get_mut(rider) {
            entity.position.copy_from(position);
        }
    }
}

impl Simulation {

    pub(crate) fn open_topped_passengers_take_target(
        &mut self,
        transport_id: u64,
        target: Option<crate::sim::combat::TargetKind>,
        rules: &RuleSet,
        frame_effects: &mut FrameEffects<'_>,
    ) {
        let Some(transport) = self.substrate.entities.get(transport_id) else {
            return;
        };
        if !self
            .object_type(transport.type_ref(), rules)
            .is_some_and(|object| object.open_topped)
        {
            return;
        }
        let mut stack = [0u64; 24];
        let mut heap = Vec::new();
        let count = {
            let ids = transport
                .passenger_role()
                .cargo()
                .map(|cargo| cargo.passengers())
                .unwrap_or(&[]);
            if ids.len() <= stack.len() {
                let count = ids.len();
                stack[..count].copy_from_slice(ids);
                count
            } else {
                heap.extend_from_slice(ids);
                heap.len()
            }
        };
        let passengers: &[u64] = if heap.is_empty() {
            &stack[..count]
        } else {
            &heap
        };
        for &passenger in passengers {

            let _ = self.assign_target_represented(passenger, target, rules, frame_effects);
        }
    }
}

fn is_at_or_below_red_hp(current: i32, strength: i32, condition_red: f64) -> bool {
    use crate::util::native_x87::MaskedX87Ordering::{Equal, Less, Unordered};
    current > 0
        && matches!(
            crate::sim::combat::Health::new(current).compare_ratio(strength, condition_red),
            Less | Equal | Unordered
        )
}

pub(crate) fn reconcile_civilian_garrison_owner_for_building(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    building_id: u64,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(building) = sim.substrate.entities.get(building_id) else {
        return false;
    };
    let Some(object) = sim.object_type(building.type_ref(), rules) else {
        return false;
    };
    if building.category() != EntityCategory::Structure
        || !object.can_be_occupied
        || sim.object_tech_level(object) != -1
    {
        return false;
    }
    if is_at_or_below_red_hp(
        building.health.current(),
        object.strength,
        rules.general.condition_red,
    ) {
        garrison_eject::sell_building_occupants(
            sim,
            rules,
            building_id,
            garrison_eject::GarrisonEjectMode::Release,
            effects,
        );
    }

    let Some(building) = sim.substrate.entities.get(building_id) else {
        return false;
    };

    let occupants = building.passenger_role().occupants();
    let current_owner = building.owner();
    let cargo_empty = occupants.is_empty();

    let first_passenger = occupants.ids().first().copied();

    let Some(civilian_owner) = sim.civilian_side_house_in_pass(rules) else {

        return false;
    };
    if !cargo_empty && current_owner == civilian_owner {
        let Some(new_owner) = first_passenger
            .and_then(|passenger_id| sim.substrate.entities.get(passenger_id))
            .map(|passenger| passenger.owner())
        else {
            return false;
        };
        refresh_garrison_anims(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building_id,
            rules,
        );
        sim.change_owner_with_rules(building_id, new_owner, rules, registry, effects);
        return new_owner != current_owner;
    }

    if cargo_empty && current_owner != civilian_owner {
        if house_is_human_player(&sim.session, &sim.houses, current_owner) {

            if let Some(sound_id) = rules.general.building_abandoned_sound.as_deref() {
                sim.sound_events.emit(SimSoundEvent::VocCentered {
                    sound_id: rules.sound_name(sound_id),
                });
            }
            let building = sim.substrate.entities.get(building_id).unwrap();
            sim.sound_events.emit(SimSoundEvent::StructureAbandoned {
                owner: current_owner,
                type_id: building.type_ref(),
                radar: crate::sim::radar::RadarEventRequest::new(
                    crate::sim::radar::RadarEventType::StructureAbandoned,
                    building.position.rx(),
                    building.position.ry(),
                ),
            });
        }
        refresh_garrison_anims(
            sim.object_placement_scope_depth(),
            &mut sim.substrate,
            &mut sim.interner,
            &sim.building_upgrade_art_names,
            &mut sim.terrain_objects,
            &sim.ore_growth_config,
            &mut sim.ore_growth_state,
            &sim.session,
            &mut sim.scenario_rng,
            &mut sim.native_unique_ids,
            &mut sim.fog,
            &mut sim.lifecycle_test_events,
            &mut sim.sound_events,
            &mut sim.projectiles,
            &mut sim.waves,
            &mut sim.expiry_listeners,
            &mut sim.resolved_terrain,
            &sim.shared_cell_dummy,
            &mut sim.overlay_grid,
            &mut sim.smudge_grid,
            &mut sim.dirty_cells,
            &sim.power_states,
            &mut sim.alpha_shapes,
            building_id,
            rules,
        );
        sim.change_owner_with_rules(building_id, civilian_owner, rules, registry, effects);
        return true;
    }

    false
}

#[cfg(any(test, feature = "test-support"))]
fn tick_entry_arrival(sim: &mut Simulation, rules: &RuleSet) {
    use crate::sim::mission::MissionType;
    let arriving: Vec<u64> = sim
        .substrate
        .entities
        .keys_sorted()
        .into_iter()
        .filter(|&id| {
            sim.substrate.entities.get(id).is_some_and(|entity| {
                matches!(
                    entity.mission.effective().known(),
                    Some(MissionType::Enter | MissionType::Capture)
                )
            })
        })
        .collect();
    for id in arriving {
        sim.per_cell_process(
            id,
            crate::sim::movement::PerCellReason::Arrival,
            rules,
            None,
            &mut FrameEffects::default(),
        )
        .expect("supplied infantry arrival");
    }
}

#[cfg(all(test, tests_sim_p_s))]
mod gunner_tests;

#[cfg(all(test, tests_sim_p_s))]
mod allegiance_tests;

#[cfg(all(test, tests_sim_p_s))]
pub(crate) mod assault_tests;

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;
    use crate::map::entities::EntityCategory;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    use crate::sim::world::RevealOutcome;

    #[test]
    fn sparse_passenger_role_avoids_default_storage_and_roundtrips() {
        let mut role = crate::util::sparse::Sparse::<PassengerRole>::default();
        assert!(!role.is_stored());
        assert_eq!(
            crate::util::save_codec::serialize(&role).unwrap(),
            crate::util::save_codec::serialize(&PassengerRole::default()).unwrap()
        );
        *role = PassengerRole::inside_for_test(7, true);
        assert!(role.is_stored());
        let bytes = crate::util::save_codec::serialize(&role).unwrap();
        let loaded: crate::util::sparse::Sparse<PassengerRole> =
            crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(*loaded, *role);
        assert_eq!(loaded.inside_transport(), Some((7, true)));
        assert_eq!(
            crate::util::save_codec::layout::describe::<crate::util::sparse::Sparse<PassengerRole>>()
                .unwrap(),
            crate::util::save_codec::layout::describe::<PassengerRole>().unwrap()
        );
    }

    fn open_topped_test_rules() -> RuleSet {
        let ini = IniFile::from_str(
            "\
[InfantryTypes]
0=E1
[VehicleTypes]
0=BFRT
[AircraftTypes]
[BuildingTypes]

[E1]
Strength=125
Armor=none
Speed=4
Size=1
OpenTransportWeapon=0

[BFRT]
Strength=600
Armor=heavy
Speed=4
Passengers=5
SizeLimit=2
OpenTopped=yes

[General]
FixtureOnly=1
[AudioVisual]
ConditionRed=25%
ConditionYellow=50%
",
        );
        RuleSet::from_ini(&ini).expect("parse open-topped test rules")
    }

    fn spawn_transport(
        sim: &mut Simulation,
        rules: &RuleSet,
        type_ref: &str,
        owner_str: &str,
        rx: u16,
        ry: u16,
    ) -> u64 {
        let stable_id = sim.substrate.allocate_stable_id();
        let owner_id = sim.interner.intern(owner_str);
        let type_id = sim.interner.intern(type_ref);
        let obj = rules.object(type_ref).expect("transport type exists");
        let mut entity = GameEntity::test_default(stable_id, type_ref, owner_str, rx, ry);
        entity.set_owner_for_test(owner_id);
        entity.set_type_ref_for_test(type_id);
        entity.set_category_for_test(EntityCategory::Unit);
        entity.set_passenger_role_for_test(PassengerRole::transport(PassengerCargo::new(
            obj.passengers.max(0) as u32,
            obj.size_limit,
        )));
        sim.substrate.entities.insert(entity);
        assert!(matches!(
            sim.reveal_entity_with_rules(stable_id, rules),
            RevealOutcome::Revealed { .. }
        ));
        if sim.resolved_terrain.is_some() {
            assert!(
                sim.substrate
                    .entities
                    .get(stable_id)
                    .unwrap()
                    .cached_spatial_threat()
                    .is_some(),
                "admitted fixture Unlimbo publishes Techno+508"
            );
        }
        stable_id
    }

    fn spawn_entering_infantry(
        sim: &mut Simulation,
        rules: &RuleSet,
        type_ref: &str,
        owner_str: &str,
        transport_id: u64,
        rx: u16,
        ry: u16,
    ) -> u64 {
        let stable_id = sim.substrate.allocate_stable_id();
        let owner_id = sim.interner.intern(owner_str);
        let type_id = sim.interner.intern(type_ref);
        let mut ge = GameEntity::test_default(stable_id, type_ref, owner_str, rx, ry);
        ge.set_owner_for_test(owner_id);
        ge.set_type_ref_for_test(type_id);
        ge.set_category_for_test(EntityCategory::Infantry);
        ge.mission_leaf =
            crate::sim::mission::leaf::MissionLeafState::for_entity_category(ge.category());
        let capture = sim
            .substrate
            .entities
            .get(transport_id)
            .and_then(|target| sim.object_type(target.type_ref(), rules))
            .is_some_and(|object| object.can_be_occupied);
        sim.substrate.entities.insert(ge);
        assert!(matches!(
            sim.reveal_entity_with_rules(stable_id, rules),
            RevealOutcome::Revealed { .. }
        ));

        let ge = sim.substrate.entities.get_mut(stable_id).unwrap();
        ge.navigation
            .set_nav_com_for_test(Some(crate::sim::components::NavTargetRef::object(
                transport_id,
            )));
        ge.mission.set_current_for_test(
            crate::sim::mission::MissionId::from_known(if capture {
                crate::sim::mission::MissionType::Capture
            } else {
                crate::sim::mission::MissionType::Enter
            }),
            0,
        );
        if sim.resolved_terrain.is_some() {
            assert!(
                sim.substrate
                    .entities
                    .get(stable_id)
                    .unwrap()
                    .cached_spatial_threat()
                    .is_some(),
                "admitted fixture Unlimbo publishes Techno+508"
            );
        }
        stable_id
    }

    #[test]
    fn retail_no_service_building_carries_passengers() {
        let Some(rules) = crate::rules::retail_ini_fixture::retail_rulesmd_rules() else {
            return;
        };
        let mut services = 0;
        for name in &rules.building_ids {
            let Some(object) = rules.object(name) else {
                continue;
            };
            if object.unit_repair || object.unit_reload || object.dock_unload {
                services += 1;
                assert!(object.passengers <= 0, "{name}");
            }
        }
        assert!(services > 0, "retail has depots and refineries");
    }
}
