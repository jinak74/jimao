use super::*;
use crate::app::presentation::render::draw_plan_lowering::{
    OwnedPlannedObject, lower_ground_object_instances, lower_object_instances,
};
use crate::render::palette_light::PaletteLight;
use crate::render::sprite_atlas::{ShpPaletteContext, ShpSpriteEntry, SpriteAtlas};
use crate::rules::{art_data::ArtRegistry, ini_parser::IniFile, ruleset::RuleSet};
use crate::sim::{game_entity::GameEntity, world::Simulation};
use std::collections::HashMap;

fn emit(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
) -> Vec<OwnedPlannedObject> {
    emit_with_material(
        sim,
        rules,
        building,
        atlas,
        order,
        PaletteLight::default(),
        DrawState::default(),
    )
}

fn emit_with_material(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
    palette: PaletteLight,
    material: DrawState,
) -> Vec<OwnedPlannedObject> {
    emit_admitted(sim, rules, building, atlas, order, palette, material, None)
}

fn emit_admitted(
    sim: &Simulation,
    rules: &RuleSet,
    building: u64,
    atlas: &SpriteAtlas,
    order: &NativeDisplayOrder,
    palette: PaletteLight,
    material: DrawState,
    admission: Option<([f32; 2], [f32; 2])>,
) -> Vec<OwnedPlannedObject> {
    let mut out = PlannedObjects::default();
    let frame = crate::app::presentation::frame::PresentationFrame::of_test(sim, rules);
    let building = frame.object(building).unwrap();

    let slot_anims = match admission {
        None => super::every_slot_anim(sim, building),
        Some((corner, size)) => super::admitted_slot_anims(
            sim,
            &frame,
            building,
            crate::app::presentation::instances::TacticalAdmission { corner, size },
        ),
    };
    let grid = crate::map::lighting::CellLightGrid::new();
    emit_building_anims(
        &mut out,
        order,
        atlas,
        rules.art(),
        Some(rules),
        sim.interner().resolve(building.type_ref()),
        HouseColorIndex(1),
        [1.0; 3],
        palette,
        &grid,
        (building.position.rx(), building.position.ry()),
        sim,
        &frame,
        Some(building.owner()),
        building,
        &slot_anims,
        &mut super::super::overlays::AnimTypeArts::new(rules, atlas),
        &|_| 0,
        0.0,
        10000.0,
        [-10000.0, -10000.0, 20000.0, 20000.0],
        material,
        0,
        2,
    );
    let out = out.into_owned();
    out
}

fn material_fixture(name: &str, keys: &str) -> (Simulation, RuleSet, u64, u64, SpriteAtlas) {
    let rules_ini = IniFile::from_str(&format!(
        "[BuildingTypes]\n0=PLANT\n[PLANT]\nStrength=100\n[Animations]\n0={name}\n"
    ));
    let art_ini = IniFile::from_str(&format!(
        "[PLANT]\nActiveAnim={name}\n[{name}]\nLayer=ground\nEnd=20\nLoopCount=-1\nShouldUseCellDrawer=yes\nUseNormalLight=yes\n{keys}"
    ));
    let mut rules = RuleSet::from_ini_with_fixed_art_for_test(&rules_ini, &art_ini).unwrap();
    let mut art = ArtRegistry::from_ini(&art_ini);
    art.bind_anim_frame_count_for_test(name, 20);
    rules.install_art_data(art);
    let mut sim = Simulation::with_seed(31);
    let building = sim.substrate_mut_for_test().allocate_stable_id();
    let mut entity = GameEntity::test_default_of_category(
        building,
        "PLANT",
        "A",
        64,
        60,
        EntityCategory::Structure,
    );
    entity.set_type_ref_for_test(sim.intern("PLANT"));
    entity.set_owner_for_test(sim.intern("A"));
    sim.entities_mut_for_test().insert(entity);
    let anim = sim
        .set_building_anim_slot(building, 3, false, false, 0, &rules)
        .unwrap();
    assert_eq!(sim.anim(anim).unwrap().runtime().current_frame, 0);
    assert!(sim.display_layers().layer_of(anim).is_some());
    let atlas = SpriteAtlas::from_test_entries(HashMap::from([(
        ShpSpriteKey {
            palette_context: ShpPaletteContext::AnimScheme,
            type_id: name.into(),
            facing: 0,
            frame: 0,
            house_color: HouseColorIndex(1),
        },
        ShpSpriteEntry {
            uv_origin: [0.25, 0.125],
            uv_size: [0.125, 0.25],
            pixel_size: [8.0, 6.0],
            offset_x: -4.0,
            offset_y: -3.0,
            canvas_rect: [-4.0, -3.0, 8.0, 6.0],
            extended: false,
            page: 3,
            source_palette: 9,
        },
    )]));
    (sim, rules, building, anim, atlas)
}

