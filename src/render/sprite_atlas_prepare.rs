use super::*;
use crate::render::picture_atlas::PictureSources;

pub(crate) fn prepare_sprite_atlas(
    max_texture_dimension_2d: u32,
    entities: &crate::sim::entity_store::EntityStore,
    asset_manager: &AssetManager,
    palette: &Palette,
    theater_ext: &str,
    theater_name: &str,
    rules: Option<&RuleSet>,
    art: Option<&ArtRegistry>,
    house_colors: &HouseColorMap,
    extra_building_types: &[&str],
    anim_remap_keys: &HashSet<AnimRemapKey>,
    cell_drawer_type_ids: &HashSet<String>,
    additional_keys: &HashSet<ShpSpriteKey>,
    cell_palette: Option<&Palette>,
    existing: Option<&SpriteAtlas>,
    interner: Option<&crate::sim::intern::StringInterner>,
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    anim_demand: &crate::render::sprite_atlas_demand::AnimDemand,
) -> PreparedSpriteAtlas {
    let started = Instant::now();
    let previous_atlas = existing;

    let collected = |type_id: &str, color| {
        previous_atlas.is_some_and(|atlas| atlas.covers_object(type_id, color))
    };
    let new_objects: HashSet<(String, HouseColorIndex)> =
        object_pairs(entities, house_colors, extra_building_types, interner)
            .filter(|&(type_id, color)| !collected(type_id, color))
            .map(|(type_id, color)| (type_id.to_string(), color))
            .collect();
    let new_remaps: HashSet<AnimRemapKey> = anim_remap_keys
        .iter()
        .filter(|remap| {
            !previous_atlas.is_some_and(|atlas| atlas.covered_anim_remaps.contains(*remap))
        })
        .cloned()
        .collect();
    let mut needed: HashSet<ShpSpriteKey> = HashSet::new();

    let mut picture_routes = PictureRoutes::new(art, rules, asset_manager, theater_name);
    let browser_pictures = cfg!(all(
        feature = "wasm",
        target_arch = "wasm32",
        target_os = "unknown"
    ));
    let mut pictures = PictureSources::default();
    let mut object_sources = insert_new_object_keys(
        &mut needed,
        &new_objects,
        entities,
        interner,
        asset_manager,
        theater_ext,
        theater_name,
        rules,
        art,
        picture_routes.as_mut(),
    );

    let (mut active_anim_frame_counts, mut make_frame_counts, mut shp_files) = previous_atlas
        .map(|atlas| {
            (
                atlas.active_anim_frame_counts.clone(),
                atlas.make_frame_counts.clone(),
                atlas.shp_files.clone(),
            )
        })
        .unwrap_or_default();
    let mut object_shp_frame_counts = previous_atlas
        .map(|atlas| atlas.object_shp_frame_counts.clone())
        .unwrap_or_default();
    for ((kind, type_id), source) in &object_sources {
        if let Some(source) = source
            && let Ok(frame_count) = u16::try_from(source.shp.frames.len())
        {
            let key = type_id.to_ascii_uppercase();
            object_shp_frame_counts.insert(key.clone(), frame_count);
            shp_files.insert((*kind, key), source.found_name.clone());
        }
    }

    if let Some(routes) = picture_routes.as_mut() {
        for (type_id, _) in &new_objects {
            if let Some(Some(count)) = routes.object_frames(type_id) {
                object_shp_frame_counts.insert(type_id.to_ascii_uppercase(), count);
            }
        }
    }

    needed.extend(additional_keys.iter().cloned());
    for key in additional_keys {

        if let Some(routes) = picture_routes.as_mut()
            && let Some(source) = routes.key(key)
        {
            if key.palette_context.image_kind() == ShpImageKind::Object
                && let Some(count) = routes.frame_count(&source)
            {
                object_shp_frame_counts.insert(key.type_id.to_ascii_uppercase(), count);
                if rules
                    .and_then(|rules| rules.object(&key.type_id))
                    .is_some_and(|object| {
                        object.category == crate::rules::object_type::ObjectCategory::Building
                    })
                    && let Some(shadow) = fogged_shadow_key(key, count)
                {
                    needed.insert(shadow);
                }
            }
            continue;
        }
        let source = object_sources
            .entry((key.palette_context.image_kind(), key.type_id.to_string()))
            .or_insert_with(|| {
                load_shp_source(
                    asset_manager,
                    &key.type_id,
                    None,
                    theater_ext,
                    theater_name,
                    rules,
                    art,
                    key.palette_context.image_kind(),
                )
            });
        let Some(source) = source else { continue };
        let Ok(count) = u16::try_from(source.shp.frames.len()) else {
            continue;
        };
        if key.palette_context.image_kind() == ShpImageKind::Object {
            object_shp_frame_counts.insert(key.type_id.to_ascii_uppercase(), count);
        }
        shp_files.insert(
            (
                key.palette_context.image_kind(),
                key.type_id.to_ascii_uppercase(),
            ),
            source.found_name.clone(),
        );
        if key.palette_context.image_kind() == ShpImageKind::Object
            && rules
                .and_then(|rules| rules.object(&key.type_id))
                .is_some_and(|object| {
                    object.category == crate::rules::object_type::ObjectCategory::Building
                })
            && let Some(shadow) = fogged_shadow_key(key, count)
        {
            needed.insert(shadow);
        }
    }
    let mut projectile_files = previous_atlas
        .map(|atlas| atlas.projectile_files.clone())
        .unwrap_or_default();
    register_projectile_frames(
        &mut needed,
        &mut projectile_files,
        asset_manager,
        rules,
        house_colors,
        theater_ext,
        theater_name,
        picture_routes.as_mut(),
    );

    let mut building_anim_counts: HashMap<String, (u16, u16)> = HashMap::new();
    if let Some(art_reg) = art {
        for (type_id, house_color) in &new_objects {
            let rules_image: String = rules
                .and_then(|r| r.object(type_id))
                .map(|o| o.image.clone())
                .unwrap_or_else(|| type_id.clone());
            let Some(entry) = art_reg.resolve_metadata_entry(type_id, &rules_image) else {
                continue;
            };

            let turret = rules
                .and_then(|rules| rules.object(type_id))
                .and_then(art_data::shp_turret_anim_config);
            for anim in entry.building_anims.iter().chain(turret.iter()) {

                let variants = [&anim.damaged_variant, &anim.garrisoned_variant];
                let anims = std::iter::once((anim.anim_type.as_str(), anim.loop_end)).chain(
                    variants
                        .into_iter()
                        .flatten()
                        .map(|variant| (variant.anim_type.as_str(), variant.loop_end)),
                );

                let facing_frames = if anim.native_slot == 9 {
                    crate::util::direction_tables::DRAGON_FRAME_TABLE.len() as u16
                } else {
                    0
                };
                for (anim_type, loop_end) in anims {
                    let loop_end = loop_end.max(facing_frames);
                    register_building_anim(
                        &mut needed,
                        &mut building_anim_counts,
                        &mut shp_files,
                        asset_manager,
                        art_reg,
                        anim_type,
                        loop_end,
                        *house_color,
                        theater_ext,
                        theater_name,
                        picture_routes.as_mut(),
                    );
                }
            }

            if let Some(ref bib) = entry.bib_shape
                && let Some(routes) = picture_routes.as_mut()
                && let Some(source) = routes.bibs.get(&bib.to_ascii_uppercase()).cloned()
            {
                let name = bib.to_ascii_uppercase();
                let count = match object_shp_frame_counts.get(&name) {
                    Some(&count) => Some(count),
                    None => routes.frame_count(&source),
                };
                if let Some(count) = count {
                    object_shp_frame_counts.insert(name.clone(), count);
                    for frame in 0..count {
                        needed.insert(ShpSpriteKey {
                            palette_context: building_art_palette_context(entry),
                            type_id: name.as_str().into(),
                            facing: 0,
                            frame,
                            house_color: *house_color,
                        });
                    }
                }
            } else if let Some(ref bib) = entry.bib_shape {
                let name = bib.to_ascii_uppercase();
                let source = object_sources
                    .entry((ShpImageKind::Object, name.clone()))
                    .or_insert_with(|| {
                        load_shp_source(
                            asset_manager,
                            &name,
                            None,
                            theater_ext,
                            theater_name,
                            rules,
                            art,
                            ShpImageKind::Object,
                        )
                    });
                if let Some(source) = source {
                    let Ok(count) = u16::try_from(source.shp.frames.len()) else {
                        continue;
                    };
                    shp_files.insert(
                        (ShpImageKind::Object, name.clone()),
                        source.found_name.clone(),
                    );
                    object_shp_frame_counts.insert(name.clone(), count);
                    for frame in 0..count {
                        needed.insert(ShpSpriteKey {
                            palette_context: building_art_palette_context(entry),
                            type_id: name.as_str().into(),
                            facing: 0,
                            frame,
                            house_color: *house_color,
                        });
                    }
                }
            }
        }
    }
    for (anim_type, (count, _)) in building_anim_counts {
        active_anim_frame_counts.entry(anim_type).or_insert(count);
    }

    if let Some(art_reg) = art {
        collect_building_make_asset_requests(
            &mut needed,
            &mut make_frame_counts,
            &mut object_shp_frame_counts,
            &mut shp_files,
            &new_objects,
            asset_manager,
            rules,
            art_reg,
            theater_name,
            picture_routes.as_mut(),
        );
    }

    let mut building_type_bounds = previous_atlas
        .map(|atlas| atlas.building_type_bounds.clone())
        .unwrap_or_default();

    if !browser_pictures && let Some(routes) = picture_routes.as_ref() {
        let sources: Vec<PictureSource> = new_objects
            .iter()
            .filter(|(type_id, _)| !building_type_bounds.contains_key(type_id))
            .filter_map(|(type_id, _)| {
                let body = routes.object(type_id)?;
                let bib = routes
                    .art
                    .get(&body.section)
                    .and_then(|entry| entry.bib_shape.as_deref())
                    .and_then(|bib| routes.bibs.get(&bib.to_ascii_uppercase()))
                    .cloned();
                Some([Some(body), routes.buildup(type_id), bib])
            })
            .flatten()
            .flatten()
            .collect();
        pictures.prefetch(&sources, routes.art, asset_manager, theater_name);
    }
    for (type_id, _) in &new_objects {
        if building_type_bounds.contains_key(type_id) {
            continue;
        }
        let Some(object) = rules
            .and_then(|rules| rules.object(type_id))
            .filter(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
            })
        else {
            continue;
        };

        if let Some(routes) = picture_routes.as_ref()
            && let Some(body) = routes.object(type_id)
        {
            let buildup = routes.buildup(type_id);
            let bib = routes
                .art
                .get(&body.section)
                .and_then(|entry| entry.bib_shape.as_deref())
                .and_then(|bib| routes.bibs.get(&bib.to_ascii_uppercase()));

            if browser_pictures {
                pictures = PictureSources::default();
            }
            let bounds = pictures.building_bounds(
                routes.art,
                asset_manager,
                theater_name,
                &body,
                buildup.as_ref(),
                bib,
            );
            building_type_bounds.insert(type_id.clone(), bounds);
            continue;
        }

        let Some(main) = object_sources.get(&(ShpImageKind::Object, type_id.clone())) else {
            continue;
        };
        let make_file = shp_files.get(&(
            ShpImageKind::Object,
            format!("{type_id}_MAKE").to_ascii_uppercase(),
        ));
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        let make = make_file.and_then(|file| asset_manager.get_ref(file));

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let make_share = make_file.and_then(|file| asset_manager.get_shared(file));
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        let make = make_share.as_deref();
        if make_file.is_some() && make.is_none() {
            continue;
        }
        let bib = art
            .and_then(|art| art.resolve_metadata_entry(type_id, &object.image))
            .and_then(|entry| entry.bib_shape.as_ref())
            .and_then(|bib| object_sources.get(&(ShpImageKind::Object, bib.to_ascii_uppercase())))
            .and_then(Option::as_ref);
        match building_type_render_bounds(
            main.as_ref().map(|source| source.data.as_ref()),
            make,
            bib.map(|source| source.data.as_ref()),
        ) {
            Ok(bounds) => {
                building_type_bounds.insert(type_id.clone(), bounds);
            }
            Err(error) => log::warn!("Building bounds unavailable for {type_id}: {error}"),
        }
    }

    if let Some(art_reg) = art {
        for (type_id, color) in &new_objects {
            if type_id.contains('_') {
                continue;
            }
            let rules_image: String = rules
                .and_then(|r| r.object(type_id))
                .map(|o| o.image.clone())
                .unwrap_or_else(|| type_id.clone());
            let Some(entry) = art_reg.resolve_metadata_entry(type_id, &rules_image) else {
                continue;
            };
            let palette_context = if entry.terrain_palette {
                ShpPaletteContext::Cell
            } else {
                ShpPaletteContext::SelectedScheme
            };
            for name in entry.factory_door.names() {
                let upper = name.to_ascii_uppercase();

                let picture = picture_routes.as_mut().and_then(|routes| {
                    let source = routes.doors.get(&upper)?.clone();
                    Some(routes.frame_count(&source))
                });
                let count = match (object_shp_frame_counts.get(&upper), picture) {
                    (Some(&count), _) => count,
                    (None, Some(None)) => continue,
                    (None, Some(Some(count))) => {
                        object_shp_frame_counts.insert(upper.clone(), count);
                        count
                    }
                    (None, None) => {
                        let candidates = art_data::theater_shp_names(&upper, theater_name)
                            .map(|name| format!("{name}.SHP"));
                        let Some((file, data)) = find_shp(asset_manager, &candidates) else {
                            continue;
                        };
                        let Ok(count) = ShpFile::frame_count_from_bytes(&data) else {
                            continue;
                        };
                        object_shp_frame_counts.insert(upper.clone(), count);
                        shp_files.insert((ShpImageKind::Object, upper.clone()), file.to_string());
                        count
                    }
                };
                for frame in 0..count {
                    needed.insert(ShpSpriteKey {
                        palette_context,
                        type_id: upper.as_str().into(),
                        facing: 0,
                        frame,
                        house_color: *color,
                    });
                }
            }
        }
    }

    if let Some(webbed) = rules.and_then(|rules| rules.general.webbed_infantry.as_deref()) {
        let upper = webbed.to_ascii_uppercase();
        for (type_id, color) in &new_objects {
            let struggles = rules
                .and_then(|rules| {
                    rules.animation_sequence_in_category(
                        crate::rules::object_type::ObjectCategory::Infantry,
                        type_id,
                    )
                })
                .and_then(|set| set.infantry_action(crate::rules::infantry_sequence::DO_STRUGGLE))
                .is_some();
            if !struggles {
                continue;
            }

            let picture = object_shp_frame_counts
                .get(&upper)
                .is_none()
                .then(|| picture_routes.as_mut()?.anim_frames(webbed))
                .flatten();
            let count = match (object_shp_frame_counts.get(&upper), picture) {
                (Some(&count), _) => count,
                (None, Some(Some(count))) => {
                    object_shp_frame_counts.insert(upper.clone(), count);
                    count
                }
                (None, Some(None)) => break,
                (None, None) => {
                    let candidates =
                        effect_anim_shp_candidates(webbed, art, theater_ext, theater_name);
                    let Some((file, data)) = find_shp(asset_manager, &candidates) else {
                        break;
                    };
                    let Ok(count) = ShpFile::frame_count_from_bytes(&data) else {
                        break;
                    };
                    object_shp_frame_counts.insert(upper.clone(), count);
                    shp_files.insert((ShpImageKind::Object, upper.clone()), file.to_string());
                    count
                }
            };
            for frame in 0..count {
                needed.insert(ShpSpriteKey {
                    palette_context: ShpPaletteContext::Legacy,
                    type_id: upper.as_str().into(),
                    facing: 0,
                    frame,
                    house_color: *color,
                });
            }
        }
    }

    let mut registered_effects = EffectRegistry::default();
    let effect_names: Vec<(String, ShpImageKind)> = match previous_atlas {
        None => rules
            .map(|rules| {
                let mut names: Vec<_> = collect_effect_names(rules)
                    .into_iter()
                    .map(|name| (name, ShpImageKind::Animation))
                    .collect();
                let particles: std::collections::BTreeSet<_> = rules
                    .particle_types_iter()
                    .map(|particle| particle.image.clone())
                    .collect();
                names.extend(
                    particles
                        .into_iter()
                        .map(|name| (name, ShpImageKind::Particle)),
                );
                names
            })
            .unwrap_or_default(),
        Some(_) => Vec::new(),
    };

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let (effect_names, deferred_effects) = browser_effect_names(
        effect_names,
        rules,
        previous_atlas,
        &new_objects,
        cell_drawer_type_ids,
        anim_demand,
    );
    for (name, kind) in &effect_names {

        let candidates = if *kind == ShpImageKind::Animation {
            effect_anim_shp_candidates(name, art, theater_ext, theater_name)
        } else {
            let image = art.map_or_else(
                || name.clone(),
                |art| art.resolve_effective_image_id(name, name),
            );
            art_data::effect_shp_candidates(
                art_data::EffectImageKind::Particle,
                art,
                name,
                &image,
                theater_ext,
                theater_name,
            )
        };
        let required_cell_drawer = *kind == ShpImageKind::Animation
            && crate::util::native_string::contains_ascii_upper(name, cell_drawer_type_ids);

        let picture = art.is_some_and(|art| art.declares_picture(name));
        let found = if picture && *kind == ShpImageKind::Animation {
            art.and_then(|art| art.anim_runtime_config(name))
                .and_then(|config| config.raw_shp_frame_count)
                .and_then(|count| u16::try_from(count).ok())
                .filter(|&count| count > 0)
                .map(|count| (None, Ok(count)))
        } else if picture {

            picture_routes
                .as_mut()
                .and_then(|routes| routes.anim_frames(name).flatten())
                .map(|count| (None, Ok(count)))
        } else {
            find_shp(asset_manager, &candidates)
                .map(|(file, data)| (Some(file), ShpFile::frame_count_from_bytes(&data)))
        };
        match found {
            Some((file, counted)) => match counted {
                Ok(raw_count) => {
                    let name_upper = name.to_ascii_uppercase();
                    let scheduler_owned = *kind == ShpImageKind::Animation
                        && art.is_some_and(|registry| {
                            registry.scheduler_anim_types().contains(&name_upper)
                        });
                    let config = art
                        .filter(|_| *kind == ShpImageKind::Animation)
                        .and_then(|registry| registry.anim_runtime_config(name));
                    let shadow = config.is_some_and(|config| config.shadow);

                    let count = register_effect_anim_frames(
                        &mut needed,
                        &mut active_anim_frame_counts,
                        name,
                        raw_count,
                        scheduler_owned,
                        shadow,
                        if *kind == ShpImageKind::Animation {
                            anim_frame_context(config, ShpPaletteContext::GlobalAnim)
                        } else {
                            ShpPaletteContext::Particle
                        },
                    );
                    if *kind == ShpImageKind::Animation {
                        registered_effects
                            .frames
                            .insert(name_upper.clone(), (name.clone(), raw_count));
                        registered_effects.type_ids.insert(name.clone());
                    }
                    if let Some(file) = file {
                        shp_files.insert((*kind, name_upper), file.to_string());
                    }
                    log::debug!("Effect anim {}: {} frames from {:?}", name, count, file);
                }
                Err(error) if required_cell_drawer => {
                    return PreparedSpriteAtlas::Abandoned(format!(
                        "bound cell-drawer animation [{name}] failed SHP decode: {error}"
                    ));
                }
                Err(_) => {}
            },
            None if required_cell_drawer => {
                return PreparedSpriteAtlas::Abandoned(format!(
                    "bound cell-drawer animation [{name}] has no SHP asset"
                ));
            }
            None => {}
        }
    }

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        registered_effects.deferred = deferred_effects;
    }

    let mut parachutes: Vec<&str> = Vec::new();
    if let Some(rules) = rules.filter(|_| previous_atlas.is_none()) {
        parachutes.extend(rules.general.parachute_shp.as_deref());
        if rules.npatch() {
            parachutes.extend(rules.general.vehicle_parachute.as_deref());
        }
    }
    for shp_name in parachutes {
        let candidates = [
            format!("{}.shp", shp_name.to_ascii_lowercase()),
            format!("{}.SHP", shp_name),
        ];

        let found = match picture_routes
            .as_mut()
            .and_then(|routes| routes.anim_frames(shp_name))
        {
            Some(Some(count)) => Some((None, Ok(count))),
            Some(None) => {
                log::warn!("Parachute picture {shp_name} has no frames; chute will not render");
                continue;
            }
            None => find_shp(asset_manager, &candidates)
                .map(|(file, data)| (Some(file), ShpFile::frame_count_from_bytes(&data))),
        };
        match found {
            Some((file, counted)) => match counted {
                Ok(frame_count) => {
                    for frame in 0..frame_count {
                        needed.insert(ShpSpriteKey {
                            palette_context: ShpPaletteContext::GlobalAnim,
                            type_id: shp_name.into(),
                            facing: 0,
                            frame,
                            house_color: HouseColorIndex(0),
                        });
                    }
                    active_anim_frame_counts.insert(shp_name.to_string(), frame_count);
                    if let Some(file) = file {
                        shp_files.insert(
                            (ShpImageKind::Animation, shp_name.to_ascii_uppercase()),
                            file.to_string(),
                        );
                    }
                    log::debug!(
                        "Parachute SHP {}: {} frames loaded (unit palette per AltPalette=yes)",
                        shp_name,
                        frame_count
                    );
                }
                Err(_) => log::warn!(
                    "Parachute SHP {} found in MIX but failed to parse",
                    shp_name
                ),
            },
            None => log::warn!(
                "Parachute SHP {} not found in MIX archives — chute will not render",
                shp_name
            ),
        }
    }

    if previous_atlas.is_none() {
        let candidates = ["infshdw.shp".to_string(), "INFSHDW.SHP".to_string()];
        match find_shp(asset_manager, &candidates)
            .and_then(|(file, data)| Some((file, ShpFile::frame_count_from_bytes(&data).ok()?)))
        {
            Some((file, frame_count)) if frame_count > INFANTRY_AIR_SHADOW_FRAME => {
                needed.insert(ShpSpriteKey {
                    palette_context: ShpPaletteContext::GlobalAnim,
                    type_id: INFANTRY_AIR_SHADOW_SHP.into(),
                    facing: 0,
                    frame: INFANTRY_AIR_SHADOW_FRAME,
                    house_color: HouseColorIndex(0),
                });
                shp_files.insert(
                    (ShpImageKind::Animation, INFANTRY_AIR_SHADOW_SHP.to_string()),
                    file.to_string(),
                );
            }
            _ => log::warn!("INFSHDW.SHP frame 1 missing: airborne infantry draw no shadow"),
        }
    }

    #[cfg(feature = "phobos")]
    if previous_atlas.is_none()
        && let Some(rules) = rules
    {
        register_custom_harvest_frames(
            &mut needed,
            &mut shp_files,
            asset_manager,
            rules,
            art,
            theater_ext,
            theater_name,
            picture_routes.as_mut(),
        );
    }

    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    let effects = previous_atlas.map_or(&registered_effects, |atlas| &atlas.effects);

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let merged_effects = previous_atlas.map(|atlas| atlas.effects.merged(&registered_effects));
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    let effects = merged_effects.as_ref().unwrap_or(&registered_effects);
    insert_anim_remap_frame_keys(&mut needed, effects, &new_remaps);

    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    if let Some(atlas) = previous_atlas {
        insert_anim_remap_frame_keys(&mut needed, &registered_effects, &atlas.covered_anim_remaps);
    }

    let mut contextual = Vec::with_capacity(needed.len());
    for key in &needed {
        if key.palette_context == ShpPaletteContext::GlobalAnim
            && effects.type_ids.contains(key.type_id.as_str())
        {
            let mut global = key.clone();
            global.house_color = HouseColorIndex(0);
            contextual.push(global.clone());
            if crate::util::native_string::contains_ascii_upper(
                key.type_id.as_str(),
                cell_drawer_type_ids,
            ) {
                global.palette_context = ShpPaletteContext::AnimCell;
                contextual.push(global);
            }
        }
    }
    needed.extend(contextual);

    if needed.is_empty() && previous_atlas.is_none() {
        log::info!("No SHP sprite entities found");
        return PreparedSpriteAtlas::Unchanged;
    }

    let resolved = |key: &ShpSpriteKey| {
        previous_atlas.is_some_and(|atlas| {
            atlas.entries.contains_key(key) || atlas.unrenderable.contains(key)
        })
    };
    let mut new_keys: Vec<ShpSpriteKey> = needed
        .iter()
        .filter(|key| !resolved(key))
        .cloned()
        .collect();
    new_keys.sort_unstable_by(sprite_key_cmp);

    let key_pictures: Vec<Option<PictureSource>> =
        picture_routes.as_ref().map_or_else(Vec::new, |routes| {
            new_keys.iter().map(|key| routes.key(key)).collect()
        });
    let picture_of = |index: usize| key_pictures.get(index).and_then(Option::as_ref);
    log::info!(
        "Sprite atlas: {} already resolved, {} new to render, {} total needed",
        needed.len() - new_keys.len(),
        new_keys.len(),
        needed.len(),
    );

    let effect_palette: Option<Palette> = asset_manager
        .get_ref("anim.pal")
        .and_then(|d| Palette::from_bytes(d).ok());
    let bullet_palette = asset_manager
        .get_ref("palette.pal")
        .and_then(|data| Palette::from_bytes(data).ok());
    if effect_palette.is_none() && !effects.type_ids.is_empty() {
        log::warn!("anim.pal not found — world effect SHPs will use unit.pal (wrong colors)");
    }

    let mut extra_palettes: HashMap<&str, Option<Palette>> = HashMap::new();
    let mut extra_palette_names = HashMap::new();
    let mut cell_palette_type_ids = cell_drawer_type_ids.clone();
    let mut extra_palette_type_ids = HashSet::new();
    let new_types: HashSet<&str> = new_keys.iter().map(|key| key.type_id.as_str()).collect();
    for type_id in new_types {
        let base = type_id.strip_suffix("_MAKE").unwrap_or(type_id);
        let object = rules.and_then(|rules| rules.object(base));
        let image = object.map_or(base, |object| object.image.as_str());
        if art
            .and_then(|art| art.resolve_metadata_entry(base, image))
            .is_some_and(|entry| entry.terrain_palette)
        {
            cell_palette_type_ids.insert(type_id.to_ascii_uppercase());
        }
        if let Some(name) = object.and_then(|object| object.custom_palette_name()) {
            let palette = extra_palettes.entry(name).or_insert_with(|| {
                rules?
                    .load_extra_building_palette(asset_manager, theater_ext, Some(name))
                    .map(|(_, palette)| palette)
            });
            if palette.is_some() {
                extra_palette_type_ids.insert(type_id.to_ascii_uppercase());
                extra_palette_names.insert(type_id.to_ascii_uppercase(), name);
            }
        }
    }

    for key in &new_keys {
        if let ShpPaletteContext::ExtraScheme(palette) = key.palette_context
            && let Some(name) = interner.map(|interner| interner.resolve(palette))
        {
            extra_palettes.entry(name).or_insert_with(|| {
                rules?
                    .load_extra_building_palette(asset_manager, theater_ext, Some(name))
                    .map(|(_, palette)| palette)
            });
        }
    }
    let mut ares_palette_files: HashMap<String, Option<Palette>> = HashMap::new();
    let mut ares_palettes = AresCustomPalettes::default();
    for key in &new_keys {
        ares_palettes.register(key, rules, art, theater_ext, &mut |file| {
            ares_palette_files
                .entry(file.to_owned())
                .or_insert_with(|| {
                    asset_manager
                        .get_ref(file)
                        .and_then(|data| Palette::from_bytes(data).ok())
                })
                .is_some()
        });
    }
    let palette_choices: Vec<SpritePaletteChoice> = new_keys
        .iter()
        .map(|key| {
            let extra_available = match key.palette_context {
                ShpPaletteContext::ExtraScheme(palette) => interner
                    .and_then(|interner| extra_palettes.get(interner.resolve(palette)))
                    .is_some_and(Option::is_some),
                _ => !extra_palette_type_ids.is_empty(),
            };
            sprite_palette_for_key(
                key,
                art,
                &effects.type_ids,
                &cell_palette_type_ids,
                extra_available.then_some(&extra_palette_type_ids),
                &ares_palettes,
            )
        })
        .collect();
    if cell_palette.is_none() && palette_choices.contains(&SpritePaletteChoice::CellIso) {
        return PreparedSpriteAtlas::Abandoned(
            "terrain-attached animations require the active theater ISO palette".to_string(),
        );
    }
    if bullet_palette.is_none() && palette_choices.contains(&SpritePaletteChoice::Bullet) {
        return PreparedSpriteAtlas::Abandoned(
            "visible projectiles require PALETTE.PAL".to_string(),
        );
    }
    if effect_palette.is_none()
        && new_keys.iter().zip(&palette_choices).any(|(key, choice)| {
            *choice != SpritePaletteChoice::AresCustom
                && matches!(
                    key.palette_context,
                    ShpPaletteContext::BulletAnim
                        | ShpPaletteContext::AnimPalette
                        | ShpPaletteContext::Harvest
                )
        })
    {
        return PreparedSpriteAtlas::Abandoned(
            "literal animation palettes require ANIM.PAL".to_string(),
        );
    }

    let mut raster = ShpRasterWork {
        keys: Vec::with_capacity(new_keys.len()),
        sources: Vec::new(),
        render_palettes: Vec::new(),

        rows: previous_atlas
            .map(|atlas| atlas.palettes.registry())
            .unwrap_or_default(),
        harvest_overlay: None,
        max_rows: max_texture_dimension_2d,
    };
    let mut render_palette_rows: HashMap<
        (SpritePaletteChoice, &str, Option<HouseColorIndex>),
        usize,
    > = HashMap::new();
    let mut prepared_pictures = crate::render::picture_atlas::PreparedPictures::default();
    let mut picture_batches = std::collections::VecDeque::new();
    let mut picture_unrenderable = Vec::new();

    if let (Some(art), Some(routes)) = (art, picture_routes.as_mut()) {
        use crate::render::picture_atlas::{HouseColor, PictureFrameId, PictureKey};
        let mut new_frames: Vec<(PictureFrameId, &PictureSource)> = Vec::new();
        let mut new_frame_ids = HashSet::new();
        for (index, key) in new_keys.iter().enumerate() {
            let Some(source) = picture_of(index) else {
                continue;
            };
            let house = (key_house_remap(key, palette_choices[index])
                && key.house_color != crate::rules::house_colors::NO_REMAP)
                .then_some(key.house_color);
            let infantry = shp_key_is_infantry(key, rules);
            let frame = crate::render::picture_atlas::picture_file(
                source,
                art,
                asset_manager,
                theater_name,
            )
            .and_then(|file| {
                let count = routes.frame_count(source)?;
                Some(PictureFrameId {
                    file,
                    size: source.decl.size,
                    frame: shp_frame_index(key, usize::from(count), infantry)?,
                    deferred: house.is_some(),
                })
            });
            let Some(frame) = frame else {
                picture_unrenderable.push(key.clone());
                continue;
            };
            match previous_atlas.and_then(|atlas| atlas.picture_frames.get(&frame)) {
                Some(None) => {
                    picture_unrenderable.push(key.clone());
                    continue;
                }
                Some(Some(_)) => {}
                None => {
                    if new_frame_ids.insert(frame.clone()) {
                        new_frames.push((frame.clone(), source));
                    }
                }
            }
            let kind = key.palette_context.image_kind();
            let draw_offsets = if kind == ShpImageKind::Projectile
                || key.palette_context == ShpPaletteContext::Harvest
            {
                (0, 0)
            } else {
                art_draw_offsets(Some(art), &key.type_id, kind)
            };
            prepared_pictures.keys.push(PictureKey {
                key: key.clone(),
                frame,
                draw_offsets,

                extended: shp_key_is_building_body(key, rules),
                house,
            });
        }
        if browser_pictures {
            picture_batches =
                PictureBatch::plan(new_frames, asset_manager, PictureBatch::DECODE_BUDGET);
        } else {

            pictures.prefetch(
                new_frames.iter().map(|(_, source)| *source),
                art,
                asset_manager,
                theater_name,
            );
            let drawn = crate::sim::parallel::map(&new_frames, |(frame, source)| {
                let house = if frame.deferred {
                    HouseColor::Deferred
                } else {
                    HouseColor::Own
                };
                pictures.frame(source, frame.frame, house)
            });

            let mut hd_files = HashSet::with_capacity(new_frames.len());
            for (frame, source) in &new_frames {
                let file = (frame.file.clone(), frame.size);
                if hd_files.insert(file.clone())
                    && let Some(hd) = pictures.hd_source(source)
                {
                    prepared_pictures.hd_sources.push((file, hd));
                }
            }
            let mut empty = HashSet::new();
            for ((id, _), drawn) in new_frames.into_iter().zip(drawn) {
                match drawn {
                    Some(drawn) => prepared_pictures.frames.push((id, drawn)),
                    None => {
                        empty.insert(id);
                    }
                }
            }
            prepared_pictures.keys.retain(|key| {
                let drawn = !empty.contains(&key.frame);
                if !drawn {
                    picture_unrenderable.push(key.key.clone());
                }
                drawn
            });
            prepared_pictures.empty = empty.into_iter().collect();
        }
        if !prepared_pictures.frames.is_empty() || !picture_batches.is_empty() {
            prepared_pictures.ramps = crate::render::picture_atlas::ramp_strip(
                rules.map_or(&HouseColorRamps::default(), |rules| {
                    &rules.house_color_ramps
                }),
            );
        }
    }

    if prepared_pictures.frames.is_empty() {
        drop(pictures);
    } else {
        crate::sim::parallel::drop_on_pool(pictures);
    }
    for (index, (key, palette_choice)) in new_keys.into_iter().zip(palette_choices).enumerate() {

        if art.is_some() && picture_of(index).is_some() {
            continue;
        }
        let projectile = key.palette_context.is_projectile();
        let kind = key.palette_context.image_kind();
        let same_source = raster.keys.last().is_some_and(|last| {
            last.key.type_id == key.type_id && last.key.palette_context.image_kind() == kind
        });
        if !same_source {
            let file = if projectile {
                projectile_files
                    .get(key.type_id.as_str())
                    .map(|(file, _)| file.as_str())
            } else {
                shp_files
                    .get(&(kind, key.type_id.to_ascii_uppercase()))
                    .map(String::as_str)
            };

            let mut source = match object_sources.remove(&(kind, key.type_id.to_string())) {
                Some(decoded) => decoded.map(ShpRasterSource::Decoded),
                None => find_shp_source(
                    asset_manager,
                    &key.type_id,
                    file,
                    theater_ext,
                    theater_name,
                    rules,
                    art,
                    kind,
                )
                .map(ShpRasterSource::Found),
            };
            if projectile && let Some(source) = &mut source {

                source.clear_draw_offsets();
            }
            raster.sources.push(source);
        }
        let (pal, extra_name): (&Palette, &str) = match palette_choice {
            SpritePaletteChoice::Anim => (effect_palette.as_ref().unwrap_or(palette), ""),
            SpritePaletteChoice::Unit => (palette, ""),
            SpritePaletteChoice::CellIso => (
                cell_palette.expect("cell-drawer palette was validated before atlas rendering"),
                "",
            ),
            SpritePaletteChoice::Bullet => (
                bullet_palette.as_ref().expect("bullet palette validated"),
                "",
            ),
            SpritePaletteChoice::ExtraBuilding => {
                let name = match key.palette_context {
                    ShpPaletteContext::ExtraScheme(palette) => interner
                        .expect("custom animation palette was resolved through the interner")
                        .resolve(palette),
                    _ => extra_palette_names[key.type_id.to_ascii_uppercase().as_str()],
                };
                let palette = extra_palettes[name]
                    .as_ref()
                    .expect("chosen only when loaded");
                (palette, name)
            }
            SpritePaletteChoice::AresCustom => {
                let name = ares_palettes
                    .file(&key)
                    .expect("chosen only when registered");
                let palette = ares_palette_files[name]
                    .as_ref()
                    .expect("registered only when loaded");
                (palette, name)
            }
        };
        let house_remap = key_house_remap(&key, palette_choice);
        let remap = (house_remap && key.house_color != crate::rules::house_colors::NO_REMAP)
            .then_some(key.house_color);
        let palette = *render_palette_rows
            .entry((palette_choice, extra_name, remap))
            .or_insert_with(|| {
                raster
                    .render_palettes
                    .push(shp_render_palette(pal, house_remap, &key, rules).into_owned());
                raster.render_palettes.len() - 1
            });
        raster.keys.push(ShpRasterKey {
            infantry: shp_key_is_infantry(&key, rules),
            required: crate::util::native_string::contains_ascii_upper(
                key.type_id.as_str(),
                cell_drawer_type_ids,
            ),
            source: raster.sources.len() - 1,
            palette,
            key,
        });
    }

    let load_harvest_overlay = !previous_atlas.is_some_and(|atlas| atlas.harvest_overlay_loaded)
        && entities.values().any(|e| e.miner().is_some());
    if load_harvest_overlay {
        raster.harvest_overlay = harvest_overlay_source(asset_manager);
    }

    PreparedSpriteAtlas::Raster(
        raster,
        ShpAtlasUpload {
            started,
            initial: previous_atlas.is_none(),
            registered_effects,
            make_frame_counts,
            active_anim_frame_counts,
            object_shp_frame_counts,
            building_type_bounds,
            shp_files,
            projectile_files,
            new_objects,
            new_remaps,
            load_harvest_overlay,
            pictures: prepared_pictures,
            picture_batches,
            picture_unrenderable,
        },
    )
}

