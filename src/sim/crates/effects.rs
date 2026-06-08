use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::object_type::ObjectCategory;
use crate::rules::ruleset::RuleSet;
use crate::sim::anim_class::spawn::spawn_named_anim;
use crate::sim::combat::veterancy;
use crate::sim::components::DriveCoord;
use crate::sim::dirty_cells::DirtyCells;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::movement::ground_pose::position_world_coord;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::ore_growth::OreGrowthConfig;
use crate::sim::ore_growth::OreGrowthState;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::projectile::ProjectileStore;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::superweapon::SuperWeapons;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::CallFollowUps;
use crate::sim::world::DamageNote;
use crate::sim::world::FrameChannel;
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::SimSoundEvent;
use crate::sim::world::Simulation;
use crate::sim::world::cell_grid;
use crate::sim::world::display_layers::DisplayLayer;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::native_x87::{MaskedX87Chop53 as X87, NativeF64Bits, distance_3d_leptons};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Multiplier {

    Armor,

    Firepower,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct CrateMultipliers {
    #[serde(default = "one")]
    armor: NativeF64Bits,
    #[serde(default = "one")]
    firepower: NativeF64Bits,
}

fn one() -> NativeF64Bits {
    NativeF64Bits::ONE
}

impl Default for CrateMultipliers {

    fn default() -> Self {
        Self {
            armor: NativeF64Bits::ONE,
            firepower: NativeF64Bits::ONE,
        }
    }
}

impl CrateMultipliers {

    pub(crate) const fn crate_armor(self) -> NativeF64Bits {
        self.armor
    }

    pub(crate) const fn crate_firepower(self) -> NativeF64Bits {
        self.firepower
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_armor_multiplier_for_test(&mut self, value: NativeF64Bits) {
        self.armor = value;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_firepower_multiplier_for_test(&mut self, value: NativeF64Bits) {
        self.firepower = value;
    }
}

fn ground_members_in_radius(
    substrate: &ObjectSubstrate,
    center: DriveCoord,
    radius: i32,
) -> Vec<u64> {
    substrate
        .display
        .members(DisplayLayer::GROUND)
        .iter()
        .copied()
        .filter(|&id| {
            substrate.entities.get(id).is_some_and(|entity| {
                let position = position_world_coord(&entity.position);
                distance_3d_leptons(
                    [center.x, center.y, center.z],
                    [position.x, position.y, position.z],
                ) < radius
            })
        })
        .collect()
}

pub(crate) fn apply_cloak_crate(
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    interner: &StringInterner,
    center: DriveCoord,
    radius: i32,
) {
    let ares = rules.ares_form();
    for id in ground_members_in_radius(substrate, center, radius) {
        if let Some(entity) = substrate.entities.get_mut(id) {
            entity.stealth_ability.grant();

            if ares {
                entity.recompute_ares_attached_stats(rules, interner);
            }
        }
    }
}

pub(crate) fn apply_multiplier_crate(
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    interner: &StringInterner,
    center: DriveCoord,
    radius: i32,
    magnitude: NativeF64Bits,
    which: Multiplier,
) -> Vec<InternedId> {
    let ares = rules.ares_form();
    let mut changed_owners = Vec::new();
    for id in ground_members_in_radius(substrate, center, radius) {
        let Some(entity) = substrate.entities.get_mut(id) else {
            continue;
        };
        let slot = match which {
            Multiplier::Armor => &mut entity.seldom.crate_multipliers.armor,
            Multiplier::Firepower => &mut entity.seldom.crate_multipliers.firepower,
        };
        if *slot != NativeF64Bits::ONE {
            continue;
        }
        *slot =
            X87::store_f64_masked_chop(X87::mul(X87::load_f64(magnitude), X87::load_f64(*slot)));

        if ares {
            entity.recompute_ares_attached_stats(rules, interner);
        }
        let owner = entity.owner();
        if !changed_owners.contains(&owner) {
            changed_owners.push(owner);
        }
    }
    changed_owners
}

fn ordered_less(a: f64, b: f64) -> bool {
    a.partial_cmp(&b) == Some(std::cmp::Ordering::Less)
}

pub(super) fn apply_veteran_crate(
    interner: &StringInterner,
    substrate: &mut ObjectSubstrate,
    rules: &RuleSet,
    center: DriveCoord,
    radius: i32,
    magnitude: NativeF64Bits,
) {
    let magnitude = f64::from_bits(magnitude.bits());

    if !ordered_less(0.0, magnitude) {
        return;
    }
    for id in ground_members_in_radius(&*substrate, center, radius) {
        let Some(entity) = substrate.entities.get(id) else {
            continue;
        };

        if !entity.lifecycle.cell_marked() {
            continue;
        }
        if !interner
            .object_type(entity.type_ref(), rules)
            .is_some_and(|object| object.trainable)
        {
            continue;
        }
        let entity = substrate.entities.get_mut(id).expect("checked above");
        let mut level = 0_i32;
        loop {
            if veterancy::raw_is_veteran(entity.veterancy.raw()) {
                entity.veterancy.set_elite();
            }
            if veterancy::raw_is_rookie(entity.veterancy.raw()) {
                entity.veterancy.set_veteran();
            }
            if veterancy::raw_is_negative(entity.veterancy.raw()) {
                entity.veterancy.set_rookie();
            }
            level += 1;
            if !ordered_less(f64::from(level), magnitude) {
                break;
            }
        }
    }
}

pub(super) fn apply_heal_base_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    collector: u64,
    frame_effects: &mut FrameEffects<'_>,
) {
    let warhead = sim.interner.intern(&rules.bridge_warheads.c4_name);
    let mut index = 0;
    while let Some(&id) = sim.logic_order().get(index) {
        index += 1;

        let Some(entity) = sim.substrate.entities.get(id) else {
            continue;
        };
        let Some(collector) = sim.substrate.entities.get(collector) else {
            break;
        };
        if entity.owner() != collector.owner() {
            continue;
        }
        let Some(object_type) = sim.object_type(entity.type_ref(), rules) else {
            continue;
        };
        let amount = entity.health.current().wrapping_sub(object_type.strength);
        sim.commit_direct_damage_receiver(
            rules,
            registry,
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                id,
                amount,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: true,
                },
            ),
            frame_effects,
        );
    }
}

