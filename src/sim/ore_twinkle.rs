use crate::map::authored_overlay::NativeOverlayMapShape;
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::map::tiberium_cell::tiberium_value;
use crate::rules::overlay_types::OverlayTypeRegistry;
use crate::rules::ruleset::RuleSet;
#[cfg(any(test, feature = "test-support"))]
use crate::rules::tiberium_type::TiberiumTypeRegistry;
use crate::sim::anim_class::AnimWorldCoord;
use crate::sim::anim_class::spawn_anim_at_world;
use crate::sim::components::AnimClassSpawnDescriptor;
use crate::sim::intern::StringInterner;
use crate::sim::native_identity::NativeUniqueIdCursor;
use crate::sim::particles::gas::initialize_gas_cloud_system;
use crate::sim::projectile::ProjectileStore;
use crate::sim::smudge_grid::SmudgeGrid;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::wave::WaveStore;
use crate::sim::world::AlphaShapes;
use crate::sim::world::ObjectSubstrate;
use crate::sim::world::Simulation;
use crate::sim::world::gated::LifecycleTestEvents;
use crate::util::fixed_math::SimFixed;
use crate::util::lepton::{
    GROUND_LEVEL_HEIGHT_LEPTONS, LEPTONS_PER_CELL_I32, ground_height_leptons,
};

const ORE_TWINKLE_DRAW_FLAGS: u32 = 0x600;

const ORE_TWINKLE_LOOP_ARG: i32 = 1;
const CELL_CENTRE_LEPTONS: i32 = LEPTONS_PER_CELL_I32 / 2;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(crate) struct OreTwinkleReceipt {

    pub(crate) resource_cells_rolled: u32,

    pub(crate) spawned: u32,

    pub(crate) spawn_failures: u32,

    pub(crate) particle_system_id_consumed: bool,
}

#[derive(Debug, Clone, Copy, Default)]
pub(crate) struct PostLoadGasCloud {
    constructed: bool,
}

impl PostLoadGasCloud {
    pub(crate) fn is_constructed(self) -> bool {
        self.constructed
    }

    fn mark_constructed(&mut self) {
        self.constructed = true;
    }
}

impl Simulation {

    pub fn construct_post_load_particle_system_id(&mut self, rules: &RuleSet) -> bool {
        construct_post_load_particle_system_id(
            &mut self.substrate,
            &self.interner,
            &mut self.terrain_objects,
            &mut self.native_unique_ids,
            &mut self.post_load_particle_system_constructed,
            &mut self.lifecycle_test_events,
            &mut self.projectiles,
            &mut self.waves,
            self.resolved_terrain.as_ref(),
            self.smudge_grid.as_ref(),
            &mut self.alpha_shapes,
            rules,
        )
    }
}

pub fn construct_post_load_particle_system_id(
    substrate: &mut ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &mut TerrainObjectStore,
    native_unique_ids_slot: &mut Option<NativeUniqueIdCursor>,
    post_load_particle_system_constructed: &mut crate::sim::ore_twinkle::PostLoadGasCloud,
    lifecycle_test_events: &mut LifecycleTestEvents,
    projectiles: &mut ProjectileStore,
    waves: &mut WaveStore,
    terrain: Option<&ResolvedTerrainGrid>,
    smudge_grid: Option<&SmudgeGrid>,
    alpha_shapes: &mut AlphaShapes,
    rules: &RuleSet,
) -> bool {
    if post_load_particle_system_constructed.is_constructed()
        || substrate.particle_systems.gas_cloud_system().is_some()
    {
        return false;
    }
    if native_unique_ids_slot.as_ref().is_none() {
        return false;
    }
    if initialize_gas_cloud_system(
        substrate,
        interner,
        terrain_objects,
        native_unique_ids_slot,
        lifecycle_test_events,
        projectiles,
        waves,
        terrain,
        smudge_grid,
        alpha_shapes,
        rules,
    )
    .is_none()
    {

        let _ = native_unique_ids_slot.as_mut().unwrap().next_id();
    }
    post_load_particle_system_constructed.mark_constructed();
    true
}

impl Simulation {

