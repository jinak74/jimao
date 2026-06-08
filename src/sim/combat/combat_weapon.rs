use super::TargetKind;
use super::veterancy::RANK_ELITE_U16;
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::{NativeCellQuery, ResolvedTerrainGrid};
use crate::rules::armor::ArmorId;
use crate::rules::locomotor_type::SpeedType;
use crate::rules::object_type::{ObjectType, WEAPON_SLOT_SECONDARY};
use crate::rules::ruleset::RuleSet;
use crate::rules::terrain_rules::LandType;
use crate::rules::warhead_type::WarheadType;
use crate::rules::weapon_type::WeaponType;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::mission::MissionType;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::terrain_object::TerrainObjectStore;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub enum WeaponSlot {
    Primary,
    Secondary,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct WeaponRecord<'a> {
    pub weapon_id: Option<&'a str>,
    pub flh: crate::rules::flh::Flh,

    resolved: crate::rules::ruleset::ResolvedWeapon,
}

impl WeaponRecord<'_> {

    #[inline]
    pub(crate) fn weapon<'r>(&self, rules: &'r RuleSet) -> Option<&'r WeaponType> {
        rules.resolved_weapon(self.weapon_id?, self.resolved)
    }
}

pub struct SelectedWeapon<'a> {

    pub weapon_id: &'a str,
    pub weapon: &'a WeaponType,
    pub warhead: &'a WarheadType,

    pub slot: WeaponSlot,

    pub index: i32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TechnoKind {
    Infantry,
    Unit,
    Aircraft,
    Building,
}