pub(super) fn money_crate_amount(
    scenario_rng: &mut SimRng,
    rules: &RuleSet,
    solo_money: i32,
    magnitude: NativeF64Bits,
) -> i32 {
    if solo_money != 0 {
        return solo_money;
    }
    let base = magnitude_amount(magnitude);

    if rules.ares_form() {
        return base.wrapping_add(
            scenario_rng.next_range_i32_inclusive(0, rules.ares_random_crate_money()),
        );
    }
    scenario_rng.next_range_i32_inclusive(base, base.wrapping_add(900))
}

fn magnitude_amount(magnitude: NativeF64Bits) -> i32 {
    crate::util::native_x87::X87Chop53::ftol_f64_low_masked(f64::from_bits(magnitude.bits()))
}

pub(super) fn apply_gas_crate(
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    cell: (i16, i16),
    magnitude: NativeF64Bits,
) {

    let Some(warhead) = rules.warhead("GAS") else {

        return;
    };
    let warhead_ref = interner.intern(&warhead.id);
    let amount = magnitude_amount(magnitude);

    let mut targets = Vec::with_capacity(9);
    targets.push(cell);
    for (dx, dy) in crate::util::direction::DIRECTION_DELTAS {
        targets.push((
            cell.0.wrapping_add(dx as i16),
            cell.1.wrapping_add(dy as i16),
        ));
    }
    for target in targets {
        let receiver = resolved_terrain.map(|terrain| {
            crate::map::resolved_terrain::NativeCellQuery::canonical(terrain).lookup(target)
        });
        let centre = super::pickup::crate_center(resolved_terrain, target, receiver);

        call_follow_ups.damage(DamageNote::Area {
            impact: crate::sim::projectile::ProjectileCoord::new(centre.x, centre.y, centre.z),
            damage: amount,
            affects_tiberium: false,
            origin: (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
        });
    }
}

pub(super) fn apply_tiberium_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    cell: (i16, i16),
    base: DriveCoord,
) -> Result<(), crate::sim::crates::RuntimeOverlayError> {

    let cell_grid = crate::sim::world::cell_grid(
        sim.playfield_bounds(),
        sim.playfield_size_height(),
        sim.resolved_terrain.as_ref(),
    );
    let tiberium_count = rules.tiberium_types.len();
    if tiberium_count == 0 {

        return Ok(());
    }
    let drawn = sim
        .scenario_rng
        .next_range_i32_inclusive(0, tiberium_count as i32 - 1);

    let Ok(type_index) = u8::try_from(if drawn == 1 { 0 } else { drawn }) else {
        return Ok(());
    };
    let type_id = crate::rules::tiberium_type::TiberiumTypeId(type_index);
    let (Ok(pickup_x), Ok(pickup_y)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return Ok(());
    };

    let mut placed_cells = Vec::new();
    let result = (|| {
        if let Some(placement) = crate::sim::tiberium::place_tiberium(
            sim,
            rules,
            registry,
            (pickup_x, pickup_y),
            type_id,
            1,
        )? {
            placed_cells.push(placement.cell());
        }

        let count = sim.scenario_rng.next_range_i32_inclusive(10, 20);
        for _ in 0..count.max(0) {
            let distance = sim.scenario_rng.next_range_i32_inclusive(0, 0x300);
            let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
                cell_grid,
                &mut sim.scenario_rng,
                base.x,
                base.y,
                distance,
                crate::sim::combat::inviso_scatter::RandomDirectionSnap::CellCenter,
            );
            let target = (
                crate::util::lepton::lepton_to_cell(x)
                    .try_into()
                    .unwrap_or(u16::MAX),
                crate::util::lepton::lepton_to_cell(y)
                    .try_into()
                    .unwrap_or(u16::MAX),
            );
            if let Some(placement) =
                crate::sim::tiberium::place_tiberium(sim, rules, registry, target, type_id, 1)?
            {
                placed_cells.push(placement.cell());
            }
        }
        Ok(())
    })();

    sim.publish_tiberium_cells(rules, registry, &placed_cells);
    result
}

