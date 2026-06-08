mod ares_survivors;

use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::FactoryType;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::occupancy::RawCellKey;
use crate::sim::passenger::clear_all_in_open_transport;
use crate::sim::rng::SimRng;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::foot_can_enter;
use crate::sim::world::owner_is_human;
use crate::sim::world::techno_select;
use crate::sim::world::terrain_cell_level;
use crate::sim::world::{
    FrameEffects, PlacementEvidence, RevealOutcome, RevealPosition, RevealRequest, Simulation,
    UninitContext,
};
use crate::util::fixed_math::SimFixed;
use crate::util::native_random::unit_draw_threshold;
use crate::util::native_x87::NativeF64Bits;

const SURVIVOR_REQUEST_X: i32 = 0x80;
const SURVIVOR_REQUEST_Y: i32 = 0xA4;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct HasBeenCaptured {
    set: bool,
}

impl HasBeenCaptured {

    pub(crate) const fn is_set(self) -> bool {
        self.set
    }

    pub(crate) fn mark(&mut self) {
        self.set = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, set: bool) {
        self.set = set;
    }
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
#[serde(transparent)]
pub(crate) struct NoSurvivor {
    set: bool,
}

impl NoSurvivor {

    pub(crate) const fn is_set(self) -> bool {
        self.set
    }

    pub(crate) fn mark(&mut self) {
        self.set = true;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_for_test(&mut self, set: bool) {
        self.set = set;
    }
}

pub(crate) fn foundation_cells(
    rx: u16,
    ry: u16,
    foundation: &crate::rules::foundation::Foundation,
) -> impl Iterator<Item = (u16, u16)> + '_ {
    foundation.cell_offsets().filter_map(move |(dx, dy)| {
        let x = u16::try_from(i32::from(rx) + i32::from(dx)).ok()?;
        let y = u16::try_from(i32::from(ry) + i32::from(dy)).ok()?;
        Some((x, y))
    })
}

fn crew_escapes(roll: u32, crew_escape: NativeF64Bits) -> bool {
    roll < unit_draw_threshold(f64::from_bits(crew_escape.bits()))
}

#[derive(Clone, Copy)]
enum CrewUnlimbo {

    Place {
        cell: (u16, u16),
        z: u8,
        raw_z: Option<i32>,
        request: (SimFixed, SimFixed),
        caller_places_first: bool,
    },

    Exact {
        rx: u16,
        ry: u16,
        z: u8,
        raw_z: Option<i32>,
        sub_x: SimFixed,
        sub_y: SimFixed,
        on_bridge: bool,
    },
}

impl CrewUnlimbo {