impl TechnoKind {
    pub(crate) fn from_category(category: EntityCategory) -> Self {
        match category {
            EntityCategory::Infantry => Self::Infantry,
            EntityCategory::Unit => Self::Unit,
            EntityCategory::Aircraft => Self::Aircraft,
            EntityCategory::Structure => Self::Building,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AttackerFacts {
    pub kind: TechnoKind,
    pub veterancy: u16,

    pub current_weapon_number: i32,

    pub open_transport_weapon: Option<i32>,

    pub gattling_stage: i32,

    pub deploy_fire_active: bool,

    pub is_occupied_building: bool,

    pub drain_target_active: bool,

    pub mission_is_unload: bool,

    pub is_overpowered_building: bool,

    pub aircraft_spawn_collision: bool,

    pub ammo: i32,
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TargetFlight<'a> {
    Live {
        entity: &'a GameEntity,
        terrain: Option<&'a ResolvedTerrainGrid>,
        rules: &'a RuleSet,
        interner: &'a StringInterner,
    },
    InQuery {
        entity: &'a GameEntity,
        cells: &'a NativeCellQuery<'a>,
        rules: &'a RuleSet,
        interner: &'a StringInterner,
    },
    #[cfg(any(test, feature = "test-support"))]
    Supplied { high: bool },
}

impl TargetFlight<'_> {
    fn high(self) -> bool {
        match self {
            Self::Live {
                entity,
                terrain,
                rules,
                interner,
            } => crate::sim::movement::air_movement::is_high_flying(
                entity,
                terrain,
                Some((rules, interner)),
            ),
            Self::InQuery {
                entity,
                cells,
                rules,
                interner,
            } => crate::sim::movement::air_movement::is_high_flying_in_query(
                entity,
                cells,
                Some((rules, interner)),
            ),
            #[cfg(any(test, feature = "test-support"))]
            Self::Supplied { high } => high,
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum TargetFacts<'a> {

    Terrain,

    Cell {

        land_type: u8,

        tile_in_water_set: bool,

        bridge_flag: bool,

        webbable: bool,
    },

    Techno {
        obj: &'a ObjectType,
        kind: TechnoKind,

        flight: TargetFlight<'a>,

        on_bridge: bool,

        cell_land_type: u8,

        submerged: bool,

        is_ally: bool,

        webbable: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ParasiteVictimFacts {
    pub(crate) infectable: bool,
    pub(crate) on_water_set: bool,
}

impl ParasiteVictimFacts {

    pub(crate) fn of(
        target: &GameEntity,
        target_obj: &ObjectType,
        terrain: Option<&ResolvedTerrainGrid>,
    ) -> Self {
        let on_water_set =
            terrain.is_none_or(|grid| {
                grid.native_cell_is_water_set_tile(grid.native_cell_identity((
                    target.position.rx() as i16,
                    target.position.ry() as i16,
                )))
            });
        Self {
            infectable: matches!(
                target.category(),
                EntityCategory::Unit | EntityCategory::Infantry | EntityCategory::Aircraft
            ) && !target.lifecycle.in_limbo()
                && target.lifecycle.object_alive()
                && target.health.current() != 0
                && target.parasite.eater().is_none()
                && target_obj.parasiteable
                && target.bunker.link().installed_in().is_none(),
            on_water_set,
        }
    }

    pub(crate) fn admits(self, naval_owner: bool) -> bool {
        self.infectable && (!naval_owner || self.on_water_set)
    }
}

impl TargetFacts<'_> {
    fn techno(&self) -> Option<&Self> {
        match self {
            TargetFacts::Techno { .. } => Some(self),
            TargetFacts::Cell { .. } | TargetFacts::Terrain => None,
        }
    }

    fn is_high_flying(&self) -> bool {
        match self {
            TargetFacts::Techno { flight, .. } => flight.high(),

            TargetFacts::Cell { .. } | TargetFacts::Terrain => false,
        }
    }

    fn kind(&self) -> Option<TechnoKind> {
        match self {
            TargetFacts::Techno { kind, .. } => Some(*kind),
            TargetFacts::Cell { .. } | TargetFacts::Terrain => None,
        }
    }

    fn webbable(&self) -> bool {
        match self {
            TargetFacts::Techno { webbable, .. } | TargetFacts::Cell { webbable, .. } => *webbable,
            TargetFacts::Terrain => false,
        }
    }
}

pub fn weapon_damage_value(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i32 {
    super::fire_error::weapon_damage_value(
        obj.turret_count,
        obj.is_gattling,
        attacker_facts(entity, obj).current_weapon_number,
        |slot| {
            get_weapon(entity, obj, slot, entities, rules, interner)
                .map(|weapon| weapon.damage.wrapping_add(weapon.ambient_damage))
        },
    )
}

pub(crate) fn controlled_transport_house(
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    rider: &GameEntity,
) -> Option<InternedId> {
    let transport = entities.get(rider.passenger_role().transporter()?)?;
    let open_topped = interner
        .object_type(transport.type_ref(), rules)
        .is_some_and(|obj| obj.open_topped);
    open_topped
        .then(|| transport.seldom.mind_control.controller())
        .flatten()
        .and_then(|controller| entities.get(controller))
        .map(|controller| controller.owner())
}

pub(crate) fn weapon_for_index(
    obj: &ObjectType,
    veterancy: u16,
    index: i32,
) -> Option<WeaponRecord<'_>> {
    if index < 0 {
        return None;
    }
    let slot_index = usize::try_from(index).ok()?;

    let slot_count = obj.weapon_record_count();
    if slot_index >= slot_count {
        return None;
    }
    let elite = uses_elite_weapon(obj, veterancy, slot_index);
    let weapon_id = if elite {
        obj.elite_weapon_at(slot_index)
    } else {
        obj.weapon_at(slot_index)
    };
    Some(WeaponRecord {
        weapon_id,
        flh: obj.weapon_flh(index, elite),
        resolved: obj.resolved_weapons().slot(slot_index, elite),
    })
}

pub(crate) fn is_not_spray_attack(obj: &ObjectType) -> bool {
    !obj.spray_attack
}

pub(crate) fn deploy_weapon(obj: &ObjectType, veterancy: u16) -> (i32, Option<(&str, WeaponSlot)>) {
    let index = if is_not_spray_attack(obj) { 1 } else { 0 };
    let weapon = weapon_for_index(obj, veterancy, index)
        .and_then(|record| record.weapon_id)
        .map(|id| {
            (
                id,
                if index == 1 {
                    WeaponSlot::Secondary
                } else {
                    WeaponSlot::Primary
                },
            )
        });
    (index, weapon)
}

pub(crate) fn uses_elite_weapon(obj: &ObjectType, veterancy: u16, index: usize) -> bool {
    veterancy >= RANK_ELITE_U16 && obj.elite_weapon_at(index).is_some()
}

pub(crate) fn primary_for_tier(obj: &ObjectType, veterancy: u16) -> Option<&str> {
    weapon_for_index(obj, veterancy, 0).and_then(|record| record.weapon_id)
}

pub(crate) fn has_shared_or_bursting_weapons(obj: &ObjectType, rules: &RuleSet) -> bool {
    let Some(primary) = obj.primary() else {
        return false;
    };
    let secondary = obj.weapon_at(WEAPON_SLOT_SECONDARY);
    secondary == Some(primary)
        || rules.weapon(primary).is_some_and(|weapon| weapon.burst > 1)
        || secondary
            .and_then(|id| rules.weapon(id))
            .is_some_and(|weapon| weapon.burst > 1)
}

pub(crate) fn secondary_for_tier(obj: &ObjectType, veterancy: u16) -> Option<&str> {
    weapon_for_index(obj, veterancy, 1).and_then(|record| record.weapon_id)
}

pub fn is_armed(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> bool {

    is_occupied(entity, obj) || current_weapon(entity, obj, entities, rules, interner).is_some()
}

pub(crate) fn aircraft_strafes(rules: &RuleSet, obj: &ObjectType, veterancy: u16) -> bool {
    weapon_for_index(obj, veterancy, 0)
        .and_then(|record| record.weapon(rules))
        .and_then(|weapon| rules.weapon_projectile(weapon))
        .is_some_and(|projectile| projectile.rot <= 1 && !projectile.inviso)
}

pub(crate) fn weapon_range(
    entity: &GameEntity,
    obj: &ObjectType,
    index: i32,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> i32 {
    let Some(weapon) = get_weapon(entity, obj, index, entities, rules, interner) else {
        return 0;
    };
    let source =
        crate::sim::attach_effect::range_modifier_source(entity, Some(entities), rules, interner);
    let range = crate::sim::attach_effect::range_with_attach_effects(
        source,
        &weapon.id,
        weapon.range_leptons,
        rules,
    );
    open_topped_cargo_range(entity, obj, entities, rules, interner)
        .map_or(range, |cargo| range.min(cargo))
}

pub(crate) fn open_topped_cargo_range(
    entity: &GameEntity,
    obj: &ObjectType,
    entities: &crate::sim::entity_store::EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
) -> Option<i32> {
    if !obj.open_topped {
        return None;
    }
    let mut shortest = None;

    for &id in entity.passenger_role().cargo()?.passengers() {
        let Some(passenger) = entities.get(id) else {
            break;
        };
        let Some(kind) = interner.object_type(passenger.type_ref(), rules) else {
            continue;
        };
        if let Some(weapon) = current_weapon(passenger, kind, entities, rules, interner) {
            let source = crate::sim::attach_effect::range_modifier_source(
                passenger,
                Some(entities),
                rules,
                interner,
            );
            let range = crate::sim::attach_effect::range_with_attach_effects(
                source,
                &weapon.id,
                weapon.range_leptons,
                rules,
            );
            shortest = Some(shortest.map_or(range, |shortest: i32| shortest.min(range)));
        }
    }
    shortest
}

fn current_weapon_index(obj: &ObjectType, facts: AttackerFacts) -> i32 {

    if obj.turret_count > 0 {
        facts.current_weapon_number
    } else {
        0
    }
}

pub fn current_weapon<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
) -> Option<&'r WeaponType> {
    let index = current_weapon_index(obj, attacker_facts(entity, obj));
    get_weapon(entity, obj, index, entities, rules, interner)
}

pub fn fresh_object_current_weapon<'r>(
    obj: &'r ObjectType,
    rules: &'r RuleSet,
) -> Option<&'r WeaponType> {
    weapon_for_index(obj, 0, 0)?.weapon(rules)
}

pub(crate) fn select_naval_targeting_weapon(obj: &ObjectType, target: Option<&TargetFacts>) -> i32 {
    let Some(TargetFacts::Techno {
        obj: target_obj,
        submerged,
        ..
    }) = target
    else {
        return -1;
    };
    match obj.naval_targeting {

        0 => {
            if !target_obj.underwater {
                0
            } else if *submerged {
                -1
            } else {
                0
            }
        }

        1 => i32::from(target_obj.underwater),

        2 => {
            if target_obj.underwater {
                0
            } else {
                -1
            }
        }

        3 => i32::from(target_obj.organic || target_obj.unnatural),

        4 => i32::from(target_obj.speed_type != SpeedType::Hover && !target_obj.organic),

        6 => -1,

        _ => 0,
    }
}

fn projectile_aa(rules: &RuleSet, weapon: &WeaponType) -> bool {
    rules
        .weapon_projectile(weapon)
        .is_some_and(|projectile| projectile.aa)
}

fn weapon_class_bits(rules: &RuleSet, weapon: &WeaponType) -> u32 {
    let (aa, ag, av) = rules
        .weapon_projectile(weapon)
        .map_or((false, true, false), |projectile| {
            (projectile.aa, projectile.ag, projectile.av)
        });
    if av {
        return 0x10;
    }
    let mut bits = 0;
    if aa {
        bits = 4;
    }
    if ag {
        bits |= 0xB8;
    }
    bits
}

pub(crate) fn passive_scan_class_bits<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: AttackerFacts,
    get_weapon: impl Fn(i32) -> Option<&'r WeaponType>,
) -> u32 {
    let slot_bits = |index| get_weapon(index).map_or(0, |weapon| weapon_class_bits(rules, weapon));
    if attacker.kind == TechnoKind::Unit && obj.turret_count > 0 && !obj.is_gattling {
        slot_bits(attacker.current_weapon_number)
    } else {
        slot_bits(0) | slot_bits(1)
    }
}

pub(crate) fn primary_warhead_spares_medium_and_wood(
    rules: &RuleSet,
    obj: &ObjectType,
    veterancy: u16,
) -> bool {
    let warhead = weapon_for_index(obj, veterancy, 0)
        .and_then(|record| record.weapon(rules))
        .and_then(|weapon| rules.weapon_warhead(weapon));
    warhead.is_some_and(WarheadType::uses_medium_wood_target_mask)
}

pub(crate) fn verses_is_zero(warhead: Option<&WarheadType>, armor: ArmorId) -> bool {
    warhead.is_some_and(|warhead| {

        f64::from_bits(warhead.interaction(armor).multiplier().bits()) == 0.0
    })
}

fn target_independent_weapon_index(obj: &ObjectType, attacker: &AttackerFacts) -> Option<i32> {
    match attacker.kind {
        TechnoKind::Infantry if obj.deploy_fire => {
            return Some(if attacker.deploy_fire_active {
                obj.deploy_fire_weapon
            } else {
                attacker.open_transport_weapon.unwrap_or(0)
            });
        }
        TechnoKind::Unit if attacker.deploy_fire_active && obj.deploy_fire => {
            return Some(obj.deploy_fire_weapon);
        }
        _ => {}
    }

    if obj.turret_count > 0 && !obj.is_gattling {
        return Some(if attacker.current_weapon_number == -1 {
            0
        } else {
            attacker.current_weapon_number
        });
    }

    if attacker.is_occupied_building {
        return Some(0);
    }
    None
}

pub(crate) fn what_weapon_should_i_use<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    get_weapon: impl Fn(i32) -> Option<&'r WeaponType>,
) -> i32 {
    if let Some(index) = target_independent_weapon_index(obj, attacker) {
        return index;
    }
    techno_what_weapon_should_i_use(rules, obj, attacker, target, get_weapon)
}

fn airstrike_secondary_selected(
    warhead: &WarheadType,
    target_obj: &ObjectType,
    kind: TechnoKind,
) -> bool {
    #[cfg(feature = "phobos")]
    {
        use crate::rules::airstrike_targets::AirstrikeKind;
        let target_kind = match kind {
            TechnoKind::Infantry => AirstrikeKind::Infantry,
            TechnoKind::Unit => AirstrikeKind::Unit,
            TechnoKind::Aircraft => AirstrikeKind::Aircraft,
            TechnoKind::Building => AirstrikeKind::Building,
        };
        warhead.airstrike_targets.allows(target_kind)
            && target_obj.allows_airstrike_weapon(kind == TechnoKind::Building)
    }
    #[cfg(not(feature = "phobos"))]
    {
        let _ = warhead;
        kind == TechnoKind::Building
            && target_obj.can_c4
            && (!target_obj.resource_destination || !target_obj.resource_gatherer)
    }
}

fn techno_what_weapon_should_i_use<'r>(
    rules: &'r RuleSet,
    obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    get_weapon: impl Fn(i32) -> Option<&'r WeaponType>,
) -> i32 {

    let Some(secondary) = get_weapon(1) else {
        return 0;
    };
    let Some(primary) = get_weapon(0) else {
        return 0;
    };

    if secondary.never_use {
        return 0;
    }

    let Some(target) = target else {
        return 0;
    };

    if let Some(slot) = attacker.open_transport_weapon {
        return slot;
    }

    if rules.ares()
        && obj.ammo >= 0
        && let Some(slot) = obj.techno_combat().ammo().no_ammo_weapon(attacker.ammo)
    {
        return slot;
    }
    let techno = target.techno();
    let secondary_aa = projectile_aa(rules, secondary);
    let secondary_warhead = rules.weapon_warhead(secondary);
    let primary_warhead = rules.weapon_warhead(primary);

    if obj.is_gattling {

        let stage = attacker.gattling_stage;
        if secondary_aa && techno.is_some_and(TargetFacts::is_high_flying) {
            return stage.wrapping_mul(2).wrapping_add(1);
        }
        return stage.wrapping_mul(2);
    }

    if let Some(warhead) = secondary_warhead.filter(|warhead| warhead.airstrike) {
        let TargetFacts::Techno {
            obj: target_obj,
            kind,
            ..
        } = target
        else {
            return 0;
        };
        return i32::from(airstrike_secondary_selected(warhead, target_obj, *kind));
    }

    if primary_warhead.is_some_and(|warhead| warhead.is_locomotor)
        && target.kind() == Some(TechnoKind::Building)
    {
        return 1;
    }

    if secondary.drain_weapon
        && let Some(TargetFacts::Techno {
            obj: target_obj,
            is_ally,
            ..
        }) = techno
        && target_obj.drainable
        && !attacker.drain_target_active
        && !is_ally
    {
        return 1;
    }

    if secondary.area_fire && attacker.mission_is_unload {
        return 1;
    }

    if attacker.kind == TechnoKind::Building && attacker.is_overpowered_building {
        return 1;
    }

    if let TargetFacts::Techno {
        obj: target_obj,
        kind: TechnoKind::Building,
        is_ally: true,
        ..
    } = target
        && secondary_warhead.is_some_and(|warhead| warhead.electric_assault)
        && target_obj.overpowerable
    {
        return 1;
    }

    if attacker.kind == TechnoKind::Aircraft && attacker.aircraft_spawn_collision {
        return 1;
    }

    if let TargetFacts::Cell {
        land_type,
        tile_in_water_set,
        bridge_flag,
        ..
    } = *target
    {
        let on_land = land_type != LandType::Water.as_index() && !tile_in_water_set;
        if (on_land || (bridge_flag && obj.naval)) && obj.land_targeting == 2 {
            return 1;
        }
    }

    let webs = |warhead: Option<&WarheadType>| warhead.is_some_and(|w| w.webby().is_some());
    let secondary_webs = webs(secondary_warhead);
    if secondary_webs || webs(primary_warhead) {
        return i32::from(target.webbable() == secondary_webs);
    }

    let Some(TargetFacts::Techno {
        obj: target_obj,
        flight,
        on_bridge,
        cell_land_type,
        ..
    }) = techno
    else {
        return 0;
    };
    let armor = target_obj.armor_id();

    if verses_is_zero(secondary_warhead, armor) {
        return 0;
    }
    if verses_is_zero(primary_warhead, armor) {
        return 1;
    }

    let mut on_water = *cell_land_type == LandType::Water.as_index()
        || *cell_land_type == LandType::Beach.as_index();
    if flight.high() {
        on_water = false;
    }
    if !*on_bridge && on_water {
        let naval = select_naval_targeting_weapon(obj, Some(target));
        if naval != -1 {
            return naval;
        }
        return 0;
    }

    if !flight.high() && obj.land_targeting == 2 {
        return 1;
    }

    if secondary_aa && flight.high() {
        return 1;
    }
    0
}

