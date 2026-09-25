use super::*;
use crate::assets::{asset_manager::AssetManager, picture_file::PictureHeader};
use std::collections::VecDeque;

struct FileWork {
    source: PictureSource,
    file: String,
    bytes: PictureBytes,
    frames: Vec<PictureFrameId>,
}

pub(crate) struct PictureBatch(Vec<FileWork>);

pub(crate) const BROWSER_PAGE_SIDE: u32 = 2048;

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
#[derive(Default)]
pub(crate) struct BufferedPictureFrames {
    frames: Vec<(PictureFrameId, PictureFrame)>,
    texels: u64,
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
pub(crate) type BufferedPictureFrames = BrowserPictureFrames;

#[cfg(any(
    all(test, tests_render_a_r),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
#[derive(Default)]
pub(crate) struct BrowserPictureFrames;

#[cfg(any(
    all(test, tests_render_a_r),
    all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")
))]
impl BrowserPictureFrames {
    pub(crate) fn coalesce(&mut self, drawn: &mut PreparedPictures, _last: bool) {
        for (_, frame) in &mut drawn.frames {
            drop_empty_house_layer(&mut frame.sprite);
        }
    }
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
impl BufferedPictureFrames {
    pub(crate) fn coalesce(&mut self, drawn: &mut PreparedPictures, last: bool) {
        for (_, frame) in &drawn.frames {

            let [w, h] = frame
                .sprite
                .size
                .map(|side| u64::from(side) + u64::from(2 * PAGE_GAP));
            self.texels = self.texels.saturating_add(w * h);
        }
        self.frames.append(&mut drawn.frames);
        if last || self.texels >= u64::from(BROWSER_PAGE_SIDE).pow(2) {
            std::mem::swap(&mut self.frames, &mut drawn.frames);
            self.texels = 0;
        }
    }
}

impl PictureBatch {

    pub(crate) const DECODE_BUDGET: u64 = 48 << 20;

    pub(crate) fn plan(
        frames: Vec<(PictureFrameId, &PictureSource)>,
        assets: &AssetManager,
        budget: u64,
    ) -> VecDeque<Self> {
        let mut indexed: Vec<(usize, PictureFrameId, &PictureSource)> = frames
            .into_iter()
            .enumerate()
            .map(|(index, (id, source))| (index, id, source))
            .collect();
        indexed.sort_unstable_by(|left, right| {
            left.1
                .file
                .cmp(&right.1.file)
                .then(left.1.size.cmp(&right.1.size))
                .then(left.0.cmp(&right.0))
        });

        let mut file_groups = usize::from(!indexed.is_empty());
        for pair in indexed.windows(2) {
            if pair[0].1.file != pair[1].1.file || pair[0].1.size != pair[1].1.size {
                file_groups += 1;
            }
        }

        let mut batches = VecDeque::new();
        let mut group = Vec::with_capacity(file_groups);
        let mut total = 0u64;
        let mut cursor = 0;
        while cursor < indexed.len() {
            let end = (cursor + 1..indexed.len())
                .find(|&at| {
                    indexed[at].1.file != indexed[cursor].1.file
                        || indexed[at].1.size != indexed[cursor].1.size
                })
                .unwrap_or(indexed.len());
            let source = indexed[cursor].2;
            let size = indexed[cursor].1.size;
            let file = indexed[cursor].1.file.clone();
            let Some(bytes) = assets.get_shared(&file) else {
                cursor = end;
                continue;
            };
            let estimate = PictureHeader::read(&bytes).map_or(budget, |header| {
                let [w, h] = size
                    .map(|side| side.map(i32::unsigned_abs))
                    .unwrap_or([header.width, header.height]);

                let canvases =
                    (u64::from(header.width) * u64::from(header.height)).saturating_mul(16);
                u64::from(w)
                    .saturating_mul(u64::from(h))
                    .saturating_mul(u64::from(header.frames))
                    .saturating_mul(5)
                    .saturating_add(canvases)
            });
            if !group.is_empty() && total.saturating_add(estimate) > budget {
                batches.push_back(Self(std::mem::take(&mut group)));
                total = 0;
            }
            total = total.saturating_add(estimate);
            let mut frames = Vec::with_capacity(end - cursor);
            for slot in &mut indexed[cursor..end] {
                frames.push(PictureFrameId {
                    file: std::mem::take(&mut slot.1.file),
                    size: slot.1.size,
                    frame: slot.1.frame,
                    deferred: slot.1.deferred,
                });
            }
            group.push(FileWork {
                bytes: picture_bytes(&file, bytes, assets),
                source: source.clone(),
                file,
                frames,
            });
            cursor = end;
        }
        if !group.is_empty() {
            batches.push_back(Self(group));
        }
        batches
    }

    pub(crate) fn draw(self) -> PreparedPictures {
        let decoded = crate::sim::parallel::map(&self.0, |file| {
            let canvas = file.source.decl.size.map(|s| s.map(i32::unsigned_abs));
            GamePictureFrames::stream(file.bytes.clone(), canvas)
                .map(std::sync::Arc::new)
                .map_err(std::sync::Arc::new)
        });
        let mut result = PreparedPictures::default();
        for (file, decoded) in self.0.into_iter().zip(decoded) {
            let size = file.source.decl.size;
            let Some(decoded) = report_decoded(&file.source, &file.file, &decoded) else {
                result.empty.extend(file.frames);
                continue;
            };

            #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
            result.redraw.push((
                (file.file, size),
                file.bytes,
                file.source.decl.size.map(|s| s.map(i32::unsigned_abs)),
            ));
            #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
            if let Some(hd) = decoded.hd_source() {
                result.hd_sources.push(((file.file, size), hd));
            }
            for id in file.frames {
                let house = if id.deferred {
                    HouseColor::Deferred
                } else {
                    HouseColor::Own
                };
                if let Some(sprite) = decoded.page_sprite(id.frame, house) {
                    result.frames.push((
                        id,
                        PictureFrame {
                            canvas: decoded.canvas,
                            sprite,
                        },
                    ));
                } else {
                    result.empty.push(id);
                }
            }
        }
        result
    }
}
