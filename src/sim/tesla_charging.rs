use crate::map::entities::EntityCategory;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::resolved_terrain::SharedCellDummy;
use crate::rules::ruleset::RuleSet;
use crate::sim::combat::TargetKind;
use crate::sim::entity_store::EntityStore;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::houses::Houses;
use crate::sim::intern::StringInterner;
#[cfg(all(test, tests_sim_t_z))]
use crate::sim::mission::MissionId;
use crate::sim::mission::MissionType;
use crate::sim::movement::ground_pose;
use crate::sim::movement::locomotor::MovementLayer;
use crate::sim::occupancy::OccupancyGrid;
use crate::sim::overlay_grid::OverlayGrid;
use crate::sim::power_system::PowerStates;
use crate::sim::scenario_session::ScenarioSession;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::voxel_anim::VoxelAnimStore;
use crate::sim::world::CallFollowUps;
#[cfg(all(test, tests_sim_t_z))]
use crate::sim::world::FrameEffects;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::util::direction::DIRECTION_DELTAS;
use crate::util::native_x87::{MaskedX87Chop53 as X87, MaskedX87Ordering, NativeF64Bits};
use serde::{Deserialize, Serialize};

#[cfg(all(test, tests_sim_t_z))]
#[path = "tesla_charging_tests.rs"]
mod tests;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct TeslaCharger {
    active: bool,
}

impl TeslaCharger {
    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn for_test(active: bool) -> Self {
        Self { active }
    }

    pub(crate) fn is_active(self) -> bool {
        self.active
    }

    pub(crate) fn clear(&mut self) {
        self.active = false;
    }

    pub(crate) fn engage(&mut self) {
        self.active = true;
    }
}

#[derive(Debug, Clone, Default, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub(crate) struct BuildingCharge {
    chargers: Vec<u64>,
    overpowered: bool,
}

impl BuildingCharge {
    pub(crate) fn chargers(&self) -> &[u64] {
        &self.chargers
    }

    pub(crate) fn is_overpowered(&self) -> bool {
        self.overpowered
    }

    pub(crate) fn is_default(&self) -> bool {
        self.chargers.is_empty() && !self.overpowered
    }

    pub(crate) fn pointer_expired(&mut self, id: u64) {
        if let Some(index) = self.chargers.iter().position(|&charger| charger == id) {
            self.chargers.remove(index);
        }
    }

    fn refresh(&mut self, id: u64, _: crate::sim::game_entity::NameNote) {
        self.pointer_expired(id);
        self.chargers.push(id);
    }
}

impl Simulation {

    pub(crate) fn update_tesla_charge(
        interner: &StringInterner,
        substrate: &mut ObjectSubstrate,
        power_states: &PowerStates,
        id: u64,
        rules: &RuleSet,
    ) {
        let Some(building) = substrate.entities.get(id) else {
            return;
        };
        let Some(object) = interner.object_type(building.type_ref(), rules) else {
            return;
        };

        let battery = rules.ares_form()
            && power_states
                .get(&building.owner())
                .is_some_and(|state| state.overpowers(&object.id));
        if object.overpowerable {
            Self::sample_tesla_charge(substrate, power_states, id);
        }
        if battery {
            substrate
                .entities
                .get_mut(id)
                .unwrap()
                .building
                .tesla_charge
                .overpowered = true;
        }
    }

    fn sample_tesla_charge(substrate: &mut ObjectSubstrate, power_states: &PowerStates, id: u64) {
        let building = substrate.entities.get(id).unwrap();
        let count = building.building.tesla_charge.chargers.len();

        for index in (0..count).rev() {
            let charger = substrate
                .entities
                .get(id)
                .unwrap()
                .building
                .tesla_charge
                .chargers[index];
            if !substrate
                .entities
                .get(charger)
                .is_some_and(|entity| entity.attack_target.target() == Some(TargetKind::Entity(id)))
            {
                substrate
                    .entities
                    .get_mut(id)
                    .unwrap()
                    .building
                    .tesla_charge
                    .chargers
                    .remove(index);
            }
        }
        let building = substrate.entities.get(id).unwrap();
        let count = building.building.tesla_charge.chargers.len();
        let overpowered = count >= 3
            || (count >= 1
                && building.building_online()
                && power_states.get(&building.owner()).is_none_or(|power| {
                    let (output, drain) = power.effective_totals();
                    X87::compare(
                        crate::sim::power_system::native_power_ratio(output, drain),
                        X87::load_f64(NativeF64Bits::ONE),
                    ) == MaskedX87Ordering::Equal
                }));
        if building.building.tesla_charge.overpowered != overpowered {
            substrate
                .entities
                .get_mut(id)
                .unwrap()
                .building
                .tesla_charge
                .overpowered = overpowered;
        }
    }
}