fn force_slot_translucency(sim: &mut Simulation, anim: u64) {
    sim.anims_mut_for_test()
        .get_mut(anim)
        .unwrap()
        .draw_runtime_mut_for_test()
        .forced_translucent = true;
}

fn assert_slot_replay(
    planned: Vec<OwnedPlannedObject>,
    anim: u64,
    alpha: f32,
    material: DrawState,
    palette: PaletteLight,
) {
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].parent.id, anim);
    assert_eq!(planned[0].pieces.len(), 1);
    let layer = planned[0].parent.layer.0 as usize;
    let piece = &planned[0].pieces[0];
    assert_eq!(piece.target, ObjectTexture::ShpPage(3));
    assert_eq!(piece.instance.source_palette, 9);
    assert_eq!(piece.instance.uv_origin, [0.25, 0.125]);
    assert_eq!(piece.instance.uv_size, [0.125, 0.25]);
    assert_eq!(piece.instance.alpha, alpha);
    assert_eq!(piece.instance.draw_state, material);
    assert_eq!(piece.instance.palette_light, palette);
    let lowered = lower_object_instances(planned.into());
    assert_eq!(lowered[layer].owners, [anim]);
    assert_eq!(lowered[layer].runs.len(), 1);
    assert_eq!(
        lowered[layer].runs[0].packed_parent,
        (material.native_selector_bits() & 6 != 0).then_some(anim)
    );
    assert_eq!(lowered[layer].instances[0].alpha, alpha);
    assert_eq!(lowered[layer].instances[0].draw_state, material);
}

#[test]
fn indexed_slot_translucency_preserves_selector_remap_and_replay() {
    for (name, keys, forced, selector) in [
        ("ORDINARY", "", true, 4),
        ("THICK", "DoubleThick=yes\n", true, 6),

        ("AUTHORED", "Translucency=25\n", true, 6),
        ("AUTHORED_ONLY", "Translucency=25\n", false, 2),
    ] {
        let (mut sim, rules, building, anim, atlas) = material_fixture(name, keys);
        if forced {
            force_slot_translucency(&mut sim, anim);
        }
        let order = NativeDisplayOrder::from_world(&sim, None);
        let palette = PaletteLight::color_scheme([900, 1000, 800], 1000);
        assert_eq!(palette.rows(), 53);
        let inherited = DrawState {
            remap_row: 7,
            ..DrawState::default()
        };
        let before = (sim.state_hash(), sim.rng_state());
        let planned =
            emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);
        assert_eq!((sim.state_hash(), sim.rng_state()), before, "{name}");
        assert_slot_replay(
            planned,
            anim,
            1.0,
            DrawState::from_native_selector(7, selector),
            palette,
        );
    }
}

#[test]
fn slot_translucency_preserves_unresolved_inherited_materials() {
    use crate::render::draw_state::{CloakDrawInput, DrawStateInput, FX_EMP};

    let cloak = DrawState::resolve(
        DrawStateInput {
            cloak: Some(CloakDrawInput {
                character: 1,
                progress: 0,
                voxel: false,
            }),
            ..DrawStateInput::default()
        },
        0,
        7,
    );
    assert!(cloak.visible);
    assert_eq!(cloak.state.native_selector_bits(), 2);

    let base = DrawState {
        remap_row: 7,
        ..DrawState::default()
    };
    for inherited in [
        cloak.state,
        DrawState {
            fx_flags: FX_EMP,
            ..base
        },
        DrawState {
            fx_params: [1.0, 0.0, 1.0, 12.0],
            ..base
        },
    ] {
        let (mut sim, rules, building, anim, atlas) = material_fixture("ORDINARY", "");
        force_slot_translucency(&mut sim, anim);
        let palette = PaletteLight::color_scheme([1000; 3], 1000);
        let order = NativeDisplayOrder::from_world(&sim, None);
        let planned =
            emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);

        assert_slot_replay(planned, anim, 0.5, inherited, palette);
    }
}

