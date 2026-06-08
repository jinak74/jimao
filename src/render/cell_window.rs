use crate::map::resolved_terrain::{LevelSpan, ResolvedTerrainCell, ResolvedTerrainGrid};
use crate::map::terrain::{HEIGHT_STEP, TILE_HEIGHT, TILE_WIDTH};
use crate::render::overlay_atlas::OverlaySpriteEntry;

#[derive(Debug, Clone, Copy)]
pub struct AnchorBounds {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

#[derive(Debug, Clone, Copy, PartialEq, Default)]
pub struct ArtExtent {
    pub left: f32,
    pub top: f32,
    pub right: f32,
    pub bottom: f32,
}

impl ArtExtent {
    pub fn of<'a>(sprites: impl IntoIterator<Item = &'a OverlaySpriteEntry>) -> Self {
        sprites
            .into_iter()
            .map(|sprite| Self {
                left: sprite.offset_x,
                top: sprite.offset_y,
                right: sprite.offset_x + sprite.pixel_size[0],
                bottom: sprite.offset_y + sprite.pixel_size[1],
            })
            .reduce(|a, b| Self {
                left: a.left.min(b.left),
                top: a.top.min(b.top),
                right: a.right.max(b.right),
                bottom: a.bottom.max(b.bottom),
            })
            .unwrap_or_default()
    }

    pub fn max_side(&self) -> f32 {
        (self.right - self.left).max(self.bottom - self.top)
    }
}

const PADDED_PIXEL_LIMIT: f64 = (1u32 << 22) as f64;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum CellWindow {

    Whole,

    Bands { diff: (i32, i32), sum: (i32, i32) },
}

impl CellWindow {

    pub fn covering(bounds: AnchorBounds, levels: LevelSpan) -> Self {
        let [left, top, right, bottom] =
            [bounds.left, bounds.top, bounds.right, bounds.bottom].map(f64::from);
        if ![left, top, right, bottom]
            .iter()
            .all(|value| value.is_finite() && value.abs() <= PADDED_PIXEL_LIMIT)
        {
            return Self::Whole;
        }
        let half_width = f64::from(TILE_WIDTH / 2.0);
        let half_height = f64::from(TILE_HEIGHT / 2.0);
        let step = f64::from(HEIGHT_STEP);

        let diff = (
            ((left + half_width) / half_width).floor() as i32 - 1,
            ((right + half_width) / half_width).ceil() as i32 + 1,
        );

        let sum = (
            ((top - half_height + step * f64::from(levels.min)) / half_height).floor() as i32 - 1,
            ((bottom - half_height + step * f64::from(levels.max)) / half_height).ceil() as i32 + 1,
        );
        Self::Bands { diff, sum }
    }

    pub fn contains(&self, rx: u16, ry: u16) -> bool {
        match *self {
            Self::Whole => true,
            Self::Bands { diff, sum } => {
                let (rx, ry) = (i32::from(rx), i32::from(ry));
                (diff.0..=diff.1).contains(&(rx - ry)) && (sum.0..=sum.1).contains(&(rx + ry))
            }
        }
    }

    pub fn rows(&self) -> Option<(u16, u16)> {
        match *self {
            Self::Whole => Some((0, u16::MAX)),
            Self::Bands { diff, sum } => {

                let first = (sum.0 - diff.1).div_euclid(2).max(0);
                let last = (sum.1 - diff.0 + 1).div_euclid(2).min(i32::from(u16::MAX));
                (first <= last).then_some((first as u16, last as u16))
            }
        }
    }

    pub fn row(&self, ry: u16) -> Option<(u16, u16)> {
        match *self {
            Self::Whole => Some((0, u16::MAX)),
            Self::Bands { diff, sum } => {
                let ry = i32::from(ry);
                let first = (ry + diff.0).max(sum.0 - ry).max(0);
                let last = (ry + diff.1).min(sum.1 - ry).min(i32::from(u16::MAX));
                (first <= last).then_some((first as u16, last as u16))
            }
        }
    }

    pub fn cells(self, width: u16, height: u16) -> impl Iterator<Item = (u16, u16)> {
        let clamp = |range: Option<(u16, u16)>, len: u16| {
            let (first, last) = range?;
            let last = last.min(len.checked_sub(1)?);
            (first <= last).then_some(first..=last)
        };
        clamp(self.rows(), height)
            .into_iter()
            .flatten()
            .flat_map(move |ry| {
                clamp(self.row(ry), width)
                    .into_iter()
                    .flatten()
                    .map(move |rx| (rx, ry))
            })
    }

    pub fn terrain_cells<'a>(
        self,
        terrain: &'a ResolvedTerrainGrid,
    ) -> impl Iterator<Item = &'a ResolvedTerrainCell> + 'a {
        let whole = (self == Self::Whole).then(|| terrain.iter());
        let banded = (self != Self::Whole).then(|| {
            self.cells(terrain.width(), terrain.height())
                .filter_map(|(rx, ry)| terrain.cell(rx, ry))
        });
        whole
            .into_iter()
            .flatten()
            .chain(banded.into_iter().flatten())
    }
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::map::terrain::iso_to_screen;

    #[test]
    fn window_holds_bound_anchors_at_both_level_extremes_in_storage_order() {
        let levels = LevelSpan { min: -2, max: 6 };

        let (left, top, right, bottom) = ((9, 14, 0), (12, 10, -2), (20, 11, 0), (16, 18, 6));
        let anchor = |(rx, ry, level): (u16, u16, i8)| iso_to_screen(rx, ry, level as u8);
        let bounds = AnchorBounds {
            left: anchor(left).0,
            top: anchor(top).1,
            right: anchor(right).0,
            bottom: anchor(bottom).1,
        };
        let window = CellWindow::covering(bounds, levels);
        for (rx, ry, _) in [left, top, right, bottom] {
            assert!(window.contains(rx, ry), "({rx},{ry})");
        }
        let walked: Vec<_> = window.cells(40, 40).collect();
        let mut sorted = walked.clone();
        sorted.sort_by_key(|&(rx, ry)| (ry, rx));
        assert_eq!(walked, sorted);
        assert!(walked.iter().all(|&(rx, ry)| window.contains(rx, ry)));
        assert_eq!(
            walked.len(),
            (0..40)
                .flat_map(|ry| (0..40).map(move |rx| (rx, ry)))
                .filter(|&(rx, ry)| window.contains(rx, ry))
                .count()
        );

        assert!(!window.contains(left.0 - 2, left.1));
        assert_eq!(
            CellWindow::covering(
                AnchorBounds {
                    left: f32::NAN,
                    ..bounds
                },
                levels
            ),
            CellWindow::Whole
        );
    }
}
