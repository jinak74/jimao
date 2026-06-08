use super::*;

#[test]
fn occupant_can_use_track_answers_only_at_the_chain_point_of_a_turning_curve() {
    use crate::sim::components::TrackProgress;

    let mut checked_true = 0;
    for (turn_index, turn) in TURN_TRACKS.iter().enumerate().take(64) {
        let raw = &RAW_TRACKS[usize::from(turn.normal_track)];
        let exit = crate::util::direction::direction_from_facing(turn.target_facing);
        for head in 0u8..8 {
            let chained = &TURN_TRACKS[usize::from(head) + usize::from(exit) * 8];
            let chained_entry_nonzero = chained.normal_track != 0
                && RAW_TRACKS[usize::from(chained.normal_track)].entry_index != 0;

            let expected = raw.chain_index != 0 && head != exit && chained_entry_nonzero;
            let at_chain =
                TrackProgress::for_test(turn_index as i32, i32::from(raw.chain_index), false, 0);
            assert_eq!(
                occupant_can_use_track(&at_chain, Some(head)),
                expected,
                "turn {turn_index} head {head} at chain point"
            );
            if expected {
                checked_true += 1;
                for off in [-1, 1] {
                    let elsewhere = {
                        let mut value = at_chain;
                        value.set_cursor(i32::from(raw.chain_index) + off);
                        value
                    };
                    assert!(
                        !occupant_can_use_track(&elsewhere, Some(head)),
                        "turn {turn_index} head {head} cursor off by {off}"
                    );
                }
                assert!(!occupant_can_use_track(&at_chain, Some(8)), "tube head");
                assert!(!occupant_can_use_track(&at_chain, None), "empty queue");
                assert!(
                    !occupant_can_use_track(
                        &{
                            let mut value = at_chain;
                            value.set_turn_index(-1);
                            value
                        },
                        Some(head)
                    ),
                    "no retained track"
                );
            }
        }
    }
    assert!(
        checked_true > 0,
        "the shipped tables must expose at least one true case"
    );

    let straight = TrackProgress::for_test(0, 0, false, 0);
    assert!(!occupant_can_use_track(&straight, Some(2)));
}

#[test]
fn turn_track_0x47_selects_raw_track_15_not_facing_0x47() {
    let turn = turn_track_at(0x47).expect("TurnTrack 0x47 exists");
    assert_eq!((turn.normal_track, turn.short_track), (15, 15));
    assert_eq!(turn.target_facing, 0xC0);
    assert_ne!(turn.target_facing, 0x47);
    assert_eq!(turn.flags & 0x07, 0);

    let meta = raw_track_meta(15).expect("RawTrack 15 exists");
    assert_eq!(meta.points_count, 16);
    assert_eq!(meta.entry_index, 0);
    assert_eq!(meta.chain_index, -1);
    assert_eq!(meta.occupation_handoff_point_index, -1);

    let points = raw_track_points(15);
    let first = points.first().expect("Track 15 first point");
    let last = points.last().expect("Track 15 last point");
    assert_eq!((first.x, first.y, first.facing), (128, -128, 0x80));
    assert_eq!((last.x, last.y, last.facing), (16, -4, 0xBC));
}

#[test]
fn raw_track_2_is_straight_ne_diagonal() {
    let points = raw_track_points(2);
    assert_eq!(points.len(), 31);

    for (i, p) in points.iter().enumerate() {
        assert_eq!(p.facing, 32, "Track2 point {} should face NE (32)", i);
    }

    for i in 1..points.len() {
        let dx = points[i].x - points[i - 1].x;
        let dy = points[i - 1].y - points[i].y;
        let step = match i {
            15 => 7,
            16 => 9,
            _ => 8,
        };
        assert_eq!(dx, step, "Track2 point {i} X step");
        assert_eq!(dy, step, "Track2 point {i} Y step");
    }
    assert_eq!(points[0].x, -248);
    assert_eq!(points[0].y, 248);
    assert_eq!(points[30].x, -8);
    assert_eq!(points[30].y, 8);
}

#[test]
fn raw_track_3_is_north_to_ne_curve() {
    let points = raw_track_points(3);
    assert_eq!(points.len(), 54);

    for (i, point) in points.iter().enumerate().take(14) {
        assert_eq!(point.x, -256, "Track3 phase1 point {} x", i);
        assert_eq!(point.facing, 0, "Track3 phase1 point {} face", i);
    }

    assert_eq!(points[12].y, 373);

    assert_eq!(points[14].facing, 1, "first turn point");
    assert_eq!(points[36].facing, 31, "last turn point before jump");

    assert_eq!(points[37].facing, 32, "jump point faces NE");
    assert_eq!(points[37].x, -136);
    assert_eq!(points[37].y, 136);

    for (i, point) in points.iter().enumerate().take(54).skip(37) {
        assert_eq!(point.facing, 32, "Track3 phase3 point {} face", i);
    }

    assert_eq!(points[53].x, -8);
    assert_eq!(points[53].y, 8);
}

