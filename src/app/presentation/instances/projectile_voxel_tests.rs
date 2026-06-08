use super::*;
use crate::sim::projectile::{
    ProjectileCollisionPolicy, ProjectilePayload, ProjectileSpawn, ProjectileTarget,
    ProjectileTrajectory, ProjectileVelocity, ProjectileVisualState, TargetExpiryPolicy,
};

#[test]
fn stock_normal_submarine_attack_has_a_visible_flat_voxel_torpedo() {
    stock_submarine_attack_has_a_visible_flat_voxel_torpedo(false);
}

#[test]
fn stock_elite_submarine_attack_has_a_visible_flat_voxel_torpedo() {
    stock_submarine_attack_has_a_visible_flat_voxel_torpedo(true);
}

pub(crate) fn launched_stock_submarine_torpedo(
    elite: bool,
) -> Option<(
    crate::rules::ruleset::RuleSet,
    crate::assets::asset_manager::AssetManager,
    crate::sim::world::Simulation,
    u64,
)> {
    use crate::sim::combat::TargetKind;
    use crate::sim::combat::combat_weapon::WeaponSlot;
    use crate::sim::command::{Command, CommandEnvelope};
    use crate::sim::world::{FrameEffects, TickLane};

    let Some(battle) = crate::rules::retail_ini_fixture::retail_battle_rules() else {
        return None;
    };
    let (_, assets) = crate::rules::retail_ini_fixture::retail_assets()
        .expect("Battle rules already opened the retail install");
    let mut rules = battle.rules;

    let roots = crate::rules::effect_asset_catalog::anim_class_roots(&rules);
    rules.bind_anim_class_assets(&roots, &assets, "TEM", "TEMPERATE");
    let sub = rules.object("SUB").unwrap();
    assert_eq!(sub.primary(), Some("SubTorpedo"));
    assert_eq!(sub.elite_primary(), Some("SubTorpedoE"));
    let weapon_name = if elite { "SubTorpedoE" } else { "SubTorpedo" };
    let weapon = rules.weapon(weapon_name).unwrap();
    assert_eq!(weapon.projectile.as_deref(), Some("Torpedo"));
    let kind = rules.projectile("Torpedo").unwrap();
    assert_eq!(kind.image.as_deref(), Some("SUBT"));
    assert_eq!(kind.voxel_image_load(), Some("SUBT"));
    assert!(kind.voxel && kind.flat && !kind.inviso && !kind.shadow);
    assert_eq!(kind.trailer.as_deref(), Some("BBBLELRG"));
    assert_eq!(kind.color_scheme(), 1, "native absent Color -> LightGold");
    assert!(
        rules
            .art()
            .anim_runtime_config("BBBLELRG")
            .unwrap()
            .raw_shp_frame_count
            .is_some_and(|count| count > 0),
        "stock bubbles must bind physical SHP bounds"
    );
    let model = crate::assets::vxl_file::VxlFile::from_bytes(
        assets
            .get_ref("SUBT.VXL")
            .expect("physical retail SUBT.VXL"),
    )
    .unwrap();
    let hva = crate::assets::hva_file::HvaFile::from_bytes(
        assets
            .get_ref("SUBT.HVA")
            .expect("physical retail SUBT.HVA"),
    )
    .unwrap();
    assert_eq!(model.limbs.len(), 1);
    let limb = &model.limbs[0];
    assert_eq!(limb.name, "DUMMY01");
    assert_eq!([limb.size_x, limb.size_y, limb.size_z], [13, 3, 3]);
    assert_eq!(limb.voxels.len(), 97);
    assert_eq!((hva.frame_count, hva.section_count), (1, 1));
    assert_eq!(hva.section_names, [limb.name.clone()]);

    let mut sim = crate::sim::arena_fixture::rival_water_arena(&rules, 31, 32);
    sim.intern_rule_type_ids(&rules);
    sim.resolve_type_handles(&rules);
    sim.resolve_rule_animation_lists(&rules);
    let source = sim
        .spawn_object("SUB", "Americans", 10, 10, 0, &rules)
        .expect("supplied human submarine enters through legal Water Unlimbo");
    let target = sim
        .spawn_object("LCRF", "Russians", 16, 10, 0, &rules)
        .expect("hostile stock landing craft enters through legal Water Unlimbo");
    if elite {
        sim.entity_mut_for_test(source)
            .unwrap()
            .veterancy
            .set_elite();
    }
    let owner = sim.entities().get(source).unwrap().owner();
    let target_owner = sim.entities().get(target).unwrap().owner();
    assert!(sim.houses().get(&owner).unwrap().is_human());
    assert_ne!(owner, target_owner);
    for cell in [(10, 10), (16, 10)] {
        assert!(
            sim.resolved_terrain()
                .unwrap()
                .cell(cell.0, cell.1)
                .unwrap()
                .land_type
                == crate::rules::terrain_rules::LandType::Water.as_index()
        );
    }

    sim.fog_mut_for_test().mark_visible_for_owner(owner, 16, 10);
    sim.fog_mut_for_test()
        .mark_visible_for_owner(target_owner, 10, 10);
    sim.session_mut_for_test()
        .set_current_house_for_test(Some(owner));
    sim.queue_command(CommandEnvelope::new(
        owner,
        1,
        Command::Attack {
            attacker_id: source,
            target_id: target,
        },
    ));
    for _ in 0..180 {
        let commands = sim.take_due_commands();
        let output = sim
            .advance_app_frame(
                &commands,
                &rules,
                33,
                TickLane::Ordinary,
                &mut FrameEffects::default(),
            )
            .expect("ordinary submarine Attack frame");
        assert!(output.tick.frame_committed);
        let Some(shot) = output
            .fire_events
            .iter()
            .find(|shot| shot.attacker_id == source)
        else {
            continue;
        };
        assert_eq!(sim.interner().resolve(shot.weapon_id), weapon_name);
        assert_eq!(shot.weapon_slot, WeaponSlot::Primary);
        assert_eq!(shot.target, TargetKind::Entity(target));
        assert!(sim.entities().get(source).unwrap().health.current() > 0);
        assert!(sim.entities().get(target).unwrap().health.current() > 0);
        let (&id, bullet) = sim
            .projectiles()
            .iter()
            .find(|(_, bullet)| bullet.source_id() == source)
            .expect("real SubTorpedo FireAt admits a live Bullet before impact");
        assert_eq!(bullet.payload().installed_weapon(), Some(shot.weapon_id));
        assert_eq!(
            sim.interner()
                .resolve(bullet.payload().projectile_type().unwrap()),
            "Torpedo"
        );
        assert!(bullet.in_logic_vector());
        let order = NativeDisplayOrder::from_world(&sim, None);
        let parent = order
            .object_draw(id, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
            .expect("the real Flat Bullet retains Display membership");
        assert_eq!(
            parent.layer.0,
            crate::sim::world::display_layers::DisplayLayer::SURFACE.index()
        );
        return Some((rules, assets, sim, id));
    }
    panic!("ordinary stock {weapon_name} Attack must launch within its live cadence");
}

fn stock_submarine_attack_has_a_visible_flat_voxel_torpedo(elite: bool) {
    let Some((rules, assets, mut sim, id)) = launched_stock_submarine_torpedo(elite) else {
        return;
    };
    let kind = rules.projectile("Torpedo").unwrap();
    let bullet = sim.projectiles().get(id).unwrap();
    let order = NativeDisplayOrder::from_world(&sim, None);
    let parent = order
        .object_draw(id, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
        .unwrap();
    let mut cache = crate::render::unit_pose_cache::VxlPoseFrameCache::default();
    let before_draw = sim.state_hash();
    let matrix = crate::render::vxl_raster::projectile_voxel_matrix(bullet.velocity())
        .expect("actual launched velocity provides the native voxel pose");
    cache.begin_frame();
    assert_eq!(cache.fill_test_page().page, 0);
    let body = cache
        .render_matrix(
            &assets,
            "SUBT",
            matrix,
            0,
            true,
            crate::render::vxl_raster::VxlLighting::Diffuse,
            false,
            None,
        )
        .expect("physical SUBT VXL/HVA/VPL must rasterize before the draw assertion");
    assert!(body.pixel_size.iter().all(|&size| size > 0.0));
    assert!(
        body.page > 0,
        "actual torpedo survives a full preceding pose page"
    );
    let (x, y) = absolute_leptons_to_screen(
        bullet.position().x,
        bullet.position().y,
        bullet.position().z,
    );
    let object = projectile_draw_instance(
        bullet,
        kind,
        "Torpedo",
        HouseColorIndex(8),
        None,
        sim.resolved_terrain().unwrap(),
        [x - 400.0, y - 300.0],
        [800.0, 600.0],
        DepthAxis::NONE,
        &order,
        |image, matrix| {
            cache.render_matrix(
                &assets,
                image,
                matrix,
                0,
                true,
                crate::render::vxl_raster::VxlLighting::Diffuse,
                false,
                None,
            )
        },
    )
    .expect("an actual in-view stock Flat torpedo must draw its physical voxel body");
    assert_eq!(object.parent.layer, parent.layer);
    assert_eq!(object.parent.policy.render_z, RenderZPolicy::ReadOnly);
    assert_eq!(object.pieces.len(), 1, "voxel body has no SHP shadow");
    let piece = &object.pieces[0];
    assert_eq!(piece.target, ObjectTexture::UnitPosePage(body.page));
    assert_eq!(piece.render_z, RenderZPolicy::ReadOnly);
    assert_eq!(piece.instance.size, body.pixel_size);
    assert_eq!(piece.instance.draw_state.remap_row, 1);
    assert_eq!(
        piece.instance.palette_light,
        PaletteLight::new([1000; 3], 53, 1000, true)
    );

    assert_eq!(piece.instance.z_adjust, -65.0);
    assert_eq!(piece.instance.z_gradient, 0);
    assert_eq!(sim.state_hash(), before_draw, "body building is read-only");

    for _ in 0..180 {
        let commands = sim.take_due_commands();
        sim.advance_app_frame(
            &commands,
            &rules,
            33,
            crate::sim::world::TickLane::Ordinary,
            &mut crate::sim::world::FrameEffects::default(),
        )
        .expect("ordinary torpedo flight/impact frame");
        if sim.projectiles().get(id).is_none() {
            assert!(
                NativeDisplayOrder::from_world(&sim, None)
                    .object_draw(id, crate::render::tactical_draw_plan::SpriteEncoding::Voxel)
                    .is_none(),
                "retirement removes the tracked torpedo's draw membership"
            );
            return;
        }
    }
    panic!("the tracked torpedo must retire through ordinary flight/impact");
}
