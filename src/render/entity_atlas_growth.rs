use std::sync::mpsc;

use crate::assets::asset_manager::AssetManager;
use crate::map::houses::HouseColorMap;
use crate::render::batch::BatchRenderer;
use crate::render::sprite_atlas::{
    self, PreparedSpriteAtlas, ShpAtlasUpload, ShpRasterOutput, ShpRasterWork, SpriteAtlas,
};
use crate::render::unit_atlas::{self, UnitAtlas};
use crate::rules::ruleset::RuleSet;
use crate::sim::Touched;
use crate::sim::world::{ChangedLooks, Simulation};
use crate::util::time::Instant;

pub(crate) struct GrowthSource<'a> {
    pub(crate) sim: &'a Simulation,
    pub(crate) rules: Option<&'a RuleSet>,
    pub(crate) asset_manager: &'a AssetManager,
    pub(crate) house_colors: &'a HouseColorMap,
    pub(crate) theater_name: &'a str,
    pub(crate) theater_ext: &'a str,

    pub(crate) max_texture_dimension_2d: u32,
}

#[derive(Default)]
pub(crate) struct EntityAtlasGrowth {
    sprite: Option<Growth<ShpRasterOutput, ShpAtlasUpload>>,

    published: u64,
}

struct Growth<Output, Upload> {
    raster: mpsc::Receiver<Output>,
    upload: Upload,
    began: Instant,
    prepare_ms: f64,
}

fn elapsed_ms(since: Instant) -> f64 {
    since.elapsed().as_secs_f64() * 1000.0
}

pub(crate) struct EntityAtlasCheck {
    entities: Touched,
    anims: Touched,

    fogged_through: u64,

    house_colors: Option<HouseColorMap>,
}

impl Default for EntityAtlasCheck {

    fn default() -> Self {
        Self {
            entities: Touched::All,
            anims: Touched::All,
            fogged_through: 0,
            house_colors: None,
        }
    }
}

impl EntityAtlasCheck {

    pub(crate) fn note(&mut self, looks: ChangedLooks) {
        self.entities.absorb(looks.entities);
        self.anims.absorb(looks.anims);
    }

    pub(crate) fn finds_miss(
        &self,
        sim: &Simulation,
        rules: Option<&RuleSet>,
        sprite_atlas: Option<&SpriteAtlas>,
        unit_atlas: Option<&UnitAtlas>,
        house_colors: &HouseColorMap,
    ) -> bool {
        let (Touched::Ids(entities), Touched::Ids(anims)) = (&self.entities, &self.anims) else {
            return true;
        };
        if self.house_colors.as_ref() != Some(house_colors) {
            return true;
        }
        let objects: Vec<_> = entities
            .iter()
            .filter_map(|&id| sim.entities().get(id))
            .collect();

        let anims: Vec<_> = anims.iter().filter_map(|&id| sim.anim(id)).collect();

        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        if !sprite_atlas::atlas_covers_anim_types(
            sprite_atlas,
            anims
                .iter()
                .map(|anim| sim.interner().resolve(anim.type_id())),
        ) {
            return true;
        }
        let records = sim
            .fog()
            .fogged_objects()
            .range(self.fogged_through.saturating_add(1)..)
            .map(|(_, record)| record);
        !(sprite_atlas::atlas_covers_changes(
            sprite_atlas,
            &objects,
            &anims,
            records,
            sim.interner(),
            rules,
            house_colors,
        ) && unit_atlas::atlas_covers_objects(
            unit_atlas,
            objects.iter().copied(),
            rules,
            Some(sim.interner()),
        ))
    }

    pub(crate) fn checked(&mut self, sim: &Simulation, house_colors: &HouseColorMap) {
        for log in [&mut self.entities, &mut self.anims] {
            match log {
                Touched::Ids(ids) => ids.clear(),
                all => *all = Touched::Ids(Vec::new()),
            }
        }
        self.fogged_through = sim
            .fog()
            .fogged_objects()
            .last_key_value()
            .map_or(0, |(&id, _)| id);
        if self.house_colors.as_ref() != Some(house_colors) {
            self.house_colors = Some(house_colors.clone());
        }
    }
}

impl EntityAtlasGrowth {