pub(crate) fn resolve_selected_weapon<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetFacts>,
    entities: &EntityStore,
    interner: &StringInterner,
) -> Option<SelectedWeapon<'a>> {
    let index = what_weapon_should_i_use(rules, obj, attacker, target, |index| {
        get_weapon(entity, obj, index, entities, rules, interner)
    });
    resolve_weapon_index(rules, entity, obj, index, entities, interner)
}

pub(crate) fn resolve_weapon_index<'a>(
    rules: &'a RuleSet,
    entity: &GameEntity,
    obj: &'a ObjectType,
    index: i32,
    entities: &EntityStore,
    interner: &StringInterner,
) -> Option<SelectedWeapon<'a>> {
    let weapon = get_weapon(entity, obj, index, entities, rules, interner)?;
    Some(SelectedWeapon {
        weapon_id: &weapon.id,
        weapon,
        warhead: rules.weapon_warhead(weapon)?,
        slot: if index == 1 {
            WeaponSlot::Secondary
        } else {
            WeaponSlot::Primary
        },
        index,
    })
}

pub fn is_ally_by_object(
    alliances: Option<&HouseAlliances>,
    interner: &StringInterner,
    asker: InternedId,
    other: InternedId,
) -> bool {
    asker == other || alliances.is_some_and(|alliances| alliances.is_allied(interner, asker, other))
}