#[test]
fn facing_to_dir_rounds_near_boundaries() {

    assert_eq!(facing_to_dir(15), 0, "15 → N (rounds down)");

    assert_eq!(facing_to_dir(16), 1, "16 → NE (rounds up)");

    assert_eq!(facing_to_dir(240), 0, "240 → N (wraps around)");

    assert_eq!(facing_to_dir(241), 0, "241 → N (wraps around)");
}

#[test]
fn select_drive_track_null_track_returns_none() {

    let sel = select_drive_track(0, 96, false);
    assert!(sel.is_none(), "135° turn should return None (null track)");
}

#[test]
fn select_drive_track_north_to_ne_gives_track_3() {

    let sel = select_drive_track(0, 32, false);
    assert!(sel.is_some(), "N→NE slight turn should give Track 3");
    let sel = sel.unwrap();
    assert_eq!(sel.raw_track_index, 3);
    assert_eq!(sel.target_facing, 0x20);
    assert_eq!(sel.chain_index, 37);
    assert_eq!(sel.occupation_handoff_point_index, 22);
    assert_eq!(sel.entry_index, 12);
}

#[test]
fn select_drive_track_all_cardinal_straights_give_track_1() {

    for facing in [0u8, 64, 128, 192] {
        let sel = select_drive_track(facing, facing, false);
        assert!(
            sel.is_some(),
            "cardinal facing {} should have a track",
            facing
        );
        assert_eq!(
            sel.unwrap().raw_track_index,
            1,
            "cardinal {} → Track 1",
            facing
        );
    }
    for facing in [32u8, 96, 160, 224] {
        let sel = select_drive_track(facing, facing, false);
        assert!(
            sel.is_some(),
            "diagonal facing {} should have a track",
            facing
        );
        assert_eq!(
            sel.unwrap().raw_track_index,
            2,
            "diagonal {} → Track 2",
            facing
        );
    }
}

#[test]
fn raw_track_4_is_north_to_east_90_degree() {
    let points = raw_track_points(4);
    assert_eq!(points.len(), 38);

    assert_eq!(points[0].facing, 0);
    assert_eq!(points[37].facing, 64);

    assert_eq!(points[11].facing, 5);

    assert_eq!(points[26].facing, 60);

    for (i, point) in points.iter().enumerate().take(38).skip(29) {
        assert!(
            point.facing >= 64,
            "Track4 exit point {} face={}",
            i,
            point.facing
        );
        assert!(point.y <= 9, "Track4 exit point {} y={}", i, point.y);
    }
}

const FACE_E: u8 = 0x40;
const FACE_S: u8 = 0x80;
const FACE_W: u8 = 0xC0;

const DIR_E: u8 = 2;
const DIR_SE: u8 = 3;
const DIR_S: u8 = 4;
const DIR_SW: u8 = 5;

struct Fresh {
    turn_index: usize,
    turn: &'static TurnTrack,
    two_node: bool,
    head: crate::sim::components::DriveCoord,
}

fn fresh(from: u8, to: u8) -> Fresh {
    let offset = super::super::track_head::offset_head;
    let turn_index = fresh_turn_index(from, to);
    let turn = &TURN_TRACKS[turn_index];
    let two_node = turn.flags & TURN_TRACK_TURNS_FLAG != 0;
    let centre = crate::sim::components::DriveCoord {
        x: 128,
        y: 128,
        z: 0,
    };
    let first = offset(centre, from);
    Fresh {
        turn_index,
        turn,
        two_node,
        head: if two_node { offset(first, to) } else { first },
    }
}

fn head_cell(fresh: &Fresh) -> (i32, i32) {
    (fresh.head.x.div_euclid(256), fresh.head.y.div_euclid(256))
}

#[test]
fn gsi_06_13_path_window_indexes_from_the_two_leading_path_directions() {
    let f = fresh(DIR_E, DIR_S);
    assert_eq!(f.turn_index, 20, "E->S turn table entry");
    assert_eq!(f.turn.normal_track, 4, "90 degree curve");
    assert_eq!(f.turn.flags, 11);
    assert_eq!(f.turn.target_facing, FACE_S);
    assert_eq!(
        head_cell(&f),
        (1, 1),
        "the reserved head is the two-cell endpoint"
    );
    assert!(f.two_node, "turning curve consumes two path nodes");
}

#[test]
fn gsi_06_13_forty_five_degree_kink_uses_entry_19_and_a_two_cell_head() {
    let f = fresh(DIR_E, DIR_SE);
    assert_eq!(f.turn_index, 19);
    assert_eq!(f.turn.normal_track, 3);
    assert_eq!(f.turn.flags, 11);
    assert_eq!(head_cell(&f), (2, 1));
    assert!(f.two_node);
}

