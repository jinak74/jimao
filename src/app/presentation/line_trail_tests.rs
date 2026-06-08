use super::*;
use serde_json::Value;

fn coord(v: &Value) -> ProjectileCoord {
    ProjectileCoord::new(
        v[0].as_i64().unwrap() as i32,
        v[1].as_i64().unwrap() as i32,
        v[2].as_i64().unwrap() as i32,
    )
}

#[test]
fn concealed_trails_keep_sampling_the_owner_and_resume_with_the_same_history() {
    let mut shown = LineTrails::default();
    let mut hidden = LineTrails::default();
    shown.attach(7, [216, 216, 255], 16, 2);
    hidden.attach(7, [216, 216, 255], 16, 2);
    for coord in [
        ProjectileCoord::new(256, 256, 0),
        ProjectileCoord::new(384, 256, 104),
    ] {
        shown.composite(|_| Some(coord), |_, _| true);
        assert!(hidden.composite(|_| Some(coord), |_, _| false).is_empty());
        assert_eq!(hidden.trails[0].owner, Some(7));
        assert!(hidden.attached.contains_key(&7));
        assert_eq!(hidden.trails[0].samples, shown.trails[0].samples);
    }
    let next = ProjectileCoord::new(512, 256, 0);
    shown.composite(|_| Some(next), |_, _| true);
    assert!(!hidden.composite(|_| Some(next), |_, _| true).is_empty());
    assert_eq!(hidden.trails[0].samples, shown.trails[0].samples);
    assert_eq!(hidden.segments.len(), shown.segments.len());
}