    fn cell_level(self) -> (u16, u16, u8) {
        match self {
            Self::Place { cell, z, .. } => (cell.0, cell.1, z),
            Self::Exact { rx, ry, z, .. } => (rx, ry, z),
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct DyingTransport {
    pub(crate) attacker: Option<u64>,
    pub(crate) ignore_defenses: bool,
    pub(crate) selected_by_player: bool,
}

impl Simulation {

    fn building_crew_type(
        interner: &StringInterner,
        scenario_rng: &mut SimRng,
        substrate: &ObjectSubstrate,
        houses: &Houses,
        rules: &RuleSet,
        building_id: u64,
    ) -> Option<String> {
        let entity = substrate.entities.get(building_id)?;
        let object = interner.object_type(entity.type_ref(), rules)?;
        let ares = rules.ares_form();
        if !ares && !object.crewed {
            return None;
        }
        let captured = entity.building.has_been_captured.is_set();
        let yard = object.factory_type() == Some(FactoryType::BuildingType);
        let house = houses.get(&entity.owner())?;
        if ares {

            let chance = object
                .crew_rules()
                .engineer_chance()
                .unwrap_or(if yard { 25 } else { 0 });
            if !captured
                && chance > 0
                && scenario_rng.next_range_u32_inclusive(0, 99) < chance as u32
            {
                return rules
                    .side_engineer(house.side_index())
                    .map(|value| value.map(str::to_owned))
                    .unwrap_or_else(|| rules.general.engineer_infantry.clone());
            }
            ares_techno_crew_type(
                scenario_rng,
                rules,
                entity,
                object,
                house,
                interner,
                &substrate.entities,
            )
        } else {
            let armed = crate::sim::combat::combat_weapon::is_armed(
                entity,
                object,
                &substrate.entities,
                rules,
                interner,
            );
            if !captured && scenario_rng.next_range_u32_inclusive(0, 99) < 25 && yard {
                return rules.general.engineer_infantry.clone();
            }
            techno_crew_type(scenario_rng, rules, house.side_index(), armed)
        }
    }

    pub fn building_survivor_count(&self, rules: &RuleSet, building_id: u64) -> i32 {
        building_survivor_count(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            rules,
            building_id,
        )
    }
}

pub fn building_survivor_count(
    entities: &crate::sim::entity_store::EntityStore,
    interner: &StringInterner,
    session: &ScenarioSession,
    houses: &Houses,
    rules: &RuleSet,
    building_id: u64,
) -> i32 {
    let Some(entity) = entities.get(building_id) else {
        return 0;
    };
    let Some(object) = interner.object_type(entity.type_ref(), rules) else {
        return 0;
    };
    if entity.building.no_survivor.is_set() || !object.crewed {
        return 0;
    }
    let Some(house) = houses.get(&entity.owner()) else {
        return 0;
    };
    let side_divisor = rules.side_survivor_divisor(house.side_index());
    let divisor = match side_divisor {
        Some(divisor) => divisor,
        None => match house.side_index() {
            0 => rules.general.allied_survivor_divisor,
            1 => rules.general.soviet_survivor_divisor,
            2 => rules.general.third_survivor_divisor,
            _ => return 0,
        },
    };

    if divisor == 0 || (side_divisor.is_some() && divisor < 0) {
        return 0;
    }
    let divisor = if entity.building.has_been_captured.is_set() {
        divisor.wrapping_add(divisor)
    } else {
        divisor
    };
    let Some(factors) = Simulation::house_cost_factors(houses, entity.owner()) else {
        return 0;
    };
    let refund = crate::sim::production::type_refund(
        rules,
        object,
        house,
        &factors,
        session.rule_policy(),
        false,
    );
    refund.checked_div(divisor).unwrap_or(0).clamp(1, 5)
}

impl Simulation {

    pub(crate) fn spawn_building_survivors(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        mut commit_cell_smudge: impl FnMut(&mut Simulation, (u16, u16)),
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(building_id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let owner = entity.owner();
        let origin = (entity.position.rx(), entity.position.ry());
        let captured = entity.building.has_been_captured.is_set();
        let cells: Vec<_> = foundation_cells(origin.0, origin.1, &object.foundation).collect();

        let c4_source = entity
            .building
            .pending_c4_detonation
            .pending()
            .and_then(|pending| pending.source_entity_id());
        let chance_max = if c4_source.is_some() { 1 } else { 2 } + if captured { 6 } else { 0 };
        let mut count = building_survivor_count(
            &self.substrate.entities,
            &self.interner,
            &self.session,
            &self.houses,
            rules,
            building_id,
        );

        if rules.ares_form() {
            self.ares_kill_tunnel_feet_if_last(
                building_id,
                c4_source,
                crate::sim::world::UninitContext::new(rules).with_effects(effects),
            );
        }

        let cursor = self.eject_absorbed_passengers(
            rules,
            registry,
            building_id,
            c4_source,
            &cells,
            effects,
        );

        if count == 0 {
            return;
        }
        for &cell in cells.iter().skip(cursor) {

            if !self
                .houses
                .get(&owner)
                .is_some_and(|house| house.is_to_die())
                && count > 0
                && self.scenario_rng.next_range_u32_inclusive(0, chance_max) == 1
                && let Some(crew) = Self::building_crew_type(
                    &self.interner,
                    &mut self.scenario_rng,
                    &self.substrate,
                    &self.houses,
                    rules,
                    building_id,
                )
                && self.spawn_building_survivor(
                    rules,
                    registry,
                    &crew,
                    building_id,
                    cell,
                    c4_source,
                    effects,
                )
            {
                count -= 1;
            }
            commit_cell_smudge(self, cell);
        }
    }

    fn spawn_building_survivor(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        crew: &str,
        building_id: u64,
        cell: (u16, u16),
        c4_source: Option<u64>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(building) = self.substrate.entities.get(building_id) else {
            return false;
        };
        let owner = building.owner();

        let has_buildup = rules.has_buildup(self.interner.resolve(building.type_ref()));
        let unlimbo = survivor_unlimbo(self.resolved_terrain.as_ref(), cell);
        let (_, _, z) = unlimbo.cell_level();
        let Some(id) = self.construct_crew_limbo(rules, crew, owner, cell, z, effects) else {
            return false;
        };
        if has_buildup && rules.object(crew).is_some_and(|object| object.nominal()) {
            self.substrate
                .entities
                .get_mut(id)
                .expect("constructed building crew")
                .mark_nominal_survivor();
        }

        let placed = self.with_object_placement_scope(|sim| {
            if !sim.unlimbo_crew(rules, id, unlimbo, None, effects) {
                sim.discard_constructed_limbo(id, rules, effects);
                return false;
            }
            let strength = rules.object(crew).map_or(0, |object| object.strength);
            let health = sim.scenario_rng.next_range_i32_inclusive(5, strength);
            sim.substrate.set_crew_health(id, health);
            sim.scatter_crew(rules, registry, id, effects);

            let enemy_planter = c4_source.filter(|&planter| {
                sim.substrate.entities.get(planter).is_some_and(|planter| {
                    !sim.house_alliances
                        .is_allied(&sim.interner, owner, planter.owner())
                })
            });
            let mission = if enemy_planter.is_some() {
                MissionType::Attack
            } else if owner_is_human(&sim.session, &sim.houses, owner) {
                MissionType::Move
            } else {
                MissionType::Hunt
            };
            sim.substrate.queue_crew_mission(id, mission);
            if let Some(planter) = enemy_planter {

                let target = Some(crate::sim::combat::TargetKind::Entity(planter));
                let stored = crate::sim::mission::concrete_effects::assign_target_stored(
                    &sim.substrate.entities,
                    sim.terrain_objects.objects(),
                    id,
                    target,
                    Some((rules, &sim.interner)),
                );
                if let Some(survivor) = sim.substrate.entities.get_mut(id) {
                    crate::sim::mission::concrete_effects::represented_assign_target_admitted(
                        survivor,
                        target,
                        stored,
                        rules.ares_form(),
                        rules.npatch_fixes(),
                    );
                }
            }
            true
        });

        placed
    }

    pub(crate) fn eject_absorbed_passengers(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        killer: Option<u64>,
        cells: &[(u16, u16)],
        effects: &mut FrameEffects<'_>,
    ) -> usize {
        let Some(building) = self.substrate.entities.get(building_id) else {
            return 0;
        };

        let no_survivor = building.building.no_survivor.is_set();
        let absorbs = self
            .object_type(building.type_ref(), rules)
            .is_some_and(|object| object.absorbs_passengers());
        let mut cursor = 0;
        if !absorbs {
            return cursor;
        }
        while let Some((passenger, _)) = self
            .substrate
            .entities
            .get_mut(building_id)
            .and_then(|building| building.passenger_role_mut().cargo_mut())
            .and_then(|cargo| cargo.unload_first())
        {
            let cell = cells.get(cursor).copied();
            cursor += 1;
            self.eject_absorbed_passenger(
                rules,
                registry,
                building_id,
                passenger,
                cell,
                no_survivor,
                killer,
                effects,
            );
        }
        cursor
    }

    fn eject_absorbed_passenger(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        passenger: u64,
        cell: Option<(u16, u16)>,
        no_survivor: bool,
        killer: Option<u64>,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(infantry) = self
            .substrate
            .entities
            .get(passenger)
            .map(|entity| entity.category() == EntityCategory::Infantry)
        else {
            return;
        };

        self.with_object_placement_scope(|sim| {
            if infantry {
                let cell = cell.map_or(RawCellKey::Dummy, |(x, y)| RawCellKey::Real(x, y));
                let _overwritten = Self::place_infantry_in_ground_key(
                    &sim.interner,
                    &mut sim.scenario_rng,
                    &sim.substrate,
                    rules,
                    cell,
                    crate::sim::components::DriveCoord {
                        x: SURVIVOR_REQUEST_X,
                        y: SURVIVOR_REQUEST_Y,
                        z: 0,
                    },
                );
            }
            let Some(building) = sim.substrate.entities.get(building_id) else {
                return;
            };
            let owner = building.owner();
            let on_bridge = building.on_bridge();

            let frame = sim.session.binary_frame();
            let facing = building.body_facing_dir(frame);
            let requested = building.position;
            let positioned = if infantry && !no_survivor {
                sim.infantry_unlimbo_position(requested, rules)
            } else {
                Some(requested)
            };
            let spot_offset = infantry.then(|| {
                let position = positioned.unwrap_or(requested);
                (position.sub_x(), position.sub_y())
            });

            if let Some(entity) = sim.substrate.entities.get_mut(passenger) {
                entity.passenger_role_mut().clear_carrier_relation();
                entity.on_bridge.store(on_bridge);
                match spot_offset {
                    Some((sub_x, sub_y)) => entity.seldom.sub_cell.hold_offset(sub_x, sub_y),
                    None => entity.seldom.sub_cell.release(),
                }
            }
            let revealed = !no_survivor
                && positioned.is_some_and(|position| {
                    matches!(
                        sim.try_reveal_entity_with_context(
                            passenger,
                            RevealRequest {
                                position,
                                placement: PlacementEvidence::MarkSucceeded,
                                logic_eligible: true,
                            },
                            UninitContext::new(rules)
                                .with_effects(effects)
                                .with_unlimbo_facing(Some(facing)),
                        ),
                        RevealOutcome::Revealed { .. }
                    )
                });
            if !revealed {
                sim.record_kill_and_uninit(
                    passenger,
                    killer,
                    UninitContext::new(rules).with_effects(effects),
                );
                return;
            }

            Self::restore_absorbed_infantry_tracking(
                &mut sim.substrate,
                &mut sim.houses,
                passenger,
            );
            if infantry {
                sim.scatter_crew(rules, registry, passenger, effects);
            }
            if !owner_is_human(&sim.session, &sim.houses, owner) {
                sim.substrate
                    .queue_crew_mission(passenger, MissionType::Hunt);
            }
        });
    }

    pub(crate) fn spawn_vehicle_crew(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        prevent_escape: bool,
        selected_by_player: bool,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(entity) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let Some(object) = self.object_type(entity.type_ref(), rules) else {
            return;
        };
        let captor_type = entity.seldom.capture_infantry_type_index.get();
        if captor_type == -1 && (prevent_escape || !object.crewed || object.passengers != 0) {
            return;
        }
        let owner = entity.owner();
        let armed = crate::sim::combat::combat_weapon::is_armed(
            entity,
            object,
            &self.substrate.entities,
            rules,
            &self.interner,
        );
        let on_bridge = entity.on_bridge();
        let position = entity.position;
        let Some(side) = self.houses.get(&owner).map(|house| house.side_index()) else {
            return;
        };

        let world_xy = crate::sim::movement::ground_pose::position_world_xy(&position);
        let floor = crate::sim::movement::ground_pose::ground_surface_z_at(
            world_xy,
            false,
            self.resolved_terrain.as_ref(),
            self.path_grid(),
        );
        let off_floor = on_bridge
            || position
                .exact_z_leptons()
                .zip(floor)
                .is_some_and(|(z, floor)| z != floor);
        let unlimbo = if off_floor {
            CrewUnlimbo::Exact {
                rx: position.rx(),
                ry: position.ry(),
                z: position.z(),
                raw_z: position.exact_z_leptons(),
                sub_x: position.sub_x(),
                sub_y: position.sub_y(),
                on_bridge,
            }
        } else {
            CrewUnlimbo::Place {
                cell: (position.rx(), position.ry()),
                z: position.z(),
                raw_z: position.exact_z_leptons(),
                request: (position.sub_x(), position.sub_y()),
                caller_places_first: false,
            }
        };

        let crew = if captor_type != -1 {
            rules
                .type_array_at(
                    crate::rules::object_type::ObjectCategory::Infantry,
                    captor_type,
                )
                .map(|object| object.id.clone())
        } else {
            let roll = self.scenario_rng.next_range_u32_inclusive(0, 0x7FFF_FFFE);
            if !crew_escapes(roll, rules.general.crew_escape) {
                return;
            }
            techno_crew_type(&mut self.scenario_rng, rules, side, armed)
        };
        let Some(crew) = crew else {
            return;
        };
        let Some(id) = self.construct_crew(rules, &crew, owner, unlimbo, effects) else {
            return;
        };

        let strength = rules.object(&crew).map_or(0, |object| object.strength);
        let health = self.scenario_rng.next_range_i32_inclusive(5, strength / 2);
        self.substrate.set_crew_health(id, health);
        self.scatter_crew(rules, registry, id, effects);
        let mission = if owner_is_human(&self.session, &self.houses, owner) {
            MissionType::Guard
        } else {
            MissionType::Hunt
        };
        self.substrate.queue_crew_mission(id, mission);
        if selected_by_player {

            techno_select(
                &mut self.substrate.entities,
                &mut self.substrate.call_follow_ups,
                &self.interner,
                &self.session,
                &self.fog,
                &self.house_alliances,
                &mut self.lifecycle_outputs,
                &self.houses,
                id,
                UninitContext::new(rules).with_effects(effects),
            );
            self.apply_call_follow_ups(rules, effects);
        }

        self.trigger_runtime.transfer_object_tag(unit_id, id);

    }

    pub(crate) fn release_dying_unit_passengers(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        dying: DyingTransport,
        effects: &mut FrameEffects<'_>,
    ) {
        let Some(unit) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let (crashable, open_topped) = self
            .object_type(unit.type_ref(), rules)
            .map_or((false, false), |object| {
                (object.crashable, object.open_topped)
            });
        let height = crate::sim::movement::air_movement::current_fly_height(
            unit,
            self.resolved_terrain.as_ref(),
        );

        if open_topped {
            clear_all_in_open_transport(&mut self.substrate.entities, unit_id);
        }
        if height > 0xD0 {
            self.kill_passengers(
                unit_id,
                dying.attacker,
                UninitContext::new(rules).with_effects(effects),
            );
        }

        if crashable && height > 0 {
            return;
        }

        while crate::sim::passenger::depart_cargo_head(
            self,
            rules,
            unit_id,
            crate::sim::passenger::DepartureRoute::DeathEscape,
            |sim, passenger, effects| {
                sim.escape_dying_unit(rules, registry, unit_id, passenger, dying, effects);
                Ok(())
            },
            effects,
        )
        .is_ok()
        {}
    }

    fn escape_dying_unit(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        unit_id: u64,
        passenger: u64,
        dying: DyingTransport,
        effects: &mut FrameEffects<'_>,
    ) {
        use crate::sim::movement::ground_pose::{ground_surface_z_at, position_world_coord};

        let Some(entity) = self.substrate.entities.get_mut(passenger) else {
            return;
        };
        if entity.passenger_role().inside_transport_id() == Some(unit_id) {
            entity.passenger_role_mut().clear_carrier_relation();
        }
        let infantry = entity.category() == EntityCategory::Infantry;
        let passenger_owner = entity.owner();
        let Some(unit) = self.substrate.entities.get(unit_id) else {
            return;
        };
        let frame = self.session.binary_frame();
        let unit_owner = unit.owner();
        let on_bridge = unit.on_bridge();
        let dropped_as_bomb = unit.was_dropped_as_bomb();
        let (rx, ry, unit_z) = (unit.position.rx(), unit.position.ry(), unit.position.z());
        let (sub_x, sub_y) = (unit.position.sub_x(), unit.position.sub_y());
        let location = position_world_coord(&unit.position);

        let facing = unit.body_facing_dir(frame);
        let open_topped = self
            .object_type(unit.type_ref(), rules)
            .is_some_and(|object| object.open_topped);

        let code = match self.resolved_terrain.as_ref() {
            Some(terrain) => {
                let cell = terrain.native_cell_identity((rx as i16, ry as i16));
                foot_can_enter(
                    self.playfield_bounds(),
                    self.object_placement_scope_depth(),
                    &self.substrate.occupancy,
                    &self.substrate.raw_cell_occupation,
                    &self.substrate.entities,
                    &self.interner,
                    &self.terrain_objects,
                    &self.session,
                    &self.debug_tools,
                    &self.fog,
                    &self.house_alliances,
                    &self.team_script_vm,
                    &self.houses,
                    self.resolved_terrain.as_ref(),
                    self.overlay_grid.as_ref(),
                    &self.ares_firestorm,
                    passenger,
                    cell,
                    crate::sim::movement::infantry_entry::InfantryEntryArgs::REPAIR,
                    rules,
                )
            }
            None => Err("no map cells".into()),
        };
        let admitted = match code {
            Ok(code) => matches!(code, 0 | 2),
            Err(cause) => {
                log::debug!("passenger {passenger} of dying unit {unit_id} cannot enter: {cause}");
                false
            }
        };

        if let Some(entity) = self.substrate.entities.get_mut(passenger) {
            entity.on_bridge.store(on_bridge);
        }

        if dying.ignore_defenses || dropped_as_bomb || !admitted {
            self.record_kill_and_uninit(
                passenger,
                dying.attacker,
                UninitContext::new(rules).with_effects(effects),
            );
            return;
        }

        self.with_object_placement_scope(|sim| {

            let terrain = sim.resolved_terrain.as_ref();
            let path_grid = sim.path_grid();
            let level = terrain
                .and_then(|terrain| terrain.cell(rx, ry))
                .map_or(0, |cell| cell.level);
            let coord_z = if on_bridge {
                location.z
            } else {
                let centre = [i32::from(rx) * 256 + 128, i32::from(ry) * 256 + 128];
                ground_surface_z_at(centre, false, terrain, path_grid).unwrap_or(location.z)
            };
            let floor = ground_surface_z_at([location.x, location.y], false, terrain, path_grid);
            let unlimbo = if infantry && floor == Some(coord_z) {
                CrewUnlimbo::Place {
                    cell: (rx, ry),
                    z: level,
                    raw_z: Some(coord_z),
                    request: (sub_x, sub_y),
                    caller_places_first: false,
                }
            } else {
                CrewUnlimbo::Exact {
                    rx,
                    ry,
                    z: if on_bridge { unit_z } else { level },
                    raw_z: Some(coord_z),
                    sub_x,
                    sub_y,
                    on_bridge,
                }
            };
            if let Some(locomotor) = sim
                .substrate
                .entities
                .get_mut(passenger)
                .and_then(|entity| entity.locomotor.as_mut())
            {
                locomotor.store_ground_layer(false);
            }

            if !sim.unlimbo_crew(rules, passenger, unlimbo, Some(facing), effects) {
                sim.record_kill_and_uninit(
                    passenger,
                    dying.attacker,
                    UninitContext::new(rules).with_effects(effects),
                );
                return;
            }

            if let Some(entity) = sim.substrate.entities.get_mut(passenger) {
                entity.passenger_role_mut().clear_transporter();
            }

            if open_topped && passenger_owner != unit_owner {
                let _ = sim.assign_target_represented(passenger, None, rules, effects);
            }

            sim.scatter_crew(rules, registry, passenger, effects);

            if !owner_is_human(&sim.session, &sim.houses, passenger_owner) {
                match sim.team_script_vm.team_of(unit_id) {
                    Some(team_id) => {
                        sim.team_add_member(team_id, passenger, false, rules, effects);
                    }
                    None => sim
                        .substrate
                        .queue_crew_mission(passenger, MissionType::Hunt),
                }
            }

            if dying.selected_by_player {
                techno_select(
                    &mut sim.substrate.entities,
                    &mut sim.substrate.call_follow_ups,
                    &sim.interner,
                    &sim.session,
                    &sim.fog,
                    &sim.house_alliances,
                    &mut sim.lifecycle_outputs,
                    &sim.houses,
                    passenger,
                    UninitContext::new(rules).with_effects(effects),
                );
                sim.apply_call_follow_ups(rules, effects);
            }
        });
    }

    fn construct_crew(
        &mut self,
        rules: &RuleSet,
        crew: &str,
        owner: InternedId,
        unlimbo: CrewUnlimbo,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        let (rx, ry, z) = unlimbo.cell_level();
        let id = self.construct_crew_limbo(rules, crew, owner, (rx, ry), z, effects)?;
        if !self.unlimbo_crew(rules, id, unlimbo, None, effects) {
            self.discard_constructed_limbo(id, rules, effects);
            return None;
        }
        Some(id)
    }

    fn construct_crew_limbo(
        &mut self,
        rules: &RuleSet,
        crew: &str,
        owner: InternedId,
        cell: (u16, u16),
        z: u8,
        effects: &mut FrameEffects<'_>,
    ) -> Option<u64> {
        self.construct_object_limbo_at_height(crew, owner, cell.0, cell.1, 0, z, rules, effects)
    }

    fn unlimbo_crew(
        &mut self,
        rules: &RuleSet,
        id: u64,
        unlimbo: CrewUnlimbo,
        facing: Option<u8>,
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let infantry = self
            .substrate
            .entities
            .get(id)
            .is_some_and(|entity| entity.category() == EntityCategory::Infantry);
        let (rx, ry, z) = unlimbo.cell_level();
        let requested_z = match unlimbo {
            CrewUnlimbo::Place { raw_z, .. } | CrewUnlimbo::Exact { raw_z, .. } => raw_z,
        };
        let (holds_spot, sub_x, sub_y, on_bridge) = match unlimbo {
            CrewUnlimbo::Place {
                cell,
                mut request,
                caller_places_first,
                ..
            } => {
                debug_assert!(infantry, "only an infantryman places in a cell");
                if caller_places_first {

                    let Some(spot) = Self::place_infantry_in_ground_cell(
                        &self.interner,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &self.resolved_terrain,
                        rules,
                        crate::sim::components::DriveCoord {
                            x: (i32::from(cell.0) << 8).wrapping_add(request.0.to_num::<i32>()),
                            y: (i32::from(cell.1) << 8).wrapping_add(request.1.to_num::<i32>()),
                            z: 0,
                        },
                    ) else {
                        return false;
                    };
                    request = crate::util::lepton::subcell_lepton_offset(Some(spot));
                }

                let Some(position) = self.infantry_unlimbo_position(
                    RevealPosition::new(cell.0, cell.1, z, requested_z, request.0, request.1),
                    rules,
                ) else {
                    return false;
                };
                (true, position.sub_x(), position.sub_y(), false)
            }
            CrewUnlimbo::Exact {
                sub_x,
                sub_y,
                on_bridge,
                ..
            } => (infantry, sub_x, sub_y, on_bridge),
        };
        if let Some(entity) = self.substrate.entities.get_mut(id) {
            if holds_spot {
                entity.seldom.sub_cell.hold_offset(sub_x, sub_y);
            } else {
                entity.seldom.sub_cell.release();
            }

            entity.on_bridge.store(on_bridge);
        }
        let facing = facing.or_else(|| {
            self.substrate
                .entities
                .get(id)
                .map(|entity| entity.body_facing_dir(self.session.binary_frame()))
        });
        let outcome = self.try_reveal_entity_with_context(
            id,
            RevealRequest {
                position: RevealPosition::new(rx, ry, z, requested_z, sub_x, sub_y),
                placement: PlacementEvidence::MarkSucceeded,
                logic_eligible: true,
            },
            UninitContext::new(rules)
                .with_effects(effects)
                .with_unlimbo_facing(facing),
        );
        matches!(outcome, RevealOutcome::Revealed { .. })
    }
}

fn survivor_unlimbo(terrain: Option<&ResolvedTerrainGrid>, cell: (u16, u16)) -> CrewUnlimbo {
    let z = terrain_cell_level(terrain, cell.0, cell.1).unwrap_or(0);
    CrewUnlimbo::Place {
        cell,
        z,
        raw_z: None,
        request: (
            SimFixed::from_num(SURVIVOR_REQUEST_X),
            SimFixed::from_num(SURVIVOR_REQUEST_Y),
        ),
        caller_places_first: true,
    }
}

impl Simulation {

    pub(crate) fn spawn_sale_crew(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        building_id: u64,
        count: i32,
        cells: &[(u16, u16)],
        effects: &mut FrameEffects<'_>,
    ) -> bool {
        let Some(owner) = self
            .substrate
            .entities
            .get(building_id)
            .map(|entity| entity.owner())
        else {
            return false;
        };

        let Some(last) = i32::try_from(cells.len())
            .ok()
            .and_then(|count| count.checked_sub(1))
            .filter(|&last| last >= 0)
        else {
            return false;
        };
        let is_engineer = |crew: &str| rules.object(crew).is_some_and(|object| object.engineer);
        let ares = rules.ares_form();
        let mut engineer_picked = false;
        let mut spawned = false;
        for _ in 0..count {
            let Some(crew) = Self::building_crew_type(
                &self.interner,
                &mut self.scenario_rng,
                &self.substrate,
                &self.houses,
                rules,
                building_id,
            ) else {
                continue;
            };

            let crew = if ares {
                if engineer_picked && is_engineer(&crew) {
                    let mut repick = None;
                    for _ in 0..9 {
                        let Some(next) = Self::building_crew_type(
                            &self.interner,
                            &mut self.scenario_rng,
                            &self.substrate,
                            &self.houses,
                            rules,
                            building_id,
                        ) else {
                            break;
                        };
                        if !is_engineer(&next) {
                            repick = Some(next);
                            break;
                        }
                    }
                    let Some(crew) = repick else {
                        continue;
                    };
                    crew
                } else {
                    crew
                }
            } else {
                let mut crew = crew;
                while engineer_picked && is_engineer(&crew) {
                    match Self::building_crew_type(
                        &self.interner,
                        &mut self.scenario_rng,
                        &self.substrate,
                        &self.houses,
                        rules,
                        building_id,
                    ) {
                        Some(next) => crew = next,
                        None => break,
                    }
                }
                crew
            };
            if is_engineer(&crew) {
                engineer_picked = true;
            }
            let Some(id) = self.construct_crew_limbo(rules, &crew, owner, cells[0], 0, effects)
            else {
                continue;
            };

            let escaped = self.with_object_placement_scope(|sim| {
                let pick = sim.scenario_rng.next_range_i32_inclusive(0, last);
                let cell = cells[pick as usize];
                if !sim.unlimbo_crew(
                    rules,
                    id,
                    survivor_unlimbo(sim.resolved_terrain.as_ref(), cell),
                    None,
                    effects,
                ) {
                    sim.discard_constructed_limbo(id, rules, effects);
                    return false;
                }

                let nominal = sim
                    .substrate
                    .entities
                    .get(id)
                    .and_then(|entity| sim.object_type(entity.type_ref(), rules))
                    .is_some_and(|object| object.nominal());
                if nominal {
                    sim.substrate
                        .entities
                        .get_mut(id)
                        .expect("successfully revealed sale crew")
                        .mark_nominal_survivor();
                }
                true
            });
            if escaped {
                self.scatter_crew(rules, registry, id, effects);
                self.with_object_placement_scope(|sim| {
                    sim.substrate.queue_crew_mission(id, MissionType::Move)
                });

                spawned = true;
            }
        }
        spawned
    }

    fn scatter_crew(
        &mut self,
        rules: &RuleSet,
        registry: Option<&OverlayTypeRegistry>,
        id: u64,
        effects: &mut FrameEffects<'_>,
    ) {
        if let Err(cause) = self.scatter(
            id,
            None,
            crate::sim::movement::ScatterFlags::new(true, false),
            rules,
            registry,
            effects,
        ) {
            log::debug!("crew {id} did not scatter: {cause}");
        }
    }
}

fn techno_crew_type(rng: &mut SimRng, rules: &RuleSet, side: i32, armed: bool) -> Option<String> {
    let general = &rules.general;
    let technician = match rules.side_technician(side) {
        Some(value) => value.map(str::to_owned),
        None => general.technician.clone(),
    };
    if side == -1 {
        return technician;
    }
    let crew = match rules.side_crew(side) {
        Some(value) => value.map(str::to_owned),
        None => match side {
            0 => general.allied_crew.clone(),
            1 => general.soviet_crew.clone(),
            2 => general.third_crew.clone(),
            _ => general.technician.clone(),
        },
    };
    if armed && rng.next_range_u32_inclusive(0, 99) < 15 {
        return technician;
    }
    crew
}

fn ares_techno_crew_type(
    rng: &mut SimRng,
    rules: &RuleSet,
    entity: &crate::sim::game_entity::GameEntity,
    object: &crate::rules::object_type::ObjectType,
    house: &crate::sim::house_state::HouseState,
    interner: &StringInterner,
    entities: &crate::sim::entity_store::EntityStore,
) -> Option<String> {
    if !object.crewed {
        return None;
    }
    let side_index = house.side_index();
    let technician = rules
        .side_technician(side_index)
        .map(|value| value.map(str::to_owned))
        .unwrap_or_else(|| rules.general.technician.clone());

    if rules
        .country_side_index_raw(interner.resolve(house.house_type_id()))
        .unwrap_or(-1)
        < 0
    {
        return technician;
    }
    let chance = object.crew_rules().technician_chance().unwrap_or_else(|| {
        if entity.category().is_foot() {
            0
        } else if crate::sim::combat::combat_weapon::is_armed(
            entity, object, entities, rules, interner,
        ) {
            15
        } else {
            0
        }
    });
    if chance > 0 && rng.next_range_u32_inclusive(0, 99) < chance as u32 {
        return technician;
    }
    if let Some(pilot) = object.crew_rules().pilot_for_side(side_index) {
        return Some(pilot.to_owned());
    }
    rules
        .side_crew(side_index)
        .map(|value| value.map(str::to_owned))
        .unwrap_or_else(|| rules.general.technician.clone())
}

impl crate::sim::world::ObjectSubstrate {

    fn set_crew_health(&mut self, id: u64, health: i32) {
        if let Some(entity) = self.entities.get_mut(id) {
            entity.health.set(health);
        }
    }
    fn queue_crew_mission(&mut self, id: u64, mission: MissionType) {
        if let Some(entity) = self.entities.get_mut(id) {
            crate::sim::mission::authority::queue_entity_mission_deferred(
                entity,
                MissionId::from_known(mission),
            );
        }
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "crew_survival_tests.rs"]
mod tests;
