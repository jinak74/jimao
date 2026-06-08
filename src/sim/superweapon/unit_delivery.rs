use super::targeting::on_map;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::object_type::ObjectCategory;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::DeliveryType;
use crate::rules::superweapon_type::{DeliveryOwner, SuperWeaponType};
use crate::sim::cell_rect::PlayfieldBounds;
use crate::sim::components::DriveCoord;
use crate::sim::find_nearby_cell::nearby_passable_cell;
use crate::sim::houses::Houses;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::mission::{MissionId, MissionType};
use crate::sim::powered_by::ares_is_powered;
use crate::sim::vehicle_theft::ares_is_operated;
use crate::sim::world::Simulation;
use crate::sim::world::house_kind;
use crate::sim::world::{FrameEffects, SimSoundEvent};
use std::hash::{Hash, Hasher};

#[cfg(all(test, tests_sim_superweapon))]
#[path = "unit_delivery_tests.rs"]
mod tests;

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
struct PendingDelivery {
    sw_type: InternedId,
    owner: InternedId,
    cell: (u16, u16),
    issued_frame: u32,
    due_frame: u32,
    types: Vec<DeliveryType>,
    base_normal: bool,
    activation_sound: Option<String>,
}

#[derive(Debug, Default, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct UnitDeliveryState {
    pending: Vec<PendingDelivery>,
}

impl UnitDeliveryState {
    pub(crate) fn hash_state(&self, hasher: &mut impl Hasher) {
        if !self.pending.is_empty() {
            b"unit-delivery-v1".hash(hasher);
            self.hash(hasher);
        }
    }

    pub(crate) fn validate_ares_compatibility(&self, ares: bool) -> Result<(), &'static str> {
        if !ares && !self.pending.is_empty() {
            return Err("pending deliveries require a game Ares plays in");
        }
        Ok(())
    }

    pub(crate) fn validate(
        &self,
        interner: &StringInterner,
        houses: &Houses,
    ) -> Result<(), &'static str> {
        if self.pending.iter().any(|delivery| {
            !houses.contains_key(&delivery.owner)
                || delivery.types.is_empty()
                || interner.try_resolve(delivery.sw_type).is_none()
                || delivery.due_frame.wrapping_sub(delivery.issued_frame) > i32::MAX as u32
        }) {
            return Err(
                "pending delivery has an invalid owner, launch identity, payload or deadline",
            );
        }
        Ok(())
    }
}

#[cfg(test)]
#[test]
fn a_game_without_ares_rejects_pending_unit_delivery_state() {
    let mut sim = Simulation::with_seed(0);
    let owner = sim.interner.intern("Americans");
    let sw_type = sim.interner.intern("Delivery");
    sim.houses
        .register(crate::sim::house_state::HouseState::new(
            owner, 0, None, true, 0, 10,
        ));
    let mut state = UnitDeliveryState::default();
    assert!(state.validate_ares_compatibility(false).is_ok());
    state.pending.push(PendingDelivery {
        sw_type,
        owner,
        cell: (20, 20),
        issued_frame: 0,
        due_frame: 20,
        types: vec![DeliveryType {
            category: crate::rules::object_type::ObjectCategory::Vehicle,
            id: "MTNK".into(),
        }],
        base_normal: true,
        activation_sound: None,
    });
    assert_eq!(
        state.validate_ares_compatibility(false),
        Err("pending deliveries require a game Ares plays in")
    );
    assert!(state.validate_ares_compatibility(true).is_ok());
    assert!(state.validate(&sim.interner, &sim.houses).is_ok());
}

fn delivery_owner(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    invoker: InternedId,
    owner: DeliveryOwner,
) -> Option<InternedId> {

    use crate::rules::ares_warhead::HouseSelector;
    let selector = match owner {
        DeliveryOwner::Invoker => HouseSelector::Invoker,
        DeliveryOwner::Civilian => HouseSelector::Civilian,
        DeliveryOwner::Neutral => HouseSelector::Neutral,
        DeliveryOwner::Special => HouseSelector::Special,
    };
    house_kind(
        interner,
        houses,
        selector,
        None,
        houses.contains_key(&invoker).then_some(invoker),
        None,
        None,
        rules,
        None,
    )
}