#[test]
fn gsi_06_13_null_curve_falls_back_to_head_node_direction_not_body_facing() {
    assert_eq!(TURN_TRACKS[21].normal_track, 0);
    let f = fresh(DIR_E, DIR_SW);
    assert_eq!(f.turn_index, 18, "E*9 straight entry");
    assert_eq!(f.turn.normal_track, 1);
    assert_eq!(f.turn.target_facing, FACE_E);
    assert_eq!(head_cell(&f), (1, 0));
    assert!(!f.two_node);
}

#[test]
fn gsi_06_13_last_step_normalises_to_the_straight_entry() {
    let f = fresh(DIR_E, DIR_E);
    assert_eq!(f.turn_index, 18);
    assert!(!f.two_node);
    assert_eq!(head_cell(&f), (1, 0));
}

#[test]
fn gsi_06_13_body_off_the_head_octant_turns_before_any_selection() {
    use crate::sim::movement::track_fresh::fresh_heading_ready;
    assert!(!fresh_heading_ready(u16::from(FACE_W) << 8, DIR_E));
    assert!(!fresh_heading_ready((u16::from(FACE_E) << 8) + 1, DIR_E));
    assert!(fresh_heading_ready(u16::from(FACE_E) << 8, DIR_E));
}

#[test]
fn gsi_06_13_turns_flag_and_head_span_agree_across_all_direction_pairs() {
    for from in 0..8u8 {
        for to in 0..8u8 {
            let f = fresh(from, to);
            let ordinary = usize::from(from) * 8 + usize::from(to);
            assert!(
                f.turn_index == ordinary || f.turn_index == usize::from(from) * 9,
                "from {from} to {to}"
            );
            assert_ne!(f.turn.normal_track, 0, "from {from} to {to}");
            assert_eq!(
                f.two_node,
                f.turn_index == ordinary && from != to,
                "from {from} to {to}: flag 8 must drive the node count"
            );
        }
    }
}

#[test]
fn gsi_06_13_selected_curve_starts_at_the_movers_own_cell_centre() {
    let f = fresh(DIR_E, DIR_S);
    assert!(f.two_node);
    let points = raw_track_points(f.turn.normal_track);
    let (tx, ty, tf) =
        transform_track_point(points[0].x, points[0].y, points[0].facing, f.turn.flags);
    let sub_x = f.head.x + i32::from(tx);
    let sub_y = f.head.y + i32::from(ty);
    assert!(
        (0..256).contains(&sub_x) && (0..256).contains(&sub_y),
        "curve point 0 must sit in the mover's own cell, got ({sub_x},{sub_y})"
    );
    assert_eq!(tf, FACE_E, "the curve begins on the entry facing");
    let last = points.len() - 1;
    let (lx, ly, lf) = transform_track_point(
        points[last].x,
        points[last].y,
        points[last].facing,
        f.turn.flags,
    );
    assert_eq!(
        (
            (f.head.x + i32::from(lx)).div_euclid(256),
            (f.head.y + i32::from(ly)).div_euclid(256),
        ),
        (1, 1),
        "the curve ends on the two-cell endpoint"
    );
    assert_eq!(lf, FACE_S, "and on the table's target facing");
}

