use super::*;
use crate::sim::voxel_anim::VoxelTypeDamage;
use crate::sim::world::write_voxel_type_damage;

pub(super) fn infantry_prone_raw_damage(
    target: &GameEntity,
    warhead: &WarheadType,
    damage: i32,
    ignore_defenses: bool,
) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    if target.category() != EntityCategory::Infantry
        || !infantry::is_prone_for_damage(target)
        || damage <= 0
        || ignore_defenses
    {
        return damage;
    }
    let multiplier = X87::load_f64(NativeF64Bits::from_bits(warhead.prone_damage_f64.to_bits()));
    X87::ftol_i32_low_masked(X87::mul(X87::load_i32(damage), multiplier)).max(1)
}

fn infantry_deployed_raw_damage(
    target: &GameEntity,
    warhead: &WarheadType,
    damage: i32,
    flags: ReceiverCallFlags,
    ares: bool,
) -> Option<i32> {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    if !ares {
        return None;
    }
    let combat = warhead.ares_combat()?;
    if target.category() != EntityCategory::Infantry
        || flags.ignore_defenses
        || !target.is_deployed()
    {
        return None;
    }
    Some(X87::ftol_i32_low_masked(X87::mul(
        X87::load_i32(damage),
        X87::load_f64(combat.deployed_damage()),
    )))
}

fn infantry_spared_mutation(
    target: &GameEntity,
    warhead: &WarheadType,
    terrain: Option<&ResolvedTerrainGrid>,
) -> bool {
    const MUTATE_INF_DEATH: i32 = 9;
    target.category() == EntityCategory::Infantry
        && warhead.inf_death == MUTATE_INF_DEATH
        && crate::sim::movement::air_movement::current_fly_height(target, terrain) > 0
}

pub(super) fn relative_damage_kind(
    target: &GameEntity,
    target_type: Option<&crate::rules::object_type::ObjectType>,
) -> Option<crate::rules::ares_warhead::RelativeDamageKind> {
    use crate::rules::ares_warhead::RelativeDamageKind as Kind;
    Some(match target.category() {
        EntityCategory::Unit => match target_type {
            Some(object) if object.considered_aircraft => Kind::Aircraft,
            Some(object) if object.organic => Kind::Infantry,
            _ => Kind::Vehicles,
        },
        EntityCategory::Structure => Kind::Buildings,
        EntityCategory::Aircraft => Kind::Aircraft,
        EntityCategory::Infantry => Kind::Infantry,
    })
}

