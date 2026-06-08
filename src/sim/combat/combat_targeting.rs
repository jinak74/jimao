use super::TargetKind;
use super::combat_weapon::{
    attacker_facts, is_ally_by_object, techno_target_facts, what_weapon_should_i_use,
};
use super::threat_range::{self, ScanMission};
use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectType;
use crate::rules::ruleset::RuleSet;
use crate::sim::capture_manager::capture_manager_is_full;
use crate::sim::entity_store::EntityStore;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::{InternedId, StringInterner};
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::team_script_vm::TeamScriptVm;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::vision::FogState;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::wave::ActiveWaveLinks;
use crate::util::fixed_math::SimFixed;
use crate::util::native_x87::{
    MaskedX87Chop53 as X87Chop53, MaskedX87Ordering as X87Ordering, MaskedX87Value,
};

#[derive(Clone, Copy)]
pub(crate) struct GarrisonSnapshot {

    pub fire_index: i32,

    pub occupant_count: i32,
}

#[derive(Clone, Copy)]
pub(crate) struct AttackerSnapshot {
    pub stable_id: u64,
    pub owner: InternedId,
    pub category: EntityCategory,

    pub target: TargetKind,
    pub pos_rx: u16,
    pub pos_ry: u16,
    pub pos_z: u8,
    pub pos_exact_z_leptons: Option<i32>,
    pub sub_x: SimFixed,
    pub sub_y: SimFixed,
    pub type_id: InternedId,
    pub veterancy: u16,
    pub barrel_facing: Option<crate::sim::movement::FacingClass>,

    pub hull_facing: crate::sim::movement::FacingClass,

    pub garrison: Option<GarrisonSnapshot>,

    pub scan_mission: ScanMission,

    pub building_shot: Option<super::BuildingShot>,
}

pub(crate) fn greatest_threat_for_entity(
    entities: &EntityStore,
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    rules: &RuleSet,
    interner: &StringInterner,
    attacker_id: u64,
    fog: Option<&FogState>,
    terrain: Option<&ResolvedTerrainGrid>,
    require_playfield_membership: bool,
    mask: ScanMission,
    zone_grid: Option<&crate::sim::pathfinding::zone_map::ZoneGrid>,
    los: super::line_of_fire::LineOfFireInputs<'_>,
    fire_world: Option<super::greatest_threat::ScanWorld<'_>>,
    scan_coord: Option<[i32; 3]>,
) -> super::greatest_threat::ThreatScanOutcome {
    let Some(entity) = entities.get(attacker_id) else {
        return super::greatest_threat::ThreatScanOutcome::default();
    };
    let Some(obj) = interner.object_type(entity.type_ref(), rules) else {
        return super::greatest_threat::ThreatScanOutcome::default();
    };

    let snapshot = AttackerSnapshot {
        scan_mission: mask,
        ..build_attacker_snapshot(entity, TargetKind::Entity(0), None)
    };
    super::greatest_threat::greatest_threat(
        entities,
        occupancy,
        rules,
        interner,
        &snapshot,
        obj,
        fog,
        terrain,
        require_playfield_membership,
        zone_grid,
        los,
        fire_world,
        scan_coord,
    )
}

pub(crate) fn calculate_ai_threat_score(
    entities: &EntityStore,
    scorer_id: u64,
    candidate_id: u64,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
    alliances: Option<&HouseAlliances>,
    scorer_enemy_house: Option<crate::sim::intern::InternedId>,
    frame: i32,
) -> Option<MaskedX87Value> {
    let scorer = entities.get(scorer_id)?;
    let scorer_type = interner.object_type(scorer.type_ref(), rules)?;
    let coefficients = super::greatest_threat::ThreatCoefficients::resolve(
        rules,
        scorer_type,
        super::greatest_threat::HOUSE_SELECTS_OWN_COEFFICIENTS,
    );
    super::greatest_threat::calculate_threat_score(
        entities,
        scorer_id,
        candidate_id,
        rules,
        interner,
        terrain,
        alliances,
        coefficients,
        super::greatest_threat::ThreatReference::NullCoord,
        scorer_enemy_house,
        frame,
    )
}

pub(crate) fn retaliation_weapon_index(
    entities: &EntityStore,
    interner: &StringInterner,
    alliances: &HouseAlliances,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    victim: &GameEntity,
    victim_type: &ObjectType,
    source: &GameEntity,
    source_type: &ObjectType,
) -> i32 {
    let allied = is_ally_by_object(Some(alliances), interner, victim.owner(), source.owner());
    let source_as_target = techno_target_facts(
        source,
        source_type,
        terrain,
        allied,
        binary_frame as i32,
        rules,
        interner,
    );
    what_weapon_should_i_use(
        rules,
        victim_type,
        &attacker_facts(victim, victim_type),
        Some(&source_as_target),
        |index| {
            super::combat_weapon::get_weapon(victim, victim_type, index, entities, rules, interner)
        },
    )
}

