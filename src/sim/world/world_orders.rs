use crate::sim::world::FrameEffects;

use super::{SimSoundEvent, Simulation};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::aircraft::carryall::carryall_tote_action;
use crate::sim::ares_tunnel::AresTunnels;
use crate::sim::ares_tunnel::ares_tunnel_type;
use crate::sim::c4_plant::infantry_per_cell_sabotage;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::combat;
use crate::sim::control_authority::{CommandCapability, ControlScope};
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;
use crate::sim::movement::assign_null_destination;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::movement::navcom::navigation_target_coordinate;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::pathfinding::PathGrid;
use crate::sim::scenario_session::{NativePlayerIdentity, ScenarioSession};
use crate::sim::spy_infiltration::infiltrate_building;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::gated::DebugTools;
use crate::sim::world::sim_construction::rule_handles;
use crate::sim::world::sim_house_ownership::owner_is_human;
use crate::sim::world::world_commands::local_grant_source;
use crate::sim::world::world_spawn::construction_yard_redeploy_core_gate;
use crate::sim::world::world_spawn::entity_object_type;

#[derive(Clone)]
pub struct ControlProjection<'a> {
    session: &'a ScenarioSession,
    houses: &'a Houses,
    source: Option<(i8, InternedId)>,
}

impl<'a> ControlProjection<'a> {

    pub fn for_native_view(session: &'a ScenarioSession, houses: &'a Houses) -> Self {
        Self {
            session,
            houses,
            source: None,
        }
    }