fn shp_key_is_building_body(key: &ShpSpriteKey, rules: Option<&RuleSet>) -> bool {
    let type_id = key.type_id.strip_suffix("_MAKE").unwrap_or(&key.type_id);
    key.palette_context.image_kind() == ShpImageKind::Object
        && rules
            .and_then(|rules| rules.object(type_id))
            .is_some_and(|object| {
                object.category == crate::rules::object_type::ObjectCategory::Building
            })
}

fn key_house_remap(key: &ShpSpriteKey, palette_choice: SpritePaletteChoice) -> bool {
    match key.palette_context {
        ShpPaletteContext::Legacy => palette_choice != SpritePaletteChoice::CellIso,
        _ => matches!(
            palette_choice,
            SpritePaletteChoice::Unit | SpritePaletteChoice::ExtraBuilding
        ),
    }
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn browser_effect_names(
    names: Vec<(String, ShpImageKind)>,
    rules: Option<&RuleSet>,
    previous_atlas: Option<&SpriteAtlas>,
    new_objects: &HashSet<(String, HouseColorIndex)>,
    cell_drawer_type_ids: &HashSet<String>,
    demand: &crate::render::sprite_atlas_demand::AnimDemand,
) -> (Vec<(String, ShpImageKind)>, HashMap<String, String>) {
    let mut left_to_growth = previous_atlas
        .map(|atlas| atlas.effects.deferred.clone())
        .unwrap_or_default();
    let (Some(rules), Some(match_types)) = (rules, demand.match_types.as_ref()) else {
        return (names, left_to_growth);
    };
    let Some(atlas) = previous_atlas else {
        let mut deferred = crate::render::sprite_atlas_demand::deferred_anims(
            rules,
            match_types,

            |name| cell_drawer_type_ids.contains(name) || rules.object(name).is_some(),
        );
        for live in &demand.live {
            deferred.remove(&live.to_ascii_uppercase());
        }
        let names = names
            .into_iter()
            .filter(|(name, kind)| {
                let upper = name.to_ascii_uppercase();
                let keep = *kind != ShpImageKind::Animation || !deferred.contains(&upper);
                if !keep {
                    left_to_growth.insert(upper, name.clone());
                }
                keep
            })
            .collect();
        return (names, left_to_growth);
    };
    let new_types: std::collections::BTreeSet<&str> = new_objects
        .iter()
        .map(|(type_id, _)| type_id.as_str())
        .collect();
    let object_anims = new_types
        .into_iter()
        .filter_map(|type_id| rules.object(type_id))
        .flat_map(|object| crate::render::sprite_atlas_demand::object_anim_names(rules, object));
    let mut grown = names;
    for name in demand.live.iter().cloned().chain(object_anims) {
        if !atlas
            .effects
            .deferred
            .contains_key(&name.to_ascii_uppercase())
        {
            continue;
        }

        if let Some(spelled) = left_to_growth.remove(&name.to_ascii_uppercase()) {
            grown.push((spelled, ShpImageKind::Animation));
        }
    }
    (grown, left_to_growth)
}