pub(super) fn apply_explosion_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&crate::rules::overlay_types::OverlayTypeRegistry>,
    actor_id: u64,
    center: DriveCoord,
    magnitude: NativeF64Bits,
    frame_effects: &mut FrameEffects<'_>,
) {

    let c4 = rules
        .warhead(&rules.bridge_warheads.c4_name)
        .map(|warhead| (warhead, sim.interner.intern(&warhead.id)));
    let amount = magnitude_amount(magnitude);

    if let Some((_, warhead_ref)) = c4 {
        sim.commit_direct_damage_receiver(
            rules,
            registry,
            crate::sim::combat::EntityDamageEvent::direct_receiver(
                actor_id,
                amount,
                0,
                crate::sim::combat::RAD_NO_ATTACKER,
                None,
                warhead_ref,
                crate::sim::combat::ReceiverCallFlags {
                    ignore_defenses: true,
                    arg6: false,
                },
            ),
            frame_effects,
        );
    }
    for _ in 0..5 {

        let distance = sim.scenario_rng.next_range_i32_inclusive(0, 0x200);
        let (x, y) = crate::sim::combat::inviso_scatter::random_direction_coord(
            cell_grid(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                sim.resolved_terrain.as_ref(),
            ),
            &mut sim.scenario_rng,
            center.x,
            center.y,
            distance,
            crate::sim::combat::inviso_scatter::RandomDirectionSnap::Preserve,
        );
        let Some((warhead, warhead_ref)) = c4 else {
            continue;
        };
        let scattered = crate::sim::projectile::ProjectileCoord::new(x, y, center.z);
        let receipt = crate::sim::combat::world_receiver::apply_area_damage(
            sim,
            rules,
            registry,
            scattered,
            amount,
            warhead,
            true,
            (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
            frame_effects,
        );

        if let Some(effect) = crate::sim::combat::detonation_anim::explosion_effect(
            &mut sim.interner,
            &mut sim.scenario_rng,
            sim.resolved_terrain.as_ref(),
            &sim.shared_cell_dummy,
            &sim.lightning_storm,
            rules,
            warhead,
            amount,
            0,
            scattered,
            scattered,
            receipt.crit_active,
        ) {
            crate::sim::world::damage_consequences::admit_explosion_effect(
                sim.object_placement_scope_depth(),
                &mut sim.substrate,
                &mut sim.interner,
                &mut sim.terrain_objects,
                &sim.ore_growth_config,
                &mut sim.ore_growth_state,
                &sim.session,
                &mut sim.scenario_rng,
                &mut sim.native_unique_ids,
                &mut sim.lifecycle_test_events,
                &mut sim.sound_events,
                &mut sim.projectiles,
                &mut sim.waves,
                &mut sim.houses,
                &sim.effect_anims,
                &mut sim.resolved_terrain,
                &sim.shared_cell_dummy,
                &mut sim.overlay_grid,
                &mut sim.smudge_grid,
                &mut sim.dirty_cells,
                &mut sim.alpha_shapes,
                rules,
                effect,
            );
        }
        sim.combat_light_requests
            .emit(crate::sim::combat::CombatLightRequest::Impact {
                target_id: None,
                damage: amount,
                warhead_ref,
                coord: scattered,
                force_create: false,
                flags: 0,
            });
    }
}

pub(super) fn apply_napalm_crate(
    object_placement_scope_depth: u32,
    substrate: &mut ObjectSubstrate,
    interner: &mut StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    ore_growth_config: &OreGrowthConfig,
    ore_growth_state: &mut OreGrowthState,
    session: &ScenarioSession,
    rng: &mut SimRng,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    lifecycle_test_events: &mut LifecycleTestEvents,
    sounds: &mut FrameChannel<SimSoundEvent>,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    resolved_terrain: &mut Option<ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlay_grid: &mut Option<OverlayGrid>,
    smudge_grid_slot: &mut Option<SmudgeGrid>,
    dirty_cells: &mut DirtyCells,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
    actor_id: u64,
    cell_center: DriveCoord,
    magnitude: NativeF64Bits,
) {
    let mid = substrate.entities.get(actor_id).map(|entity| {
        let picker = position_world_coord(&entity.position);
        DriveCoord {
            x: cell_center.x.wrapping_add(picker.x) / 2,
            y: cell_center.y.wrapping_add(picker.y) / 2,
            z: cell_center.z.wrapping_add(picker.z) / 2,
        }
    });
    let Some(mid) = mid else {

        return;
    };
    if let Some(fire_anim) = rules.anim_type_runtime_key_by_index(0) {

        spawn_named_anim(
            object_placement_scope_depth,
            &mut *substrate,
            &mut *interner,
            &mut *terrain_objects,
            ore_growth_config,
            &mut *ore_growth_state,
            session,
            &mut *rng,
            &mut *native_unique_ids_slot,
            &mut *lifecycle_test_events,
            &mut *sounds,
            &mut *projectiles,
            &mut *waves,
            &mut *resolved_terrain,
            shared_cell_dummy,
            &mut *overlay_grid,
            &mut *smudge_grid_slot,
            &mut *dirty_cells,
            &mut *alpha_shapes,
            rules,
            &fire_anim,
            crate::sim::anim_class::AnimWorldCoord {
                x: mid.x,
                y: mid.y,
                z: mid.z,
            },
            0,
            0x600,
            0,
        );
    }

    let Some(warhead) = rules
        .combat_damage
        .flame_damage()
        .and_then(|name| rules.warhead(name))
    else {
        return;
    };
    let warhead_ref = interner.intern(&warhead.id);
    let amount = magnitude_amount(magnitude);
    let notes = &mut substrate.call_follow_ups;
    notes.damage(DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            actor_id,
            amount,
            0,
            crate::sim::combat::RAD_NO_ATTACKER,
            None,
            warhead_ref,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: false,
            },
        ),
    ));
    notes.damage(DamageNote::Area {
        impact: crate::sim::projectile::ProjectileCoord::new(mid.x, mid.y, mid.z),
        damage: amount,
        affects_tiberium: true,
        origin: (crate::sim::combat::RAD_NO_ATTACKER, None, warhead_ref),
    });
}

