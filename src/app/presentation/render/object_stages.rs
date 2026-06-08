const TILE: u32 = 8;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum StageKind {

    Ordinary,

    OpaqueBody,

    Packed,

    PackedAlone,

    EditReadOnly,

    EditReadWrite,

    DepthTested,

    Light,

    Lines,
}

impl StageKind {

    fn composes_in_order(self, next: Self) -> bool {
        matches!(
            (self, next),
            (
                Self::Ordinary | Self::OpaqueBody,
                Self::Ordinary | Self::OpaqueBody
            ) | (
                Self::OpaqueBody | Self::DepthTested,
                Self::OpaqueBody | Self::DepthTested
            ) | (Self::EditReadOnly, Self::EditReadOnly)
                | (Self::EditReadWrite, Self::EditReadWrite)
                | (Self::Light, Self::Light)
        )
    }

    fn joins(self, next: Self) -> bool {
        (self == next && self != Self::PackedAlone) || self.composes_in_order(next)
    }

    fn joined(self, next: Self) -> Self {
        if self == Self::OpaqueBody { next } else { self }
    }
}

pub(super) struct ObjectStages<T> {
    columns: u32,
    rows: u32,

    grid: Vec<u32>,
    touched: Vec<usize>,
    stages: Vec<(StageKind, Vec<T>)>,
}

impl<T> ObjectStages<T> {
    pub(super) fn new(size: [u32; 2]) -> Self {
        let columns = size[0].div_ceil(TILE).max(1);
        let rows = size[1].div_ceil(TILE).max(1);
        Self {
            columns,
            rows,
            grid: vec![0; (columns * rows) as usize],
            touched: Vec::new(),
            stages: Vec::new(),
        }
    }

    pub(super) fn push(&mut self, kind: StageKind, rect: [u32; 4], item: T) {
        let [x0, y0, x1, y1] = self.tiles(rect);
        let mut first = 0;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let above = self.grid[(ty * self.columns + tx) as usize] as usize;
                if above != 0 {
                    let stage = above - 1;
                    let after = if self.stages[stage].0.composes_in_order(kind) {
                        stage
                    } else {
                        stage + 1
                    };
                    first = first.max(after);
                }
            }
        }
        let stage = match (first..self.stages.len()).find(|&s| self.stages[s].0.joins(kind)) {
            Some(stage) => stage,
            None => {
                self.stages.push((kind, Vec::new()));
                self.stages.len() - 1
            }
        };
        self.stages[stage].0 = self.stages[stage].0.joined(kind);
        self.stages[stage].1.push(item);
        let mark = stage as u32 + 1;
        for ty in y0..=y1 {
            for tx in x0..=x1 {
                let cell = (ty * self.columns + tx) as usize;
                if self.grid[cell] == 0 {
                    self.touched.push(cell);
                }
                self.grid[cell] = self.grid[cell].max(mark);
            }
        }
    }

    pub(super) fn take(&mut self) -> Vec<(StageKind, Vec<T>)> {
        for cell in self.touched.drain(..) {
            self.grid[cell] = 0;
        }
        std::mem::take(&mut self.stages)
    }

    fn tiles(&self, [x, y, width, height]: [u32; 4]) -> [u32; 4] {
        #[cfg(test)]
        if SERIAL.get() {
            return [0, 0, self.columns - 1, self.rows - 1];
        }
        let last = |start: u32, extent: u32| start.saturating_add(extent.max(1) - 1);
        [
            (x / TILE).min(self.columns - 1),
            (y / TILE).min(self.rows - 1),
            (last(x, width) / TILE).min(self.columns - 1),
            (last(y, height) / TILE).min(self.rows - 1),
        ]
    }
}

