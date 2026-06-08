use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::util::direction_tables::facing16_from_delta;
use crate::util::fixed_math::SimFixed;

pub fn facing_toward_lepton(
    from_rx: u16,
    from_ry: u16,
    from_sub_x: SimFixed,
    from_sub_y: SimFixed,
    to_rx: u16,
    to_ry: u16,
    to_sub_x: SimFixed,
    to_sub_y: SimFixed,
) -> u16 {
    let from_lep_x: i32 = from_rx as i32 * 256 + from_sub_x.to_num::<i32>();
    let from_lep_y: i32 = from_ry as i32 * 256 + from_sub_y.to_num::<i32>();
    let to_lep_x: i32 = to_rx as i32 * 256 + to_sub_x.to_num::<i32>();
    let to_lep_y: i32 = to_ry as i32 * 256 + to_sub_y.to_num::<i32>();
    let dx: i32 = to_lep_x - from_lep_x;
    let dy: i32 = to_lep_y - from_lep_y;
    facing16_from_delta(dx, dy)
}

#[cfg(any(test, feature = "test-support"))]
pub fn body_facing_to_turret(body: u8) -> u16 {
    (body as u16) << 8
}

pub fn facing_toward_target(
    entity: &GameEntity,
    target: &crate::sim::combat::TargetKind,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<u16> {
    let (trx, try_, tsx, tsy) =
        crate::sim::combat::resolve_target_coords(target, entities, terrain_objects, terrain)?;
    Some(facing_toward_lepton(
        entity.position.rx(),
        entity.position.ry(),
        entity.position.sub_x(),
        entity.position.sub_y(),
        trx,
        try_,
        tsx,
        tsy,
    ))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub(crate) struct FacingUpdate {

    pub turret_destination: Option<u16>,

    pub turret_spins: bool,

    pub hull_destination: Option<u16>,

    pub turret_destination_is_idle_return: bool,
}

pub(crate) fn facing_update(
    entity: &GameEntity,
    entity_store: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
    binary_frame: u32,
) -> FacingUpdate {
    let entities = entity_store;
    let mut out = FacingUpdate {
        turret_destination: None,
        turret_spins: false,
        hull_destination: None,
        turret_destination_is_idle_return: false,
    };
    let obj = interner.object_type(entity.type_ref(), rules);
    let has_turret = entity.barrel_facing.is_some();

    let target_facing: Option<u16> = if entity.turret_rotation_latch.is_set() {
        None
    } else {
        entity.attack_target.target().and_then(|attack| {
            facing_toward_target(entity, &attack, entity_store, terrain_objects, terrain)
        })
    };
    if let Some(tgt) = target_facing {
        if has_turret {
            if !current_weapon_is_omni_fire(entity, entities, rules, interner) {
                out.turret_destination = Some(tgt);
            }
        } else if obj
            .is_some_and(|o| o.speed_type == crate::rules::locomotor_type::SpeedType::Track)

            && entity.navigation.nav_com().is_none()
            && super::motion_query::is_moving(entity) != Some(true)
            && entity.body_facing_current(binary_frame) == tgt
        {
            out.hull_destination = Some(tgt);
        }
    }

    let frozen = rules.kratos() && obj.is_some_and(|object| object.kratos_freeze().frozen());
    if has_turret && obj.is_some_and(|object| object.turret_spins) && !frozen {
        out.turret_spins = true;
        return out;
    }

    if has_turret {
        let barrel = entity.barrel_facing.as_ref().expect("has_turret");

        let committed_to_an_arc = barrel.is_rotating(binary_frame);
        if !committed_to_an_arc && entity.attack_target.target().is_none() {
            let dwell =
                i64::from(rules.general.guard_area_targeting_delay) + NATIVE_IDLE_TURRET_DWELL_BIAS;
            let dwell_elapsed = i64::from(binary_frame) - entity.last_fire_frame.frame() >= dwell;

            let bunkered = entity.bunker.link().installed_in().is_some();
            let deployed_simple_deployer =
                obj.is_some_and(|obj| obj.is_simple_deployer) && entity.is_fully_deployed();

            let lifted_with_destination =
                entity.lift.swap_active() && entity.navigation.nav_com().is_some();
            if dwell_elapsed && !bunkered && !deployed_simple_deployer && !lifted_with_destination {
                out.turret_destination = Some(
                    match nav_destination_facing(entity, entity_store, terrain_objects, terrain) {
                        Some(nav) => nav,
                        None => entity.body_facing_current(binary_frame),
                    },
                );

                out.turret_destination_is_idle_return = true;
            }
        }
    }

    out
}

pub(crate) fn turret_spin_destination(current: u16) -> u16 {
    u16::from(crate::util::direction_tables::round_facing16_to_8(current))
        .wrapping_add(8)
        .wrapping_shl(8)
}

const NATIVE_IDLE_TURRET_DWELL_BIAS: i64 = 5;

fn nav_destination_facing(
    entity: &GameEntity,
    entities: &EntityStore,
    terrain_objects: &TerrainObjectStore,
    terrain: Option<&ResolvedTerrainGrid>,
) -> Option<u16> {
    let nav_com = entity.navigation.nav_com()?;
    facing_toward_target(entity, &nav_com.into(), entities, terrain_objects, terrain)
}

pub(crate) fn current_weapon_is_omni_fire(
    entity: &GameEntity,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &crate::sim::intern::StringInterner,
) -> bool {
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return false;
    };
    crate::sim::combat::combat_weapon::current_weapon(entity, obj, entities, rules, interner)
        .is_some_and(|weapon| weapon.omni_fire)
}

#[cfg(all(test, tests_sim_movement))]
mod tests {
    use super::*;

    #[test]
    fn gunner_selection_controls_omni_fire_before_the_first_shot_and_after_reset() {
        use crate::rules::ini_parser::IniFile;
        use crate::sim::combat::TargetKind;
        for ares_way in [false, true] {
            let _ares = crate::rules::ares_switch::read_ares_way(ares_way);
            let rules = RuleSet::from_ini(&IniFile::from_str(
                "[VehicleTypes]\n0=FV\n[InfantryTypes]\n[AircraftTypes]\n[BuildingTypes]\n\
             [FV]\nTurret=yes\nTurretCount=4\nGunner=yes\nWeaponCount=3\n\
             NormalTurretWeapon=0\nMachineGunTurretWeapon=2\n\
             Weapon1=Direct\nWeapon2=Direct\nWeapon3=Omni\n\
             [Direct]\nDamage=10\nROF=20\nRange=6\nWarhead=WH\n\
             [Omni]\nDamage=10\nROF=20\nRange=6\nWarhead=WH\nOmniFire=yes\n\
             [WH]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
            ))
            .unwrap();
            let object = rules.object("FV").unwrap();
            let mut entity = GameEntity::test_default(1, "FV", "Americans", 5, 5);
            entity.barrel_facing = Some(crate::sim::movement::FacingClass::new(0, 5));
            entity
                .attack_target
                .set_for_test(Some(TargetKind::Cell(10, 5)));
            let mut sim = crate::sim::world::Simulation::new();
            *sim.interner = crate::sim::intern::test_interner();
            for (mode, turns) in [(0, true), (2, false), (0, true)] {
                entity.set_gunner_weapon(mode, object, ares_way);
                assert_eq!(
                    facing_update(
                        &entity,
                        &sim.substrate.entities,
                        &sim.terrain_objects,
                        sim.resolved_terrain.as_ref(),
                        &rules,
                        &sim.interner,
                        100
                    )
                    .turret_destination
                    .is_some(),
                    turns,
                    "selected mode {mode} must govern facing without a previous shot",
                );
            }
        }
    }

    #[test]
    fn test_facing_toward_lepton_cardinal() {
        use crate::util::fixed_math::SimFixed;
        let center = SimFixed::from_num(128);

        let f = facing_toward_lepton(10, 10, center, center, 15, 10, center, center);
        assert!((f as i32 - 16384).abs() < 2, "east facing={f}");

        let f = facing_toward_lepton(10, 10, center, center, 10, 15, center, center);
        assert!((f as i32 - 32768).abs() < 2, "south facing={f}");
    }

    #[test]
    fn test_facing_toward_lepton_subcell_precision() {
        use crate::util::fixed_math::SimFixed;

        let f = facing_toward_lepton(
            10,
            10,
            SimFixed::from_num(50),
            SimFixed::from_num(128),
            10,
            10,
            SimFixed::from_num(200),
            SimFixed::from_num(128),
        );
        assert!((f as i32 - 16384).abs() < 2, "sub-cell east facing={f}");
    }
}
