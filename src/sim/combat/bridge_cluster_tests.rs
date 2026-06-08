use super::*;
use crate::rules::ini_parser::IniFile;
use crate::sim::bridge_state::BridgeRuntimeState;
use crate::sim::components::DriveCoord;
use crate::sim::projectile::ProjectileDetonationReason;
use crate::sim::world::Simulation;
use crate::sim::world::intern_rule_type_ids;
use serde_json::Value;

fn rules(input: &Value) -> RuleSet {
    RuleSet::from_ini(&IniFile::from_str(&format!(
        "[VehicleTypes]\n0=SHOOTER\n\
         [SHOOTER]\nStrength=100\nPrimary=SHOT\n\
         [SHOT]\nDamage={}\nProjectile=SHELL\nWarhead=WH\n\
         [SHELL]\nArcing=yes\nCluster={}\n\
         [WH]\nCellSpread=0\nWall={}\nMaxDebris=0\n\
         Verses=100%,100%,100%,100%,100%,100%,100%,100%,100%,100%,100%\n",
        input["damage"].as_i64().unwrap(),
        input["cluster"].as_i64().unwrap(),
        if input["wall"].as_bool().unwrap() {
            "yes"
        } else {
            "no"
        },
    )))
    .unwrap()
}

fn world(rules: &RuleSet, input: &Value) -> Simulation {
    let cells = (0..64)
        .flat_map(|y| {
            (0..64).map(move |x| {
                let mut cell = crate::map::resolved_terrain::test_flat_cell(x, y);
                cell.level = input["level"].as_i64().unwrap() as u8;
                cell.final_tile_index = -1;
                cell
            })
        })
        .collect();
    let mut terrain = ResolvedTerrainGrid::from_cells(64, 64, cells);
    let anchor = terrain.native_cell_identity((9, 20));

    let mut overlays = crate::sim::overlay_grid::OverlayGrid::new(64, 64);
    let anchor_overlay = overlays.cell_mut_for_test(9, 20);
    anchor_overlay.overlay_id = Some(input["anchor_overlay"].as_u64().unwrap() as u8);
    anchor_overlay.overlay_data = 255;
    for y in 17..24 {
        for x in 7..14 {
            if (x, y) == (10, 20) || (input["bridge_patch"].as_bool().unwrap() && (x, y) != (9, 20))
            {
                let cell = terrain.cell_mut_for_test(x, y).unwrap();
                cell.bridge_facts.raw_flags = input["flags"].as_u64().unwrap() as u32;
                cell.bridge_facts.native_anchor = Some(anchor);
            }
        }
    }
    let bridges = BridgeRuntimeState::from_resolved_terrain(
        &terrain,
        input["destroyable"].as_bool().unwrap(),
        input["strength"].as_i64().unwrap() as i32,
    );
    let mut sim = Simulation::with_seed(input["seed"].as_u64().unwrap());
    intern_rule_type_ids(&mut sim.interner, rules);
    sim.resolve_type_handles(rules);
    sim.install_resolved_terrain_for_new_map(terrain);
    *sim.bridge_state = Some(bridges);
    *sim.overlay_grid = Some(overlays);
    sim.session
        .set_no_damage_for_test(input["no_damage"].as_bool().unwrap());
    sim
}

fn detonation(sim: &mut Simulation, input: &Value) -> ProjectileDetonation {
    ProjectileDetonation {
        projectile_id: 1,
        source_id: RAD_NO_ATTACKER,
        target: ProjectileTarget::Cell { rx: 10, ry: 20 },
        impact: ProjectileCoord::new(2688, 5248, input["impact_z"].as_i64().unwrap() as i32),
        payload: ProjectilePayload::new(
            input["damage"].as_i64().unwrap() as i32,
            sim.interner.intern("WH"),
            Some(sim.interner.intern("SHELL")),
            false,
        )
        .with_installed_weapon(Some(sim.interner.intern("SHOT"))),
        reason: ProjectileDetonationReason::ReachedTarget,
    }
}
