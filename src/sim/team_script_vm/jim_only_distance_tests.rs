use super::membership::{RecruitCandidate, recruit_pick};
use super::team_ai::{CenterSample, center_of};

const NEAR: [i32; 2] = [1_000, 0];
const FAR: [i32; 2] = [64_000, 64_000];

fn center_closest(jim_only_map: bool) -> Option<u64> {
    let samples = [
        CenterSample {
            id: 1,
            xy: NEAR,
            doubled: false,
            naval_transport: false,
        },
        CenterSample {
            id: 2,
            xy: FAR,
            doubled: false,
            naval_transport: false,
        },
    ];
    center_of(samples, Some([0, 0]), false, jim_only_map).and_then(|(_, closest)| closest)
}

fn recruit_winner(jim_only_map: bool) -> Option<u64> {
    let candidates = [
        RecruitCandidate {
            id: 1,
            xy: NEAR,
            group: 0,
            matches: true,
        },
        RecruitCandidate {
            id: 2,
            xy: FAR,
            group: 0,
            matches: true,
        },
    ];
    recruit_pick(candidates, [0, 0], 0, false, |_| true, false, jim_only_map)
}

#[test]
fn calc_center_skips_the_wrapped_far_sample_on_a_jim_only_map() {
    assert_eq!(center_closest(false), Some(2));
    assert_eq!(center_closest(true), Some(1));
}

#[test]
fn recruit_skips_the_wrapped_far_candidate_on_a_jim_only_map() {
    assert_eq!(recruit_winner(false), Some(2));
    assert_eq!(recruit_winner(true), Some(1));
}
