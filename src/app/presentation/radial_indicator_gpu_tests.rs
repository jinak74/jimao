use super::{RangePulse, build};
use crate::map::houses::HouseColorMap;
use crate::render::batch::BatchRenderer;
use crate::render::radial_indicator::radius_pixels;
use crate::render::surface_line::SurfaceLineViewport;
use crate::render::terrain_draw::TerrainDrawRenderer;
use crate::render::terrain_draw_gpu_tests::{Gpu, camera, encoded, seed_depth_grid};
use crate::sim::world::Simulation;
use serde_json::Value;

fn native_radii(control: &Value) -> Vec<u32> {
    control["radii_f32_bits"]
        .as_array()
        .unwrap()
        .iter()
        .map(|bits| u32::from_str_radix(bits.as_str().unwrap(), 16).unwrap())
        .collect()
}

fn sim(rules: &crate::rules::ruleset::RuleSet) -> Simulation {
    let mut sim = Simulation::with_seed(1);
    crate::sim::arena_fixture::flat_arena(&mut sim, rules);
    for name in ["Americans", "British"] {
        let owner = sim.intern(name);
        sim.houses_mut_for_test()
            .register(crate::sim::house_state::HouseState::new(
                owner, 0, None, true, 0, 10,
            ));
    }
    sim.session_mut_for_test()
        .set_game_mode(crate::sim::scenario_session::ScenarioGameMode::from_legacy_nonzero(true));
    let house = sim.interner().get("Americans");
    sim.session_mut_for_test().set_current_house_for_test(house);
    sim.intern_rule_type_ids(rules);
    sim.resolve_type_handles(rules);
    sim
}

fn build_nuke(
    sim: &Simulation,
    rules: &crate::rules::ruleset::RuleSet,
    viewport: SurfaceLineViewport,
    pulse: &mut RangePulse,
) -> Vec<crate::render::radial_indicator::RadialIndicatorDraw> {
    let colors = HouseColorMap::from([(
        "Americans".to_owned(),
        crate::rules::house_colors::HouseColorIndex(3),
    )]);
    build(
        Some(sim),
        Some(&crate::app::presentation::frame::PresentationFrame::of_test(sim, rules)),
        Some(rules),
        &[],
        Some("NukeSpecial"),
        None,
        Some((16, 16)),
        false,
        true,
        &mut RangePulse::default(),
        pulse,
        &colors,
        viewport,
        0,
        1,
    )
    .draws
}