pub(super) fn apply_icbm_crate(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    super_weapons: &mut SuperWeapons,
    rules: &RuleSet,
    owner: InternedId,
) {

    if crate::sim::superweapon::super_types_with_type(rules, 0)
        .next()
        .is_none()
    {
        return;
    }
    let Some(type_name) = crate::sim::superweapon::first_super_type_with_action(rules, "Nuke")
    else {

        return;
    };
    let Some(type_id) = interner.get(type_name) else {
        return;
    };
    crate::sim::superweapon::trigger_grant_super(
        interner,
        session,
        &mut *substrate,
        houses,
        &mut *super_weapons,
        rules,
        owner,
        type_id,
        true,
    );

}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum UnitCrateOutcome {

    Placed,

    NoObject,

    FellBackToMoney,
}

pub(super) fn choose_unit_crate_type<'r>(
    interner: &StringInterner,
    session: &ScenarioSession,
    scenario_rng: &mut SimRng,
    houses: &Houses,
    rules: &'r RuleSet,
    owner: InternedId,
    preempted: bool,
) -> Option<&'r crate::rules::object_type::ObjectType> {
    use crate::sim::ai_buildable::first_owner_compatible;
    let house = houses.get(&owner)?;
    let country_bit = rules.country_owner_mask(interner.resolve(house.house_type_id()));
    let mut chosen = None;
    if preempted {
        chosen = first_owner_compatible(
            rules,
            &rules.general.base_unit_types,
            ObjectCategory::Vehicle,
            country_bit,
        );
    }
    if chosen.is_none() {
        let tracked = |category: EntityCategory, type_id: &str| -> i32 {
            interner
                .get(type_id)
                .map_or(0, |type_id| house.tracking().owned_count(category, type_id))
        };
        let has_refinery = rules
            .build_refinery_types
            .iter()
            .take(2)
            .any(|type_id| tracked(EntityCategory::Structure, type_id) > 0);
        let has_harvester = rules
            .harvester_unit_types
            .iter()
            .take(2)
            .any(|type_id| tracked(EntityCategory::Unit, type_id) != 0);
        if has_refinery && !has_harvester {
            chosen = first_owner_compatible(
                rules,
                &rules.harvester_unit_types,
                ObjectCategory::Vehicle,
                country_bit,
            );
        }
    }
    if let Some(named) = rules
        .crate_rules
        .unit_crate_type
        .as_deref()
        .and_then(|name| rules.object_in_category(ObjectCategory::Vehicle, name))
    {
        chosen = Some(named);
    }
    if chosen.is_some() {
        return chosen;
    }
    let human = house.is_controlled_by_human(session.rule_policy());
    let bases = session.game_options().bases;
    let ids = rules.type_array_ids(ObjectCategory::Vehicle);
    let eligible = |candidate: &crate::rules::object_type::ObjectType| {
        let is_base_unit = rules
            .general
            .base_unit_types
            .iter()
            .any(|base| base.eq_ignore_ascii_case(&candidate.id));
        candidate.crate_goodie && (!is_base_unit || (bases && (human || preempted)))
    };
    let any_eligible = ids.iter().any(|id| {
        rules
            .object_in_category(ObjectCategory::Vehicle, id)
            .is_some_and(eligible)
    });
    if !any_eligible {
        return None;
    }
    let count = i32::try_from(ids.len()).unwrap_or(i32::MAX);
    loop {
        let index = scenario_rng.next_range_i32_inclusive(0, count.wrapping_sub(1));
        let Some(candidate) = usize::try_from(index)
            .ok()
            .and_then(|index| ids.get(index))
            .and_then(|id| rules.object_in_category(ObjectCategory::Vehicle, id))
        else {
            continue;
        };
        if eligible(candidate) {
            return Some(candidate);
        }
    }
}

