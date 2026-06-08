use super::*;
use crate::sim::combat::Health;
use crate::sim::game_entity::GameEntity;
use crate::sim::house_state::HouseState;
use crate::sim::world::deploy_voice_request;
use crate::util::save_codec;
use serde_json::json;



#[test]
fn a_clients_own_deploy_click_does_not_reach_the_state_hash() {
    let Some(retail) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return;
    };
    let rules = retail.rules;
    let client = |clicked: bool| {
        let mut sim = crate::sim::arena_fixture::rival_arena(&rules, 0x708E00);
        let miner = sim
            .spawn_object("SMIN", "Americans", 10, 10, 0, &rules)
            .expect("SMIN spawns");
        let entity = sim.substrate.entities.get_mut(miner).unwrap();
        entity.seldom.suppress_deploy_voice.suppress();
        if clicked {
            let _ = deploy_voice_request(
                &mut sim.substrate.entities,
                &sim.interner,
                &sim.session,
                &sim.houses,
                sim.resolved_terrain.as_ref(),
                sim.overlay_grid.as_ref(),
                &rules,
                miner,
                true,
            );
            assert!(!sim.entities().get(miner).unwrap().deploy_voice_suppressed());
        }
        sim
    };
    assert_eq!(client(true).state_hash(), client(false).state_hash());
}
