use crate::assets::asset_manager::AssetManager;
use crate::assets::shp_file::ShpFile;
use crate::render::batch::{BatchRenderer, create_r8_texture_view};
use crate::render::gpu::GpuContext;
use crate::render::native_z::{ZSHAPE_TEXEL_BIAS, zshape_remap};

pub const BUILDNGZ_FILE: &str = "buildngz.sha";

pub struct BuildingZShape {
    pub bind_group: wgpu::BindGroup,
    pub width: u32,
    pub height: u32,

    pub frame_offset: (i32, i32),
}

pub struct ZShapeFrame {
    pub size: [u32; 2],

    pub offset: (i32, i32),

    pub texels: Vec<u8>,
}

pub fn decode_zshape_frame(bytes: &[u8], shp: &ShpFile) -> Option<ZShapeFrame> {
    let frame = shp.frames.first()?;
    let size = [frame.frame_width, frame.frame_height].map(u32::from);
    if size.contains(&0) {
        return None;
    }
    let data = ShpFile::encoded_frame_data(bytes, 0).ok()?;
    let texels = (0..(size[0] * size[1]) as usize)
        .map(|index| {
            let byte = data.get(index).copied().unwrap_or(0);
            (i32::from(zshape_remap(byte)) + ZSHAPE_TEXEL_BIAS).clamp(0, 255) as u8
        })
        .collect();
    let signed = |value: u16| i32::from(value as i16);
    Some(ZShapeFrame {
        size,
        offset: (signed(frame.frame_x), signed(frame.frame_y)),
        texels,
    })
}

impl BuildingZShape {

    pub fn load(
        gpu: &GpuContext,
        batch: &BatchRenderer,
        asset_manager: &AssetManager,
    ) -> Option<Self> {
        let file = asset_manager.load_file_from_mix(BUILDNGZ_FILE)?;
        let shp = match ShpFile::from_bytes(&file.bytes) {
            Ok(shp) => shp,
            Err(err) => {
                log::warn!("{BUILDNGZ_FILE}: unparsable z-shape: {err}");
                return None;
            }
        };
        let ZShapeFrame {
            size: [width, height],
            offset,
            texels,
        } = decode_zshape_frame(&file.bytes, &shp)?;

        if !crate::render::gpu::texture_fits(&gpu.device, [width, height]) {
            log::warn!(
                "{BUILDNGZ_FILE}: {width}x{height} px z-shape does not fit this GPU's {} px textures",
                gpu.device.limits().max_texture_dimension_2d
            );
            return None;
        }
        let view = create_r8_texture_view(gpu, "BUILDNGZ ZShape", &texels, width, height);
        log::info!(
            "BUILDNGZ.SHA z-shape: {width}x{height} from {} ({} frames)",
            file.source_archive,
            shp.frames.len()
        );
        Some(Self {
            bind_group: batch.create_zshape_bind_group(gpu, &view),
            width,
            height,
            frame_offset: offset,
        })
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::assets::shp_file::ShpFrame;

    fn shp(width: u16, height: u16, frame: ShpFrame) -> ShpFile {
        ShpFile {
            width,
            height,
            frames: vec![frame],
        }
    }

    #[test]
    fn the_frame_reads_its_encoded_bytes_and_keeps_a_signed_offset() {
        let frame = ShpFrame {
            frame_x: 1,
            frame_y: (-2i16) as u16,
            frame_width: 2,
            frame_height: 2,
            format: 1,
            radar_color: [0; 3],
            pixels: vec![0x41, 0x43, 0x45, 0x47],
        };

        let mut bytes = vec![0u8; 8 + 24];
        bytes[6] = 1;
        bytes[8 + 4..8 + 8].copy_from_slice(&[2, 0, 2, 0]);
        bytes[8 + 20..8 + 24].copy_from_slice(&32u32.to_le_bytes());
        bytes.extend([0x41, 0x43, 0x00]);
        let decoded = decode_zshape_frame(&bytes, &shp(4, 3, frame)).unwrap();
        assert_eq!(decoded.size, [2, 2]);
        assert_eq!(decoded.offset, (1, -2));

        assert_eq!(decoded.texels, [128, 130, 128, 128]);
    }
}