pub(crate) fn admits(
    playfield_bounds: Option<PlayfieldBounds>,
    interner: &StringInterner,
    houses: &Houses,
    terrain: Option<&ResolvedTerrainGrid>,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) -> bool {
    on_map(playfield_bounds, terrain, cell) && configured(interner, houses, rules, owner, sw)
}

pub(crate) fn configured(
    interner: &StringInterner,
    houses: &Houses,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
) -> bool {
    rules.ares_form()
        && !sw.pre_click
        && !sw.post_click
        && !sw.use_charge_drain
        && sw.unit_delivery.as_ref().is_some_and(|delivery| {
            !delivery.types.is_empty()
                && delivery_owner(interner, houses, rules, owner, delivery.owner).is_some()
                && delivery
                    .types
                    .iter()
                    .all(|ty| rules.object_in_category(ty.category, &ty.id).is_some())
        })
}

pub(crate) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(config) = sw.unit_delivery.as_ref() else {
        return false;
    };
    let Some(delivery_house) =
        delivery_owner(&sim.interner, &sim.houses, rules, owner, config.owner)
    else {
        return false;
    };

    let deferment = rules
        .super_weapon_metadata(&sw.id)
        .and_then(|metadata| metadata.launch().deferment())
        .filter(|frames| *frames >= 0)
        .unwrap_or(20);
    let frame = sim.session.binary_frame();
    let request = PendingDelivery {
        sw_type,
        owner: delivery_house,
        cell,
        issued_frame: frame,
        due_frame: frame.wrapping_add(deferment as u32),
        types: config.types.clone(),
        base_normal: config.base_normal,
        activation_sound: config.activation_sound.clone(),
    };
    if deferment == 0 {
        apply(sim, rules, request, registry, effects);
    } else {
        sim.unit_deliveries.pending.push(request);
    }
    true
}

pub(crate) fn tick(
    sim: &mut Simulation,
    rules: &RuleSet,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let pending = std::mem::take(&mut sim.unit_deliveries.pending);
    let mut retained = Vec::new();

    for request in pending.into_iter().rev() {
        if sim.session.binary_frame().wrapping_sub(request.due_frame) as i32 >= 0 {
            apply(sim, rules, request, registry, effects);
        } else {
            retained.push(request);
        }
    }
    retained.reverse();
    retained.append(&mut sim.unit_deliveries.pending);
    sim.unit_deliveries.pending = retained;
}

