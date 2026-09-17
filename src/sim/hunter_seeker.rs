use crate::map::resolved_terrain::SharedCellDummy;
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::authority::leave_target_represented;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::superweapon::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
use crate::sim::world::effective_shared_cell_dummy;
use crate::sim::world::map_coordinates_legal;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct AttachedSuper {
    pub owner: InternedId,
    pub sw_type: InternedId,
}

pub(crate) fn acquire_hunter_seeker_target(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    rng: &mut SimRng,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    use crate::map::entities::EntityCategory;
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::rules::superweapon_targeting::{HouseMask, TargetMask};
    use crate::sim::combat::TargetKind;
    let Some(hunter) = entities.get(id) else {
        return false;
    };

    if hunter.attack_target.target().is_some()
        || hunter
            .locomotor
            .as_ref()
            .is_none_or(|l| l.active_kind() != LocomotorKind::Fly)
    {
        return false;
    }
    let origin = hunter.ares_super_weapon();
    let source = origin.map_or(hunter.owner(), |origin| origin.owner);
    let Some(house) = houses.get(&source) else {
        return false;
    };
    let settings = origin
        .and_then(|origin| rules.super_weapon(interner.resolve(origin.sw_type)))
        .and_then(|sw| sw.hunter_seeker.as_ref());
    let policy = origin
        .and_then(|origin| rules.super_weapon_metadata(interner.resolve(origin.sw_type)))
        .map(|metadata| metadata.targeting());

    let rules_policy = session.rule_policy();
    let human = house.is_controlled_by_human(rules_policy);
    let directed = rules_policy.uses_directed_hunter_seeker_targeting();
    let designated_enemy = if !human && directed {
        house.enemy_house()
    } else {
        None
    };
    let prefer_players = human && directed && settings.is_none_or(|s| !s.random_only);
    let mut preferred = false;
    // Resolve the house gate once per owner. Friendly / out-of-policy stores then skip
    // before object_type / terrain work, while values() order (and thus RNG picks) stays put.
    let house_mask = policy.map_or(HouseMask::ENEMIES, |p| p.affects_house());
    let mut allowed_owners = std::collections::HashSet::new();
    let mut owner_budget = 0usize;
    const OWNED_CATEGORIES: [EntityCategory; 4] = [
        EntityCategory::Infantry,
        EntityCategory::Structure,
        EntityCategory::Unit,
        EntityCategory::Aircraft,
    ];
    if let Some(enemy) = designated_enemy {
        allowed_owners.insert(enemy);
        for category in OWNED_CATEGORIES {
            owner_budget += entities.owned_ids(enemy, category).len();
        }
    } else {
        for &owner in houses.keys() {
            if !house_mask.intersects(ares_house_relation(interner, alliances, source, owner)) {
                continue;
            }
            allowed_owners.insert(owner);
            for category in OWNED_CATEGORIES {
                owner_budget += entities.owned_ids(owner, category).len();
            }
        }
    }
    let mut candidates = Vec::with_capacity(owner_budget);

    // Preserve EntityStore slot order while skipping owners outside the relation mask.
    for candidate in entities.values_of_owners(|_, owner| allowed_owners.contains(&owner)) {
        if candidate.health.current() <= 0
            || candidate.lifecycle.in_limbo()
            || !candidate.is_object_alive()
            || !candidate.in_playfield()
            || candidate.is_warped_out()
            || crate::sim::superweapon::invulnerability::is_invulnerable(
                candidate.invulnerability.as_ref(),
                session.binary_frame(),
            )
        {
            continue;
        }
        let Some(ty) = interner.object_type(candidate.type_ref(), rules) else {
            continue;
        };
        if ty.invisible
            || !ty.legal_target
            || ty.hunter_seeker_ignored()
            || (session.harvester_immune()
                && candidate.category() == EntityCategory::Unit
                && ty.harvester)
            || session.no_harvester_auto_attack_spares(candidate.category(), ty)
        {
            continue;
        }
        if let Some(policy) = policy {
            let mask = policy.affects_target();
            if mask.intersects(TargetMask::ALL_CELLS) {
                let water = resolved_terrain
                    .and_then(|terrain| {
                        terrain.cell(candidate.position.rx(), candidate.position.ry())
                    })
                    .is_some_and(|cell| {
                        cell.land_type == crate::rules::terrain_rules::LandType::Water.as_index()
                    });
                if !mask.intersects(if water {
                    TargetMask::WATER
                } else {
                    TargetMask::LAND
                }) {
                    continue;
                }
            }
            let category = match candidate.category() {
                EntityCategory::Infantry => TargetMask::INFANTRY,
                EntityCategory::Structure => TargetMask::BUILDING,
                EntityCategory::Unit | EntityCategory::Aircraft => TargetMask::UNIT,
            };
            if mask.intersects(TargetMask::ALL_CONTENTS) && !mask.intersects(category) {
                continue;
            }
        }
        let player = prefer_players
            && houses
                .get(&candidate.owner())
                .is_some_and(|h| !h.multiplay_passive());
        if player && !preferred {
            candidates.clear();
            preferred = true;
        }
        if player || !preferred {
            candidates.push(candidate.stable_id());
        }
    }
    if candidates.is_empty() {
        return false;
    }

    let picked = rng.next_range_i32_inclusive(0, candidates.len() as i32 - 1);
    leave_target_represented(
        entities,
        call_follow_ups,
        voxel_anims,
        interner,
        terrain_objects,
        session,
        alliances,
        houses,
        resolved_terrain,
        overlays,
        id,
        Some(TargetKind::Entity(candidates[picked as usize])),
        rules,
        false,
    )
    .expect("live Fly target setter");
    true
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HunterSeekerHeight {

    Stock,

    Level(i32),

    Detonate,
}

const DESCEND_MIN_LEVEL: i32 = 10;

const LOOK_AHEAD_STEPS: i32 = 10;

fn is_hunter_seeker(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> bool {
    entities
        .get(id)
        .and_then(|entity| interner.object_type(entity.type_ref(), rules))
        .is_some_and(|object| object.hunter_seeker)
}

fn hunter_seeker_techno_target(entities: &EntityStore, id: u64) -> Option<u64> {
    match entities.get(id)?.attack_target.target()? {
        crate::sim::combat::TargetKind::Entity(target) if entities.contains(target) => Some(target),
        _ => None,
    }
}

impl crate::sim::world::Simulation {

    pub(crate) fn ares_hunter_seeker_process(
        &mut self,
        id: u64,
        rules: &crate::rules::ruleset::RuleSet,
        effects: &mut crate::sim::world::FrameEffects<'_>,
    ) -> bool {
        if !is_hunter_seeker(&self.substrate.entities, &self.interner, id, rules) {
            return false;
        }
        let frame = self.session.binary_frame();
        let lost = hunter_seeker_techno_target(&self.substrate.entities, id)
            .and_then(|target| self.substrate.entities.get(target))
            .is_some_and(|target| {
                !target.in_playfield()
                    || crate::sim::superweapon::invulnerability::is_invulnerable(
                        target.invulnerability.as_ref(),
                        frame,
                    )
                    || target.is_warped_out()
            });
        if lost {
            let _ = self.assign_target_represented(id, None, rules, effects);
        }
        self.ares_hunter_seeker_reacquire(id, rules, effects);
        true
    }
}

pub(crate) fn ares_hunter_seeker_update_target(
    entities: &mut EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if !is_hunter_seeker(&*entities, interner, id, rules) {
        return;
    }
    let Some(target) = entities
        .get(id)
        .and_then(|entity| entity.attack_target.target())
    else {
        return;
    };
    let cells = resolved_terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let Some(mut at) = crate::sim::movement::ground_pose::target_get_coords(
        target,
        &*entities,
        voxel_anims,
        terrain_objects,
        cells.as_ref(),
    ) else {
        return;
    };
    let floor = crate::sim::projectile::projectile_ground_z(
        resolved_terrain,
        &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
        crate::sim::projectile::ProjectileCoord::new(at.x, at.y, at.z),
    );
    at.z = at.z.max(floor);
    let frame = binary_frame;
    let terrain = resolved_terrain;
    let Some(entity) = entities.get_mut(id) else {
        return;
    };
    let source = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);

    let facing =
        crate::util::direction_tables::facing16_between([source.x, source.y], [at.x, at.y]);
    if let Some(fly) = entity
        .locomotor
        .as_mut()
        .and_then(|locomotor| locomotor.fly_runtime_mut())
    {
        fly.hunt_destination(at);
    }
    entity.body_facing.snap(facing, frame);
    entity.ensure_fly_secondary_facing();
    if let Some(turret) = entity.barrel_facing.as_mut() {
        turret.snap(facing, frame);
    }
}

pub(crate) fn ares_hunter_seeker_height(
    playfield_bounds: Option<PlayfieldBounds>,
    playfield_size_height: Option<i32>,
    entities: &EntityStore,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    resolved_terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    binary_frame: u32,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> HunterSeekerHeight {
    use crate::util::native_x87::X87Chop53 as X;
    let Some(entity) = entities.get(id) else {
        return HunterSeekerHeight::Stock;
    };
    let Some(object) = interner
        .object_type(entity.type_ref(), rules)
        .filter(|object| object.hunter_seeker)
    else {
        return HunterSeekerHeight::Stock;
    };
    let Some(target) = entity.attack_target.target() else {
        return HunterSeekerHeight::Stock;
    };
    let Some(fly) = entity
        .locomotor
        .as_ref()
        .and_then(|locomotor| locomotor.fly_runtime())
    else {
        return HunterSeekerHeight::Stock;
    };
    let (detonate, descend) = object
        .techno_combat()
        .hunter_seeker_proximities(rules.ares_general());
    let terrain = resolved_terrain;
    let own = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    let destination = fly.destination();
    let (dx, dy) = (
        f64::from(own.x.wrapping_sub(destination.x)),
        f64::from(own.y.wrapping_sub(destination.y)),
    );

    let distance = (dx * dx + dy * dy).sqrt() as i32;
    if distance < detonate {
        return if hunter_seeker_techno_target(entities, id).is_some() {
            HunterSeekerHeight::Detonate
        } else {
            HunterSeekerHeight::Stock
        };
    }
    let flight_level =
        crate::sim::movement::air_movement::type_flight_level(entity, Some((rules, interner)));
    let floor_at = |x: i32, y: i32, z: i32| {
        crate::sim::projectile::projectile_ground_z(
            terrain,
            &effective_shared_cell_dummy(resolved_terrain, shared_cell_dummy),
            crate::sim::projectile::ProjectileCoord::new(x, y, z),
        )
    };
    if distance < descend {
        let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
        let target_z = crate::sim::movement::ground_pose::target_get_coords(
            target,
            entities,
            voxel_anims,
            terrain_objects,
            cells.as_ref(),
        )
        .map_or(0, |at| at.z);
        let floor = floor_at(own.x, own.y, own.z);
        let height = floor.wrapping_add(flight_level);
        let ratio = X::div(X::load_i32(distance), X::load_i32(descend))
            .expect("a positive DescendProximity divides");
        let one = X::load_i32(1);
        let lerp = X::add(
            X::mul(X::load_i32(target_z), X::sub(one, ratio)),
            X::mul(X::load_i32(height), ratio),
        );
        let level = (X::ftol_i64(lerp).unwrap_or(0) as i32).wrapping_sub(floor);
        return HunterSeekerHeight::Level(level.max(DESCEND_MIN_LEVEL));
    }

    let speed = crate::sim::movement::air_movement::current_fly_speed(
        crate::util::fixed_math::ra2_speed_to_leptons_per_frame(object.speed),
        fly.current_speed(),
    );
    if speed <= 0 {
        return HunterSeekerHeight::Stock;
    }
    let frame = binary_frame;
    let radians =
        crate::util::direction_tables::radians_from_facing16(entity.body_facing.current(frame));
    let trig = crate::util::retail_trig::TrigTable::embedded();
    let radians = X::load_f64(radians).expect("a facing's radians are finite");
    let step = |value| X::ftol_i64(X::mul(value, X::load_i32(speed))).unwrap_or(0) as i32;
    let (step_x, step_y) = (
        step(trig.cos_from_table(radians)),
        step(trig.sin_from_table(radians)).wrapping_neg(),
    );
    let cells = terrain.map(crate::map::resolved_terrain::NativeCellQuery::canonical);
    let (mut x, mut y) = (own.x, own.y);
    let (mut highest, mut current) = (0, 0);
    for step_index in 0..=LOOK_AHEAD_STEPS {

        let (rx, ry) = ((x / 256) as i16, (y / 256) as i16);
        let mut z =
            crate::sim::movement::navcom::target_cell_coord(rx as u16, ry as u16, cells.as_ref()).z;
        if let Some(cells) = cells.as_ref() {
            let cell = cells.lookup((rx, ry));
            if cells.flags(cell) & crate::map::bridge_facts::BRIDGE_FLAG_STRUCTURAL != 0 {

                z = crate::sim::movement::ground_pose::deck_surface_z(cells, cell, z);
            }
        }
        highest = highest.max(z);
        if step_index == 0 {
            current = z;
        }
        x = x.wrapping_add(step_x);
        y = y.wrapping_add(step_y);
        if !map_coordinates_legal(playfield_bounds, playfield_size_height, x, y) {
            break;
        }
    }
    if highest > current {
        HunterSeekerHeight::Level(flight_level)
    } else {
        HunterSeekerHeight::Stock
    }
}

pub(crate) fn ares_hunter_seeker_detonate(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &mut StringInterner,
    terrain: Option<&crate::map::resolved_terrain::ResolvedTerrainGrid>,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    let Some((damage, warhead)) = hunter_seeker_weapon(entities, &*interner, id, rules) else {
        return;
    };
    let Some(entity) = entities.get(id) else {
        return;
    };
    let at = crate::sim::movement::ground_pose::object_get_coords(entity, terrain);
    if let Some(target) = hunter_seeker_techno_target(entities, id) {
        hunter_seeker_strike(call_follow_ups, target, id, damage, warhead);
    }
    hunter_seeker_strike(
        call_follow_ups,
        id,
        crate::sim::combat::RAD_NO_ATTACKER,
        damage,
        warhead,
    );

    let coord = crate::sim::projectile::ProjectileCoord::new(at.x, at.y, at.z);
    let flash = crate::sim::combat::CombatLightRequest::Impact {
        target_id: None,
        damage,
        warhead_ref: interner.intern(&rules.bridge_warheads.c4_name),
        coord,
        force_create: false,
        flags: 0,
    };
    call_follow_ups.push(crate::sim::world::CallFollowUp::Light(flash));

    call_follow_ups.damage(crate::sim::world::DamageNote::Area {
        impact: coord,
        damage,
        affects_tiberium: true,
        origin: (id, None, warhead),
    });
}

pub(crate) fn ares_hunter_seeker_parting_strike(
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    interner: &StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) {
    if !is_hunter_seeker(entities, interner, id, rules) {
        return;
    }
    let Some(target) = hunter_seeker_techno_target(entities, id) else {
        return;
    };
    if let Some((damage, warhead)) = hunter_seeker_weapon(entities, interner, id, rules) {
        hunter_seeker_strike(call_follow_ups, target, id, damage, warhead);
    }
}

fn hunter_seeker_weapon(
    entities: &EntityStore,
    interner: &StringInterner,
    id: u64,
    rules: &crate::rules::ruleset::RuleSet,
) -> Option<(i32, InternedId)> {
    let entity = entities.get(id)?;
    let object = interner.object_type(entity.type_ref(), rules)?;
    let weapon =
        crate::sim::combat::combat_weapon::primary_for_tier(object, entity.veterancy.rank())
            .and_then(|weapon| rules.weapon(weapon))?;
    let warhead = interner.get(weapon.warhead.as_deref()?)?;
    Some((weapon.damage, warhead))
}

fn hunter_seeker_strike(
    call_follow_ups: &mut CallFollowUps,
    victim: u64,
    attacker: u64,
    damage: i32,
    warhead: InternedId,
) {
    call_follow_ups.damage(crate::sim::world::DamageNote::Object(
        crate::sim::combat::EntityDamageEvent::direct_receiver(
            victim,
            damage,
            0,
            attacker,
            None,
            warhead,
            crate::sim::combat::ReceiverCallFlags {
                ignore_defenses: true,
                arg6: true,
            },
        ),
    ));
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::HunterSeekerHeight;
    use crate::rules::ini_parser::IniFile;
    use crate::rules::ruleset::RuleSet;
    use crate::sim::combat::TargetKind;
    use crate::sim::components::DriveCoord;
    use crate::sim::world::Simulation;

    #[test]
    fn ares_hunter_seeker_detonates_and_descends_inside_its_proximities() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nHunterSeekerDetonateProximity=100\nHunterSeekerDescendProximity=1000\n\
             [AircraftTypes]\n0=TEST\n[VehicleTypes]\n0=PREY\n\
             [TEST]\nHunterSeeker=yes\nStrength=100\nSpeed=10\n\
             Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n\
             [PREY]\nStrength=100\nSpeed=4\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let hunter = sim.spawn_object("TEST", "A", 10, 10, 0, &rules).unwrap();
        let prey = sim.spawn_object("PREY", "B", 20, 10, 0, &rules).unwrap();
        let height_at = |sim: &mut Simulation, dx: i32, target: Option<TargetKind>| {
            let entity = sim.substrate.entities.get_mut(hunter).unwrap();
            entity.attack_target.set_for_test(target);
            let at = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
            entity
                .locomotor
                .as_mut()
                .and_then(|locomotor| locomotor.fly_runtime_mut())
                .expect("the hunter flies")
                .hunt_destination(DriveCoord {
                    x: at.x + dx,
                    y: at.y,
                    z: 0,
                });
            crate::sim::hunter_seeker::ares_hunter_seeker_height(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                sim.session.binary_frame(),
                hunter,
                &rules,
            )
        };
        let prey_target = Some(TargetKind::Entity(prey));
        assert_eq!(
            height_at(&mut sim, 50, prey_target),
            HunterSeekerHeight::Detonate
        );
        assert_eq!(
            height_at(&mut sim, 50, Some(TargetKind::Cell(20, 10))),
            HunterSeekerHeight::Stock,
            "only a Techno target detonates"
        );
        assert!(matches!(
            height_at(&mut sim, 500, prey_target),
            HunterSeekerHeight::Level(level) if level >= 10
        ));
        assert_eq!(
            height_at(&mut sim, 5000, prey_target),
            HunterSeekerHeight::Stock
        );
        assert_eq!(
            height_at(&mut sim, 50, None),
            HunterSeekerHeight::Stock,
            "without a Target the hook does nothing"
        );
    }

    #[test]
    fn ares_hunter_seeker_looks_ahead_at_the_fixed_bridge_deck() {
        use crate::map::bridge_facts::{BRIDGE_FLAG_ANCHOR_SELF, BRIDGE_FLAG_STRUCTURAL};
        use crate::map::resolved_terrain::{ResolvedTerrainGrid, test_flat_cell};
        use crate::sim::movement::facing_class::FacingClass;
        use crate::util::fixed_math::SIM_ONE;

        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules = RuleSet::from_ini(&IniFile::from_str(
            "[General]\nHunterSeekerDescendProximity=1000\n\
             [AircraftTypes]\n0=TEST\n\
             [TEST]\nHunterSeeker=yes\nStrength=100\nSpeed=10\n\
             Locomotor={4A582746-9839-11D1-B709-00A024DDAFD1}\n",
        ))
        .unwrap();
        let mut sim = Simulation::new();
        let hunter = sim.spawn_object("TEST", "A", 10, 10, 0, &rules).unwrap();
        let entity = sim.substrate.entities.get_mut(hunter).unwrap();
        entity
            .attack_target
            .set_for_test(Some(TargetKind::Cell(15, 10)));
        entity.body_facing = FacingClass::new(0x3fff, 0);
        let at = crate::sim::movement::ground_pose::position_world_coord(&entity.position);
        let fly = entity
            .locomotor
            .as_mut()
            .and_then(|locomotor| locomotor.fly_runtime_mut())
            .expect("the hunter flies");
        fly.hunt_destination(DriveCoord {
            x: at.x + 5000,
            y: at.y,
            z: 0,
        });
        fly.set_current_speed_for_test(SIM_ONE);

        let terrain_with_deck = |fixed: bool| {
            let cells = (0..16)
                .flat_map(|ry| (0..16).map(move |rx| test_flat_cell(rx, ry)))
                .collect();
            let mut terrain = ResolvedTerrainGrid::from_cells(16, 16, cells);
            for (rx, ground) in [(10, 2), (11, 6)] {
                terrain.cell_mut_for_test(rx, 10).unwrap().level = ground;
                let anchor = terrain.native_cell_identity((rx as i16, 10));
                terrain.write_native_cell_flags(
                    anchor,
                    BRIDGE_FLAG_STRUCTURAL | BRIDGE_FLAG_ANCHOR_SELF,
                );
                if fixed {
                    terrain.set_authored_high_bridge_deck(anchor, 8);
                }
            }
            terrain
        };
        sim.install_resolved_terrain_for_new_map(terrain_with_deck(true));
        assert_eq!(
            crate::sim::hunter_seeker::ares_hunter_seeker_height(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                sim.session.binary_frame(),
                hunter,
                &rules
            ),
            HunterSeekerHeight::Stock,
            "rising ground beneath a level deck does not reset FlightLevel"
        );

        sim.install_resolved_terrain_for_new_map(terrain_with_deck(false));
        assert!(matches!(
            crate::sim::hunter_seeker::ares_hunter_seeker_height(
                sim.playfield_bounds(),
                sim.playfield_size_height(),
                &sim.substrate.entities,
                &sim.substrate.voxel_anims,
                &sim.interner,
                &sim.terrain_objects,
                sim.resolved_terrain.as_ref(),
                &sim.shared_cell_dummy,
                sim.session.binary_frame(),
                hunter,
                &rules
            ),
            HunterSeekerHeight::Level(_)
        ));
    }
}
