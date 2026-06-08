use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::hunter_seeker::AttachedSuper;
use crate::sim::intern::InternedId;
use crate::sim::mission::MissionType;
use crate::sim::world::{FrameEffects, Simulation};

pub(super) fn launch(
    sim: &mut Simulation,
    rules: &RuleSet,
    owner: InternedId,
    sw_type_id: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
    overlays: Option<&OverlayTypeRegistry>,
    effects: &mut FrameEffects<'_>,
) -> bool {
    let Some(emp) = rules
        .super_weapon_metadata(&sw.id)
        .map(|metadata| metadata.launch().emp_pulse())
    else {
        return true;
    };
    if let Some(house) = sim.houses.get_mut(&owner) {
        house.aim_emp_cannons(cell);
    }
    let count = usize::try_from(emp.max_count).unwrap_or(usize::MAX);
    let ignore_range = emp.linked || emp.target_self;
    let target = (i32::from(cell.0), i32::from(cell.1));
    let super_target = sim
        .resolved_terrain
        .as_ref()
        .and_then(|terrain| terrain.cell(cell.0, cell.1))
        .map(|_| cell);
    let firing_type = rules
        .super_weapon_index(&sw.id)
        .map_or(-1, |index| index as i32);

    let buildings = sim
        .houses
        .get(&owner)
        .map(|house| house.base_projection().buildings().to_vec())
        .unwrap_or_default();
    let mut fired = 0;
    for id in buildings {
        if fired >= count {
            break;
        }

        let Some(site) = super::targeting::launch_site(
            &sim.substrate.entities,
            &sim.interner,
            &sim.session,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            &sim.power_states,
            &sim.super_weapons,
            rules,
            owner,
            sw,
            id,
        ) else {
            continue;
        };
        let eligible = if ignore_range {
            site.eligible
        } else {
            site.admits(target, (-1.0, -1.0))
        };
        if !eligible {
            continue;
        }
        fired += 1;
        if emp.target_self {
            sim.emp_cannon_detonate_self(id, rules, overlays, effects);
            continue;
        }
        if let Some(building) = sim.substrate.entities.get_mut(id) {
            building.attach_ares_super_target(
                AttachedSuper {
                    owner,
                    sw_type: sw_type_id,
                },
                super_target,
            );
            building
                .mission_leaf
                .set_building_firing_super_weapon(firing_type);
        }
        crate::sim::world::queue_and_commence(
            &mut sim.substrate,
            &sim.interner,
            &sim.houses,
            sim.resolved_terrain.as_ref(),
            sim.session.binary_frame(),
            id,
            MissionType::Missile,
            rules,
        );
    }
    true
}