pub(super) fn place_unit_crate(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: &crate::rules::overlay_types::OverlayTypeRegistry,
    owner: InternedId,
    type_id: &str,
    cell: (i16, i16),
    center: DriveCoord,
    frame_effects: &mut FrameEffects<'_>,
) -> UnitCrateOutcome {
    use crate::rules::locomotor_type::MovementZone;
    use crate::sim::find_nearby_cell::{NearbyArgs, NearbyFootprint, PassabilityArgs};
    use crate::sim::world::PlacementEvidence;
    let (Ok(rx), Ok(ry)) = (u16::try_from(cell.0), u16::try_from(cell.1)) else {
        return UnitCrateOutcome::NoObject;
    };
    let level =
        u8::try_from(center.z / crate::util::lepton::GROUND_LEVEL_HEIGHT_LEPTONS).unwrap_or(0);
    let Some(id) = sim.construct_object_limbo_at_height(
        type_id,
        owner,
        rx,
        ry,
        0,
        level,
        rules,
        frame_effects,
    ) else {
        return UnitCrateOutcome::NoObject;
    };
    if sim
        .reveal_constructed_object_at_coord_with_overlay_context(
            id,
            center,
            0,
            PlacementEvidence::EvaluateMark,
            rules,
            Some(registry),
            frame_effects,
        )
        .is_some()
    {
        return UnitCrateOutcome::Placed;
    }
    let nearby = rules
        .object_in_category(ObjectCategory::Vehicle, type_id)
        .and_then(|object| {

            nearby_passable_cell(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.occupancy,
                &sim.substrate.raw_cell_occupation,
                &sim.substrate.entities,
                &sim.terrain_objects,
                sim.zone_grid.as_ref(),
                sim.path_grid.as_deref(),
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                sim.session.binary_frame(),
                (i32::from(rx), i32::from(ry)),
                NearbyArgs::plain(
                    PassabilityArgs {
                        speed_type: object.speed_type,
                        required_zone_id: None,
                        movement_zone: MovementZone::Normal,
                        bridge_aware_zone: false,
                    },
                    NearbyFootprint::SINGLE,
                ),
            )
        });
    if let Some((nx, ny)) = nearby {
        let coord = DriveCoord {
            x: i32::from(nx).wrapping_mul(256).wrapping_add(128),
            y: i32::from(ny).wrapping_mul(256).wrapping_add(128),
            z: 0,
        };
        if sim
            .reveal_constructed_object_at_coord_with_overlay_context(
                id,
                coord,
                0,
                PlacementEvidence::EvaluateMark,
                rules,
                Some(registry),
                frame_effects,
            )
            .is_some()
        {
            return UnitCrateOutcome::Placed;
        }
    }
    sim.discard_constructed_limbo(id, rules, frame_effects);
    UnitCrateOutcome::FellBackToMoney
}
