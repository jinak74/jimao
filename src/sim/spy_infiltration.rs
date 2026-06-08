use crate::map::resolved_terrain::NativeAllocatedCellCursor;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::FactoryType;
use crate::rules::ruleset::RuleSet;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::credit_income;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::pathfinding::PathGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::radar::{RadarEventRequest, RadarEventType};
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::trigger_runtime::TriggerRuntime;
use crate::sim::vision::FogState;
use crate::sim::vision::RevealViewers;
use crate::sim::world::FrameChannel;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::owner_is_human;
use crate::sim::world::reset_shroud_for_owner;
use crate::util::native_x87::NativeF32Bits;

#[cfg(any(test, feature = "test-support"))]
#[path = "spy_infiltration_tests.rs"]
pub mod spy_infiltration_tests;

#[cfg(all(test, tests_sim_p_s))]
#[path = "spy_infiltration_retail_tests.rs"]
mod retail_tests;

#[cfg(all(test, tests_sim_p_s))]
#[path = "spy_infiltration_ares_tests.rs"]
mod ares_tests;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum InfiltrationEffect {

    Radar {
        owner_spy_sat: bool,
    },
    Power,
    Tech,
    SuperWeapon,
    Cash,

    Factory,

    None,

    Ares(AresInfiltrationArms),
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct AresInfiltrationArms {

    pub radar_reset: Option<bool>,

    pub power_outage: bool,

    pub tech_stolen: bool,

    pub undo_reverse_engineer: bool,

    pub supers_reset: bool,

    pub super_granted: bool,

    pub cash_stolen: bool,

    pub veterancy_stolen: bool,

    pub production_revealed: bool,

    pub radar_revealed: bool,
}

#[derive(Debug, Clone, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct DisplayProductionTo(std::collections::BTreeSet<InternedId>);

impl DisplayProductionTo {
    pub(crate) fn contains(&self, house: InternedId) -> bool {
        self.0.contains(&house)
    }

    fn add(&mut self, house: InternedId) {
        self.0.insert(house);
    }

    pub(crate) fn clear(&mut self) {
        self.0.clear();
    }

    pub(crate) fn remove(&mut self, house: InternedId) {
        self.0.remove(&house);
    }

    pub(crate) fn hash_state(&self, hasher: &mut impl std::hash::Hasher) {
        if !self.0.is_empty() {
            std::hash::Hash::hash(b"ares-display-production-to-v1", hasher);
            std::hash::Hash::hash(&self.0, hasher);
        }
    }
}

pub(crate) fn stolen_money(available: i32, percent: NativeF32Bits) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    X87::ftol_i32_low_masked(X87::mul(X87::load_i32(available), X87::load_f32(percent)))
}