pub(crate) const RAD_NO_ATTACKER: u64 = 0;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct ReceiverCallFlags {
    pub(crate) ignore_defenses: bool,
    pub(crate) arg6: bool,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DamageWriteback {
    VoxelType(crate::rules::voxel_anim_type::VoxelAnimTypeId),
}

pub(super) enum ReceiverDamage {
    Local(i32),
    Field(DamageWriteback),
}

impl ReceiverDamage {
    pub(super) fn new(raw: i32, field: Option<DamageWriteback>) -> Self {
        match field {
            Some(field) => Self::Field(field),
            None => Self::Local(raw),
        }
    }

    pub(super) fn read(&self, voxel_type_damage: &VoxelTypeDamage, rules: &RuleSet) -> i32 {
        match self {
            Self::Local(value) => *value,
            Self::Field(DamageWriteback::VoxelType(id)) => {
                crate::sim::world::voxel_type_damage(voxel_type_damage, *id, rules)
            }
        }
    }

    pub(super) fn write(
        &mut self,
        voxel_type_damage: &mut VoxelTypeDamage,
        rules: &RuleSet,
        value: i32,
    ) {
        match self {
            Self::Local(local) => *local = value,
            Self::Field(DamageWriteback::VoxelType(id)) => {
                write_voxel_type_damage(&mut *voxel_type_damage, *id, value, rules)
            }
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntityDamageEvent {
    pub(crate) target_id: u64,
    pub(crate) damage: i32,
    pub(crate) attacker_id: u64,

    pub(crate) source_house: Option<InternedId>,
    pub(crate) warhead_ref: InternedId,
    pub(crate) distance_leptons: i32,
    pub(crate) receiver_flags: ReceiverCallFlags,

    pub(crate) near_center_ic_isolation_eligible: bool,

    pub(crate) adjacent_ground_cell_record: bool,
    pub(crate) damage_writeback: Option<DamageWriteback>,
}

impl EntityDamageEvent {
    pub(crate) fn with_damage_writeback(mut self, writeback: Option<DamageWriteback>) -> Self {
        self.damage_writeback = writeback;
        self
    }

    pub(crate) fn area(
        target_id: u64,
        raw_damage: i32,
        distance_leptons: i32,
        attacker_id: u64,
        source_house: Option<InternedId>,
        warhead_ref: InternedId,
    ) -> Self {
        Self {
            target_id,
            damage: raw_damage,
            attacker_id,
            source_house,
            warhead_ref,
            distance_leptons,
            receiver_flags: ReceiverCallFlags {
                ignore_defenses: false,
                arg6: false,
            },
            near_center_ic_isolation_eligible: false,
            adjacent_ground_cell_record: false,
            damage_writeback: None,
        }
    }

    pub(crate) fn direct_receiver(
        target_id: u64,
        raw_damage: i32,
        distance_leptons: i32,
        attacker_id: u64,
        source_house: Option<InternedId>,
        warhead_ref: InternedId,
        receiver_flags: ReceiverCallFlags,
    ) -> Self {
        Self {
            target_id,
            damage: raw_damage,
            attacker_id,
            source_house,
            warhead_ref,
            distance_leptons,
            receiver_flags,
            near_center_ic_isolation_eligible: false,
            adjacent_ground_cell_record: false,
            damage_writeback: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct TerrainDamageEvent {
    pub stable_id: u64,
    pub rx: u16,
    pub ry: u16,
    pub damage: i32,
    pub distance_leptons: i32,
    pub warhead_ref: InternedId,

    pub near_center_ic_isolation_eligible: bool,
    pub damage_writeback: Option<DamageWriteback>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum BaseDefenseResponseCallSite {
    BuildingPrelude,
    ProtectedTechno,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct ResolvedReceiveDamage {
    pub(super) outcome: damage::DamageOutcome,
    pub(super) invulnerability_impact: Option<CombatLightRequest>,
}

fn receiver_effect_coord(
    target: &GameEntity,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
) -> ProjectileCoord {
    let location = crate::sim::movement::ground_pose::object_location(target, terrain);
    ProjectileCoord::new(location.x, location.y, location.z)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum BuildingReceivePrelude {
    Continue,
    Respond,
    ReturnZero,
}

pub(super) fn apply_building_receive_prelude(
    event: &EntityDamageEvent,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    houses: &mut crate::sim::houses::Houses,
    current_tick: u64,
) -> BuildingReceivePrelude {
    let Some(target) = entities.get(event.target_id) else {
        return BuildingReceivePrelude::Continue;
    };
    if target.category() != EntityCategory::Structure {
        return BuildingReceivePrelude::Continue;
    }
    let Some(target_type) = interner.object_type(target.type_ref(), rules) else {
        return BuildingReceivePrelude::Continue;
    };

    if event.attacker_id == event.target_id
        && !target_type.damage_self
        && !interner
            .warhead_type(event.warhead_ref, rules)
            .is_some_and(|warhead| rules.allow_damage_on_self_for(warhead))
    {
        return BuildingReceivePrelude::ReturnZero;
    }
    if event.attacker_id == RAD_NO_ATTACKER || target_type.is_1x1_with_undeploy() {
        return BuildingReceivePrelude::Continue;
    }
    if let Some(owner) = houses.get_mut(&target.owner()) {
        owner
            .strategy_emergency_mut()
            .note_building_attack(current_tick as u32 as i32);
    }

    BuildingReceivePrelude::Respond
}

pub(super) fn building_type_gate_returns_zero(
    target_type: Option<&crate::rules::object_type::ObjectType>,
    receiver_flags: ReceiverCallFlags,
) -> bool {
    target_type.is_some_and(|object| {
        (!receiver_flags.ignore_defenses && object.laser_fence)
            || (object.bridge_repair_hut && object.immune)
    })
}

pub(super) fn prepare_infantry_receiver(
    event: &EntityDamageEvent,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    terrain: Option<&ResolvedTerrainGrid>,
) -> EntityDamageEvent {
    let mut prepared = *event;
    if let Some(target) = entities.get(event.target_id)
        && let Some(warhead) = interner.warhead_type(event.warhead_ref, rules)
    {
        prepared.damage = if infantry_spared_mutation(target, warhead, terrain) {
            0
        } else if let Some(damage) = infantry_deployed_raw_damage(
            target,
            warhead,
            event.damage,
            event.receiver_flags,
            rules.ares(),
        ) {
            damage
        } else {
            infantry_prone_raw_damage(
                target,
                warhead,
                event.damage,
                event.receiver_flags.ignore_defenses,
            )
        };
    }
    prepared
}

pub(crate) fn receiver_divisors(
    target: &crate::sim::game_entity::GameEntity,
    target_type: Option<&crate::rules::object_type::ObjectType>,
    rules: &RuleSet,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    ae_armor: f64,
) -> damage::DefenceDivisors {
    let house_type_armor = houses.get(&target.owner()).map_or(1.0, |house| {
        target_type.map_or(1.0, |object| {
            rules.country_armor_mult_for_type(interner.resolve(house.house_type_id()), object)
        })
    });
    let rank_armor = target_type
        .is_some_and(|object| {
            super::veterancy::has_weapon_ability(
                target.veterancy.rank_kind(),
                object,
                crate::rules::object_type::Ability::Stronger,
            )
        })
        .then(|| {
            crate::util::native_x87::NativeF64Bits::from_bits(rules.general.veteran_armor.to_bits())
        });
    damage::DefenceDivisors {
        house_type_armor: crate::util::native_x87::NativeF32Bits::from_bits(
            house_type_armor.to_bits(),
        ),
        unit_armor: target.armor_multiplier(),

        ae_armor,
        rank_armor,
    }
}

pub(super) fn resolve_receive_damage(
    event: &EntityDamageEvent,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    scenario_no_damage: bool,
    current_tick: u64,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,

    ae_armor: Option<f64>,
) -> Option<ResolvedReceiveDamage> {
    resolve_receive_damage_with_input(
        event,
        entities,
        rules,
        interner,
        houses,
        alliances,
        scenario_no_damage,
        current_tick,
        terrain,
        event.damage,
        false,
        ae_armor,
    )
}

pub(super) fn resolve_receive_damage_with_input(
    event: &EntityDamageEvent,
    entities: &EntityStore,
    rules: &RuleSet,
    interner: &StringInterner,
    houses: &crate::sim::houses::Houses,
    alliances: &HouseAlliances,
    scenario_no_damage: bool,
    current_tick: u64,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    receiver_input: i32,
    skip_low_damage_check: bool,
    ae_armor: Option<f64>,
) -> Option<ResolvedReceiveDamage> {
    let distance_leptons = event.distance_leptons;
    let receiver_flags = event.receiver_flags;
    let target = entities.get(event.target_id)?;
    let target_type = interner.object_type(target.type_ref(), rules);
    let target_is_building = target.category() == EntityCategory::Structure;
    if target_is_building && building_type_gate_returns_zero(target_type, receiver_flags) {
        return None;
    }

    if target_is_building && target.health.current() == 0 {
        return None;
    }

    let warhead = interner.warhead_type(event.warhead_ref, rules);
    if warhead.is_none() && interner.try_resolve(event.warhead_ref) != Some("") {
        return None;
    }
    let source = (event.attacker_id != RAD_NO_ATTACKER)
        .then(|| entities.get(event.attacker_id))
        .flatten();

    let allied = |asker: InternedId, other: InternedId| alliances.is_allied(interner, asker, other);

    let attacker_is_allied =
        source.is_some_and(|attacker| allied(attacker.owner(), target.owner()));
    let source_house_is_allied = event
        .source_house
        .is_some_and(|owner| allied(target.owner(), owner));

    let (rank_rad, rank_psychic, rank_poison, rank_psionics) = if rules.ares() {
        target_type
            .and_then(|object| object.promotion_abilities())
            .map_or((false, false, false, false), |abilities| {
                let xp = target.veterancy.raw();
                (
                    abilities.rad_immune(xp),
                    abilities.psionic_weapon_immune(xp),
                    abilities.poison_immune(xp),
                    abilities.psionics_immune(xp),
                )
            })
    } else {
        (false, false, false, false)
    };

    let ares_house_damage_allowed = if rules.ares() {
        warhead.and_then(|warhead| {
            let settings = warhead.ares_rules()?;
            let owner = source.map(|entity| entity.owner()).or(event.source_house);
            Some(settings.can_affect_house(
                owner.is_some(),
                owner == Some(target.owner()),
                owner.is_some_and(|owner| allied(owner, target.owner())),
                warhead.affects_allies,
            ))
        })
    } else {
        None
    };

    let target_view = damage::TargetDamageView {
        current_hp: target.health.current(),
        object_immune: target_type.is_some_and(|object| object.immune),
        relative_damage: if rules.ares() {
            warhead
                .and_then(|warhead| warhead.ares_combat())
                .and_then(|combat| {
                    combat.relative_damage(
                        relative_damage_kind(target, target_type),
                        target.health.current(),
                        target_type.map(|object| object.strength),
                    )
                })
        } else {
            None
        },
    };

    let type_immune = !receiver_flags.ignore_defenses
        && receiver_input >= 0
        && target_type.is_some_and(|object| object.type_immune)
        && source.is_some_and(|source| {
            source.type_ref() == target.type_ref() && source.owner() == target.owner()
        });

    let bunker_blocked = !receiver_flags.ignore_defenses
        && warhead.is_some_and(|warhead| {
            if target_is_building && target.bunker.occupant().is_some() {
                warhead.penetrates_bunker
            } else {
                target.bunker.link().installed_in().is_some() && !warhead.penetrates_bunker
            }
        });
    let active_invulnerability = target.invulnerability.as_ref().filter(|_| {
        crate::sim::superweapon::invulnerability::is_invulnerable(
            target.invulnerability.as_ref(),
            current_tick as u32,
        )
    });
    let gates = damage::ImmunityInputs {
        ignore_defenses: receiver_flags.ignore_defenses,
        attacker_present: event.attacker_id != RAD_NO_ATTACKER,
        type_immune,

        invulnerable: !receiver_flags.ignore_defenses
            && receiver_input >= 0
            && active_invulnerability.is_some(),

        warping_out: !receiver_flags.ignore_defenses && target.is_warped_out(),
        bunker_blocked,

        radiation_immune: warhead.is_some_and(|warhead| warhead.radiation)
            && (rank_rad || target_type.is_some_and(|object| object.immune_to_radiation)),
        psychic_immune: warhead.is_some_and(|warhead| warhead.psychic_damage)
            && (rank_psychic || target_type.is_some_and(|object| object.immune_to_psionic_weapons)),
        poison_immune: warhead.is_some_and(|warhead| warhead.poison)
            && (rank_poison || target_type.is_some_and(|object| object.immune_to_poison)),
        affects_allies: warhead.is_none_or(|warhead| warhead.affects_allies),
        attacker_is_allied,
        ares_house_damage_allowed,
        source_house_is_allied,
        psychedelic: warhead.is_some_and(|warhead| warhead.psychedelic),

        psionics_immune: target_type.is_some_and(|object| {
            let immune = rank_psionics || object.immune_to_psionics;
            if rules.ares() {
                object.techno_combat().combat().immune_to_berserk(immune)
            } else {
                immune
            }
        }),
        target_is_building,
        skip_low_damage_check,
    };

    let divisors = receiver_divisors(
        target,
        target_type,
        rules,
        interner,
        houses,
        ae_armor.unwrap_or_else(|| target.phobos_armor_multiplier()),
    );

    let outcome = damage::receive::receive_damage(
        receiver_input,
        warhead.map(|warhead| damage::kernel::DamageWarhead {
            cell_spread: warhead.cell_spread_f64,
            percent_at_max: warhead.percent_at_max_f64,
            armor_multiplier: warhead
                .interaction(
                    target_type.map_or(crate::rules::armor::ArmorId::NONE, |object| {
                        object.armor_id()
                    }),
                )
                .multiplier(),
        }),
        &target_view,
        &divisors,
        &gates,
        distance_leptons,
        scenario_no_damage,
        rules.combat_damage.max_damage,
    );

    let invulnerability_flashes = !rules.ares()
        || warhead
            .and_then(|warhead| warhead.ares_combat())
            .is_none_or(|combat| {
                combat
                    .iron_curtain_flash()
                    .unwrap_or(rules.ares_warhead_globals().iron_curtain_flash())
            });
    let invulnerability_impact = outcome
        .invulnerability_impact_damage
        .filter(|_| invulnerability_flashes)
        .map(|damage| {
            let flags = match active_invulnerability
                .expect("receiver gate retained active state")
                .kind()
            {
                crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain => 1,
                crate::sim::superweapon::invulnerability::InvulnKind::ForceShield => 6,
            };
            CombatLightRequest::Impact {
                target_id: Some(target.stable_id()),
                damage,
                warhead_ref: event.warhead_ref,
                coord: receiver_effect_coord(target, terrain),
                force_create: true,
                flags,
            }
        });
    Some(ResolvedReceiveDamage {
        outcome,
        invulnerability_impact,
    })
}

pub(super) fn receiver_anger_delta(final_damage: i32, strength: i32, cost: i32) -> i32 {
    if strength == 0 {
        return 0;
    }
    let ratio = X87Chop53::div(
        X87Chop53::load_i32(final_damage),
        X87Chop53::load_i32(strength),
    )
    .expect("live Techno strength is nonzero");
    X87Chop53::ftol_i64(X87Chop53::mul(ratio, X87Chop53::load_i32(cost)))
        .expect("i32 damage/cost ratio fits native ftol i64") as i32
}

fn postmortem_delay_duration(warhead: &WarheadType, distance_leptons: i32) -> i32 {
    use crate::util::native_x87::MaskedX87Chop53 as X87;
    let base = X87::load_i32(warhead.delay_kill_frames);
    let at_max = X87::load_f32(NativeF32Bits::from_bits(
        (warhead.delay_kill_at_max_f64 as f32).to_bits(),
    ));
    let slope = X87::sub(X87::mul(at_max, base), base);
    let denominator = cell_spread::whole_cells(warhead.cell_spread_f64).wrapping_shl(8);
    let slope_per_lepton = X87::div(slope, X87::load_i32(denominator));
    let delay = X87::add(
        base,
        X87::mul(X87::load_i32(distance_leptons), slope_per_lepton),
    );
    X87::ftol_i32_low_masked(delay)
}

pub(super) fn postmortem_duration_for_event(
    event: &EntityDamageEvent,
    target: &GameEntity,
    rules: &RuleSet,
    interner: &StringInterner,
    state: damage::DamageState,
) -> Option<i32> {
    if state != damage::DamageState::Dead || target.category() != EntityCategory::Structure {
        return None;
    }
    let warhead = interner.warhead_type(event.warhead_ref, rules)?;
    let object = interner.object_type(target.type_ref(), rules)?;
    (warhead.causes_delay_kill && object.eligible_for_delay_kill)
        .then(|| postmortem_delay_duration(warhead, event.distance_leptons))
}

fn event_arms_ic_isolation(
    event: &EntityDamageEvent,
    entities: &EntityStore,
    current_tick: u64,
) -> bool {
    event.near_center_ic_isolation_eligible
        && !event.adjacent_ground_cell_record
        && event.distance_leptons < 85
        && entities.get(event.target_id).is_some_and(|target| {

            crate::sim::superweapon::invulnerability::is_invulnerable(
                target.invulnerability.as_ref(),
                current_tick as u32,
            ) && target.invulnerability.as_ref().is_some_and(|state| {
                state.kind() == crate::sim::superweapon::invulnerability::InvulnKind::IronCurtain
            })
        })
}

pub(super) fn near_center_ic_isolation_armed(
    damage_events: &[EntityDamageEvent],
    entities: &EntityStore,
    current_tick: u64,
) -> bool {
    damage_events
        .iter()
        .any(|event| event_arms_ic_isolation(event, entities, current_tick))
}

pub(super) fn area_near_center_ic_isolation_armed(
    receivers: &[combat_aoe::AreaDamageReceiver],
    entities: &EntityStore,
    current_tick: u64,
) -> bool {
    receivers.iter().any(|receiver| {
        matches!(receiver, combat_aoe::AreaDamageReceiver::Entity(event)
            if event_arms_ic_isolation(event, entities, current_tick))
    })
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod house_damage_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn fixture_rules(extra: &str) -> RuleSet {
        let ini = crate::sim::arena_fixture::clear_ground_ini(&format!(
            "[Countries]\n0=Americans\n1=Russians\n[VehicleTypes]\n0=TARGET\n\
             [TARGET]\nStrength=1000\nArmor=light\n[Warheads]\n0=HIT\n\
             [HIT]\nVerses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n{extra}"
        ));
        let processed = crate::rules::native_processing::RulesLayerStack::new(ini)
            .process_with_fixed_art(&IniFile::from_str(""))
            .unwrap();
        RuleSet::from_processed_rules(&processed).unwrap()
    }

    fn receive(
        extra: &str,
        live_attacker: bool,
        explicit_house: bool,
        ae_armor: Option<f64>,
    ) -> i32 {
        let rules = fixture_rules(extra);
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 17);
        let target = sim
            .spawn_object("TARGET", "Russians", 20, 20, 0, &rules)
            .unwrap();
        let attacker = if live_attacker {
            sim.spawn_object("TARGET", "Americans", 22, 20, 0, &rules)
                .unwrap()
        } else {
            RAD_NO_ATTACKER
        };
        let source = explicit_house.then(|| sim.interner.intern("Russians"));
        let wh = sim.interner.intern("HIT");
        let event = EntityDamageEvent::area(target, 10, 0, attacker, source, wh);
        resolve_receive_damage(
            &event,
            sim.entities(),
            &rules,
            &sim.interner,
            &sim.houses,
            &sim.house_alliances,
            false,
            0,
            sim.resolved_terrain(),
            ae_armor,
        )
        .unwrap()
        .outcome
        .hp_delta
    }

    #[test]
    fn receiver_armor_override_replaces_the_cached_effect_product() {
        assert_eq!(receive("", false, false, None), 10);
        assert_eq!(receive("", false, false, Some(2.0)), 5);
        assert_eq!(receive("", false, false, Some(0.5)), 20);
    }

    #[test]
    fn house_only_animation_damage_obeys_allies_and_owner_override() {

        let blocked = |extra: &str| if fixture_rules(extra).ares() { 0 } else { 10 };
        assert_eq!(
            receive("AffectsAllies=no\n", false, true, None),
            blocked("AffectsAllies=no\n")
        );
        assert_eq!(
            receive("AffectsAllies=no\nAffectsOwner=yes\n", false, true, None),
            10
        );
        assert_eq!(
            receive("AffectsAllies=yes\nAffectsOwner=no\n", false, true, None),
            blocked("AffectsAllies=yes\nAffectsOwner=no\n")
        );
        assert_eq!(
            receive("AffectsAllies=no\nAffectsEnemies=no\n", false, false, None),
            10
        );
    }

    #[test]
    fn live_attacker_house_precedes_explicit_house_for_ares_damage_admission() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        assert_eq!(receive("AffectsAllies=no\n", true, true, None), 10);
        assert_eq!(
            receive("AffectsAllies=yes\nAffectsEnemies=no\n", true, true, None),
            0,
        );
    }
}

#[cfg(all(test, tests_sim_combat_d_z))]
mod postmortem_delay_tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    fn armed_duration(delay_kill_at_max: &str) -> i32 {
        let ini = IniFile::from_str(&format!(
            "[VehicleTypes]\n\
             [BuildingTypes]\n0=BARREL\n\
             [Warheads]\n0=W\n\
             [BARREL]\nStrength=5\nArmor=concrete\nEligibleForDelayKill=yes\n\
             [W]\nCellSpread=4\nPercentAtMax=1\nCausesDelayKill=yes\n\
             DelayKillFrames=5\nDelayKillAtMax={delay_kill_at_max}\n\
             Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n"
        ));
        let rules = RuleSet::from_ini(&ini).expect("PostMortem rules");
        let mut sim = crate::sim::world::Simulation::new();
        sim.resolve_type_handles(&rules);
        let barrel = sim
            .spawn_object("BARREL", "Neutral", 8, 5, 0, &rules)
            .expect("barrel spawns");
        let warhead = sim.interner.intern("W");
        let hit = EntityDamageEvent::area(barrel, 10, 512, RAD_NO_ATTACKER, None, warhead);
        sim.commit_noncombat_aoe_hits(&rules, None, &[hit], &mut Default::default());
        sim.entities()
            .get(barrel)
            .and_then(|entity| entity.building.pending_c4_detonation.pending())
            .expect("a qualifying fatal hit becomes PostMortem")
            .timer()
            .duration()
    }

    #[test]
    fn postmortem_arms_the_native_duration_for_finite_and_overflowing_multipliers() {
        assert_eq!(armed_duration("7"), 20);
        assert_eq!(armed_duration("1e39"), 0);
    }
}