#[test]
fn bouncing_slot_anims_take_the_ordinary_material_after_their_ground_shadow() {
    use crate::render::{tactical_draw_plan::RenderZPolicy, terrain_draw::TerrainPiece};

    for (name, keys) in [("BOUNCER", "Bouncer=yes\n"), ("METEOR", "IsMeteor=yes\n")] {
        let (mut sim, rules, building, anim, atlas) = material_fixture(name, keys);
        assert!(sim.anim(anim).unwrap().bounce().is_some(), "{name}");
        force_slot_translucency(&mut sim, anim);
        let palette = PaletteLight::color_scheme([1000; 3], 1000);
        let inherited = DrawState {
            remap_row: 7,
            ..DrawState::default()
        };
        let order = NativeDisplayOrder::from_world(&sim, None);
        let mut planned =
            emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);
        assert_eq!(planned.len(), 1, "{name}");
        assert_eq!(planned[0].pieces.len(), 2, "{name}");
        let ground = planned[0].pieces.remove(0);
        assert_eq!(
            ground.target,
            ObjectTexture::SpriteAtlasEdit(3, TerrainPiece::Shadow),
            "{name}"
        );
        assert_eq!(ground.render_z, RenderZPolicy::ReadOnly, "{name}");
        assert_eq!(ground.instance.palette_light.colour_word(), 0, "{name}");
        assert_slot_replay(
            planned,
            anim,
            1.0,
            DrawState::from_native_selector(7, 4),
            palette,
        );
    }
}

#[test]
fn metadata_free_slot_keeps_alpha_and_compatibility_replay() {
    let (mut sim, rules, building, anim, atlas) = material_fixture("ORDINARY", "");
    force_slot_translucency(&mut sim, anim);
    let inherited = DrawState {
        remap_row: 7,
        ..DrawState::default()
    };

    let palette = PaletteLight::default().with_brightness(1000);
    assert_eq!(palette.rows(), 0);
    let order = NativeDisplayOrder::from_world(&sim, None);
    let planned = emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);
    assert_slot_replay(planned, anim, 0.5, inherited, palette);
}

#[test]
fn rgba_slot_with_palette_metadata_keeps_compatibility_replay() {
    let (mut sim, rules, building, anim, indexed_atlas) = material_fixture("ORDINARY", "");
    force_slot_translucency(&mut sim, anim);

    let atlas = SpriteAtlas::from_test_entries(
        indexed_atlas
            .entries_iter()
            .map(|(key, entry)| {
                (
                    key.clone(),
                    ShpSpriteEntry {
                        source_palette: 0,
                        ..*entry
                    },
                )
            })
            .collect(),
    );
    let inherited = DrawState {
        remap_row: 7,
        ..DrawState::default()
    };
    let palette = PaletteLight::color_scheme([1000; 3], 1000);
    assert_eq!(palette.rows(), 53);
    let order = NativeDisplayOrder::from_world(&sim, None);
    let planned = emit_with_material(&sim, &rules, building, &atlas, &order, palette, inherited);
    assert_eq!(planned.len(), 1);
    assert_eq!(planned[0].parent.id, anim);
    assert_eq!(planned[0].pieces.len(), 1);
    let layer = planned[0].parent.layer.0 as usize;
    let piece = &planned[0].pieces[0];
    assert_eq!(piece.target, ObjectTexture::ShpPage(3));
    assert_eq!(piece.instance.source_palette, 0);
    assert_eq!(piece.instance.palette_light, palette);
    assert_eq!(piece.instance.alpha, 0.5);
    assert_eq!(piece.instance.draw_state, inherited);
    let lowered = lower_object_instances(planned.into());
    assert_eq!(lowered[layer].owners, [anim]);
    assert_eq!(lowered[layer].runs.len(), 1);
    assert_eq!(lowered[layer].runs[0].packed_parent, None);
    assert_eq!(lowered[layer].instances[0].alpha, 0.5);
    assert_eq!(lowered[layer].instances[0].draw_state, inherited);
}