fn open_transport_weapon(in_open_transport: bool, obj: &ObjectType) -> Option<i32> {
    (in_open_transport && obj.open_transport_weapon != -1).then_some(obj.open_transport_weapon)
}

pub fn attacker_facts(entity: &GameEntity, obj: &ObjectType) -> AttackerFacts {
    let kind = TechnoKind::from_category(entity.category());
    let deploy_fire_active = match kind {

        TechnoKind::Infantry => entity.infantry_deploy_doing(),
        TechnoKind::Unit => entity.is_fully_deployed(),
        TechnoKind::Aircraft | TechnoKind::Building => false,
    };
    AttackerFacts {
        kind,
        veterancy: entity.veterancy.rank(),
        current_weapon_number: entity.current_weapon_number(),
        open_transport_weapon: open_transport_weapon(
            entity.passenger_role().in_open_transport(),
            obj,
        ),
        gattling_stage: entity.gattling.stage(),
        deploy_fire_active,
        is_occupied_building: is_occupied(entity, obj),

        drain_target_active: entity.drain.target().is_some(),

        mission_is_unload: entity.mission.effective().known() == Some(MissionType::Unload),
        is_overpowered_building: entity.building.tesla_charge.is_overpowered(),
        aircraft_spawn_collision: false,
        ammo: entity.ammo().map_or(-1, |ammo| ammo.current()),
    }
}

pub(crate) fn techno_target_facts<'a>(
    target: &'a GameEntity,
    target_obj: &'a ObjectType,
    terrain: Option<&'a ResolvedTerrainGrid>,
    is_ally: bool,
    frame: i32,
    rules: &'a RuleSet,
    interner: &'a StringInterner,
) -> TargetFacts<'a> {
    let cell = terrain.and_then(|grid| grid.cell(target.position.rx(), target.position.ry()));
    let cell_land_type = cell
        .map(|cell| cell.land_type)
        .unwrap_or(LandType::Clear.as_index());
    TargetFacts::Techno {
        obj: target_obj,
        kind: TechnoKind::from_category(target.category()),
        flight: TargetFlight::Live {
            entity: target,
            terrain,
            rules,
            interner,
        },
        on_bridge: target.on_bridge(),
        cell_land_type,
        submerged: target.cloak().is_some_and(|cloak| cloak.state() != 0),
        is_ally,

        webbable: target.category() == EntityCategory::Infantry
            && !target_obj.is_web_immune
            && !target.is_immobilized(frame),
    }
}

pub(crate) fn cell_target_facts(
    rx: u16,
    ry: u16,
    terrain: Option<&ResolvedTerrainGrid>,
    overlay: Option<u8>,
) -> TargetFacts<'static> {

    let low_bridge = overlay.is_some_and(|overlay| {
        crate::sim::bridge_state::ordinary::standing(
            i32::from(overlay),
            crate::sim::bridge_state::ramp_repair::Family::Low,
        )
    });
    match terrain.and_then(|grid| grid.cell(rx, ry).map(|cell| (grid, cell))) {
        Some((grid, cell)) => {
            let bridge_flag = cell.bridge_facts.has_structural_bridge();

            let base = grid.concrete_bridge_set_base();
            let tile = cell.final_tile_index;
            let bridge_tile = base != -1 && (tile == base || tile == base.wrapping_add(1));
            TargetFacts::Cell {
                land_type: cell.land_type,
                tile_in_water_set: grid.tile_is_water_set(cell.final_tile_index),
                bridge_flag,
                webbable: !bridge_tile && !bridge_flag && !low_bridge,
            }
        }
        None => TargetFacts::Cell {
            land_type: LandType::Clear.as_index(),
            tile_in_water_set: false,
            bridge_flag: false,
            webbable: !low_bridge,
        },
    }
}

pub(crate) fn select_weapon_against<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    let cells = terrain.map(NativeCellQuery::canonical);
    select_weapon_against_in_query(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells.as_ref(),
        alliances,
    )
}

pub fn select_weapon_against_in_query<'a>(
    rules: &'a RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &'a ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
) -> Option<(i32, Option<SelectedWeapon<'a>>)> {
    let index = select_weapon_index_against_in_query(
        rules,
        attacker_entity,
        attacker_obj,
        attacker,
        target,
        entities,
        terrain_objects,
        overlays,
        binary_frame,
        interner,
        cells,
        alliances,
    )?;
    Some((
        index,
        resolve_weapon_index(
            rules,
            attacker_entity,
            attacker_obj,
            index,
            entities,
            interner,
        ),
    ))
}

