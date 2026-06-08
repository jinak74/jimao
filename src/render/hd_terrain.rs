use std::path::PathBuf;

use super::hd_art::{TwinSwap, compose_rgba_twin, create_twin_texture, write_twin};
use super::hd_loader::HdLoader;

const MAX_IN_FLIGHT: usize = 512;

const UPLOAD_BYTES_PER_FRAME: usize = 16 << 20;

pub(crate) fn tile_hash(width: u32, height: u32, rgba: &[u8]) -> u64 {
    super::hd_art::frame_hash(width, height, rgba)
}

fn pack_dir() -> Option<PathBuf> {
    super::hd_art::pack_subdir("terrain")
}

pub(crate) fn dump_tiles<'a>(images: impl IntoIterator<Item = &'a crate::map::theater::TileImage>) {
    dump_rgba(
        images
            .into_iter()
            .map(|tile| (tile.width, tile.height, tile.rgba.as_slice())),
        "rgba",
    );
}

pub(crate) fn dump_rgba<'a>(
    pictures: impl IntoIterator<Item = (u32, u32, &'a [u8])>,
    extension: &str,
) {
    let Some(dump) = std::env::var("JIMAO_HD_DUMP_TERRAIN")
        .ok()
        .map(PathBuf::from)
    else {
        return;
    };
    let pack = pack_dir();
    let _ = std::fs::create_dir_all(&dump);
    let mut written = 0;
    for (width, height, rgba) in pictures {
        if width == 0 || height == 0 || rgba.len() != (width * height * 4) as usize {
            continue;
        }
        let name = format!("{:016x}", tile_hash(width, height, rgba));
        if pack
            .as_ref()
            .is_some_and(|pack| pack.join(format!("{name}.png")).exists())
        {
            continue;
        }
        let path = dump.join(format!("{name}.{extension}"));
        if path.exists() {
            continue;
        }
        let mut bytes = Vec::with_capacity(4 + rgba.len());
        bytes.extend_from_slice(&(width as u16).to_le_bytes());
        bytes.extend_from_slice(&(height as u16).to_le_bytes());
        bytes.extend_from_slice(rgba);
        if std::fs::write(path, bytes).is_ok() {
            written += 1;
        }
    }
    log::info!(
        "HD art terrain dump: {written} new .{extension} in {}",
        dump.display()
    );
}

pub(crate) struct RgbaTwin {
    dir: PathBuf,

    rgba: Vec<u8>,
    size: [u32; 2],

    pictures: Vec<([u32; 2], [u32; 2])>,
    label: &'static str,

    debug: [u8; 3],
    texture: Option<wgpu::Texture>,
    binding: Option<wgpu::BindGroup>,

    asked: usize,

    loader: Option<HdLoader>,

    left_out: bool,
    swap: TwinSwap,
}

impl RgbaTwin {

    pub(crate) fn new(
        label: &'static str,
        rgba: Vec<u8>,
        size: [u32; 2],
        pictures: Vec<([u32; 2], [u32; 2])>,
        debug: [u8; 3],
    ) -> Option<Self> {
        let dir = pack_dir().filter(|dir| dir.is_dir())?;
        (rgba.len() == (size[0] * size[1] * 4) as usize).then_some(Self {
            dir,
            rgba,
            size,
            pictures,
            label,
            debug,
            texture: None,
            binding: None,
            asked: 0,
            loader: None,
            left_out: false,
            swap: TwinSwap::default(),
        })
    }

    fn picture(&self, [x, y]: [u32; 2], [width, height]: [u32; 2]) -> Vec<u8> {
        let mut rgba = Vec::with_capacity((width * height * 4) as usize);
        for row in y..y + height {
            let start = ((row * self.size[0] + x) * 4) as usize;
            rgba.extend_from_slice(&self.rgba[start..start + (width * 4) as usize]);
        }
        rgba
    }

    fn art_path(&self, index: usize) -> (PathBuf, [u32; 2]) {
        let (origin, size) = self.pictures[index];
        let native = self.picture(origin, size);
        let hash = tile_hash(size[0], size[1], &native);
        (
            self.dir.join(format!("{hash:016x}.png")),
            size.map(|v| v * 2),
        )
    }