#[test]
fn track_tables_match_the_retail_bytes_entry_for_entry() {

    const NATIVE_TURN_TRACKS: [(u8, u8, u8, u8); 72] = [
        (1, 0, 0x00, 0x00),
        (3, 7, 0x20, 0x08),
        (4, 9, 0x40, 0x08),
        (0, 0, 0x60, 0x00),
        (0, 0, 0x80, 0x00),
        (0, 0, 0xA0, 0x00),
        (4, 9, 0xC0, 0x0A),
        (3, 7, 0xE0, 0x0A),
        (6, 8, 0x00, 0x0F),
        (2, 0, 0x20, 0x00),
        (6, 8, 0x40, 0x08),
        (5, 10, 0x60, 0x08),
        (0, 0, 0x80, 0x00),
        (0, 0, 0xA0, 0x00),
        (0, 0, 0xC0, 0x00),
        (5, 10, 0xE0, 0x0F),
        (4, 9, 0x00, 0x0F),
        (3, 7, 0x20, 0x0F),
        (1, 0, 0x40, 0x03),
        (3, 7, 0x60, 0x0B),
        (4, 9, 0x80, 0x0B),
        (0, 0, 0xA0, 0x00),
        (0, 0, 0xC0, 0x00),
        (0, 0, 0xE0, 0x00),
        (0, 0, 0x00, 0x00),
        (5, 10, 0x20, 0x0C),
        (6, 8, 0x40, 0x0C),
        (2, 0, 0x60, 0x04),
        (6, 8, 0x80, 0x0B),
        (5, 10, 0xA0, 0x0B),
        (0, 0, 0xC0, 0x00),
        (0, 0, 0xE0, 0x00),
        (0, 0, 0x00, 0x00),
        (0, 0, 0x20, 0x00),
        (4, 9, 0x40, 0x0C),
        (3, 7, 0x60, 0x0C),
        (1, 0, 0x80, 0x04),
        (3, 7, 0xA0, 0x0E),
        (4, 9, 0xC0, 0x0E),
        (0, 0, 0xE0, 0x00),
        (0, 0, 0x00, 0x00),
        (0, 0, 0x20, 0x00),
        (0, 0, 0x40, 0x00),
        (5, 10, 0x60, 0x09),
        (6, 8, 0x80, 0x09),
        (2, 0, 0xA0, 0x01),
        (6, 8, 0xC0, 0x0E),
        (5, 10, 0xE0, 0x0E),
        (4, 9, 0x00, 0x0D),
        (0, 0, 0x20, 0x00),
        (0, 0, 0x40, 0x00),
        (0, 0, 0x60, 0x00),
        (4, 9, 0x80, 0x09),
        (3, 7, 0xA0, 0x09),
        (1, 0, 0xC0, 0x01),
        (3, 7, 0xE0, 0x0D),
        (6, 8, 0x00, 0x0D),
        (5, 10, 0x20, 0x0D),
        (0, 0, 0x40, 0x00),
        (0, 0, 0x60, 0x00),
        (0, 0, 0x80, 0x00),
        (5, 10, 0xA0, 0x0A),
        (6, 8, 0xC0, 0x0A),
        (2, 0, 0xE0, 0x02),
        (11, 11, 0xA0, 0x00),
        (12, 12, 0xA0, 0x00),
        (13, 13, 0xA0, 0x00),
        (14, 14, 0x20, 0x00),
        (14, 14, 0x60, 0x04),
        (14, 14, 0xA0, 0x01),
        (14, 14, 0xE0, 0x02),
        (15, 15, 0xC0, 0x00),
    ];

    const NATIVE_RAW_TRACKS: [(i16, u16, i16); 16] = [
        (0, 192, 0),
        (-1, 0, -1),
        (-1, 0, -1),
        (37, 12, 22),
        (26, 11, 19),
        (45, 15, 31),
        (44, 16, 27),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
        (-1, 0, -1),
    ];

    for (index, native) in NATIVE_TURN_TRACKS.iter().enumerate() {
        let ours = &TURN_TRACKS[index];
        assert_eq!(
            (
                ours.normal_track,
                ours.short_track,
                ours.target_facing,
                ours.flags
            ),
            *native,
            "TURN_TRACKS[{index}] disagrees with gamemd 0x007E7B28 + {index} * 12",
        );
    }
    for (index, native) in NATIVE_RAW_TRACKS.iter().enumerate() {
        let ours = &RAW_TRACKS[index];
        assert_eq!(
            (
                ours.chain_index,
                ours.entry_index,
                ours.occupation_handoff_point_index
            ),
            *native,
            "RAW_TRACKS[{index}] disagrees with gamemd 0x007E7A28 + {index} * 16",
        );
    }
}

#[test]
fn no_shipped_track_holds_an_interior_sentinel_point() {
    for index in 1..=15u8 {
        for (slot, point) in raw_track_points(index).iter().enumerate().skip(1) {
            assert!(
                point.x != 0 || point.y != 0,
                "track {index} slot {slot} is an interior zero-XY terminator"
            );
        }
    }
}

#[test]
fn occupation_handoff_releases_on_the_retained_native_cursor() {
    use crate::rules::locomotor_type::LocomotorKind;
    use crate::sim::components::DriveCoord;
    use crate::sim::movement::at_coord::{AtCoordQuery, AtCoordTrack};
    assert_eq!(
        raw_track_meta(3).unwrap().occupation_handoff_point_index,
        22
    );
    for kind in [LocomotorKind::Drive, LocomotorKind::Ship] {
        let claim_at = |cursor| {
            AtCoordQuery::from_state(
                kind,
                DriveCoord::cell(10, 10, 0),
                Some(DriveCoord::cell(11, 8, 0)),
                AtCoordTrack {
                    turn_index: 1,
                    cursor,
                    reversed: false,
                },
            )
            .unwrap()
            .cells()
            .0
        };
        assert!(claim_at(0).is_some(), "fresh acceptance claims the handoff");
        assert!(claim_at(21).is_some(), "last cursor before handoff");
        assert!(
            claim_at(22).is_none(),
            "the native JGE releases on cursor 22"
        );
    }
}