    pub(crate) fn run_post_load_ore_twinkle_pass(
        &mut self,
        rules: &RuleSet,
        overlay_registry: &OverlayTypeRegistry,
        map_width: u16,
        map_height: u16,
    ) -> Result<OreTwinkleReceipt, crate::sim::crates::RuntimeOverlayError> {

        let mut receipt = OreTwinkleReceipt {
            particle_system_id_consumed: construct_post_load_particle_system_id(
                &mut self.substrate,
                &self.interner,
                &mut self.terrain_objects,
                &mut self.native_unique_ids,
                &mut self.post_load_particle_system_constructed,
                &mut self.lifecycle_test_events,
                &mut self.projectiles,
                &mut self.waves,
                self.resolved_terrain.as_ref(),
                self.smudge_grid.as_ref(),
                &mut self.alpha_shapes,
                rules,
            ),
            ..Default::default()
        };
        let Some(anim_name) = rules.general.ore_twinkle.as_deref() else {
            return Ok(receipt);
        };
        let chance = rules.general.ore_twinkle_chance;
        let type_id = self.interner.intern(anim_name);
        let shape = NativeOverlayMapShape::new(i32::from(map_width), i32::from(map_height));
        for (x, y) in shape.recalc_cells() {
            let (Ok(rx), Ok(ry)) = (u16::try_from(x), u16::try_from(y)) else {
                continue;
            };
            let Some((level, slope_type)) = self
                .resolved_terrain
                .as_ref()
                .and_then(|terrain| terrain.cell(rx, ry))
                .map(|cell| (cell.level, cell.slope_type))
            else {
                continue;
            };
            let Some(grid) = self.overlay_grid.as_ref() else {
                break;
            };
            let cell = grid.cell(rx, ry);
            if tiberium_value(
                cell.overlay_id,
                cell.overlay_data,
                overlay_registry,
                &rules.tiberium_types,
            )? == 0
            {
                continue;
            }
            receipt.resource_cells_rolled += 1;

            let roll = self
                .scenario_rng
                .next_range_i32_inclusive(0, chance.wrapping_sub(1));
            if roll != 0 {
                continue;
            }

            let world_x = i32::from(rx)
                .wrapping_mul(LEPTONS_PER_CELL_I32)
                .wrapping_add(CELL_CENTRE_LEPTONS);
            let world_y = i32::from(ry)
                .wrapping_mul(LEPTONS_PER_CELL_I32)
                .wrapping_add(CELL_CENTRE_LEPTONS);

            let world_z = ground_height_leptons(level, slope_type, world_x, world_y)
                .unwrap_or_else(|_| i32::from(level).wrapping_mul(GROUND_LEVEL_HEIGHT_LEPTONS));
            let mut descriptor = AnimClassSpawnDescriptor::new(
                type_id,
                rx,
                ry,
                SimFixed::from_num(CELL_CENTRE_LEPTONS),
                SimFixed::from_num(CELL_CENTRE_LEPTONS),
                level,
            );
            descriptor.draw_flags = ORE_TWINKLE_DRAW_FLAGS;
            descriptor.loop_count = ORE_TWINKLE_LOOP_ARG;
            match spawn_anim_at_world(
                self.object_placement_scope_depth(),
                &mut self.substrate,
                &mut self.interner,
                &mut self.terrain_objects,
                &self.ore_growth_config,
                &mut self.ore_growth_state,
                &self.session,
                &mut self.scenario_rng,
                &mut self.native_unique_ids,
                &mut self.lifecycle_test_events,
                &mut self.sound_events,
                &mut self.projectiles,
                &mut self.waves,
                &mut self.resolved_terrain,
                &self.shared_cell_dummy,
                &mut self.overlay_grid,
                &mut self.smudge_grid,
                &mut self.dirty_cells,
                &mut self.alpha_shapes,
                rules,
                descriptor,
                AnimWorldCoord {
                    x: world_x,
                    y: world_y,
                    z: world_z,
                },
            ) {
                Ok(_) => receipt.spawned += 1,
                Err(error) => {
                    receipt.spawn_failures += 1;
                    log::error!(
                        "OreTwinkle {anim_name} at ({rx},{ry}) failed to construct: {error}"
                    );
                }
            }

            self.apply_world_follow_ups(rules, &mut crate::sim::world::FrameEffects::default());
        }
        Ok(receipt)
    }
}

#[cfg(all(test, tests_sim_h_o))]
mod tests {
    use super::*;
    use crate::rules::ini_parser::IniFile;

    #[test]
    fn get_tiberium_value_is_zero_for_non_resources_and_wraps_signed_products() {
        let ini = IniFile::from_str(
            "[Tiberiums]\n0=Riparius\n[Riparius]\nImage=1\nValue=2147483647\n\
             [OverlayTypes]\n0=ORE\n1=ROCK\n[ORE]\nTiberium=yes\n[ROCK]\nIsARock=yes\n",
        );
        let ini = crate::rules::tiberium_type::with_tiberium_image_slots(&ini);
        let overlays = OverlayTypeRegistry::from_ini(&ini, None);
        let tiberiums = TiberiumTypeRegistry::from_ini(&ini);

        assert_eq!(tiberium_value(None, 5, &overlays, &tiberiums).unwrap(), 0);
        assert_eq!(
            tiberium_value(Some(1), 5, &overlays, &tiberiums).unwrap(),
            0
        );
        assert_eq!(
            tiberium_value(Some(0), 0, &overlays, &tiberiums).unwrap(),
            i32::MAX
        );
        assert_eq!(
            tiberium_value(Some(0), 1, &overlays, &tiberiums).unwrap(),
            i32::MAX.wrapping_mul(2),
            "native imul wraps the signed product"
        );
    }
}