pub(crate) fn should_retaliate(
    occupancy: &crate::sim::occupancy::OccupancyGrid,
    entity_store: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    string_interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    fog: &FogState,
    alliances: &HouseAlliances,
    active_wave_links: &ActiveWaveLinks,
    teams: &TeamScriptVm,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    power_states: &PowerStates,
    rules: &RuleSet,
    victim_id: u64,
    source_id: u64,
) -> bool {
    use crate::rules::object_type::Ability;
    let entities = entity_store;
    let interner = string_interner;
    let (Some(victim), Some(source)) = (entities.get(victim_id), entities.get(source_id)) else {
        return false;
    };

    if !victim.is_alive()
        || victim.death.is_dying()
        || !victim.lifecycle.object_alive()
        || victim.lifecycle.in_limbo()
    {
        return false;
    }
    let (Some(victim_type), Some(source_type)) = (
        interner.object_type(victim.type_ref(), rules),
        interner.object_type(source.type_ref(), rules),
    ) else {
        return false;
    };
    let house = houses.get(&victim.owner());
    let human = house.is_some_and(|house| house.is_controlled_by_human(session.rule_policy()));

    if rules.ares() && victim.driver_killed() {
        return false;
    }
    if !victim_type.can_retaliate
        || victim.seldom.slave.owner().is_some()
        || victim.slave_manager().is_some()
    {
        return false;
    }

    if victim.drain.target().is_some() && !house.is_some_and(|house| house.is_human()) {
        return false;
    }

    if capture_manager_is_full(entities, interner, victim.stable_id(), rules)
        || victim.spawn_manager().is_some()
        || ((human || rules.npatch_fixes()) && victim.attack_target.target().is_some())
        || crate::sim::mission::control::current_control(rules, &victim.mission)
            .is_some_and(|entry| !entry.retaliate)
    {
        return false;
    }

    let allied = is_ally_by_object(Some(alliances), interner, victim.owner(), source.owner());
    if allied || source.is_disguised_to(victim.owner(), Some(fog), Some(alliances), interner) {
        return false;
    }

    let mut subject = super::fire_error_world::FireSubject {
        occupancy,
        entities: entity_store,
        voxel_anims,
        interner: string_interner,
        terrain_objects,
        session,
        alliances,
        active_wave_links,
        houses,
        terrain,
        overlays,
        power_states,
        rules,
        fog: Some(fog.fire_view(alliances)),
        firer: victim,
        obj: victim_type,
        target: Some(TargetKind::Entity(source_id)),
        weapon_index: 0,
    };

    if subject.weapon_damage_value() <= 0
        || !super::combat_weapon::is_armed(victim, victim_type, entity_store, rules, interner)
    {
        return false;
    }

    subject.weapon_index = retaliation_weapon_index(
        entity_store,
        string_interner,
        alliances,
        terrain,
        session.binary_frame(),
        rules,
        victim,
        victim_type,
        source,
        source_type,
    );
    if matches!(
        subject.fire_error(false),
        super::fire_error::FireError::Illegal | super::fire_error::FireError::Cant
    ) {
        return false;
    }
    if human {

        if source.category() == EntityCategory::Structure
            && ((victim.category() == EntityCategory::Infantry && victim_type.c4)
                || super::veterancy::has_weapon_ability(
                    victim.veterancy.rank_kind(),
                    victim_type,
                    Ability::C4,
                ))
        {
            return false;
        }

        if victim.category() == EntityCategory::Unit
            && victim_type
                .deploys_into
                .as_deref()
                .and_then(|building| rules.object(building))
                .is_some_and(|building| building.artillary)
        {
            return false;
        }

        const GUARD: i32 = 5;
        const AREA_GUARD: i32 = 0x0B;
        const PATROL: i32 = 0x19;
        if !rules.general.player_return_fire
            && victim.category() != EntityCategory::Structure
            && !matches!(victim.mission.current().raw(), GUARD | AREA_GUARD | PATROL)
        {
            return false;
        }
    }

    if victim.category() != EntityCategory::Structure
        && teams
            .member_team_type(victim_id)
            .is_some_and(|team_type| team_type.suicide)
    {
        return false;
    }

    let victim_enemy = houses
        .get(&victim.owner())
        .and_then(|house| house.enemy_house());
    if !human
        && let Some(TargetKind::Entity(current_id)) = victim.attack_target.target()
        && let (Some(current_score), Some(source_score)) = (
            calculate_ai_threat_score(
                entities,
                victim_id,
                current_id,
                rules,
                interner,
                terrain,
                Some(alliances),
                victim_enemy,
                session.binary_frame() as i32,
            ),
            calculate_ai_threat_score(
                entities,
                victim_id,
                source_id,
                rules,
                interner,
                terrain,
                Some(alliances),
                victim_enemy,
                session.binary_frame() as i32,
            ),
        )
        && retaliation_score_refuses(current_score, source_score)
    {
        return false;
    }

    if victim.parasite.eater() == Some(source_id) {
        return false;
    }

    subject
        .weapon_at(subject.weapon_index)
        .and_then(|weapon| rules.weapon_warhead(weapon))
        .is_none_or(|warhead| {

            warhead.interaction(source_type.armor_id()).can_retaliate()
        })
}

pub(super) fn retaliation_score_refuses(current: MaskedX87Value, attacker: MaskedX87Value) -> bool {
    let current = X87Chop53::load_f64(X87Chop53::store_f64_masked_chop(current));
    matches!(
        X87Chop53::compare(attacker, current),
        X87Ordering::Less | X87Ordering::Unordered
    )
}

pub(crate) fn build_attacker_snapshot(
    entity: &GameEntity,
    target: TargetKind,
    garrison: Option<GarrisonSnapshot>,
) -> AttackerSnapshot {
    AttackerSnapshot {
        stable_id: entity.stable_id(),
        owner: entity.owner(),
        category: entity.category(),
        target,
        pos_rx: entity.position.rx(),
        pos_ry: entity.position.ry(),
        pos_z: entity.position.z(),
        pos_exact_z_leptons: entity.position.exact_z_leptons(),
        sub_x: entity.position.sub_x(),
        sub_y: entity.position.sub_y(),
        type_id: entity.type_ref(),
        veterancy: entity.veterancy.rank(),
        barrel_facing: entity.barrel_facing,
        hull_facing: entity.body_facing,
        garrison,
        scan_mission: threat_range::scan_mission_for(entity),
        building_shot: None,
    }
}