    pub(crate) fn start(&mut self, source: &GrowthSource, sprite_atlas: Option<&SpriteAtlas>) {
        let sim = source.sim;
        if self.sprite.is_some() {
            return;
        }

        let coverage =
            sprite_atlas::EntityAtlasCoverage::collect(sim, source.rules, source.house_colors);
        if sprite_atlas::atlas_covers_world(
            sprite_atlas,
            sim.entities(),
            source.house_colors,
            &coverage.extra_types,
            &coverage.anim_remap_keys,
            Some(sim.interner()),
        ) && sprite_atlas::atlas_covers_sprite_keys(
            sprite_atlas,
            &coverage.frozen_keys,
            source.rules,
        ) {

            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            if sprite_atlas::atlas_covers_anim_types(
                sprite_atlas,
                coverage.anim_demand.live.iter().map(String::as_str),
            ) {
                return;
            }
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            return;
        }

        let Some((palette, cell_palette)) = crate::map::theater::load_theater_unit_and_iso_palettes(
            source.asset_manager,
            source.theater_name,
        ) else {
            log::warn!("Sprite atlas refresh skipped: theater palettes not found");
            return;
        };
        log::info!("Refreshing the sprite atlas: new SHP object types or colour remaps");
        let began = Instant::now();
        let prepared = sprite_atlas::prepare_sprite_atlas(
            source.max_texture_dimension_2d,
            sim.entities(),
            source.asset_manager,
            &palette,
            source.theater_ext,
            source.theater_name,
            source.rules,
            source.rules.map(|rules| rules.art()),
            source.house_colors,
            &coverage.extra_types,
            &coverage.anim_remap_keys,
            &coverage.cell_drawer_type_ids,
            &coverage.frozen_keys,
            Some(&cell_palette),
            sprite_atlas,
            Some(sim.interner()),
            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            &coverage.anim_demand,
        );
        match prepared {
            PreparedSpriteAtlas::Unchanged => {}
            PreparedSpriteAtlas::Abandoned(failure) => {
                log::warn!("{failure}; keeping the previous valid sprite atlas");
            }
            PreparedSpriteAtlas::Raster(work, upload) => self.grow_sprites(work, upload, began),
        }
    }

    fn grow_sprites(&mut self, work: ShpRasterWork, upload: ShpAtlasUpload, began: Instant) {
        match work.spawn() {
            Ok(raster) => {
                self.sprite = Some(Growth {
                    raster,
                    upload,
                    began,
                    prepare_ms: elapsed_ms(began),
                });
            }
            Err(err) => log::error!("Sprite atlas growth not started: {err}"),
        }
    }

    #[cfg(test)]
    pub(crate) fn grow_sprites_for_test(&mut self, work: ShpRasterWork, upload: ShpAtlasUpload) {
        self.grow_sprites(work, upload, Instant::now());
    }

    pub(crate) fn publish(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        batch: &BatchRenderer,
        sprite_atlas: &mut Option<SpriteAtlas>,
        wait: bool,
    ) -> bool {
        let published = self.published;
        if let Some((growth, output)) = finished(&mut self.sprite, wait)
            && growth.publish("Sprite", output, |upload, output| {
                upload.finish(device, queue, batch, output, sprite_atlas)
            })
        {
            self.published += 1;
        }
        self.published != published
    }

    pub(crate) fn cancel(&mut self) {
        self.sprite = None;
    }

    pub(crate) fn published(&self) -> u64 {
        self.published
    }

    #[cfg(test)]
    pub(crate) fn running(&self) -> bool {
        self.sprite.is_some()
    }
}

fn finished<Output, Upload>(
    growth: &mut Option<Growth<Output, Upload>>,
    wait: bool,
) -> Option<(Growth<Output, Upload>, Output)> {
    let raster = &growth.as_ref()?.raster;
    let output = if wait {
        raster.recv().map_err(|_| mpsc::TryRecvError::Disconnected)
    } else {
        raster.try_recv()
    };
    match output {
        Ok(output) => Some((growth.take()?, output)),
        Err(mpsc::TryRecvError::Empty) => None,

        Err(mpsc::TryRecvError::Disconnected) => {
            panic!("an entity atlas raster worker ended without its output")
        }
    }
}

impl<Output, Upload> Growth<Output, Upload> {

    fn publish(
        self,
        atlas: &str,
        output: Output,
        finish: impl FnOnce(Upload, Output) -> bool,
    ) -> bool {
        let publishing = Instant::now();
        let published = finish(self.upload, output);
        log::info!(
            "{atlas} atlas growth {} {:.1} ms after it began; main thread: \
             {:.1} ms preparing, {:.1} ms publishing",
            if published {
                "published"
            } else {
                "changed nothing"
            },
            elapsed_ms(self.began),
            self.prepare_ms,
            elapsed_ms(publishing),
        );
        published
    }
}