pub(crate) fn infiltrate_building(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    triggers: &TriggerRuntime,
    building_id: u64,
    infiltrator: InternedId,
    rules: &RuleSet,
) {
    let Some(building) = substrate.entities.get(building_id) else {
        return;
    };
    let owner = building.owner();
    let ares = rules.ares_form();

    if ares && alliances.is_allied(interner, infiltrator, owner) {
        return;
    }
    if owner == infiltrator {
        return;
    }

    let radar = RadarEventRequest::new(
        RadarEventType::SpyInfiltration,
        building.position.rx(),
        building.position.ry(),
    );
    let Some(object) = interner.object_type(building.type_ref(), rules) else {
        return;
    };
    if ares && object.infiltration_rules().custom {
        let arms = ares_infiltrated_by(
            playfield_bounds,
            playfield_size_height,
            object_placement_scope_depth,
            substrate,
            interner,
            session,
            fog,
            alliances,
            sounds,
            houses,
            reveal_viewers,
            path_grid_slot,
            resolved_terrain,
            native_allocated_cell_cursor_slot,
            dirty_cells,
            power_states,
            super_weapons,
            triggers,
            building_id,
            owner,
            infiltrator,
            object,
            rules,
        );
        announce_infiltration(
            session,
            &mut *sounds,
            &*houses,
            owner,
            infiltrator,
            InfiltrationEffect::Ares(arms),
            radar,
        );
        return;
    }
    let effect = if object.radar {
        let owner_spy_sat = houses
            .get(&owner)
            .is_some_and(|house| house.spy_sat_active());
        if !owner_spy_sat {
            reset_shroud_for_owner(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                interner,
                session,
                &mut *fog,
                alliances,
                &mut *houses,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                &mut *native_allocated_cell_cursor_slot,
                &mut *dirty_cells,
                &mut *power_states,
                triggers,
                owner,
                rules,
            );
        }
        InfiltrationEffect::Radar { owner_spy_sat }
    } else if object.power > 0 {
        let frame = session.binary_frame();
        power_states
            .house_mut(owner)
            .start_blackout(frame, rules.general.spy_power_blackout);
        InfiltrationEffect::Power
    } else if rules.is_build_tech(&object.id) {
        if let Some(house) = houses.get_mut(&infiltrator) {
            house.steal_tech(object.ai_base_planning_side);
        }
        InfiltrationEffect::Tech
    } else if let Some(super_weapon) = object
        .super_weapon
        .as_deref()
        .filter(|name| rules.super_weapon(name).is_some())
    {
        crate::sim::superweapon::reset_super(
            interner,
            session,
            &mut *substrate,
            &mut *sounds,
            &mut *super_weapons,
            rules,
            owner,
            super_weapon,
        );
        InfiltrationEffect::SuperWeapon
    } else if object.storage > 0 {
        let amount = stolen_money(
            credit_income::available_money(&*houses, owner),
            rules.general.spy_money_steal_percent,
        );
        credit_income::spend_money(&mut *houses, owner, amount);
        credit_income::add_credits(&mut *houses, infiltrator, amount);
        InfiltrationEffect::Cash
    } else if let Some(factory @ (FactoryType::UnitType | FactoryType::InfantryType)) =
        object.factory_type()
    {
        if let Some(house) = houses.get_mut(&infiltrator) {
            if factory == FactoryType::UnitType {
                house.grant_veteran_units();
            } else {
                house.grant_veteran_infantry();
            }
        }
        InfiltrationEffect::Factory
    } else {
        InfiltrationEffect::None
    };
    announce_infiltration(
        session,
        &mut *sounds,
        &*houses,
        owner,
        infiltrator,
        effect,
        radar,
    );
}

fn announce_infiltration(
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    owner: InternedId,
    infiltrator: InternedId,
    effect: InfiltrationEffect,
    radar: RadarEventRequest,
) {
    if owner_is_human(session, houses, owner) || owner_is_human(session, houses, infiltrator) {
        sounds.emit(SimSoundEvent::BuildingInfiltrated {
            owner,
            infiltrator,
            effect,
            radar,
        });
    }
}