    pub fn native_player_on(&self, owner: InternedId, viewer: Option<InternedId>) -> bool {
        match self.session.native_player_identity() {
            NativePlayerIdentity::PlayerPointer => viewer == Some(owner),
            NativePlayerIdentity::HouseFlags => self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_human() || house.player_control()),
        }
    }

    pub(super) fn uses_player_pointer(&self) -> bool {
        self.session.native_player_identity() == NativePlayerIdentity::PlayerPointer
    }

    pub fn local_command_house(&self) -> Option<InternedId> {
        if self.session.has_custom_control_grants() {
            self.source.map(|(_, house)| house)
        } else {
            self.native_player_pointer()
        }
    }

    fn native_player_pointer(&self) -> Option<InternedId> {

        self.session.current_house()
    }

    pub fn native_current_player(&self, owner: InternedId) -> bool {
        self.native_player_on(owner, self.native_player_pointer())
    }

    pub(super) const fn source(&self) -> Option<(i8, InternedId)> {
        self.source
    }

    fn granted_scope(&self, owner: InternedId) -> Option<ControlScope> {
        self.session
            .has_custom_control_grants()
            .then(|| match self.source {
                Some((_, primary)) if primary == owner => ControlScope::OwnFull,
                Some((source, _)) => {
                    self.session
                        .delegated_control_scope(self.houses, source, owner)
                }
                None => ControlScope::None,
            })
    }

    pub(super) fn has_delegated_full_control(&self, owner: InternedId) -> bool {
        self.granted_scope(owner) == Some(ControlScope::FullControl)
    }

    pub(super) fn permits(&self, owner: InternedId, capability: CommandCapability) -> Option<bool> {
        self.granted_scope(owner)
            .map(|scope| scope.permits(capability))
    }

    pub fn can_order(&self, owner: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or_else(|| self.native_current_player(owner))
    }

    pub fn can_order_from(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or(owner == player)
    }

    pub fn can_manage_primary_house(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::PrimaryHouse)
            .unwrap_or(owner == player)
    }

    pub fn can_manage_from(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::FullControl)
            .unwrap_or(owner == player)
    }

    pub fn can_manage(&self, owner: InternedId) -> bool {
        self.permits(owner, CommandCapability::FullControl)
            .unwrap_or_else(|| self.native_current_player(owner))
    }

    pub fn can_select(&self, owner: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or_else(|| match self.session.native_player_identity() {
                NativePlayerIdentity::PlayerPointer => self.native_current_player(owner),
                NativePlayerIdentity::HouseFlags => self
                    .houses
                    .get(&owner)
                    .is_some_and(|house| house.player_control()),
            })
    }

    fn can_order_as_native_owner(&self, owner: InternedId, player: InternedId) -> bool {
        self.permits(owner, CommandCapability::Tactical)
            .unwrap_or_else(|| owner == player && self.native_current_player(owner))
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct CapturedInfantryType(i32);

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct VehicleCaptureOutcome {
    pub(crate) consumed: bool,
    pub(crate) bridge_state_changed: bool,
}

impl CapturedInfantryType {

    pub(crate) const fn constructed() -> Self {
        Self(-1)
    }

    pub(crate) const fn get(self) -> i32 {
        self.0
    }

    pub(crate) fn record(&mut self, native_index: i32) {
        self.0 = native_index;
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum InfantryPerCellBuildingAdmission {
    MissionNotAdmitted,
    NoMatchingGroundBuilding,
    UndeployBuilding,
    GroundBuilding(u64),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EngineerBuildingAction {
    Capture,
    Damage,
    Repair(bool),
    EnterHospital,
    EnterGrinder,

    NoEnter,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UnitRepairAction {
    Repair,
    Select,
    Move,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct HealArmKeys {
    pub force_move: bool,
    pub guard_area: bool,
    pub moves: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfantryHealAction {

    AttackSupport,

    Heal { organic: bool },

    Select,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryClickAction {

    Enter,

    Grind,

    NoEnter,

    Tote,

    Nothing,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EntryBaseAction {

    Select,

    Other,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct BuildingEntryResult {
    pub(crate) bridge_state_changed: bool,
    pub(crate) return_before_foot: bool,
}

impl Simulation {

    pub(crate) fn infantry_try_thief_capture(
        &mut self,
        actor_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        effects: &mut FrameEffects<'_>,
    ) -> Result<VehicleCaptureOutcome, String> {
        use crate::sim::components::NavTargetRef;
        use crate::sim::movement::ground_pose::object_get_coords;
        use crate::util::native_x87::distance_3d_leptons;
        let Some(actor) = self.substrate.entities.get(actor_id) else {
            return Ok(VehicleCaptureOutcome::default());
        };
        if actor.category() != EntityCategory::Infantry {
            return Ok(VehicleCaptureOutcome::default());
        }

        let Some(nav @ NavTargetRef::Object { id: target_id }) = actor.navigation.nav_com() else {
            return Ok(VehicleCaptureOutcome::default());
        };
        if !entity_object_type(&self.interner, actor, rules).is_some_and(|ty| {
            if rules.ares() {

                ty.vehicle_thief || ty.driver_rules().can_drive()
            } else {
                ty.thief
            }
        }) {
            return Ok(VehicleCaptureOutcome::default());
        }
        let Some(target) = self.substrate.entities.get(target_id) else {
            return Ok(VehicleCaptureOutcome::default());
        };
        if target.category() != EntityCategory::Unit
            || crate::sim::combat::combat_weapon::is_ally_by_object(
                Some(&self.house_alliances),
                &self.interner,
                actor.owner(),
                target.owner(),
            )
        {
            return Ok(VehicleCaptureOutcome::default());
        }

        let approach = navigation_target_coordinate(
            &self.substrate.entities,
            &self.substrate.voxel_anims,
            &self.interner,
            &self.terrain_objects,
            self.resolved_terrain.as_ref(),
            nav,
            Some(actor_id),
            rules,
        )?;
        let from = object_get_coords(actor, self.resolved_terrain.as_ref());
        let to = object_get_coords(target, self.resolved_terrain.as_ref());
        let xyz = |point: crate::sim::components::DriveCoord| [point.x, point.y, point.z];
        let distance = distance_3d_leptons(xyz(from), xyz(to));
        if approach.z.wrapping_sub(from.z).wrapping_abs()
            < crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS
            && distance < 128
        {
            if rules.ares() {

                let outcome =
                    self.ares_capture_vehicle(actor_id, target_id, rules, registry, effects)?;
                if outcome.consumed {
                    self.uninit_with_context(
                        actor_id,
                        super::UninitContext::new(rules).with_effects(effects),
                    );
                }
                return Ok(outcome);
            } else {

                let mut context = super::UninitContext::new(rules).with_effects(effects);
                self.dispatch_object_tag_event(
                    target_id,
                    1,
                    Some(actor_id),
                    None,
                    context.reborrow(),
                );
                crate::sim::radio::transmit_object_message_to_contact(
                    &mut self.substrate,
                    &self.interner,
                    &self.house_alliances,
                    &self.houses,
                    &self.ares_tunnels,
                    &self.terrain_objects,
                    self.resolved_terrain.as_ref(),
                    self.session.binary_frame(),
                    &mut self.lifecycle_test_events,
                    target_id,
                    crate::sim::radio::RadioMessage::Break,
                    rules,
                );
                self.detach_all(target_id, false, context.reborrow());
                self.trigger_runtime
                    .transfer_object_tag(actor_id, target_id);
                if let Some(owner) = self
                    .substrate
                    .entities
                    .get(actor_id)
                    .map(|actor| actor.owner())
                {
                    self.change_owner_with_rules(
                        target_id,
                        owner,
                        rules,
                        registry,
                        context.effects(),
                    );
                }
                let captor_type = self
                    .substrate
                    .entities
                    .get(actor_id)
                    .and_then(|actor| entity_object_type(&self.interner, actor, rules))
                    .and_then(|ty| {
                        rules.type_array_index(
                            crate::rules::object_type::ObjectCategory::Infantry,
                            &ty.id,
                        )
                    });
                if let Some(index) = captor_type
                    && let Some(target) = self.substrate.entities.get_mut(target_id)
                {
                    target.seldom.capture_infantry_type_index.record(index);
                }

                self.uninit_with_context(actor_id, context);
                return Ok(VehicleCaptureOutcome {
                    consumed: true,
                    bridge_state_changed: false,
                });
            }
        }

        let destination = crate::sim::movement::motion_query::destination(actor)
            .ok_or_else(|| format!("Thief {actor_id} has no active locomotor destination"))?;
        let null = crate::sim::components::DriveCoord { x: 0, y: 0, z: 0 };
        let reissue = if destination == null {
            true
        } else if distance < 512 {
            distance_3d_leptons(xyz(to), xyz(destination)) > 128
        } else {
            let cell = |coord: crate::sim::components::DriveCoord| {
                (
                    crate::util::lepton::lepton_to_cell_packed(coord.x),
                    crate::util::lepton::lepton_to_cell_packed(coord.y),
                )
            };
            cell(destination) != cell(approach)
        };
        if reissue {
            self.assign_destination_represented(actor_id, Some(nav), rules, effects)
                .map_err(|error| format!("Thief {actor_id} destination: {error}"))?;
        }
        Ok(VehicleCaptureOutcome::default())
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "bridge_engineer_admission_tests.rs"]
mod bridge_engineer_admission_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "building_control_tests.rs"]
mod building_control_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "multi_engineer_tests.rs"]
mod multi_engineer_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "passenger_entry_tests.rs"]
mod passenger_entry_tests;

#[cfg(all(test, tests_sim_world_t_z))]
#[path = "self_deploy_site_tests.rs"]
mod self_deploy_site_tests;

fn infiltrator_admits(
    infantry: &crate::rules::object_type::ObjectType,
    building: &crate::rules::object_type::ObjectType,
) -> bool {
    infantry.infiltrate
        && if infantry.agent {
            building.spyable
        } else {
            building.capturable
        }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfiltrateAction {
    None,
    Spy,
    Sabotage,
    Capture,
    C4,
}

fn multi_engineer_damage(health: combat::Health, strength: i32, condition_red: f64) -> Option<i32> {
    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};

    if health.compare_ratio(strength, condition_red) != MaskedX87Ordering::Greater {
        return None;
    }
    let constant = |value: f64| X87::load_f64(NativeF64Bits::from_bits(value.to_bits()));

    let (half, one) = (constant(0.5), constant(1.0));
    let red = constant(condition_red);
    let strength = X87::load_i32(strength);

    let floor = X87::ftol_i32_low_masked(X87::mul(X87::mul(strength, red), half));
    let remaining = health.current().wrapping_sub(floor);

    let share = X87::mul(strength, X87::mul(X87::sub(one, X87::mul(red, half)), half));
    Some(match X87::compare(share, X87::load_i32(remaining)) {
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => X87::ftol_i32_low_masked(share),
        MaskedX87Ordering::Equal | MaskedX87Ordering::Greater => remaining,
    })
}

impl Simulation {

    pub fn click_order_receivers(&self, selection: &[u64], ares: bool) -> Vec<u64> {
        click_order_receivers(&self.substrate.entities, selection, ares)
    }
}

pub fn click_order_receivers(entities: &EntityStore, selection: &[u64], ares: bool) -> Vec<u64> {
    selection
        .iter()
        .copied()
        .filter(|&id| {
            !entities.get(id).is_some_and(|entity| {
                entity.berserk.is_active() || (ares && entity.deactivated.is_offline())
            })
        })
        .collect()
}

impl Simulation {

    pub fn unit_repair_action(
        &self,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<UnitRepairAction> {
        unit_repair_action(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

pub fn unit_repair_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<UnitRepairAction> {
    unit_repair_action_with(
        occupancy,
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        &control_projection(session, houses),
        actor_id,
        target_id,
        issuing_house,
        keys,
        rules,
    )
}

impl Simulation {
    pub fn unit_repair_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<UnitRepairAction> {
        unit_repair_action_with(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            control,
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

pub fn unit_repair_action_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<UnitRepairAction> {
    let actor = entities.get(actor_id)?;
    let actor_type = interner.object_type(actor.type_ref(), rules)?;
    if actor.category() != EntityCategory::Unit
        || !control.can_order_as_native_owner(actor.owner(), issuing_house)
        || combat::combat_weapon::weapon_damage_value(actor, actor_type, entities, rules, interner)
            >= 0
    {
        return None;
    }
    let target = entities.get(target_id)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    if !alliances.is_allied(interner, actor.owner(), target.owner()) {
        return Some(UnitRepairAction::Move);
    }
    if rules.ares() {
        return ares_unit_heal_arm(
            occupancy,
            entities,
            interner,
            terrain_objects,
            alliances,
            terrain,
            overlays,
            binary_frame,
            actor_id,
            target_id,
            keys,
            rules,
        );
    }
    vanilla_unit_heal_arm(
        occupancy,
        interner,
        terrain,
        actor_id,
        target_id,
        target,
        target_type,
        rules,
    )
}

fn vanilla_unit_heal_arm(
    occupancy: &OccupancyGrid,
    interner: &StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    actor_id: u64,
    target_id: u64,
    target: &crate::sim::game_entity::GameEntity,
    target_type: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> Option<UnitRepairAction> {

    let vehicle = crate::sim::combat::vehicle_like(
        target.category(),
        target_type.non_vehicle,
        target_type.is_1x1_with_undeploy(),
        || {
            if let Some(terrain) = resolved_terrain {
                let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
                crate::sim::movement::air_movement::is_low_flying_in_query(
                    target,
                    &cells,
                    Some((rules, interner)),
                )
            } else {
                crate::sim::movement::air_movement::is_low_flying(
                    target,
                    None,
                    Some((rules, interner)),
                )
            }
        },
    );
    if !vehicle || target_id == actor_id {

        return (target.category() != EntityCategory::Structure)
            .then_some(UnitRepairAction::Select);
    }

    if aircraft_rests_on_building(occupancy, resolved_terrain, target) {
        return None;
    }

    (!target.health.is_full(target_type.strength)).then_some(UnitRepairAction::Repair)
}

fn aircraft_rests_on_building(
    occupancy: &OccupancyGrid,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    target: &crate::sim::game_entity::GameEntity,
) -> bool {
    if target.category() != EntityCategory::Aircraft {
        return false;
    }
    let coord = crate::sim::movement::ground_pose::position_world_coord(&target.position);
    let cell = resolved_terrain.and_then(|terrain| {
        let cells = crate::map::resolved_terrain::NativeCellQuery::isolated(terrain);
        match cells.lookup_world(coord.x, coord.y) {
            crate::map::cell_index::NativeCellIdentity::Real(index) => {
                let cell = &terrain.cells()[index];
                Some((cell.rx, cell.ry))
            }
            crate::map::cell_index::NativeCellIdentity::Dummy => None,
        }
    });
    cell.is_some_and(|(rx, ry)| {
        occupancy
            .first_building_on_layer(rx, ry, MovementLayer::Ground)
            .is_some()
    })
}

fn ares_heal_verses_positive(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some(target)) = (entities.get(actor_id), entities.get(target_id)) else {
        return false;
    };
    let (Some(actor_type), Some(target_type)) = (
        interner.object_type(actor.type_ref(), rules),
        interner.object_type(target.type_ref(), rules),
    ) else {
        return false;
    };
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::isolated);
    combat::combat_weapon::select_weapon_index_against_in_query(
        rules,
        actor,
        actor_type,
        &combat::combat_weapon::attacker_facts(actor, actor_type),
        Some(&combat::TargetKind::Entity(target_id)),
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        Some(alliances),
    )
    .and_then(|index| {
        combat::combat_weapon::get_weapon(actor, actor_type, index, entities, rules, interner)
    })
    .and_then(|weapon| rules.weapon_warhead(weapon))
    .is_some_and(|warhead| {
        f64::from_bits(
            warhead
                .interaction(target_type.armor_id())
                .multiplier()
                .bits(),
        ) > 0.0
    })
}

fn ares_unit_heal_arm(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    actor_id: u64,
    target_id: u64,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<UnitRepairAction> {
    if keys.guard_area {
        return None;
    }
    let select = Some(UnitRepairAction::Select);
    if target_id == actor_id || keys.force_move {
        return select;
    }
    let target = entities.get(target_id)?;
    let target_type = interner.object_type(target.type_ref(), rules)?;
    if target.health.is_full(target_type.strength)
        || aircraft_rests_on_building(occupancy, terrain, target)
        || !ares_heal_verses_positive(
            entities,
            interner,
            terrain_objects,
            alliances,
            terrain,
            overlays,
            binary_frame,
            actor_id,
            target_id,
            rules,
        )
    {
        return select;
    }
    Some(UnitRepairAction::Repair)
}

impl Simulation {

    pub fn infantry_heal_action(
        &self,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<InfantryHealAction> {
        infantry_heal_action(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.house_alliances,
            &self.houses,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

pub fn infantry_heal_action(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<InfantryHealAction> {
    infantry_heal_action_with(
        entities,
        interner,
        terrain_objects,
        alliances,
        terrain,
        overlays,
        session.binary_frame(),
        &control_projection(session, houses),
        actor_id,
        target_id,
        issuing_house,
        keys,
        rules,
    )
}

impl Simulation {
    pub fn infantry_heal_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        issuing_house: InternedId,
        keys: HealArmKeys,
        rules: &RuleSet,
    ) -> Option<InfantryHealAction> {
        infantry_heal_action_with(
            &self.substrate.entities,
            &self.interner,
            &self.terrain_objects,
            &self.house_alliances,
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            self.session.binary_frame(),
            control,
            actor_id,
            target_id,
            issuing_house,
            keys,
            rules,
        )
    }
}

pub fn infantry_heal_action_with(
    entities: &EntityStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    issuing_house: InternedId,
    keys: HealArmKeys,
    rules: &RuleSet,
) -> Option<InfantryHealAction> {
    let actor = entities.get(actor_id)?;
    let actor_type = interner.object_type(actor.type_ref(), rules)?;
    if actor.category() != EntityCategory::Infantry
        || target_id == actor_id
        || !control.can_order_as_native_owner(actor.owner(), issuing_house)
        || combat::combat_weapon::weapon_damage_value(actor, actor_type, entities, rules, interner)
            >= 0
    {
        return None;
    }
    let Some(target) = entities.get(target_id) else {
        return terrain_objects
            .get(target_id)
            .map(|_| InfantryHealAction::AttackSupport);
    };
    let target_type = interner.object_type(target.type_ref(), rules)?;
    if !alliances.is_allied(interner, actor.owner(), target.owner()) {
        return Some(InfantryHealAction::AttackSupport);
    }
    let damaged = !target.health.is_full(target_type.strength);
    let infantry = target.category() == EntityCategory::Infantry;
    if rules.ares() {
        if damaged
            && !keys.force_move
            && ares_heal_verses_positive(
                entities,
                interner,
                terrain_objects,
                alliances,
                terrain,
                overlays,
                binary_frame,
                actor_id,
                target_id,
                rules,
            )
        {
            return Some(InfantryHealAction::Heal {
                organic: target_type.organic || infantry,
            });
        }
        if target.category() == EntityCategory::Structure && target_type.grinding {
            return None;
        }
    } else if infantry && damaged {
        return Some(InfantryHealAction::Heal { organic: true });
    }
    if target_type.passengers != 0 || keys.guard_area || keys.moves {
        return None;
    }
    Some(InfantryHealAction::Select)
}

impl Simulation {

    pub fn infantry_healer_guards_itself(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        rules: &RuleSet,
    ) -> bool {
        infantry_healer_guards_itself(
            &self.substrate.entities,
            &self.interner,
            control,
            actor_id,
            rules,
        )
    }
}

pub fn infantry_healer_guards_itself(
    entities: &EntityStore,
    interner: &StringInterner,
    control: &ControlProjection<'_>,
    actor_id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(actor) = entities.get(actor_id) else {
        return false;
    };
    let Some(actor_type) = interner.object_type(actor.type_ref(), rules) else {
        return false;
    };
    actor.category() == EntityCategory::Infantry
        && control.can_order(actor.owner())
        && combat::combat_weapon::weapon_damage_value(actor, actor_type, entities, rules, interner)
            < 0
        && !(rules.ares() && actor_type.techno_combat().no_self_guard_area())
}

impl Simulation {

    pub fn unit_building_click_action(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        unit_building_click_action(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            &self.ares_tunnels,
            actor_id,
            target_id,
            rules,
        )
    }
}

pub fn unit_building_click_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    unit_building_click_action_with(
        occupancy,
        entities,
        interner,
        alliances,
        ares_tunnels,
        &control_projection(session, houses),
        actor_id,
        target_id,
        rules,
    )
}

fn unit_building_click_action_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    let actor = entities.get(actor_id)?;
    let target = entities.get(target_id)?;
    if actor.category() != EntityCategory::Unit
        || !control.can_order(actor.owner())
        || !combat::combat_weapon::is_ally_by_object(
            Some(alliances),
            interner,
            target.owner(),
            actor.owner(),
        )
        || target.is_warped_out()
        || target.category() != EntityCategory::Structure
        || crate::sim::radio::receive::can_load_query(
            occupancy,
            entities,
            interner,
            alliances,
            ares_tunnels,
            target_id,
            actor_id,
            rules,
        ) != crate::sim::radio::RadioResponse::Roger
    {
        return None;
    }
    if interner.object_type(actor.type_ref(), rules)?.movement_zone
        == crate::rules::locomotor_type::MovementZone::Fly
    {
        return Some(EntryClickAction::NoEnter);
    }
    {
        let target_obj = interner.object_type(target.type_ref(), rules)?;
        Some(
            if target_obj.grinding || (rules.ra2() && target_obj.cloning) {
                EntryClickAction::Grind
            } else {
                EntryClickAction::Enter
            },
        )
    }
}

#[cfg(test)]
pub fn entry_click_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    actor_id: u64,
    target_id: u64,
    base: EntryBaseAction,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    entry_click_action_with(
        occupancy,
        entities,
        interner,
        session,
        alliances,
        teams,
        houses,
        ares_tunnels,
        &control_projection(session, houses),
        actor_id,
        target_id,
        base,
        rules,
    )
}

impl Simulation {
    pub fn entry_click_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        base: EntryBaseAction,
        rules: &RuleSet,
    ) -> Option<EntryClickAction> {
        entry_click_action_with(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.team_script_vm,
            &self.houses,
            &self.ares_tunnels,
            control,
            actor_id,
            target_id,
            base,
            rules,
        )
    }
}

pub fn entry_click_action_with(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    base: EntryBaseAction,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    let actor = entities.get(actor_id)?;
    let target = entities.get(target_id)?;
    let select = base == EntryBaseAction::Select;
    match actor.category() {
        EntityCategory::Unit => {
            let building = if select {
                unit_building_click_action_with(
                    occupancy,
                    entities,
                    interner,
                    alliances,
                    ares_tunnels,
                    control,
                    actor_id,
                    target_id,
                    rules,
                )
            } else {
                None
            };
            if building == Some(EntryClickAction::NoEnter) {
                return building;
            }
            passenger_click_action(
                occupancy,
                entities,
                interner,
                session,
                alliances,
                teams,
                houses,
                ares_tunnels,
                control,
                actor_id,
                target_id,
                rules,
            )
            .or(building)
        }
        EntityCategory::Infantry => {
            if let Some(action) = passenger_click_action(
                occupancy,
                entities,
                interner,
                session,
                alliances,
                teams,
                houses,
                ares_tunnels,
                control,
                actor_id,
                target_id,
                rules,
            ) {
                return Some(action);
            }
            let target_obj = interner.object_type(target.type_ref(), rules)?;
            (select
                && target.category() == EntityCategory::Structure
                && (target_obj.grinding || (rules.ra2() && target_obj.cloning))
                && control.can_order(actor.owner())
                && !target_obj.is_1x1_with_undeploy())
            .then(|| {

                if actor.owner() == target.owner()
                    && control
                        .local_command_house()
                        .is_some_and(|player| control.can_order_from(target.owner(), player))
                {
                    EntryClickAction::Grind
                } else {
                    EntryClickAction::NoEnter
                }
            })
        }
        EntityCategory::Aircraft => {

            if select
                && let Some(tote) = carryall_tote_action(
                    occupancy, entities, interner, session, alliances, houses, actor_id, target_id,
                    rules,
                )
            {
                use crate::sim::aircraft::carryall::CarryallTote;
                return match tote {
                    CarryallTote::Tote => Some(EntryClickAction::Tote),
                    CarryallTote::Nothing => Some(EntryClickAction::Nothing),
                    CarryallTote::Kept => None,
                };
            }
            let target_obj = interner.object_type(target.type_ref(), rules)?;
            if !select
                || !control.can_order(actor.owner())
                || target.category() != EntityCategory::Structure
            {
                return None;
            }

            if rules.ares() {
                let docks =
                    interner
                        .object_type(actor.type_ref(), rules)
                        .is_some_and(|actor_obj| {
                            actor_obj
                                .dock
                                .iter()
                                .any(|dock| dock.eq_ignore_ascii_case(&target_obj.id))
                        });
                docks.then(|| {
                    if target.seldom.radio_contacts.has_free_or(actor_id)
                        && target.passenger_role().passenger_count() == 0
                        && crate::sim::radio::receive::can_load_query(
                            occupancy,
                            entities,
                            interner,
                            alliances,
                            ares_tunnels,
                            target_id,
                            actor_id,
                            rules,
                        ) == crate::sim::radio::RadioResponse::Roger
                    {
                        EntryClickAction::Enter
                    } else {
                        EntryClickAction::NoEnter
                    }
                })
            } else {
                target_obj.unit_repair.then_some(EntryClickAction::NoEnter)
            }
        }
        _ => None,
    }
}

fn passenger_click_action(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    teams: &TeamScriptVm,
    houses: &Houses,
    ares_tunnels: &AresTunnels,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> Option<EntryClickAction> {
    let actor = entities.get(actor_id)?;
    let target = entities.get(target_id)?;
    let infantry = match actor.category() {
        EntityCategory::Infantry => true,
        EntityCategory::Unit => false,
        _ => return None,
    };

    let tunnel = rules.ares()
        && infantry
        && ares_tunnel_type(entities, interner, target_id, rules).is_some();
    let target_obj = interner.object_type(target.type_ref(), rules)?;

    let hospital_entry = rules.ra2()
        && infantry
        && target.category() == EntityCategory::Structure
        && target_obj.hospital;

    let armory_entry =
        infantry && target.category() == EntityCategory::Structure && target_obj.armory();
    if !combat::combat_weapon::is_ally_by_object(
        Some(alliances),
        interner,
        actor.owner(),
        target.owner(),
    ) || !control.can_order(actor.owner())
        || target.is_warped_out()
        || target.is_warping_in()
        || (!infantry && actor_id == target_id)
        || (target_obj.passengers <= 0 && !tunnel && !hospital_entry && !armory_entry)
    {
        return None;
    }

    if rules.ares()
        && !tunnel
        && interner
            .object_type(target.type_ref(), rules)?
            .techno_combat()
            .movement()
            .no_manual_enter()
    {
        return None;
    }
    if infantry {
        if !local_techno_controllable_with(
            entities, interner, session, houses, control, actor_id, rules,
        ) {
            return None;
        }
        if interner.object_type(actor.type_ref(), rules)?.balloon_hover {
            return Some(EntryClickAction::NoEnter);
        }
    }
    if target.category() != EntityCategory::Structure
        && ((infantry && teams.member_team_loadable(target_id) == Some(false))
            || crate::sim::movement::motion_query::is_moving(target) == Some(true))
    {
        return Some(EntryClickAction::NoEnter);
    }
    match crate::sim::radio::receive::can_load_query(
        occupancy,
        entities,
        interner,
        alliances,
        ares_tunnels,
        target_id,
        actor_id,
        rules,
    ) {
        crate::sim::radio::RadioResponse::Roger => Some(EntryClickAction::Enter),
        crate::sim::radio::RadioResponse::Negatory => Some(EntryClickAction::NoEnter),
        _ => None,
    }
}

impl Simulation {

    pub fn unit_self_deploy_site_refused(
        &self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    ) -> bool {
        unit_self_deploy_site_refused(
            self.playfield_bounds(),
            self.object_placement_scope_depth(),
            &self.substrate,
            &self.interner,
            &self.terrain_objects,
            &self.session,
            &self.debug_tools,
            &self.houses,
            self.path_grid.as_deref(),
            self.resolved_terrain.as_ref(),
            self.overlay_grid.as_ref(),
            id,
            rules,
            registry,
        )
    }
}

pub fn unit_self_deploy_site_refused(
    playfield_bounds: Option<PlayfieldBounds>,
    object_placement_scope_depth: u32,
    substrate: &ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    debug_tools: &DebugTools,
    houses: &Houses,
    path_grid: Option<&PathGrid>,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
) -> bool {
    use crate::rules::locomotor_type::SpeedType;
    let Some(entity) = substrate
        .entities
        .get(id)
        .filter(|entity| entity.category() == EntityCategory::Unit)
    else {
        return false;
    };
    if let Some(yard) = crate::sim::mcv_deploy::deploys_into(interner, entity, rules) {
        let origin = super::world_spawn::deploy_origin_from_unit_cell(
            entity.position.rx(),
            entity.position.ry(),
            &yard.foundation,
        );
        return !crate::sim::build_site::can_place_building_at(
            playfield_bounds,
            object_placement_scope_depth,
            &substrate.occupancy,
            &substrate.raw_cell_occupation,
            &substrate.entities,
            interner,
            terrain_objects,
            session,
            debug_tools,
            houses,
            resolved_terrain,
            overlays,
            rules,
            registry,
            yard,
            origin,
            None,
            None,
            Some(&crate::sim::build_site::LiftedUnit::read(
                substrate,
                path_grid,
                resolved_terrain,
                id,
            )),
        );
    }
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    if object.is_simple_deployer
        || object.passengers <= 0
        || entity.bunker.link().installed_in().is_some()
        || entity.on_bridge()
    {
        return false;
    }
    let Some(first) = entity
        .passenger_role()
        .cargo()
        .and_then(|cargo| cargo.passengers().first())
        .and_then(|&first| substrate.entities.get(first))
    else {
        return false;
    };
    let terrain = resolved_terrain;
    let stranded = terrain
        .zip(interner.object_type(first.type_ref(), rules))
        .is_some_and(|(terrain, passenger)| {
            let cells = crate::map::resolved_terrain::NativeCellQuery::canonical(terrain);
            let coord = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            let land = cells.land_type(cells.lookup_world(coord.x, coord.y));
            land != i32::from(crate::rules::terrain_rules::LandType::Water.as_index())
                && u8::try_from(land)
                    .ok()
                    .and_then(|land| rules.terrain_rules.semantics_for_land_type(land))
                    .is_some_and(|row| {

                        row.cost_for_speed_type(passenger.speed_type)
                            .is_some_and(|cost| {
                                matches!(
                                    crate::rules::terrain_rules::compare_speed_to_one_percent(cost),
                                    crate::util::native_x87::MaskedX87Ordering::Less
                                        | crate::util::native_x87::MaskedX87Ordering::Unordered
                                )
                            })
                    })
        });
    stranded
        || (object.speed_type != SpeedType::Hover
            && crate::sim::movement::air_movement::current_fly_height(entity, terrain) != 0)
}

impl Simulation {
    pub fn control_projection(&self) -> ControlProjection<'_> {
        control_projection(&self.session, &self.houses)
    }
}

pub fn control_projection<'w>(
    session: &'w ScenarioSession,
    houses: &'w Houses,
) -> ControlProjection<'w> {
    let source = session
        .has_custom_control_grants()
        .then(|| local_grant_source(session, houses))
        .flatten();
    ControlProjection {
        session,
        houses,
        source,
    }
}

impl Simulation {
    pub fn house_is_human_player(&self, owner: InternedId) -> bool {
        house_is_human_player(&self.session, &self.houses, owner)
    }
}

pub fn house_is_human_player(
    session: &ScenarioSession,
    houses: &Houses,
    owner: InternedId,
) -> bool {
    crate::sim::world::Simulation::is_human_player(session, houses, owner)
}

impl Simulation {

    pub(crate) fn is_human_player(
        session: &ScenarioSession,
        houses: &Houses,
        owner: InternedId,
    ) -> bool {
        ControlProjection::for_native_view(session, houses).native_current_player(owner)
    }
}

impl Simulation {

    pub(super) fn assigned_control_group(
        control: &ControlProjection<'_>,
        entity: &crate::sim::game_entity::GameEntity,
        current: i32,
        group: i32,
        selected: &std::collections::HashSet<u64>,
    ) -> i32 {
        if !(0..10).contains(&group) || !control.can_select(entity.owner()) {
            current
        } else if selected.contains(&entity.stable_id()) {
            group
        } else if current == group {
            -1
        } else {
            current
        }
    }
}

pub(super) fn assign_control_group(
    entities: &mut EntityStore,
    session: &ScenarioSession,
    houses: &Houses,
    group: i32,
    selected: &[u64],
) -> bool {
    if !(0..10).contains(&group) {
        return false;
    }
    let selected = selected.iter().copied().collect();
    let control = control_projection(session, houses);
    let changes: Vec<_> = entities
        .iter_sorted()
        .filter_map(|(id, entity)| {
            let current = entity.control_group();
            let next = crate::sim::world::Simulation::assigned_control_group(
                &control, entity, current, group, &selected,
            );
            (next != current).then_some((id, next))
        })
        .collect();

    let local = session.execution_topology().is_lockstep();
    for (id, group) in changes {
        let entity = entities.get_mut(id).unwrap();
        if local {
            entity.assign_local_control_group(group);
        } else {
            entity.assign_object_group(group);
        }
    }
    true
}

impl Simulation {

    pub fn can_redeploy_construction_yard_from_input(
        &self,
        yard: &GameEntity,
        control: Option<&ControlProjection<'_>>,
    ) -> bool {
        can_redeploy_construction_yard_from_input(&self.session, &self.houses, yard, control)
    }
}

pub fn can_redeploy_construction_yard_from_input(
    session: &ScenarioSession,
    houses: &Houses,
    yard: &GameEntity,
    control: Option<&ControlProjection<'_>>,
) -> bool {
    session.rule_policy().allows_construction_yard_redeploy()
        && construction_yard_redeploy_core_gate(
            session,
            yard,
            owner_is_human(session, houses, yard.owner())
                || control.is_some_and(|view| view.has_delegated_full_control(yard.owner())),
        )
}

impl Simulation {

    pub fn techno_player_controllable(&self, id: u64, rules: &RuleSet) -> bool {
        techno_player_controllable(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            id,
            rules,
        )
    }
}

pub fn techno_player_controllable(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    techno_controllable_for(
        entities,
        interner,
        session,
        houses,
        id,
        rules,
        None,
        |owner| house_is_human_player(session, houses, owner),
    )
}

pub fn local_techno_controllable(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    local_techno_controllable_with(
        entities,
        interner,
        session,
        houses,
        &control_projection(session, houses),
        id,
        rules,
    )
}

impl Simulation {
    pub fn local_techno_controllable_with(
        &self,
        control: &ControlProjection<'_>,
        id: u64,
        rules: &RuleSet,
    ) -> bool {
        local_techno_controllable_with(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            control,
            id,
            rules,
        )
    }
}

pub fn local_techno_controllable_with(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    control: &ControlProjection<'_>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    if !session.has_custom_control_grants() {
        return techno_player_controllable(entities, interner, session, houses, id, rules);
    }
    entities
        .get(id)
        .is_some_and(|actor| control.can_order(actor.owner()))
        && techno_controllable_for(
            entities,
            interner,
            session,
            houses,
            id,
            rules,
            Some(control),
            |_| true,
        )
}

fn techno_controllable_for(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
    control: Option<&ControlProjection<'_>>,
    player_actor: impl FnOnce(InternedId) -> bool,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return false;
    };
    if actor.category() == EntityCategory::Structure {

        if object.has_rally_line() {
            return true;
        }
        if object.construction_yard
            && !can_redeploy_construction_yard_from_input(session, houses, actor, control)
        {
            return false;
        }
        return crate::sim::production::undeploy_target(rules, &object.id).is_some();
    }
    if !player_actor(actor.owner()) || actor.bunker.link().installed_in().is_some() {
        return false;
    }
    if object.spawned
        || actor.parasite.is_paralyzed(session.binary_frame())
        || actor.is_warped_out()
        || actor.is_warping_in()
        || actor.seldom.slave.owner().is_some()
        || actor.deactivated.is_offline()

        || actor.is_immobilized(session.binary_frame() as i32)
    {
        return false;
    }
    if let Some(manager) = actor.spawn_manager() {
        let count = manager.count_launched_missiles(entities, rules, interner) as i32;
        if count > 0 && count < object.spawns_number {
            return false;
        }
    }
    true
}

#[cfg(test)]
pub fn techno_is_active(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    techno_active_for(
        entities,
        interner,
        session.binary_frame(),
        id,
        rules,
        |owner| house_is_human_player(session, houses, owner),
    )
}

impl Simulation {
    pub fn local_techno_is_active(&self, id: u64, rules: &RuleSet) -> bool {
        local_techno_is_active(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            id,
            rules,
        )
    }
}

pub fn local_techno_is_active(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    id: u64,
    rules: &RuleSet,
) -> bool {
    local_techno_is_active_with(
        entities,
        interner,
        session.binary_frame(),
        &control_projection(session, houses),
        id,
        rules,
    )
}

impl Simulation {
    pub fn local_techno_is_active_with(
        &self,
        control: &ControlProjection<'_>,
        id: u64,
        rules: &RuleSet,
    ) -> bool {
        local_techno_is_active_with(
            &self.substrate.entities,
            &self.interner,
            self.session.binary_frame(),
            control,
            id,
            rules,
        )
    }
}

pub fn local_techno_is_active_with(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    control: &ControlProjection<'_>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    techno_active_for(entities, interner, binary_frame, id, rules, |owner| {
        control.can_order(owner)
    })
}

fn techno_active_for(
    entities: &EntityStore,
    interner: &StringInterner,
    binary_frame: u32,
    id: u64,
    rules: &RuleSet,
    player_actor: impl FnOnce(InternedId) -> bool,
) -> bool {
    let Some(actor) = entities.get(id) else {
        return false;
    };

    !actor.deactivated.is_offline()
        && !actor.is_immobilized(binary_frame as i32)
        && player_actor(actor.owner())
        && interner
            .object_type(actor.type_ref(), rules)
            .is_some_and(|object| {
                combat::combat_weapon::is_armed(actor, object, entities, rules, interner)
            })
}

pub(crate) fn ares_engineer_enemy_building_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    building_id: u64,
    rules: &RuleSet,
) -> EngineerBuildingAction {
    let allow_damage = !session.uses_campaign_world()
        && (session.execution_topology().is_lockstep() || session.game_options().multi_engineer);
    let Some(building) = entities.get(building_id) else {
        return EngineerBuildingAction::Capture;
    };
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return EngineerBuildingAction::Capture;
    };
    let globals = rules.ares_building_globals();
    let tech = houses
        .get(&building.initial_owner())
        .is_some_and(|house| house.multiplay_passive());
    let ratio = building.health.current() as f32 / object.strength as f32;
    if allow_damage
        && (!tech || !globals.engineer_always_capture_tech)
        && f32::from_bits(rules.general.engineer_capture_level.bits()) < ratio
    {
        return if f64::from_bits(globals.engineer_damage.bits()) > 0.0 {
            EngineerBuildingAction::Damage
        } else {
            EngineerBuildingAction::NoEnter
        };
    }
    EngineerBuildingAction::Capture
}

impl Simulation {

    pub fn ares_engineer_repairs_rubble(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        ares_engineer_repairs_rubble(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            actor_id,
            target_id,
            rules,
        )
    }
}

pub fn ares_engineer_repairs_rubble(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some(target)) = (entities.get(actor_id), entities.get(target_id)) else {
        return false;
    };
    interner
        .object_type(target.type_ref(), rules)
        .is_some_and(|object| object.building_type_ext().rubble_intact.applies())
        && alliances.is_allied(interner, target.owner(), actor.owner())
}

impl Simulation {

    pub fn engineer_building_action(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EngineerBuildingAction> {
        self.engineer_building_action_with(
            &control_projection(&self.session, &self.houses),
            actor_id,
            target_id,
            rules,
        )
    }

    pub fn engineer_building_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> Option<EngineerBuildingAction> {
        let actor = self.substrate.entities.get(actor_id)?;
        if actor.category() != EntityCategory::Infantry
            || !self.object_type(actor.type_ref(), rules)?.engineer
            || !control.can_order(actor.owner())
        {
            return None;
        }
        let target = self.substrate.entities.get(target_id)?;
        if target.category() != EntityCategory::Structure {
            return None;
        }
        let object = self.object_type(target.type_ref(), rules)?;

        let repairable = if rules.ares() {
            object
                .building_type_ext()
                .engineer_repairable(object.repairable)
        } else {
            object.repairable
        };
        if object.is_1x1_with_undeploy() || !repairable {
            return None;
        }
        if !object.bridge_repair_hut {
            let allied =
                self.house_alliances
                    .is_allied(&self.interner, actor.owner(), target.owner());
            let passive_occupation = self
                .houses
                .get(&target.owner())
                .is_some_and(|house| house.multiplay_passive())
                && object.can_be_occupied
                && !target.is_warped_out();
            if !allied && !passive_occupation {
                if !object.capturable {
                    return None;
                }

                if rules.ares() {
                    return Some(ares_engineer_enemy_building_action(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        target_id,
                        rules,
                    ));
                } else {

                    use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering};
                    return Some(
                        if matches!(
                            X87::compare(
                                X87::load_f32(rules.general.engineer_capture_level),
                                target.health.ratio(object.strength),
                            ),
                            MaskedX87Ordering::Less | MaskedX87Ordering::Unordered
                        ) {
                            EngineerBuildingAction::Damage
                        } else {
                            EngineerBuildingAction::Capture
                        },
                    );
                }
            }

            if object.hospital
                && !actor
                    .health
                    .is_full(self.object_type(actor.type_ref(), rules)?.strength)
            {
                return Some(EngineerBuildingAction::EnterHospital);
            }

            if rules.ares()
                && ares_engineer_repairs_rubble(
                    &self.substrate.entities,
                    &self.interner,
                    &self.house_alliances,
                    actor_id,
                    target_id,
                    rules,
                )
            {
                return Some(EngineerBuildingAction::Repair(true));
            }
            let full = matches!(
                target.health.compare_ratio(object.strength, 1.0),
                crate::util::native_x87::MaskedX87Ordering::Equal
                    | crate::util::native_x87::MaskedX87Ordering::Unordered
            );
            return Some(if !full {
                EngineerBuildingAction::Repair(true)
            } else if object.grinding || (rules.ra2() && object.cloning) {
                EngineerBuildingAction::EnterGrinder
            } else {
                EngineerBuildingAction::Repair(false)
            });
        }
        let coord = crate::sim::movement::ground_pose::object_get_coords(
            target,
            self.resolved_terrain.as_ref(),
        );

        Some(EngineerBuildingAction::Repair(
            crate::sim::world::bridge_orchestrator::bridge_hut_can_repair(
                self,
                ((coord.x / 256) as u16, (coord.y / 256) as u16),
            ),
        ))
    }

    pub fn infiltrator_building_action(
        &self,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        infiltrator_building_action(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.house_alliances,
            &self.houses,
            actor_id,
            target_id,
            rules,
        )
    }
}

pub fn infiltrator_building_action(
    entities: &EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    infiltrator_building_action_with(
        entities,
        interner,
        alliances,
        &control_projection(session, houses),
        actor_id,
        target_id,
        rules,
    )
}

impl Simulation {
    pub fn infiltrator_building_action_with(
        &self,
        control: &ControlProjection<'_>,
        actor_id: u64,
        target_id: u64,
        rules: &RuleSet,
    ) -> bool {
        infiltrator_building_action_with(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            control,
            actor_id,
            target_id,
            rules,
        )
    }
}

pub fn infiltrator_building_action_with(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    control: &ControlProjection<'_>,
    actor_id: u64,
    target_id: u64,
    rules: &RuleSet,
) -> bool {
    let (Some(actor), Some(target)) = (entities.get(actor_id), entities.get(target_id)) else {
        return false;
    };
    if actor.category() != EntityCategory::Infantry
        || target.category() != EntityCategory::Structure
        || !control.can_order(actor.owner())
    {
        return false;
    }
    let (Some(infantry), Some(building)) = (
        interner.object_type(actor.type_ref(), rules),
        interner.object_type(target.type_ref(), rules),
    ) else {
        return false;
    };
    let allied = alliances.is_allied(interner, actor.owner(), target.owner());

    if rules.ares() {
        infantry.infiltrate
            && !allied
            && infiltrate_action(entities, interner, alliances, actor_id, target_id, rules)
                != InfiltrateAction::None
    } else {
        infiltrator_admits(infantry, building) && !allied
    }
}

impl Simulation {

    pub fn infiltrate_action(
        &self,
        infantry_id: u64,
        building_id: u64,
        rules: &RuleSet,
    ) -> InfiltrateAction {
        infiltrate_action(
            &self.substrate.entities,
            &self.interner,
            &self.house_alliances,
            infantry_id,
            building_id,
            rules,
        )
    }
}

pub fn infiltrate_action(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    infantry_id: u64,
    building_id: u64,
    rules: &RuleSet,
) -> InfiltrateAction {
    let (Some(infantry), Some(building)) = (entities.get(infantry_id), entities.get(building_id))
    else {
        return InfiltrateAction::None;
    };
    if building.category() != EntityCategory::Structure {
        return InfiltrateAction::None;
    }
    let (Some(kind), Some(target)) = (
        interner.object_type(infantry.type_ref(), rules),
        interner.object_type(building.type_ref(), rules),
    ) else {
        return InfiltrateAction::None;
    };
    if combat::veterancy::holds_c4(infantry.veterancy.rank_kind(), kind) && target.can_c4 {
        return InfiltrateAction::C4;
    }
    if kind.agent
        && target.spyable
        && !alliances.is_allied(interner, infantry.owner(), building.owner())
    {
        return InfiltrateAction::Spy;
    }
    let saboteur = kind.saboteur();
    if saboteur && target.infiltration_rules().sabotagable(target) {
        return InfiltrateAction::Sabotage;
    }
    if !kind.agent && !saboteur && target.capturable {
        return InfiltrateAction::Capture;
    }
    InfiltrateAction::None
}

pub(crate) fn infiltrator_target_building(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    actor_id: u64,
    target: Option<crate::sim::combat::TargetKind>,
    rules: &RuleSet,
) -> Option<u64> {
    let Some(crate::sim::combat::TargetKind::Entity(building_id)) = target else {
        return None;
    };
    let actor = entities.get(actor_id)?;
    let building = entities.get(building_id)?;
    if actor.category() != EntityCategory::Infantry
        || actor.navigation.nav_com().is_some()
        || building.category() != EntityCategory::Structure
    {
        return None;
    }

    if rules.ares() {
        (interner.object_type(actor.type_ref(), rules)?.infiltrate
            && matches!(
                infiltrate_action(entities, interner, alliances, actor_id, building_id, rules),
                InfiltrateAction::Spy | InfiltrateAction::Sabotage | InfiltrateAction::Capture
            ))
        .then_some(building_id)
    } else {
        infiltrator_admits(
            interner.object_type(actor.type_ref(), rules)?,
            interner.object_type(building.type_ref(), rules)?,
        )
        .then_some(building_id)
    }
}

fn announce_bridge_repair(
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    cell: (u16, u16),
    hut_location: crate::sim::anim_class::AnimWorldCoord,
) {
    let radar = house_is_human_player(session, houses, owner).then(|| {
        crate::sim::radar::RadarEventRequest::new(
            crate::sim::radar::RadarEventType::BridgeRepaired,
            cell.0,
            cell.1,
        )
    });
    sounds.emit(SimSoundEvent::BridgeRepaired {
        world: hut_location,
        radar,
    });
}

pub(crate) fn announce_building_capture(
    entities: &EntityStore,
    interner: &mut StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<crate::sim::world::SimSoundEvent>,
    houses: &Houses,
    building_id: u64,
    new_owner: InternedId,
    rules: &RuleSet,
) {
    let Some((old_owner, type_ref, rx, ry)) = entities
        .get(building_id)
        .map(|e| (e.owner(), e.type_ref(), e.position.rx(), e.position.ry()))
    else {
        return;
    };
    if old_owner == new_owner {
        return;
    }
    if !(owner_is_human(session, houses, old_owner) || owner_is_human(session, houses, new_owner)) {
        return;
    }
    if houses
        .get(&new_owner)
        .is_some_and(|h| h.multiplay_passive())
    {
        return;
    }
    let (tech_building, capture_eva_event) = interner
        .object_type(type_ref, rules)
        .map(|obj| (obj.needs_engineer, obj.capture_eva_event.clone()))
        .unwrap_or((false, None));
    let capture_eva_event = capture_eva_event.map(|name| interner.intern(&name));

    let ares_tech = if rules.ares() {
        let (lost_eva, labels) = interner
            .object_type(type_ref, rules)
            .map(|obj| {
                let ext = obj.building_type_ext();
                (
                    obj.lost_eva().map(str::to_owned),
                    [ext.message_lost.clone(), ext.message_capture.clone()],
                )
            })
            .unwrap_or_default();
        let [lost, capture] =
            labels.map(|label| (!label.is_empty()).then(|| interner.intern(&label)));
        crate::sim::world::AresTechCaptureLines {
            lost_eva_event: lost_eva.map(|name| interner.intern(&name)),
            message_lost: lost,
            message_capture: capture,
        }
    } else {
        crate::sim::world::AresTechCaptureLines::default()
    };
    let radar = (!tech_building).then(|| {
        crate::sim::radar::RadarEventRequest::new(
            crate::sim::radar::RadarEventType::BuildingCaptured,
            rx,
            ry,
        )
    });
    sounds.emit(SimSoundEvent::BuildingCaptured {
        old_owner,
        new_owner,
        tech_building,
        radar,
        capture_eva_event,
        ares_tech,
    });
}

fn infantry_per_cell_building_admission(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    interner: &StringInterner,
    infantry: &crate::sim::game_entity::GameEntity,
    rules: &RuleSet,
) -> InfantryPerCellBuildingAdmission {
    use crate::sim::components::NavTargetRef;
    if !matches!(
        infantry.mission.effective().known(),
        Some(MissionType::Capture | MissionType::AreaGuard | MissionType::Patrol)
    ) {
        return InfantryPerCellBuildingAdmission::MissionNotAdmitted;
    }
    let nav_object = infantry
        .navigation
        .nav_com()
        .and_then(NavTargetRef::object_id);

    if let Some(target) = nav_object.and_then(|id| entities.get(id))
        && target.category() == EntityCategory::Structure
        && interner
            .object_type(target.type_ref(), rules)
            .is_some_and(|object| object.is_1x1_with_undeploy())
    {
        return InfantryPerCellBuildingAdmission::UndeployBuilding;
    }
    let cell = (infantry.position.rx(), infantry.position.ry());
    let Some(building_id) =
        occupancy.first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
    else {
        return InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding;
    };
    if nav_object == Some(building_id)
        || infantry.attack_target.target().is_some_and(|attack| {
            matches!(attack, crate::sim::combat::TargetKind::Entity(id) if id == building_id)
        })
    {
        InfantryPerCellBuildingAdmission::GroundBuilding(building_id)
    } else {
        InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding
    }
}

impl Simulation {

    fn infantry_per_cell_no_destination(
        &mut self,
        id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<BuildingEntryResult, super::FrameAdvanceError> {
        let Some(infantry) = self.substrate.entities.get(id) else {
            return Ok(BuildingEntryResult::default());
        };
        if infantry.navigation.nav_com().is_some() {
            return Ok(BuildingEntryResult::default());
        }
        if infantry.mission.current().known() != Some(MissionType::AreaGuard) {
            self.infantry_enter_idle_mode(id, rules, registry, frame_effects);
        }
        let Some(infantry) = self.substrate.entities.get(id) else {
            return Ok(BuildingEntryResult::default());
        };
        let at = crate::sim::movement::ground_pose::position_world_coord(&infantry.position);
        let cell = ((at.x / 256) as i16 as u16, (at.y / 256) as i16 as u16);
        if self
            .substrate
            .occupancy
            .first_building_on_layer(cell.0, cell.1, MovementLayer::Ground)
            .is_none()
        {
            return Ok(BuildingEntryResult::default());
        }
        let bridge_state_changed = self
            .scatter(
                id,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                frame_effects,
            )
            .map_err(|cause| super::FrameAdvanceError {
                tick: self.session.tick(),
                binary_frame: self.session.binary_frame(),
                entity_id: id,
                cause,
            })?;
        Ok(BuildingEntryResult {
            bridge_state_changed,
            return_before_foot: false,
        })
    }

    pub(crate) fn infantry_per_cell_building_entry(
        &mut self,
        engineer_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<BuildingEntryResult, super::FrameAdvanceError> {
        let Some(engineer) = self.substrate.entities.get(engineer_id) else {
            return Ok(BuildingEntryResult::default());
        };
        if engineer.category() != EntityCategory::Infantry {
            return Ok(BuildingEntryResult::default());
        }
        let building_id = match infantry_per_cell_building_admission(
            &self.substrate.occupancy,
            &self.substrate.entities,
            &self.interner,
            engineer,
            rules,
        ) {
            InfantryPerCellBuildingAdmission::GroundBuilding(building_id) => building_id,
            InfantryPerCellBuildingAdmission::NoMatchingGroundBuilding => {
                return self.infantry_per_cell_no_destination(
                    engineer_id,
                    rules,
                    registry,
                    frame_effects,
                );
            }
            InfantryPerCellBuildingAdmission::MissionNotAdmitted
            | InfantryPerCellBuildingAdmission::UndeployBuilding => {
                return Ok(BuildingEntryResult::default());
            }
        };

        let mut context = super::UninitContext::new(rules).with_effects(frame_effects);
        self.dispatch_object_tag_event(building_id, 1, Some(engineer_id), None, context.reborrow());
        let Some(engineer) = self.substrate.entities.get(engineer_id) else {
            return Ok(BuildingEntryResult::default());
        };
        let Some(infantry_type) = self.object_type(engineer.type_ref(), rules) else {
            return Ok(BuildingEntryResult::default());
        };
        if !infantry_type.engineer {
            return self.infantry_per_cell_infiltrator_entry(
                engineer_id,
                building_id,
                infantry_type.agent,
                rules,
                registry,
                frame_effects,
            );
        }
        let cell = (engineer.position.rx(), engineer.position.ry());
        let owner = engineer.owner();
        let Some(building) = self.substrate.entities.get(building_id) else {
            return Ok(BuildingEntryResult::default());
        };
        let Some(object) = self.object_type(building.type_ref(), rules) else {
            return Ok(BuildingEntryResult::default());
        };
        if !object.bridge_repair_hut {
            let allied = self
                .house_alliances
                .is_allied(&self.interner, owner, building.owner());

            let repair = allied
                || (object.can_be_occupied
                    && self
                        .houses
                        .get(&building.owner())
                        .is_some_and(|house| house.multiplay_passive()));
            let full = building.health.current() == object.strength;
            let refused_capture = building.mission.current().known() == Some(MissionType::Selling)
                || building.is_warped_out();
            let capturable = object.capturable;
            let native_type_index = self
                .interner
                .type_array_index(
                    engineer.type_ref(),
                    crate::rules::object_type::ObjectCategory::Infantry,
                    rules,
                )
                .unwrap_or(-1);
            let multi_engineer = if rules.ares() {

                (!repair
                    && ares_engineer_enemy_building_action(
                        &self.substrate.entities,
                        &self.interner,
                        &self.session,
                        &self.houses,
                        building_id,
                        rules,
                    ) == EngineerBuildingAction::Damage)
                    .then(|| {
                        let share =
                            f64::from_bits(rules.ares_building_globals().engineer_damage.bits());
                        (f64::from(object.strength) * share).ceil() as i32
                    })
            } else {

                (!repair
                    && self.session.game_mode_nonzero()
                    && self.session.game_options().multi_engineer)
                    .then(|| {
                        multi_engineer_damage(
                            building.health,
                            object.strength,
                            rules.general.condition_red,
                        )
                    })
                    .flatten()
            };
            if let Some(damage) = multi_engineer {
                let warhead = self.interner.intern(&rules.bridge_warheads.c4_name);
                let receipt = self.commit_direct_damage_receiver(
                    rules,
                    registry,
                    combat::EntityDamageEvent::direct_receiver(
                        building_id,
                        damage,
                        0,
                        engineer_id,
                        None,
                        warhead,
                        combat::ReceiverCallFlags {
                            ignore_defenses: true,
                            arg6: false,
                        },
                    ),
                    context.effects(),
                );

                self.dispatch_object_tag_event(engineer_id, 48, Some(engineer_id), None, context);
                self.uninit_with_context(
                    engineer_id,
                    super::UninitContext::new(rules).with_effects(frame_effects),
                );
                return Ok(BuildingEntryResult {
                    bridge_state_changed: receipt.bridge_state_changed,
                    return_before_foot: true,
                });
            }

            if rules.ares() && repair {
                let ext = object.building_type_ext();
                let turned_away = if ext.rubble_intact.applies() {
                    Some(!self.ares_engineer_rebuilds_rubble(
                        engineer_id,
                        building_id,
                        &ext.rubble_intact,
                        rules,
                        registry,
                        context.effects(),
                    ))
                } else {
                    (!ext.engineer_repairable(object.repairable)).then_some(true)
                };
                if let Some(turned_away) = turned_away {
                    if turned_away {
                        self.turn_away_from_building(
                            engineer_id,
                            building_id,
                            rules,
                            registry,
                            frame_effects,
                        )?;
                    }
                    return Ok(BuildingEntryResult {
                        return_before_foot: true,
                        ..Default::default()
                    });
                }
            }
            if (repair && full) || (!repair && capturable && refused_capture) {

                self.turn_away_from_building(
                    engineer_id,
                    building_id,
                    rules,
                    registry,
                    frame_effects,
                )?;
                return Ok(BuildingEntryResult {
                    return_before_foot: true,
                    ..Default::default()
                });
            }
            let mut changed = false;
            if repair {
                crate::sim::production::engineer_repair(
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &mut self.interner,
                    &self.building_upgrade_art_names,
                    &mut self.terrain_objects,
                    &self.ore_growth_config,
                    &mut self.ore_growth_state,
                    &self.session,
                    &mut self.scenario_rng,
                    &mut self.native_unique_ids,
                    &mut self.fog,
                    &mut self.lifecycle_test_events,
                    &mut self.sound_events,
                    &mut self.projectiles,
                    &mut self.waves,
                    &self.houses,
                    &mut self.expiry_listeners,
                    &mut self.resolved_terrain,
                    &self.shared_cell_dummy,
                    &mut self.overlay_grid,
                    &mut self.smudge_grid,
                    &mut self.dirty_cells,
                    &self.power_states,
                    &mut self.alpha_shapes,
                    rules,
                    building_id,
                );
            } else if capturable {

                self.dispatch_object_tag_event(
                    building_id,
                    1,
                    Some(engineer_id),
                    None,
                    context.reborrow(),
                );
                if let Some(old_owner) = self
                    .substrate
                    .entities
                    .get(building_id)
                    .map(|building| building.owner())
                    && let Some(old_house) = self.houses.get_mut(&old_owner)
                {
                    old_house.notify_building_capture();
                }
                self.trigger_runtime
                    .transfer_object_tag(engineer_id, building_id);

                if let Some(capture_owner) = self
                    .substrate
                    .entities
                    .get(engineer_id)
                    .map(|engineer| engineer.owner())
                {
                    announce_building_capture(
                        &self.substrate.entities,
                        &mut self.interner,
                        &self.session,
                        &mut self.sound_events,
                        &self.houses,
                        building_id,
                        capture_owner,
                        rules,
                    );
                    self.change_owner_with_rules(
                        building_id,
                        capture_owner,
                        rules,
                        registry,
                        context.effects(),
                    );
                }
                if let Some(building) = self.substrate.entities.get_mut(building_id) {

                    building
                        .seldom
                        .capture_infantry_type_index
                        .record(native_type_index);
                }
                changed = self.scatter_building_infantry(
                    building_id,
                    rules,
                    registry,
                    context.effects(),
                )?;
            }

            self.dispatch_object_tag_event(engineer_id, 48, Some(engineer_id), None, context);
            self.uninit_with_context(
                engineer_id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            return Ok(BuildingEntryResult {
                bridge_state_changed: changed,
                return_before_foot: true,
            });
        }

        let hut_location = crate::sim::movement::ground_pose::object_location(
            building,
            self.resolved_terrain.as_ref(),
        )
        .into();
        announce_bridge_repair(
            &self.session,
            &mut self.sound_events,
            &self.houses,
            owner,
            cell,
            hut_location,
        );
        let mut changed = crate::sim::world::bridge_orchestrator::repair_from_engineer(
            self,
            rules,
            engineer_id,
            context.effects(),
        )
        .map_err(|cause| {
            super::FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                engineer_id,
                cause,
            )
        })?;

        self.expire_infantry_bridge_hut_targets(building_id, rules, context.effects());
        changed |=
            self.scatter_building_infantry(building_id, rules, registry, context.effects())?;

        self.dispatch_object_tag_event(engineer_id, 48, Some(engineer_id), None, context);
        self.uninit_with_context(
            engineer_id,
            super::UninitContext::new(rules).with_effects(frame_effects),
        );
        Ok(BuildingEntryResult {
            bridge_state_changed: changed,
            return_before_foot: true,
        })
    }

    fn infantry_per_cell_infiltrator_entry(
        &mut self,
        infantry_id: u64,
        building_id: u64,
        agent: bool,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<BuildingEntryResult, super::FrameAdvanceError> {
        let entered = BuildingEntryResult {
            return_before_foot: true,
            ..Default::default()
        };

        let action = rules.ares().then(|| {
            infiltrate_action(
                &self.substrate.entities,
                &self.interner,
                &self.house_alliances,
                infantry_id,
                building_id,
                rules,
            )
        });
        let agent = action.map_or(agent, |action| action == InfiltrateAction::Spy);
        let consumed = if agent {
            if let Some(owner) = self
                .substrate
                .entities
                .get(infantry_id)
                .map(|infantry| infantry.owner())
            {
                infiltrate_building(
                    self.playfield_bounds(),
                    self.playfield_size_height(),
                    self.object_placement_scope_depth(),
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.fog,
                    &self.house_alliances,
                    &mut self.sound_events,
                    &mut self.houses,
                    &self.reveal_viewers,
                    &self.path_grid,
                    &self.resolved_terrain,
                    &mut self.native_allocated_cell_cursor,
                    &mut self.dirty_cells,
                    &mut self.power_states,
                    &mut self.super_weapons,
                    &self.trigger_runtime,
                    building_id,
                    owner,
                    rules,
                );

            }
            true
        } else {
            let planted = action == Some(InfiltrateAction::Sabotage)
                && infantry_per_cell_sabotage(
                    &mut self.substrate,
                    &self.interner,
                    &self.session,
                    &mut self.scenario_rng,
                    &self.receiver_fixture,
                    &mut self.sound_events,
                    &self.houses,
                    infantry_id,
                    building_id,
                    rules,
                );

            self.apply_call_follow_ups(rules, frame_effects);
            planted
        };
        if consumed {
            self.dispatch_object_tag_event(
                infantry_id,
                48,
                Some(infantry_id),
                None,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            self.uninit_with_context(
                infantry_id,
                super::UninitContext::new(rules).with_effects(frame_effects),
            );
            return Ok(entered);
        }
        self.turn_away_from_building(infantry_id, building_id, rules, registry, frame_effects)?;
        Ok(entered)
    }

    pub(crate) fn turn_away_from_building(
        &mut self,
        infantry_id: u64,
        building_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), super::FrameAdvanceError> {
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
            infantry_id,
            rules,
        );
        self.apply_call_follow_ups(rules, frame_effects);
        self.scatter_from_building(infantry_id, building_id, rules, registry, frame_effects)
    }

    pub(crate) fn scatter_from_building(
        &mut self,
        infantry_id: u64,
        building_id: u64,
        rules: &RuleSet,
        registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> Result<(), super::FrameAdvanceError> {
        let Some(coord) = self.substrate.entities.get(building_id).map(|building| {
            crate::sim::movement::ground_pose::object_get_coords(
                building,
                self.resolved_terrain.as_ref(),
            )
        }) else {
            return Ok(());
        };
        self.infantry_scatter_from(
            infantry_id,
            (coord.x, coord.y),
            crate::sim::movement::ScatterFlags::new(true, true),
            rules,
            registry,
            frame_effects,
        )
        .map_err(|cause| {
            super::FrameAdvanceError::new(
                self.session.tick(),
                self.session.binary_frame(),
                infantry_id,
                cause,
            )
        })
    }

    pub(crate) fn tick_pending_building_detonation(
        &mut self,
        building_id: u64,
        rules: &RuleSet,
        overlay_registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
        frame_effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some((pending, health, bridge_hut, cell)) = self
            .substrate
            .entities
            .get(building_id)
            .and_then(|building| {
                let pending = building.building.pending_c4_detonation.pending()?;
                let object = self.interner.object_type(building.type_ref(), rules)?;
                Some((
                    pending,
                    building.health.current(),
                    object.bridge_repair_hut,
                    (building.position.rx(), building.position.ry()),
                ))
            })
        else {
            return false;
        };
        if !pending.timer().expired(self.session.binary_frame() as i32) || health <= 0 {
            return false;
        }

        if bridge_hut {
            let changed = crate::sim::world::bridge_orchestrator::dispatch_bridge_collapse_from_hut_with_overlay_registry(
                self,
                rules,
                cell,
                frame_effects,
            );
            if let Some(hut) = self.substrate.entities.get_mut(building_id) {
                hut.building.pending_c4_detonation.cancel();
            }
            return changed;
        }

        let event = crate::sim::combat::EntityDamageEvent::direct_receiver(
            building_id,
            health,
            0,
            pending
                .source_entity_id()
                .unwrap_or(crate::sim::combat::RAD_NO_ATTACKER),
            None,
            rule_handles(&self.rule_handles).c4,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        );
        self.commit_noncombat_aoe_hits(rules, overlay_registry, &[event], frame_effects);
        false
    }
}

#[cfg(all(test, tests_sim_world_t_z))]
mod repair_notification_tests {
    use super::*;

    #[test]
    fn native_current_house_gates_repair_on_headless_restore() {
        let mut sim = Simulation::new();
        let owner = sim.interner.intern("Americans");
        let other = sim.interner.intern("Russians");
        for id in [owner, other] {
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    id, 0, None, true, 0, 1,
                ));
        }
        sim.session.set_current_house_for_test(Some(owner));
        sim.session.set_game_mode(
            crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true),
        );
        *sim.scenario_rng = crate::sim::rng::SimRng::new(0);
        let bytes = crate::sim::snapshot::GameSnapshot::save(&sim, 0, 0, "notification", 0);
        let restore = || {
            crate::sim::snapshot::GameSnapshot::load(&bytes)
                .unwrap()
                .sim
        };
        let hut = crate::sim::components::DriveCoord::cell(8, 8, 0).into();
        let mut restored = restore();
        assert_eq!(restored.session.current_house(), Some(owner));
        announce_bridge_repair(
            &restored.session,
            &mut restored.sound_events,
            &restored.houses,
            owner,
            (7, 8),
            hut,
        );
        assert!(
            matches!(
                restored.sound_events.last(),
                Some(SimSoundEvent::BridgeRepaired {
                    radar: Some(crate::sim::radar::RadarEventRequest {
                        event_type: crate::sim::radar::RadarEventType::BridgeRepaired,
                        rx: 7,
                        ry: 8,
                    }),
                    ..
                })
            ),
            "headless restore needs no app viewer bind"
        );

        let mut other_current = restore();
        other_current
            .session
            .set_current_house_for_test(Some(other));
        announce_bridge_repair(
            &other_current.session,
            &mut other_current.sound_events,
            &other_current.houses,
            owner,
            (7, 8),
            hut,
        );
        assert!(
            matches!(
                other_current.sound_events.last(),
                Some(SimSoundEvent::BridgeRepaired { radar: None, .. })
            ),
            "the spatial repair sound remains even when the native radar/EVA gate refuses"
        );
        assert_eq!(restored.state_hash(), other_current.state_hash());
        assert_eq!(
            crate::sim::world::sim_state_access::rng_state(
                &restored.scenario_rng,
                &restored.main_rng,
                &restored.mapgen_rng
            ),
            crate::sim::world::sim_state_access::rng_state(
                &other_current.scenario_rng,
                &other_current.main_rng,
                &other_current.mapgen_rng
            )
        );
    }

    #[test]
    fn offline_ai_does_not_take_the_human_repair_radar_dedup_slot() {
        let mut sim = Simulation::new();
        let ai = sim.interner.intern("Russians");
        let player = sim.interner.intern("Americans");
        for owner in [ai, player] {
            sim.houses
                .register(crate::sim::house_state::HouseState::new(
                    owner, 0, None, false, 0, 0,
                ));
        }
        sim.houses
            .get_mut(&player)
            .unwrap()
            .set_player_control_for_test(true);
        let hut = crate::sim::components::DriveCoord::cell(8, 8, 0).into();
        announce_bridge_repair(
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            ai,
            (7, 8),
            hut,
        );
        assert!(
            matches!(
                sim.sound_events.last(),
                Some(SimSoundEvent::BridgeRepaired { radar: None, .. })
            ),
            "an AI repair never reaches CreateRadarEvent, so it cannot dedupe the human's"
        );
        announce_bridge_repair(
            &sim.session,
            &mut sim.sound_events,
            &sim.houses,
            player,
            (7, 8),
            hut,
        );
        assert!(matches!(
            sim.sound_events.last(),
            Some(SimSoundEvent::BridgeRepaired { radar: Some(_), .. })
        ));
    }
}