pub(crate) fn select_weapon_index_against_in_query(
    rules: &RuleSet,
    attacker_entity: &GameEntity,
    attacker_obj: &ObjectType,
    attacker: &AttackerFacts,
    target: Option<&TargetKind>,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    overlays: Option<&OverlayGrid>,
    binary_frame: u32,
    interner: &StringInterner,
    cells: Option<&NativeCellQuery<'_>>,
    alliances: Option<&HouseAlliances>,
) -> Option<i32> {
    if let Some(index) = target_independent_weapon_index(attacker_obj, attacker) {
        return Some(index);
    }
    let terrain = cells.map(NativeCellQuery::terrain);
    let target_facts = match target.copied() {
        Some(TargetKind::Entity(target_id)) => {

            if let Some(target_entity) = entities.get(target_id) {
                let target_obj = interner.object_type(target_entity.type_ref(), rules)?;
                let is_ally = is_ally_by_object(
                    alliances,
                    interner,
                    attacker_entity.owner(),
                    target_entity.owner(),
                );
                let mut facts = techno_target_facts(
                    target_entity,
                    target_obj,
                    terrain,
                    is_ally,
                    binary_frame as i32,
                    rules,
                    interner,
                );
                if let Some(cells) = cells
                    && let TargetFacts::Techno { flight, .. } = &mut facts
                {
                    *flight = TargetFlight::InQuery {
                        entity: target_entity,
                        cells,
                        rules,
                        interner,
                    };
                }
                Some(facts)
            } else {
                terrain_objects.objects().get(&target_id)?;
                Some(TargetFacts::Terrain)
            }
        }
        Some(TargetKind::Cell(rx, ry)) => Some(cell_target_facts(
            rx,
            ry,
            terrain,
            overlays.and_then(|grid| grid.cell(rx, ry).overlay_id),
        )),
        None => None,
    };
    Some(what_weapon_should_i_use(
        rules,
        attacker_obj,
        attacker,
        target_facts.as_ref(),
        |index| {
            get_weapon(
                attacker_entity,
                attacker_obj,
                index,
                entities,
                rules,
                interner,
            )
        },
    ))
}

fn occupant_weapon_record(occupant: &ObjectType, veterancy: u16) -> Option<WeaponRecord<'_>> {
    let elite = veterancy >= RANK_ELITE_U16;
    let occupy = if elite {
        occupant.elite_occupy_weapon.as_deref()
    } else {
        occupant.occupy_weapon.as_deref()
    };
    if let Some(weapon_id) = occupy {

        Some(WeaponRecord {
            weapon_id: Some(weapon_id),
            flh: crate::rules::flh::Flh::default(),
            resolved: occupant.resolved_weapons().occupy(elite),
        })
    } else {
        weapon_for_index(occupant, veterancy, 0)
    }
}

pub(crate) fn is_occupied(entity: &GameEntity, obj: &ObjectType) -> bool {
    entity.category() == EntityCategory::Structure
        && obj.can_be_occupied
        && obj.occupants_fire()
        && entity.passenger_role().occupants().count() > 0
}

pub(crate) fn half_foundation(obj: &ObjectType) -> i32 {
    let (width, height) = obj.foundation.dimensions();
    i32::from(width.min(height)) / 2
}

pub(crate) fn occupied_reach_cells(obj: &ObjectType, rules: &RuleSet) -> i32 {
    if rules.ra2() {

        if let Some(id) = obj.weapon_at(0)
            && let Some(weapon) = rules.weapon(id)
        {
            return weapon.range_leptons.wrapping_shr(8);
        }
    }
    half_foundation(obj).wrapping_add(rules.garrison_rules.occupy_weapon_range)
}

pub(crate) fn firing_occupant_id(entity: &GameEntity, obj: &ObjectType) -> Option<u64> {
    if !is_occupied(entity, obj) {
        return None;
    }
    let occupants = entity.passenger_role().occupants();

    occupants
        .ids()
        .get(usize::try_from(occupants.fire_index()).ok()?)
        .copied()
}

pub fn get_weapon<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
) -> Option<&'r WeaponType> {
    get_weapon_record(entity, obj, index, entities, rules, interner)?.weapon(rules)
}

pub(crate) fn get_weapon_record<'r>(
    entity: &GameEntity,
    obj: &'r ObjectType,
    index: i32,
    entities: &EntityStore,
    rules: &'r RuleSet,
    interner: &StringInterner,
) -> Option<WeaponRecord<'r>> {
    if entity.category() == EntityCategory::Structure {
        let upgrades = entity.building_upgrades();
        for &kind in upgrades
            .types()
            .iter()
            .take(upgrades.count().max(0) as usize)
            .flatten()
        {
            let Some(upgrade) = interner.object_type_in_category(
                kind,
                crate::rules::object_type::ObjectCategory::Building,
                rules,
            ) else {
                continue;
            };

            if let Some(record) = weapon_for_index(upgrade, 0, index)
                && record.weapon_id.is_some()
            {
                return Some(record);
            }
        }
    }
    if let Some(id) = firing_occupant_id(entity, obj) {
        if rules.ra2() {

            return weapon_for_index(obj, entity.veterancy.rank(), index)
                .or_else(|| weapon_for_index(obj, entity.veterancy.rank(), 0));
        }
        let occupant = entities.get(id)?;
        let kind = interner.object_type_in_category(
            occupant.type_ref(),
            crate::rules::object_type::ObjectCategory::Infantry,
            rules,
        )?;
        return occupant_weapon_record(kind, occupant.veterancy.rank());
    }
    let mut record = weapon_for_index(obj, entity.veterancy.rank(), index)?;

    if rules.kratos()
        && entity.category() == EntityCategory::Infantry
        && !obj.fearless
        && let Some(infantry) = entity.infantry
        && (0..=1).contains(&index)
    {
        let elite = entity.veterancy.rank() >= RANK_ELITE_U16;
        record.flh = obj
            .kratos_crawling()
            .flh(index as usize, elite, infantry.is_prone());
    }
    Some(record)
}