fn apply(
    sim: &mut Simulation,
    rules: &RuleSet,
    request: PendingDelivery,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {

    sim.sound_events
        .emit(SimSoundEvent::AresSuperWeaponActivated {
            owner: request.owner,
            sw_type: request.sw_type,
        });
    if !sim.houses.contains_key(&request.owner) {
        return;
    }

    if let Some(sound) = request.activation_sound.as_ref() {
        let ground = crate::sim::projectile::cell_ground_coord(
            sim.resolved_terrain.as_ref(),
            request.cell.0,
            request.cell.1,
        );
        sim.sound_events.emit(SimSoundEvent::voc_at_world_coord(
            rules.sound_name(sound),
            crate::sim::anim_class::AnimWorldCoord {
                x: ground.x,
                y: ground.y,
                z: ground.z,
            },
        ));
    }
    for payload in &request.types {
        place(sim, rules, &request, payload, registry, effects);
    }
}

fn place(
    sim: &mut Simulation,
    rules: &RuleSet,
    request: &PendingDelivery,
    payload: &DeliveryType,
    registry: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) {
    let Some(ty) = rules.object_in_category(payload.category, &payload.id) else {
        return;
    };

    if rules
        .object(&payload.id)
        .is_none_or(|object| object.category != ty.category)
    {
        return;
    }
    let Some(id) = sim.construct_object_limbo_at_height(
        &payload.id,
        request.owner,
        request.cell.0,
        request.cell.1,
        0,
        0,
        rules,
        effects,
    ) else {
        return;
    };

    if let Some(entity) = sim.substrate.entities.get_mut(id) {
        entity.set_unit_delivery_base_normal(request.base_normal);
    }

    use crate::rules::locomotor_type::{MovementZone, SpeedType};
    use crate::sim::find_nearby_cell::{
        NearbyArgs, NearbyFootprint, NearbySearchOptions, PassabilityArgs,
    };
    let building = payload.category == ObjectCategory::Building;
    let (width, height) = if building {
        let (width, _) = ty.foundation.dimensions();
        (
            i32::from(width),
            ty.foundation.height_with_bib(true, ty.bib),
        )
    } else {
        (1, 1)
    };
    let (speed_type, movement_zone, buildable) = if building {
        if ty.speed_type == SpeedType::Float {
            (SpeedType::Float, MovementZone::Normal, false)
        } else {
            (SpeedType::Track, MovementZone::Normal, true)
        }
    } else if payload.category == ObjectCategory::Aircraft {
        (SpeedType::Track, MovementZone::Normal, false)
    } else {
        (ty.speed_type, ty.movement_zone, false)
    };

    if building {
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(MissionType::Construction),
            1,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );
    }
    let anchor = (
        i32::from(request.cell.0) - width / 2,
        i32::from(request.cell.1) - height / 2,
    );
    let cell = if building && ty.place_anywhere {
        u16::try_from(anchor.0)
            .ok()
            .zip(u16::try_from(anchor.1).ok())
    } else {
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
            anchor,
            NearbyArgs {
                passability: PassabilityArgs {
                    speed_type,
                    required_zone_id: None,
                    movement_zone,
                    bridge_aware_zone: false,
                },
                footprint: NearbyFootprint::new(width, height),
                allow_bridge_cells: false,
                check_height: false,
                require_burrowable: false,
                check_occupancy: buildable,
                target_cell: None,
                options: NearbySearchOptions {
                    reject_any_overlay: false,
                },
            },
        )

        .filter(|&cell| cell != (0, 0))
    };

    let placed = cell.is_some_and(|cell| {
        let [x, y, z] = super::deck_coords(sim.resolved_terrain.as_ref(), cell);
        let on_bridge = super::cell_grid::cell_has_bridge_flag(
            sim.resolved_terrain.as_ref(),
            cell.0 as i16,
            cell.1 as i16,
        );
        let facing = ((cell.0 & 7) << 5) as u8;
        sim.reveal_delivered_object_at_coord(
            id,
            DriveCoord { x, y, z },
            facing,
            on_bridge,
            rules,
            registry,
            effects,
        )
        .is_some()
    });
    if !placed {
        sim.discard_constructed_limbo(id, rules, effects);
        return;
    }
    if !building {
        let mission =
            if sim.houses[&request.owner].is_controlled_by_human(sim.session.rule_policy()) {
                MissionType::AreaGuard
            } else {
                MissionType::Hunt
            };
        let _ = sim.mission_queue_exact(
            id,
            MissionId::from_known(mission),
            1,
            sim.session.binary_frame(),
            &crate::sim::mission::authority::LiveReadyInputProvider { rules },
        );

        if (ty.balloon_hover || ty.jumpjet)
            && let Err(error) = sim.scatter(
                id,
                None,
                crate::sim::movement::ScatterFlags::new(true, false),
                rules,
                registry,
                effects,
            )
        {
            log::debug!("UnitDelivery {id} post-placement Scatter failed: {error}");
        }
    }

    if !ares_is_powered(
        &sim.substrate.entities,
        &sim.interner,
        &sim.houses,
        id,
        rules,
    ) || !ares_is_operated(&sim.substrate.entities, &sim.interner, id, rules)
    {
        sim.techno_deactivate(id, rules, effects);
        if building {
            sim.houses.request_house_tech_tree_recheck(request.owner);
        }
    }
}