#[cfg(test)]
thread_local! {

    pub(super) static SERIAL: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

#[cfg(all(test, tests_app_presentation_render))]
mod tests {
    use super::*;

    fn stage_items(plan: &mut ObjectStages<u32>) -> Vec<(StageKind, Vec<u32>)> {
        plan.take()
    }

    #[test]
    fn disjoint_anims_share_stages_and_overlaps_keep_parent_order() {
        let packed = StageKind::Packed;
        let mut plan = ObjectStages::new([256, 64]);

        plan.push(StageKind::Ordinary, [0, 0, 40, 40], 0);
        plan.push(packed, [10, 10, 20, 20], 1);
        plan.push(StageKind::EditReadOnly, [12, 12, 20, 20], 2);
        plan.push(StageKind::Ordinary, [128, 0, 40, 40], 3);
        plan.push(packed, [138, 10, 20, 20], 4);
        plan.push(StageKind::EditReadOnly, [140, 12, 20, 20], 5);
        plan.push(StageKind::Ordinary, [64, 40, 16, 16], 6);
        plan.push(StageKind::Ordinary, [15, 15, 4, 4], 7);
        assert_eq!(
            stage_items(&mut plan),
            [
                (StageKind::Ordinary, vec![0, 3, 6]),
                (packed, vec![1, 4]),
                (StageKind::EditReadOnly, vec![2, 5]),
                (StageKind::Ordinary, vec![7]),
            ]
        );
    }

    #[test]
    fn exclusive_waves_never_take_an_overlapping_member() {
        let mut plan = ObjectStages::new([64, 64]);
        let packed = StageKind::Packed;
        plan.push(packed, [0, 0, 20, 20], 0);
        plan.push(packed, [10, 10, 20, 20], 1);
        plan.push(StageKind::PackedAlone, [48, 48, 4, 4], 4);
        plan.push(StageKind::PackedAlone, [56, 56, 4, 4], 5);
        assert_eq!(
            stage_items(&mut plan),
            [
                (packed, vec![0]),
                (packed, vec![1]),
                (StageKind::PackedAlone, vec![4]),
                (StageKind::PackedAlone, vec![5]),
            ]
        );

        plan.push(StageKind::Ordinary, [0, 0, 64, 64], 6);
        assert_eq!(stage_items(&mut plan), [(StageKind::Ordinary, vec![6])]);
    }

    #[test]
    fn overlapping_read_write_edits_share_a_stage_until_another_draw_meets_them() {
        let edit = StageKind::EditReadWrite;
        let mut plan = ObjectStages::new([64, 64]);
        plan.push(edit, [0, 0, 8, 8], 0);
        plan.push(edit, [4, 4, 8, 8], 1);
        plan.push(StageKind::Ordinary, [6, 6, 8, 8], 2);
        plan.push(edit, [10, 10, 8, 8], 3);
        plan.push(edit, [40, 40, 8, 8], 4);
        assert_eq!(
            stage_items(&mut plan),
            [
                (edit, vec![0, 1, 4]),
                (StageKind::Ordinary, vec![2]),
                (edit, vec![3]),
            ]
        );
    }

    #[test]
    fn opaque_bodies_and_depth_tested_edits_share_a_stage_until_an_ordinary_draw_meets_them() {
        let (body, edit) = (StageKind::OpaqueBody, StageKind::DepthTested);
        let mut plan = ObjectStages::new([64, 64]);
        plan.push(body, [0, 0, 8, 8], 0);
        plan.push(edit, [4, 4, 8, 8], 1);
        plan.push(body, [6, 6, 8, 8], 2);
        plan.push(edit, [10, 10, 8, 8], 3);
        plan.push(StageKind::Ordinary, [12, 12, 8, 8], 4);
        plan.push(body, [16, 16, 8, 8], 5);
        plan.push(edit, [18, 18, 8, 8], 6);
        assert_eq!(
            stage_items(&mut plan),
            [
                (edit, vec![0, 1, 2, 3]),
                (StageKind::Ordinary, vec![4, 5]),
                (edit, vec![6]),
            ]
        );
        plan.push(body, [0, 0, 8, 8], 7);
        plan.push(StageKind::Ordinary, [4, 4, 8, 8], 8);
        plan.push(body, [40, 40, 8, 8], 9);
        assert_eq!(
            stage_items(&mut plan),
            [(StageKind::Ordinary, vec![7, 8, 9])]
        );
    }

    #[test]
    fn overlapping_lights_share_a_stage_until_another_draw_meets_them() {
        let light = StageKind::Light;
        let mut plan = ObjectStages::new([64, 64]);
        plan.push(light, [0, 0, 20, 20], 0);
        plan.push(light, [10, 10, 20, 20], 1);
        plan.push(StageKind::Ordinary, [12, 12, 4, 4], 2);
        plan.push(light, [14, 14, 4, 4], 3);
        assert_eq!(
            stage_items(&mut plan),
            [
                (light, vec![0, 1]),
                (StageKind::Ordinary, vec![2]),
                (light, vec![3]),
            ]
        );
    }
}