#[cfg(all(test, tests_sim_combat_a_c))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::sim::world::Simulation;

    #[test]
    fn installed_upgrade_records_select_per_index_and_follow_removal() {
        let ini = IniFile::from_str(
            "[BuildingTypes]\n0=BASE\n1=UP1\n2=UP2\n\
             [BASE]\nStrength=500\nUpgrades=3\nPrimary=HOST\nElitePrimary=ELITE\nLandTargeting=2\n\
             [UP1]\nStrength=100\nPowersUpBuilding=BASE\nPowersUpToLevel=2\nPrimary=FIRST\nElitePrimary=WRONG\n\
             [UP2]\nStrength=100\nPowersUpBuilding=BASE\nPrimary=SECOND\nSecondary=SECOND\n\
             [HOST]\nWarhead=WH\n[ELITE]\nWarhead=WH\n[FIRST]\nWarhead=WH\n\
             [WRONG]\nWarhead=WH\n[SECOND]\nWarhead=WH\n[WH]\n\
             [Structures]\n0=Americans,BASE,256,10,12,0,None,1,0,1,2,0,UP1,UP2,None,0,1\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        let mut world = Simulation::new();
        assert_eq!(
            world.spawn_from_map(
                &crate::map::entities::parse_map_entities(&ini, 4),
                Some(&rules)
            ),
            3
        );
        world
            .substrate
            .entities
            .get_mut(1)
            .unwrap()
            .veterancy
            .set_elite();
        let obj = rules.object("BASE").unwrap();
        let host = world.substrate.entities.get(1).unwrap();
        assert_eq!(host.building_upgrades().count(), 3);
        assert_eq!(host.building_upgrades().types()[0], None);
        assert_eq!(
            get_weapon(
                host,
                obj,
                0,
                &world.substrate.entities,
                &rules,
                &world.interner
            )
            .unwrap()
            .id,
            "FIRST"
        );
        assert_eq!(
            get_weapon(
                host,
                obj,
                1,
                &world.substrate.entities,
                &rules,
                &world.interner
            )
            .unwrap()
            .id,
            "SECOND"
        );
        let selected = resolve_selected_weapon(
            &rules,
            host,
            obj,
            &attacker_facts(host, obj),
            Some(&TargetFacts::Cell {
                land_type: 0,
                tile_in_water_set: false,
                bridge_flag: false,
                webbable: true,
            }),
            &world.substrate.entities,
            &world.interner,
        )
        .unwrap();
        assert_eq!((selected.index, selected.weapon_id), (1, "SECOND"));
        assert_eq!(
            world.power_down_building_upgrade(1, &rules, &mut Default::default()),
            world.interner.get("UP2")
        );
        let host = world.substrate.entities.get(1).unwrap();
        assert!(
            get_weapon(
                host,
                obj,
                1,
                &world.substrate.entities,
                &rules,
                &world.interner
            )
            .is_none()
        );
        assert_eq!(
            world.power_down_building_upgrade(1, &rules, &mut Default::default()),
            world.interner.get("UP1")
        );
        let host = world.substrate.entities.get(1).unwrap();
        assert_eq!(
            current_weapon(
                host,
                obj,
                &world.substrate.entities,
                &rules,
                &world.interner
            )
            .unwrap()
            .id,
            "ELITE"
        );
    }

    #[test]
    fn occupied_record_keeps_dedicated_and_primary_fallback_offsets_distinct() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str(
                "[BuildingTypes]\n0=HOUSE\n[InfantryTypes]\n0=GI\n\
             [HOUSE]\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
             [GI]\nPrimary=PRIMARY\nElitePrimary=ELITE\nOccupyWeapon=OCCUPY\n",
            ),
            &IniFile::from_str(
                "[GI]\nPrimaryFireFLH=1,2,3\nElitePrimaryFireFLH=4,5,6\n\
             [HOUSE]\nSecondaryFireFLH=7,8,9\n",
            ),
        )
        .unwrap();
        let mut world = Simulation::new();
        let mut host = GameEntity::test_default_of_category(
            1,
            "HOUSE",
            "Americans",
            5,
            5,
            EntityCategory::Structure,
        );
        host.passenger_role_mut_for_test()
            .occupants_mut()
            .add_for_test(2);
        world.substrate.entities.insert(host);
        world
            .substrate
            .entities
            .insert(GameEntity::test_default_of_category(
                2,
                "GI",
                "Americans",
                5,
                5,
                EntityCategory::Infantry,
            ));
        *world.interner = crate::sim::intern::test_interner();
        let obj = rules.object("HOUSE").unwrap();
        let read = |world: &Simulation| {
            get_weapon_record(
                world.substrate.entities.get(1).unwrap(),
                obj,
                1,
                &world.substrate.entities,
                &rules,
                &world.interner,
            )
            .unwrap()
        };
        assert_eq!(
            (read(&world).weapon_id, read(&world).flh.height),
            (Some("OCCUPY"), 0)
        );
        world
            .substrate
            .entities
            .get_mut(2)
            .unwrap()
            .veterancy
            .set_elite();
        assert_eq!(
            (read(&world).weapon_id, read(&world).flh.height),
            (Some("ELITE"), 6)
        );

        let empty = weapon_for_index(obj, 0, 1).unwrap();
        assert_eq!((empty.weapon_id, empty.flh.height), (None, 9));
    }

    #[test]
    fn records_answer_as_their_weapon_names_in_any_rule_set() {
        let gi = "[GI]\nStrength=100\nPrimary=GUN\nElitePrimary=EGUN\n\
                  OccupyWeapon=OGUN\nEliteOccupyWeapon=EOGUN\n\
                  [GUN]\nWarhead=WH\n[EGUN]\nWarhead=WH\n[OGUN]\nWarhead=WH\n\
                  [EOGUN]\nWarhead=WH\n[WH]\n";
        let rules =
            RuleSet::from_ini(&IniFile::from_str(&format!("[InfantryTypes]\n0=GI\n{gi}"))).unwrap();

        let other = RuleSet::from_ini(&IniFile::from_str(&format!(
            "[InfantryTypes]\n0=FIRST\n1=GI\n\
             [FIRST]\nStrength=100\nPrimary=EOGUN\nSecondary=OGUN\nElitePrimary=EGUN\n{gi}"
        )))
        .unwrap();
        assert_ne!(rules.weapon_handle("GUN"), other.weapon_handle("GUN"));
        let copy = rules.clone().with_fresh_serial();
        for owner in [&rules, &copy] {
            let gi = owner.object("GI").unwrap();
            for set in [&rules, &other, &copy] {
                for (record, name) in [
                    (weapon_for_index(gi, 0, 0), "GUN"),
                    (weapon_for_index(gi, RANK_ELITE_U16, 0), "EGUN"),
                    (occupant_weapon_record(gi, 0), "OGUN"),
                    (occupant_weapon_record(gi, RANK_ELITE_U16), "EOGUN"),
                ] {
                    let record = record.unwrap();
                    assert_eq!(record.weapon_id, Some(name));
                    assert!(
                        std::ptr::eq(record.weapon(set).unwrap(), set.weapon(name).unwrap()),
                        "{name}"
                    );
                }
            }
        }
    }

    #[test]
    fn passive_scan_occupied_building_uses_weapon_identity_without_target_fallback() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[BuildingTypes]\n0=HOUSE\n[InfantryTypes]\n0=GI\n1=ELITEGI\n\
             [HOUSE]\nPrimary=AIR\nCanBeOccupied=yes\nCanOccupyFire=yes\n\
             [GI]\nPrimary=AIR\nElitePrimary=AIR\nOccupyWeapon=GROUND\n\
             [ELITEGI]\nPrimary=GROUND\nOccupyWeapon=GROUND\nEliteOccupyWeapon=AIR\n\
             [WeaponTypes]\n0=GROUND\n1=AIR\n[GROUND]\nProjectile=AG\n[AIR]\nProjectile=AA\n\
             [AG]\nAG=yes\nAA=no\n[AA]\nAG=yes\nAA=yes\n",
        ))
        .unwrap();
        let obj = rules.object("HOUSE").unwrap();

        let bits = |occupant: Option<(&str, u16)>| {
            let mut entities = EntityStore::new();
            let mut building = GameEntity::test_default_of_category(
                1,
                "HOUSE",
                "Americans",
                5,
                5,
                EntityCategory::Structure,
            );
            if let Some((kind, veterancy)) = occupant {
                let mut inside = GameEntity::test_default_of_category(
                    2,
                    kind,
                    "Americans",
                    5,
                    5,
                    EntityCategory::Infantry,
                );
                inside.veterancy.set_rank_for_test(veterancy);
                entities.insert(inside);
                building
                    .passenger_role_mut_for_test()
                    .occupants_mut()
                    .add_for_test(2);
            }
            entities.insert(building);
            let interner = crate::sim::intern::test_interner();
            let building = entities.get(1).unwrap();
            passive_scan_class_bits(&rules, obj, attacker_facts(building, obj), |index| {
                get_weapon(building, obj, index, &entities, &rules, &interner)
            })
        };
        assert_eq!(bits(None), 0xBC);

        for (occupant, veterancy, expected) in [
            ("GI", 0, false),
            ("GI", 200, true),
            ("ELITEGI", 0, false),
            ("ELITEGI", 200, true),
        ] {
            assert_eq!(
                bits(Some((occupant, veterancy))) & 4 != 0,
                expected,
                "{occupant} at {veterancy}"
            );
        }
    }

    #[test]
    fn slot_zero_warhead_flag_reads_the_exact_medium_and_wood_verses_at_the_live_tier() {
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            for medium in ["0%", "0.1%", "0.001"] {
                let rules = RuleSet::from_ini(&IniFile::from_str(&format!(
                    "[InfantryTypes]\n0=DOG\n[DOG]\nPrimary=BITE\nSecondary=SCANNER\nElitePrimary=ELITEBITE\n\
                     [WeaponTypes]\n0=BITE\n1=SCANNER\n2=ELITEBITE\n\
                     [BITE]\nProjectile=AG\nWarhead=SOFT\n[ELITEBITE]\nProjectile=AG\nWarhead=FULL\n\
                     [SCANNER]\nProjectile=AA\nWarhead=FULL\n[AG]\nAA=no\nAG=yes\n[AA]\nAA=yes\nAG=yes\n\
                     [SOFT]\nVerses=100%,100%,100%,100%,{medium},100%,0%,100%,100%,100%,100%\n\
                     [FULL]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
                ))).unwrap();
                let obj = rules.object("DOG").unwrap();
                let mut dog = GameEntity::test_default(1, "DOG", "Americans", 5, 5);
                dog.set_category_for_test(EntityCategory::Infantry);
                let entities = EntityStore::new();
                let interner = crate::sim::intern::test_interner();
                assert_eq!(
                    passive_scan_class_bits(&rules, obj, attacker_facts(&dog, obj), |index| {
                        get_weapon(&dog, obj, index, &entities, &rules, &interner)
                    }),
                    0xBC,
                    "slot 0 AG and slot 1 AA+AG"
                );
                assert_eq!(
                    primary_warhead_spares_medium_and_wood(&rules, obj, 0),
                    !ares_way && medium != "0.001"
                );
                assert!(
                    !primary_warhead_spares_medium_and_wood(&rules, obj, 200),
                    "elite primary is resolved first"
                );
            }
        }
    }

    fn facts(kind: TechnoKind) -> AttackerFacts {
        AttackerFacts {
            kind,
            veterancy: 0,
            current_weapon_number: 0,
            open_transport_weapon: None,
            gattling_stage: 0,
            deploy_fire_active: false,
            is_occupied_building: false,
            drain_target_active: false,
            mission_is_unload: false,
            is_overpowered_building: false,
            aircraft_spawn_collision: false,
            ammo: -1,
        }
    }

    #[test]
    fn turreted_selection_does_not_resolve_the_target() {
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=TURRET\n[TURRET]\nStrength=100\nTurretCount=1\n",
        ))
        .unwrap();
        let obj = rules.object("TURRET").unwrap();
        let mut entity = GameEntity::test_default(1, "TURRET", "Americans", 0, 0);
        entity.set_category_for_test(EntityCategory::Unit);
        let mut attacker = attacker_facts(&entity, obj);
        attacker.current_weapon_number = 1;
        let sim = Simulation::new();
        let interner = crate::sim::intern::test_interner();

        assert_eq!(
            select_weapon_index_against_in_query(
                &rules,
                &entity,
                obj,
                &attacker,
                Some(&TargetKind::Entity(99)),
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                &interner,
                None,
                None,
            ),
            Some(1),
            "the turreted arm needs no target facts"
        );
    }

    fn techno<'a>(obj: &'a ObjectType, kind: TechnoKind) -> TargetFacts<'a> {
        TargetFacts::Techno {
            obj,
            kind,
            flight: TargetFlight::Supplied { high: false },
            on_bridge: false,
            cell_land_type: LandType::Clear.as_index(),
            submerged: false,
            is_ally: false,
            webbable: false,
        }
    }

    fn high_flying<'a>(target: TargetFacts<'a>) -> TargetFacts<'a> {
        match target {
            TargetFacts::Techno {
                obj,
                kind,
                on_bridge,
                cell_land_type,
                submerged,
                is_ally,
                webbable,
                ..
            } => TargetFacts::Techno {
                obj,
                kind,
                flight: TargetFlight::Supplied { high: true },
                on_bridge,
                cell_land_type,
                submerged,
                is_ally,
                webbable,
            },
            cell => cell,
        }
    }

    #[test]
    fn ares_no_ammo_weapon_answers_at_low_ammo() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[VehicleTypes]\n0=LAUNCH\n1=TGT\n[LAUNCH]\nStrength=100\nAmmo=4\n\
             NoAmmoAmount=1\nNoAmmoWeapon=1\nPrimary=W0\nSecondary=W1\n\
             [TGT]\nStrength=100\n[W0]\nDamage=10\nWarhead=WH\nProjectile=P\n\
             [W1]\nDamage=10\nWarhead=WH\nProjectile=P\n[P]\nAG=yes\n[WH]\nVerses=100%\n",
        ))
        .unwrap();
        let launcher = rules.object("LAUNCH").unwrap();
        let target = techno(rules.object("TGT").unwrap(), TechnoKind::Unit);
        let select = |ammo| {
            let mut attacker = facts(TechnoKind::Unit);
            attacker.ammo = ammo;
            what_weapon_should_i_use(&rules, launcher, &attacker, Some(&target), |index| {
                rules.weapon(weapon_for_index(launcher, 0, index)?.weapon_id?)
            })
        };
        assert_eq!((select(2), select(1), select(0)), (0, 1, 1));
    }

    #[test]
    fn a_cargo_rider_has_no_controlled_transport_house() {
        use crate::sim::capture_manager::MindControlLink;
        use crate::sim::passenger::PassengerRole;
        let ini = IniFile::from_str(
            "[VehicleTypes]\n0=CARRIER\n[InfantryTypes]\n0=RIDER\n\
             [BuildingTypes]\n[AircraftTypes]\n\
             [CARRIER]\nStrength=200\nPassengers=1\nOpenTopped=yes\n\
             [RIDER]\nStrength=100\n",
        );
        let rules = RuleSet::from_ini(&ini).unwrap();
        assert!(rules.object("CARRIER").unwrap().open_topped);
        let mut sim = Simulation::with_seed(0x3838);
        sim.substrate
            .entities
            .insert(GameEntity::test_default(1, "CARRIER", "Americans", 10, 10));
        sim.substrate
            .entities
            .insert(GameEntity::test_default_of_category(
                2,
                "RIDER",
                "Americans",
                11,
                10,
                EntityCategory::Infantry,
            ));
        sim.substrate
            .entities
            .insert(GameEntity::test_default_of_category(
                3,
                "RIDER",
                "Soviet",
                12,
                10,
                EntityCategory::Infantry,
            ));

        *sim.interner = crate::sim::intern::test_interner();
        sim.substrate
            .entities
            .get_mut(1)
            .unwrap()
            .seldom
            .mind_control = MindControlLink::controlled_by_for_test(3);
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::inside_for_test(1, false));
        let rider = sim.substrate.entities.get(2).unwrap();
        assert_eq!(
            controlled_transport_house(&sim.substrate.entities, &rules, &sim.interner, rider),
            None,
            "a garrison occupant or cargo rider stores no Transporter"
        );
        sim.substrate
            .entities
            .get_mut(2)
            .unwrap()
            .set_passenger_role_for_test(PassengerRole::boarded_for_test(1, true));
        let expected = sim.substrate.entities.get(3).unwrap().owner();
        let rider = sim.substrate.entities.get(2).unwrap();
        assert_eq!(
            controlled_transport_house(&sim.substrate.entities, &rules, &sim.interner, rider),
            Some(expected),
            "a transport-arm rider reaches its OpenTopped carrier's controller"
        );
    }

    fn infantry_muzzle(
        rules: &RuleSet,
        unit: &str,
        slot: i32,
        prone: bool,
        elite: bool,
    ) -> [i32; 3] {
        let world = Simulation::new();
        let mut entity = GameEntity::test_default_of_category(
            1,
            unit,
            "Americans",
            5,
            5,
            EntityCategory::Infantry,
        );
        entity
            .infantry
            .as_mut()
            .unwrap()
            .set_is_prone_for_test(prone);
        if elite {
            entity.veterancy.set_rank_for_test(RANK_ELITE_U16);
        }
        get_weapon_record(
            &entity,
            rules.object(unit).unwrap(),
            slot,
            &world.substrate.entities,
            rules,
            &world.interner,
        )
        .unwrap()
        .flh
        .into()
    }

    #[test]
    fn kratos_crawling_flh_replaces_the_fire_flh_only_while_prone() {
        let roster = IniFile::from_str(
            "[InfantryTypes]\n0=GI\n1=HERO\n[GI]\nPrimary=GUN\n[HERO]\nPrimary=GUN\nFearless=yes",
        );
        let stock = RuleSet::from_ini_with_fixed_art_for_test(
            &roster,
            &IniFile::from_str("[GI]\nPrimaryFireFLH=80,0,105"),
        )
        .unwrap();
        assert!(!stock.kratos());
        assert_eq!(infantry_muzzle(&stock, "GI", 0, true, false), [80, 0, 105]);

        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &roster,
            &IniFile::from_str(
                "[GI]\nPrimaryFireFLH=80,0,105\nSecondaryCrawlingFLH=7,8,9\n\
                [HERO]\nPrimaryFireFLH=60,0,101\nPrimaryCrawlingFLH=1,2,3",
            ),
        )
        .unwrap();
        assert!(rules.kratos());
        assert_eq!(infantry_muzzle(&rules, "GI", 0, false, false), [80, 0, 105]);
        assert_eq!(infantry_muzzle(&rules, "GI", 0, true, false), [80, 0, 20]);
        assert_eq!(
            infantry_muzzle(&rules, "HERO", 0, true, false),
            [60, 0, 101]
        );
    }

    #[test]
    fn kratos_elite_muzzles_follow_rank_with_normal_weapons() {
        let rules = RuleSet::from_ini_with_fixed_art_for_test(
            &IniFile::from_str("[InfantryTypes]\n0=GI\n[GI]\nPrimary=GUN\nSecondary=GUN"),
            &IniFile::from_str(
                "[GI]\nPrimaryFireFLH=20,0,80\nElitePrimaryFireFLH=90,0,99\n\
                ElitePrimaryCrawlingFLH=1Eh,4\nSecondaryCrawlingFLH=4,5,6\n\
                EliteSecondaryFireFLH=8,9,72\nEliteSecondaryCrawlingFLH=77,88,99",
            ),
        )
        .unwrap();
        assert!(rules.kratos());
        let gi = rules.object("GI").unwrap();
        assert_eq!(gi.elite_weapon_at(0), None);
        assert_eq!(gi.elite_weapon_at(1), None);
        assert_eq!(infantry_muzzle(&rules, "GI", 0, false, true), [90, 0, 99]);

        assert_eq!(infantry_muzzle(&rules, "GI", 0, true, true), [30, 4, 0]);
        assert_eq!(infantry_muzzle(&rules, "GI", 1, true, false), [4, 5, 6]);

        assert_eq!(infantry_muzzle(&rules, "GI", 1, true, true), [8, 9, 72]);
    }

}