    fn put_art(&self, queue: &wgpu::Queue, texture: &wgpu::Texture, index: usize, art: &[u8]) {
        let Some(&(origin, size)) = self.pictures.get(index) else {
            return;
        };
        let native = self.picture(origin, size);
        let texels = compose_rgba_twin(&native, size, Some(art), self.debug);
        write_twin(
            queue,
            texture,
            origin.map(|v| v * 2),
            size.map(|v| v * 2),
            &texels,
        );
    }

    pub(crate) fn bind(
        &mut self,
        device: &wgpu::Device,
        queue: &wgpu::Queue,
        slot: &mut wgpu::BindGroup,
        on: bool,
        make: impl FnOnce(&wgpu::TextureView) -> wgpu::BindGroup,
    ) {
        if on && !self.left_out && self.texture.is_none() {
            let size = self.size.map(|side| side * 2);
            let max = device.limits().max_texture_dimension_2d;
            if size[0] > max || size[1] > max {
                log::warn!(
                    "HD art: the {} twin ({}x{}) is past this GPU's {max} px; it stays 1x",
                    self.label,
                    size[0],
                    size[1]
                );
                self.left_out = true;
                self.rgba = Vec::new();
            } else {
                let texture = create_twin_texture(device, self.label, size);
                for &(origin, size) in &self.pictures {
                    let native = self.picture(origin, size);
                    let texels = compose_rgba_twin(&native, size, None, self.debug);
                    write_twin(
                        queue,
                        &texture,
                        origin.map(|v| v * 2),
                        size.map(|v| v * 2),
                        &texels,
                    );
                }
                self.binding = Some(make(&texture.create_view(&Default::default())));
                self.texture = Some(texture);
                log::info!(
                    "HD art: {} twin {}x{}, {} pictures",
                    self.label,
                    size[0],
                    size[1],
                    self.pictures.len()
                );
            }
        }
        if let Some(texture) = &self.texture {
            let mut uploaded = 0;
            while uploaded < UPLOAD_BYTES_PER_FRAME {
                let Some(loaded) = self.loader.as_mut().and_then(HdLoader::take) else {
                    break;
                };
                if let Some(art) = loaded.rgba {
                    uploaded += art.len();
                    self.put_art(queue, texture, loaded.key as usize, &art);
                }
            }
            if on && self.asked < self.pictures.len() {
                if super::hd_art::read_at_once() {
                    for index in self.asked..self.pictures.len() {
                        let (path, size) = self.art_path(index);
                        if let Some(art) = super::hd_loader::read_picture(&path, size) {
                            self.put_art(queue, texture, index, &art);
                        }
                    }
                    self.asked = self.pictures.len();
                } else {
                    while self.asked < self.pictures.len()
                        && self
                            .loader
                            .as_ref()
                            .is_none_or(|loader| loader.in_flight() < MAX_IN_FLIGHT)
                    {
                        let index = self.asked;
                        let (path, size) = self.art_path(index);
                        self.loader
                            .get_or_insert_with(|| HdLoader::new("HD terrain reader"))
                            .request(index as u64, path, size);
                        self.asked += 1;
                    }
                }
            }
            if self.asked == self.pictures.len()
                && self
                    .loader
                    .as_ref()
                    .is_none_or(|loader| loader.in_flight() == 0)
            {

                self.rgba = Vec::new();
                self.loader = None;
            }
        }
        self.swap.set(slot, self.binding.as_ref(), on);
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    #[test]
    fn twin_pictures_keep_the_1x_coverage() {
        let native = [10, 20, 30, 255, 0, 0, 0, 0];
        let doubled = compose_rgba_twin(&native, [2, 1], None, [255, 0, 255]);
        assert_eq!(&doubled[..4], &[10, 20, 30, 255]);
        assert_eq!(&doubled[2 * 4..3 * 4], &[0; 4]);
        let art = [[90, 80, 70, 255]; 8].concat();
        let with_art = compose_rgba_twin(&native, [2, 1], Some(&art), [255, 0, 255]);
        if !crate::render::hd_switch::env_override().is_some_and(|(_, debug)| debug) {
            assert_eq!(&with_art[4..8], &[90, 80, 70, 255]);
        }
        assert_eq!(&with_art[3 * 4..4 * 4], &[0; 4]);
    }
}
