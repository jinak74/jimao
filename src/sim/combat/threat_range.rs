use crate::rules::object_type::ObjectType;
use crate::sim::game_entity::GameEntity;
use crate::sim::intern::StringInterner;
use crate::sim::mission::MissionType;

const AREA_GUARD_RANGE_MULTIPLIER: i32 = 2;

const HEALER_GUARD_RADIUS: i32 = 0x200;

const AREA_GUARD_MAX_SCAN_CELLS: i32 = 16;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ScanMission {

    Guard,

    AreaGuard,

    Hunt,

    Quarry {
        mask: u32,
        only_target_house_enemy: bool,
    },
}

impl ScanMission {

    pub(crate) const fn literal_mask(self) -> u32 {
        match self {
            Self::Guard => 1,
            Self::AreaGuard => 2,
            Self::Hunt => 0,
            Self::Quarry { mask, .. } => mask,
        }
    }

    pub(crate) const fn only_target_house_enemy(self) -> bool {
        matches!(
            self,
            Self::Quarry {
                only_target_house_enemy: true,
                ..
            }
        )
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ScanRange {

    CanFireAt,

    Hard(i32),

    NoCutoff,
}

pub(crate) fn scan_mission_for(entity: &GameEntity) -> ScanMission {
    if entity.mission.current().known() == Some(MissionType::AreaGuard) {
        ScanMission::AreaGuard
    } else {
        ScanMission::Guard
    }
}

pub(crate) fn object_threat_range(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> i32 {
    let Some(actor) = entities.get(id) else {
        return 0;
    };
    let Some(object) = interner.object_type(actor.type_ref(), rules) else {
        return 0;
    };
    let ranges = if object.guard_range.is_none_or(|range| range.to_bits() == 0) {
        std::array::from_fn(|index| {
            super::combat_weapon::weapon_range(
                actor,
                object,
                index as i32,
                entities,
                rules,
                interner,
            )
        })
    } else {
        [0, 0]
    };
    threat_range_leptons(object, 1, ranges)
}

pub(crate) fn scan_range(
    obj: &ObjectType,
    mask: u32,
    weapon_ranges: [i32; 2],
    healer: bool,
    current_mission: Option<MissionType>,
) -> ScanRange {
    if healer && current_mission == Some(MissionType::Guard) && mask & 3 != 0 {
        return ScanRange::Hard(HEALER_GUARD_RADIUS);
    }
    match mask & 3 {
        1 | 3 => range_from_leptons(threat_range_leptons(obj, 0, weapon_ranges)),

        0 => ScanRange::NoCutoff,
        2 => range_from_leptons(threat_range_leptons(
            obj,
            if current_mission == Some(MissionType::Patrol) {
                2
            } else {
                1
            },
            weapon_ranges,
        )),
        _ => unreachable!("two mask bits"),
    }
}

fn range_from_leptons(leptons: i32) -> ScanRange {
    if leptons == 0 {
        ScanRange::CanFireAt
    } else {
        ScanRange::Hard(leptons)
    }
}

pub(crate) fn threat_range_leptons(obj: &ObjectType, mode: i32, weapon_ranges: [i32; 2]) -> i32 {
    if mode == -1 {
        return -1;
    }
    let guard = obj.guard_range.map_or(0, |range| range.to_bits() >> 8);
    if mode == 0 {
        return if obj.category == crate::rules::object_type::ObjectCategory::Infantry
            && obj.engineer
        {
            0
        } else {
            guard
        };
    }
    let base = if guard != 0 {
        guard
    } else {
        weapon_ranges[0].max(weapon_ranges[1])
    };
    let doubled = base.wrapping_mul(AREA_GUARD_RANGE_MULTIPLIER);
    doubled.clamp(
        if mode == 2 { 0x700 } else { 0 },
        AREA_GUARD_MAX_SCAN_CELLS * 256,
    )
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;

    fn test_rules() -> RuleSet {
        let ini_str: &str = "\
[VehicleTypes]\n0=NOGUARD\n1=WITHGUARD\n2=ONLYPRIMARY\n\n\
[NOGUARD]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\n\
[WITHGUARD]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\nSecondary=LongGun\n\
GuardRange=9\n\n\
[ONLYPRIMARY]\nStrength=100\nArmor=heavy\nSpeed=6\nPrimary=ShortGun\n\n\
[ShortGun]\nDamage=50\nROF=20\nRange=4\nWarhead=AP\n\n\
[LongGun]\nDamage=50\nROF=20\nRange=6\nWarhead=AP\n\n\
[AP]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n";
        RuleSet::from_ini(&IniFile::from_str(ini_str))
            .expect("threat-range test rules should parse")
    }

    fn obj<'a>(rules: &'a RuleSet, id: &str) -> &'a ObjectType {
        rules.object(id).expect("test type present")
    }

    fn type_weapon_ranges(rules: &RuleSet, obj: &ObjectType, veterancy: u16) -> [i32; 2] {
        let mut actor = crate::sim::game_entity::GameEntity::test_default(1, &obj.id, "Test", 0, 0);
        actor.veterancy.set_rank_for_test(veterancy);
        let entities = crate::sim::entity_store::EntityStore::new();
        let interner = crate::sim::intern::test_interner();
        std::array::from_fn(|index| {
            super::super::combat_weapon::weapon_range(
                &actor,
                obj,
                index as i32,
                &entities,
                rules,
                &interner,
            )
        })
    }

    #[test]
    fn guard_without_guard_range_defers_to_can_fire_at() {

        let rules = test_rules();
        assert_eq!(
            scan_range(
                obj(&rules, "NOGUARD"),
                ScanMission::Guard.literal_mask(),
                type_weapon_ranges(&rules, obj(&rules, "NOGUARD"), 0),
                false,
                Some(MissionType::Guard),
            ),
            ScanRange::CanFireAt
        );
    }

    #[test]
    fn guard_and_area_guard_do_not_share_a_filter() {
        let rules = test_rules();
        for type_id in ["NOGUARD", "WITHGUARD", "ONLYPRIMARY"] {
            let guard = scan_range(
                obj(&rules, type_id),
                ScanMission::Guard.literal_mask(),
                type_weapon_ranges(&rules, obj(&rules, type_id), 0),
                false,
                Some(MissionType::Guard),
            );
            let area = scan_range(
                obj(&rules, type_id),
                ScanMission::AreaGuard.literal_mask(),
                type_weapon_ranges(&rules, obj(&rules, type_id), 0),
                false,
                Some(MissionType::AreaGuard),
            );
            assert_ne!(
                guard, area,
                "{type_id}: Guard (mask 1) and Area Guard (mask 2) select different formulas"
            );
            assert!(
                matches!(area, ScanRange::Hard(_)),
                "{type_id}: Area Guard is always a hard cutoff"
            );
        }

        assert_eq!(
            scan_range(
                obj(&rules, "WITHGUARD"),
                ScanMission::Guard.literal_mask(),
                type_weapon_ranges(&rules, obj(&rules, "WITHGUARD"), 0),
                false,
                Some(MissionType::Guard),
            ),
            ScanRange::Hard(9 * 256)
        );
    }

    #[test]
    fn area_guard_prefers_guard_range_over_the_weapon_and_clamps_the_double() {

        let rules = test_rules();
        let clamped = scan_range(
            obj(&rules, "WITHGUARD"),
            ScanMission::AreaGuard.literal_mask(),
            type_weapon_ranges(&rules, obj(&rules, "WITHGUARD"), 0),
            false,
            Some(MissionType::AreaGuard),
        );
        let ScanRange::Hard(leptons) = clamped else {
            panic!("Area Guard always produces a hard cutoff");
        };
        assert!(leptons > 12 * 256, "GuardRange must win: {leptons}");
        assert_eq!(clamped, ScanRange::Hard(16 * 256));
    }

}