pub(crate) fn acquire_adjacent_tesla_coil(
    occupancy: &OccupancyGrid,
    entities: &EntityStore,
    call_follow_ups: &mut CallFollowUps,
    voxel_anims: &VoxelAnimStore,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    session: &ScenarioSession,
    alliances: &HouseAlliances,
    houses: &Houses,
    resolved_terrain: Option<&ResolvedTerrainGrid>,
    shared_cell_dummy: &SharedCellDummy,
    overlays: Option<&OverlayGrid>,
    id: u64,
    rules: &RuleSet,
) -> bool {
    let Some(entity) = entities.get(id) else {
        return false;
    };
    if entity.attack_target.target().is_some()
        || !crate::sim::world::weapon_at_index(entities, interner, rules, id, 1)
            .and_then(|weapon| rules.weapon_warhead(weapon))
            .is_some_and(|warhead| warhead.electric_assault)
    {
        return false;
    }
    let owner = entity.owner();
    for (dx, dy) in DIRECTION_DELTAS {

        let location = ground_pose::object_location(entities.get(id).unwrap(), resolved_terrain);
        let x = crate::util::lepton::lepton_to_cell_packed(location.x).wrapping_add(dx as i16);
        let y = crate::util::lepton::lepton_to_cell_packed(location.y).wrapping_add(dy as i16);
        let building = if let Some(terrain) = resolved_terrain {
            match terrain.native_cell_identity((x, y)) {
                crate::map::cell_index::NativeCellIdentity::Real(index) => {
                    let cell = &terrain.cells()[index];
                    occupancy.first_building_on_layer(cell.rx, cell.ry, MovementLayer::Ground)
                }
                crate::map::cell_index::NativeCellIdentity::Dummy => None,
            }
        } else {
            shared_cell_dummy.stamp_coord(i32::from(x), i32::from(y));
            None
        };
        let Some(building) = building.filter(|&building| {
            entities.get(building).is_some_and(|entity| {
                entity.owner() == owner
                    && interner
                        .object_type(entity.type_ref(), rules)
                        .is_some_and(|object| object.overpowerable)
            })
        }) else {
            continue;
        };
        let _ = crate::sim::mission::authority::leave_target_represented(
            entities,
            &mut *call_follow_ups,
            voxel_anims,
            interner,
            terrain_objects,
            session,
            alliances,
            houses,
            resolved_terrain,
            overlays,
            id,
            Some(TargetKind::Entity(building)),
            rules,
            false,
        );
        let notes = &mut *call_follow_ups;
        notes.push(crate::sim::world::CallFollowUp::TeslaCharge { id });
        notes.push(crate::sim::world::CallFollowUp::QueueMission {
            id,
            mission: MissionType::Attack,
            commence: false,
        });
        return true;
    }
    false
}

impl crate::sim::world::ObjectSubstrate {

    pub(crate) fn electric_assault_detonation(
        &mut self,
        source: u64,
        target: Option<u64>,
        ares: bool,
    ) {

        if !self.entities.get(source).is_some_and(|entity| {
            entity.category() == EntityCategory::Infantry
                || ares && entity.category() == EntityCategory::Unit
        }) {
            return;
        }
        let Some(target) = target.filter(|&id| {
            self.entities
                .get(id)
                .is_some_and(|entity| entity.category() == EntityCategory::Structure)
        }) else {
            return;
        };
        let building = self
            .entities
            .get_mut(target)
            .expect("the admitted building remains present");
        let note = building.note_names();
        building.building.tesla_charge.refresh(source, note);
    }
}