pub(crate) fn ares_infiltrated_by(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    fog: &mut FogState,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses_owner: &mut Houses,
    reveal_viewers: &RevealViewers,
    path_grid_slot: &Option<std::sync::Arc<PathGrid>>,
    resolved_terrain: &Option<ResolvedTerrainGrid>,
    native_allocated_cell_cursor_slot: &mut Option<NativeAllocatedCellCursor>,
    dirty_cells: &mut DirtyCells,
    power_states: &mut PowerStates,
    super_weapons: &mut SuperWeapons,
    triggers: &TriggerRuntime,
    building_id: u64,
    owner: InternedId,
    infiltrator: InternedId,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> AresInfiltrationArms {
    let spy = object.infiltration_rules();
    let mut arms = AresInfiltrationArms::default();
    let frame = session.binary_frame();
    let spy_sat = |houses: &Houses| {
        houses
            .get(&owner)
            .is_some_and(|house| house.spy_sat_active())
    };
    if spy.reset_radar {
        if !spy_sat(&*houses_owner) {
            reset_shroud_for_owner(
                playfield_bounds,
                playfield_size_height,
                object_placement_scope_depth,
                &mut *substrate,
                interner,
                session,
                &mut *fog,
                alliances,
                &mut *houses_owner,
                reveal_viewers,
                path_grid_slot,
                resolved_terrain,
                &mut *native_allocated_cell_cursor_slot,
                &mut *dirty_cells,
                &mut *power_states,
                triggers,
                owner,
                rules,
            );
        }
        arms.radar_reset = Some(spy_sat(&*houses_owner));
    }
    if spy.power_outage_duration > 0 {
        power_states
            .house_mut(owner)
            .start_blackout(frame, spy.power_outage_duration);
        arms.power_outage = true;
    }
    if spy.stolen_tech != 0 {
        if let Some(house) = houses_owner.get_mut(&infiltrator) {
            house.steal_ares_tech(spy.stolen_tech);
        }
        arms.tech_stolen = true;
    }
    if spy.undo_reverse_engineer {
        if let Some(house) = houses_owner.get_mut(&owner) {
            house.undo_ares_reverse_engineering();
        }
        arms.undo_reverse_engineer = true;
    }
    if spy.reset_super_weapons {
        arms.supers_reset = reset_infiltrated_supers(
            &mut *substrate,
            interner,
            session,
            &mut *sounds,
            &*houses_owner,
            &mut *super_weapons,
            building_id,
            owner,
            object,
            rules,
        );
    }
    if let Some(type_id) = spy
        .super_weapon
        .as_deref()
        .and_then(|name| interner.get(name))
    {
        arms.super_granted = crate::sim::superweapon::spy_grant_super(
            &mut *substrate,
            interner,
            session,
            &*houses_owner,
            &*power_states,
            &mut *super_weapons,
            rules,
            infiltrator,
            type_id,
            spy.super_weapon_permanent,
        );
    }
    if spy.sabotage_delay != 0 {
        let delay = if spy.sabotage_delay < 0 {
            rules.c4_delay_frames()
        } else {
            spy.sabotage_delay
        };
        if delay >= 0
            && let Some(building) = substrate.entities.get_mut(building_id)
        {
            building
                .building
                .pending_c4_detonation
                .arm_sabotage(frame as i32, delay);
        }
    }
    let available = credit_income::available_money(&*houses_owner, owner);
    let amount = spy.stolen_money_amount;
    let take = if f32::from_bits(spy.stolen_money_percentage.bits()) > 0.0 {
        let share = stolen_money(available, spy.stolen_money_percentage);
        if amount > 0 { share.min(amount) } else { share }
    } else if amount > 0 {
        amount
    } else {
        0
    };
    if take > 0 {
        let take = take.min(available);
        credit_income::spend_money(&mut *houses_owner, owner, take);
        credit_income::add_credits(&mut *houses_owner, infiltrator, take);
        arms.cash_stolen = true;
    }
    let factory = object.factory_type();
    let veterancy = crate::sim::house_state::AresSpyVeterancy {
        infantry: spy.infantry_veterancy
            || spy.unit_veterancy && factory == Some(FactoryType::InfantryType),
        units: spy.vehicle_veterancy
            || spy.unit_veterancy && factory == Some(FactoryType::UnitType),
        naval: spy.naval_veterancy,
        aircraft: spy.aircraft_veterancy,
        buildings: spy.building_veterancy,
    };
    arms.veterancy_stolen = houses_owner
        .get_mut(&infiltrator)
        .is_some_and(|house| house.grant_ares_spy_veterancy(veterancy));

    arms.production_revealed = spy.reveal_production;
    arms.radar_revealed = spy.reveal_radar;
    if (spy.reveal_production || spy.reveal_radar)
        && let Some(building) = substrate.entities.get_mut(building_id)
    {
        building.seldom.ares.display_production_to.add(infiltrator);
    }
    arms
}

fn reset_infiltrated_supers(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    sounds: &mut FrameChannel<SimSoundEvent>,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    building_id: u64,
    owner: InternedId,
    object: &crate::rules::object_type::ObjectType,
    rules: &RuleSet,
) -> bool {
    let upgrades = substrate
        .entities
        .get(building_id)
        .map(|building| *building.building_upgrades().types())
        .unwrap_or_default();
    let supers: Vec<String> = std::iter::once(Some(object))
        .chain(
            upgrades
                .into_iter()
                .map(|upgrade| upgrade.and_then(|id| interner.object_type(id, rules))),
        )
        .flatten()
        .flat_map(crate::sim::superweapon::type_super_weapons)
        .filter(|name| {
            crate::sim::superweapon::super_weapon_available(
                &substrate.entities,
                interner,
                session,
                houses,
                &*super_weapons,
                rules,
                owner,
                name,
            )
        })
        .map(str::to_owned)
        .collect();
    for name in &supers {
        crate::sim::superweapon::reset_super(
            interner,
            session,
            &mut *substrate,
            &mut *sounds,
            &mut *super_weapons,
            rules,
            owner,
            name,
        );
    }
    !supers.is_empty()
}
