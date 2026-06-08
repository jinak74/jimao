use super::*;
use crate::sim::intern::InternedId;
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::{MainRng, SimRng};
use serde_json::Value;

fn integer(value: &Value) -> i32 {
    value.as_i64().unwrap() as i32
}

fn coordinate(value: &Value) -> ProjectileCoord {
    ProjectileCoord::new(integer(&value[0]), integer(&value[1]), integer(&value[2]))
}

fn birth(value: &Value) -> LaserBirth {
    LaserBirth {
        frame: integer(&value["timer_start"]),
        from: coordinate(&value["source"]),
        to: coordinate(&value["target"]),
        z_adjust: integer(&value["z_adjust"]),
        duration: integer(&value["duration"]),
        width: integer(&value["width"]),
        supported: integer(&value["supported"]) != 0,
        color: if integer(&value["house_color"]) != 0 {
            LaserColor::House(InternedId::default())
        } else {
            LaserColor::Explicit {
                inner: rgb(value),
                outer: std::array::from_fn(|i| integer(&value["outer"][i]) as u8),
                spread: std::array::from_fn(|i| integer(&value["spread"][i]) as u8),
            }
        },
        fade_start: crate::util::native_x87::NativeF32Bits::ONE,
        fade_end: crate::util::native_x87::NativeF32Bits::from_bits(
            value["fade_end_bits"].as_u64().unwrap() as u32,
        ),
    }
}

fn rgb(value: &Value) -> [u8; 3] {
    std::array::from_fn(|i| integer(&value["inner"][i]) as u8)
}

fn assert_state(lasers: &Lasers, state: &Value, context: &str) {
    assert_eq!(
        lasers.live.len(),
        state["registered"].as_u64().unwrap() as usize,
        "{context}"
    );
    let expected = &state["laser"];
    if expected.is_null() {
        assert!(lasers.draws().next().is_none(), "{context}");
        return;
    }
    let actual = &lasers.live[0];
    assert_eq!(actual.age, integer(&expected["age"]), "{context} age");
    assert_eq!(
        actual.timer.start_frame(),
        integer(&expected["timer_start"]),
        "{context} timer start"
    );
    assert_eq!(
        actual.timer.duration(),
        integer(&expected["timer_duration"]),
        "{context} timer duration"
    );
    assert_eq!(
        actual.color.inner(),
        rgb(expected),
        "{context} copied color"
    );
    assert_eq!(
        actual.birth.from,
        coordinate(&expected["source"]),
        "{context} copied source"
    );
    assert_eq!(
        actual.birth.to,
        coordinate(&expected["target"]),
        "{context} copied target"
    );
}
