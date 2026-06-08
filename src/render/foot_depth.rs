use crate::util::native_x87::adjust_for_z_standard;

pub(crate) type CellCoord = [i16; 2];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct DepthCell {
    pub coord: CellCoord,
    pub level: i8,
    pub fixed_deck_z: Option<i32>,
    pub ramp: u8,
    pub flags: u32,
    pub iso_tile_index: i32,
    pub low_bridge: bool,

    pub overlay_rock: Option<bool>,

    pub tmp_height: i32,

    pub is_dummy: bool,
}

impl Default for DepthCell {
    fn default() -> Self {
        Self {
            coord: [0, 0],
            level: 0,
            fixed_deck_z: None,
            ramp: 0,
            flags: 0,
            iso_tile_index: 0xffff,
            low_bridge: false,
            overlay_rock: None,
            tmp_height: 30,
            is_dummy: false,
        }
    }
}

impl DepthCell {
    pub(crate) fn deck_z(self, floor: i32) -> i32 {
        self.fixed_deck_z
            .unwrap_or_else(|| floor.wrapping_add(crate::util::lepton::BRIDGE_DECK_HEIGHT_LEPTONS))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FootDepthContext {

    pub cell: CellCoord,
    pub on_bridge: bool,
    pub facing_u16: u16,
    pub world_z_leptons: i32,
    pub locomotor_z: i32,
    pub bridge_set_base: i32,

    pub unit_special_adjustment: Option<i32>,
}

impl Default for FootDepthContext {
    fn default() -> Self {
        Self {
            cell: [0, 0],
            on_bridge: false,
            facing_u16: 0,
            world_z_leptons: 0,
            locomotor_z: 0,
            bridge_set_base: -1,
            unit_special_adjustment: None,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FootDepthCoefficients {
    pub cliff: i32,
    pub column: i32,
    pub tunnel: i32,
    pub bridge: i32,
}

impl Default for FootDepthCoefficients {
    fn default() -> Self {

        Self {
            cliff: 10,
            column: 5,
            tunnel: 10,
            bridge: 0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct FootDepthTerms {
    pub column_score: i32,
    pub tunnel_score: i32,
    pub cliff_score: i32,
    pub near_bridge: bool,
    pub additional_z: i32,
    pub maximum_fudge: i32,
    pub z_adjust: i32,
}

const DIRECTIONS: [CellCoord; 8] = [
    [0, -1],
    [1, -1],
    [1, 0],
    [1, 1],
    [0, 1],
    [-1, 1],
    [-1, 0],
    [-1, -1],
];

fn offset(coord: CellCoord, delta: CellCoord) -> CellCoord {
    [
        coord[0].wrapping_add(delta[0]),
        coord[1].wrapping_add(delta[1]),
    ]
}

const KEPT_CELLS: usize = 16;

struct Cells<F> {
    lookup: F,
    dummy_coord: CellCoord,

    kept: [(CellCoord, DepthCell); KEPT_CELLS],
    kept_len: usize,
}

impl<F: FnMut(CellCoord) -> DepthCell> Cells<F> {
    fn new(lookup: F) -> Self {
        Self {
            lookup,
            dummy_coord: [0, 0],
            kept: [([0, 0], DepthCell::default()); KEPT_CELLS],
            kept_len: 0,
        }
    }

    fn get(&mut self, coord: CellCoord) -> DepthCell {
        let kept = self.kept[..self.kept_len]
            .iter()
            .find(|(at, _)| *at == coord)
            .map(|&(_, cell)| cell);
        let mut cell = kept.unwrap_or_else(|| {
            let cell = (self.lookup)(coord);
            if self.kept_len < KEPT_CELLS {
                self.kept[self.kept_len] = (coord, cell);
                self.kept_len += 1;
            }
            cell
        });
        if cell.is_dummy {
            self.dummy_coord = coord;
            cell.coord = coord;
        }
        cell
    }

    fn coord(&self, cell: DepthCell) -> CellCoord {
        if cell.is_dummy {
            self.dummy_coord
        } else {
            cell.coord
        }
    }

    fn near_bridge(&mut self, context: FootDepthContext, mask: u32) -> bool {
        let current = self.get(context.cell);
        if context.on_bridge {
            return false;
        }
        let [south, north, east, west] = [4, 0, 2, 6]
            .map(|direction| self.get(offset(context.cell, DIRECTIONS[direction])).flags);
        crate::map::bridge_facts::near_bridge(
            current.flags,
            [Some(south), Some(north), Some(east), Some(west)],
            mask,
        )
    }

    fn column_score(&mut self, context: FootDepthContext) -> i32 {
        self.get(context.cell);
        if !self.near_bridge(context, 0x100) && !self.near_bridge(context, 0x400) {
            return 0;
        }
        let south = self.get(offset(context.cell, DIRECTIONS[4]));
        let east = self.get(offset(context.cell, DIRECTIONS[2]));
        let southeast = self.get(offset(context.cell, DIRECTIONS[3]));
        let column = |cell: DepthCell| {
            !matches!(cell.iso_tile_index, 0xff | 0xffff)
                && (7..=16).contains(
                    &cell
                        .iso_tile_index
                        .wrapping_sub(context.bridge_set_base)
                        .wrapping_add(1),
                )
        };
        i32::from(column(south) || column(east)) + i32::from(column(southeast))
    }

    fn tunnel_score(&mut self, context: FootDepthContext) -> i32 {
        if context.on_bridge {
            return 0;
        }
        let north = self.get(offset(context.cell, DIRECTIONS[0]));
        let west = self.get(offset(context.cell, DIRECTIONS[6]));
        let current = self.get(context.cell);
        let Some(selected) = [current, north, west]
            .into_iter()
            .find(|cell| cell.low_bridge)
        else {
            return 0;
        };
        let selected = self.coord(selected);

        if selected == [0, 0] {
            return 0;
        }
        let north_one = self.get(offset(selected, DIRECTIONS[0]));
        let west_one = self.get(offset(selected, DIRECTIONS[6]));
        let north_two = self.get(offset(self.coord(north_one), DIRECTIONS[0]));
        let west_two = self.get(offset(self.coord(west_one), DIRECTIONS[6]));
        i32::from(west_two.low_bridge || north_two.low_bridge)
    }

    fn cliff_score(&mut self, context: FootDepthContext) -> i32 {
        let current = self.get(context.cell);
        if context.on_bridge {
            return 0;
        }
        let first = self.get(offset(context.cell, DIRECTIONS[3]));
        let first_score = if i32::from(first.level) - i32::from(current.level) >= 4 {
            2
        } else {
            0
        };
        let second = self.get(offset(self.coord(first), DIRECTIONS[3]));
        if i32::from(second.level) - i32::from(current.level) >= 4 {
            1
        } else {
            first_score
        }
    }

    fn additional_z(&mut self, context: FootDepthContext) -> i32 {
        let base = adjust_for_z_standard(context.world_z_leptons).wrapping_neg();
        let current = self.get(context.cell);
        if let Some(special) = context.unit_special_adjustment {
            return base.wrapping_add(special);
        }
        if current.ramp != 0 {
            let south = self.get(offset(context.cell, DIRECTIONS[4]));
            let east = self.get(offset(context.cell, DIRECTIONS[2]));
            let southeast = self.get(offset(context.cell, DIRECTIONS[3]));

            if [south, east, southeast]
                .into_iter()
                .find_map(|cell| cell.overlay_rock)
                == Some(true)
            {
                return base.wrapping_add(2);
            }
        }
        let facing = usize::from(crate::util::direction_tables::dir_from_facing16(
            context.facing_u16,
        ));
        let probes = [
            facing + 1,
            facing + 7,
            facing,
            facing + 4,
            facing + 3,
            facing + 5,
        ]
        .map(|direction| self.get(offset(context.cell, DIRECTIONS[direction & 7])));
        if probes.iter().any(|cell| cell.ramp != 0) || current.ramp != 0 {
            return base.wrapping_sub(1);
        }
        let chosen = match facing {
            0 | 6 => &probes[3..6],
            2 | 4 => &probes[0..3],
            _ => return base.wrapping_sub(1),
        };
        if current.flags & 0x10000 != 0 || chosen.iter().any(|cell| cell.flags & 0x10000 != 0) {
            return base.wrapping_sub(1);
        }
        if chosen.iter().any(|cell| cell.tmp_height > 36) {
            base.wrapping_sub(2)
        } else {
            base.wrapping_sub(1)
        }
    }
}

pub(crate) fn foot_depth_terms(
    context: FootDepthContext,
    coefficients: FootDepthCoefficients,
    lookup: impl FnMut(CellCoord) -> DepthCell,
) -> FootDepthTerms {
    let mut cells = Cells::new(lookup);
    let column_score = cells.column_score(context);
    let tunnel_score = cells.tunnel_score(context);
    let cliff_score = cells.cliff_score(context);
    let near_bridge = cells.near_bridge(context, 0x100);
    let maximum_fudge = coefficients
        .column
        .wrapping_mul(column_score)
        .max(coefficients.tunnel.wrapping_mul(tunnel_score))
        .max(coefficients.cliff.wrapping_mul(cliff_score))
        .max(if near_bridge { coefficients.bridge } else { 0 });
    let additional_z = cells.additional_z(context);
    let z_adjust = additional_z
        .wrapping_add(maximum_fudge)
        .wrapping_add(context.locomotor_z);
    FootDepthTerms {
        column_score,
        tunnel_score,
        cliff_score,
        near_bridge,
        additional_z,
        maximum_fudge,
        z_adjust,
    }
}

pub(crate) fn foot_z_adjust(
    context: FootDepthContext,
    coefficients: FootDepthCoefficients,
    lookup: impl FnMut(CellCoord) -> DepthCell,
) -> i32 {
    foot_depth_terms(context, coefficients, lookup).z_adjust
}

pub(crate) fn unit_composite_split(
    context: FootDepthContext,
    too_big: bool,
    navigating_to_weapons_factory: bool,
    lookup: impl FnMut(CellCoord) -> DepthCell,
) -> bool {
    if !too_big {
        return false;
    }
    let mut cells = Cells::new(lookup);
    (cells.near_bridge(context, 0x100) && cells.column_score(context) == 0)
        || navigating_to_weapons_factory
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;

    fn evaluate(mut at: impl FnMut(CellCoord) -> DepthCell) -> FootDepthTerms {
        foot_depth_terms(
            FootDepthContext {
                cell: [10, 10],
                ..Default::default()
            },
            FootDepthCoefficients::default(),
            |coord| {
                let mut cell = at(coord);
                cell.coord = coord;
                cell
            },
        )
    }

    #[test]
    fn second_cliff_probe_is_independent_and_overrides_first() {
        for (first, second, score) in [(0, 0, 0), (4, 0, 2), (0, 4, 1), (4, 4, 1)] {
            let terms = evaluate(|coord| DepthCell {
                level: match coord {
                    [11, 11] => first,
                    [12, 12] => second,
                    _ => 0,
                },
                ..Default::default()
            });
            assert_eq!(terms.cliff_score, score);
            assert_eq!(terms.z_adjust, score * 10 - 1);
        }
    }

    #[test]
    fn cliff_uses_signed_level_and_resolved_first_coordinate() {
        let terms = foot_depth_terms(
            FootDepthContext {
                cell: [10, 10],
                ..Default::default()
            },
            FootDepthCoefficients::default(),
            |coord| match coord {
                [10, 10] => DepthCell {
                    coord,
                    level: -3,
                    ..Default::default()
                },
                [11, 11] => DepthCell {
                    coord: [20, 20],
                    level: 1,
                    ..Default::default()
                },
                [21, 21] => DepthCell {
                    coord,
                    level: 1,
                    ..Default::default()
                },
                _ => DepthCell {
                    coord,
                    level: -3,
                    ..Default::default()
                },
            },
        );
        assert_eq!(terms.cliff_score, 1);
    }

    #[test]
    fn column_neighbors_are_not_three_independent_addends() {
        let terms = evaluate(|coord| DepthCell {
            flags: if coord == [10, 10] { 0x100 } else { 0 },
            iso_tile_index: if matches!(coord, [10, 11] | [11, 10] | [11, 11]) {
                6
            } else {
                0xffff
            },
            ..Default::default()
        });
        assert_eq!(terms.column_score, 2);
    }

    #[test]
    fn tunnel_priority_and_retained_dummy_coordinate_are_preserved() {
        let context = FootDepthContext {
            cell: [10, 10],
            ..Default::default()
        };
        let mut cells = Cells::new(|coord| DepthCell {
            coord,
            low_bridge: matches!(coord, [10, 10] | [10, 9] | [10, 7]),
            ..Default::default()
        });

        assert_eq!(cells.tunnel_score(context), 0);

        let mut probes = Vec::new();
        let mut cells = Cells::new(|coord| {
            probes.push(coord);
            DepthCell {
                coord,
                low_bridge: matches!(coord, [10, 10] | [9, 9]),
                is_dummy: matches!(coord, [10, 9] | [9, 10]),
                ..Default::default()
            }
        });

        assert_eq!(cells.tunnel_score(context), 1);
        assert_eq!(&probes[probes.len() - 2..], &[[9, 9], [8, 10]]);
    }

    #[test]
    fn an_evaluation_looks_each_cell_up_once() {
        let mut probes = Vec::new();
        foot_depth_terms(
            FootDepthContext {
                cell: [10, 10],
                ..Default::default()
            },
            FootDepthCoefficients::default(),
            |coord| {
                probes.push(coord);

                DepthCell {
                    coord,
                    ramp: 1,
                    flags: 0x500,
                    low_bridge: true,
                    ..Default::default()
                }
            },
        );
        let distinct: std::collections::BTreeSet<_> = probes.iter().collect();
        assert_eq!(probes.len(), distinct.len(), "{probes:?}");
    }

    #[test]
    fn first_present_overlay_wins_and_tall_tile_only_changes_cardinal_base() {
        let context = FootDepthContext {
            cell: [10, 10],
            ..Default::default()
        };
        let cells = |coord| DepthCell {
            coord,
            ramp: u8::from(coord == [10, 10]),
            overlay_rock: match coord {
                [10, 11] => Some(false),
                [11, 10] => Some(true),
                _ => None,
            },
            tmp_height: 100,
            ..Default::default()
        };
        assert_eq!(
            foot_depth_terms(context, Default::default(), cells).additional_z,
            -1
        );
        for (facing_u16, expected) in [(0, -2), (8192, -1)] {
            assert_eq!(
                foot_depth_terms(
                    FootDepthContext {
                        facing_u16,
                        ..context
                    },
                    Default::default(),
                    |coord| DepthCell {
                        coord,
                        tmp_height: 37,
                        ..Default::default()
                    }
                )
                .additional_z,
                expected
            );
        }
    }

    #[test]
    fn on_bridge_suppresses_fudges_but_keeps_exact_height_and_special_base() {
        let context = FootDepthContext {
            cell: [10, 10],
            on_bridge: true,
            world_z_leptons: 728,
            unit_special_adjustment: Some(-14),
            ..Default::default()
        };
        let result = foot_z_adjust(context, Default::default(), |coord| DepthCell {
            coord,
            flags: 0x500,
            low_bridge: true,
            level: if coord == [10, 10] { 0 } else { 8 },
            ..Default::default()
        });
        assert_eq!(result, -119);
    }

    #[test]
    fn max_is_signed_after_wrapping_multiply_and_then_wraps_addition() {
        let context = FootDepthContext {
            cell: [10, 10],
            locomotor_z: i32::MAX,
            ..Default::default()
        };
        let result = foot_depth_terms(
            context,
            FootDepthCoefficients {
                cliff: i32::MAX,
                column: 0,
                tunnel: 0,
                bridge: 0,
            },
            |coord| DepthCell {
                coord,
                level: if coord == [11, 11] { 4 } else { 0 },
                ..Default::default()
            },
        );
        assert_eq!(result.cliff_score, 2);
        assert_eq!(result.maximum_fudge, 0);
        assert_eq!(result.z_adjust, i32::MAX - 1);
        let result = foot_z_adjust(context, Default::default(), |coord| DepthCell {
            coord,
            level: if coord == [11, 11] { 4 } else { 0 },
            ..Default::default()
        });
        assert_eq!(result, i32::MIN + 18);
    }

}
