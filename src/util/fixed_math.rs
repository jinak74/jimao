use fixed::types::I16F16;

pub type SimFixed = I16F16;

pub const SIM_ZERO: SimFixed = SimFixed::ZERO;

pub const SIM_ONE: SimFixed = SimFixed::ONE;

pub const SIM_HALF: SimFixed = SimFixed::lit("0.5");

pub const RA2_LOGIC_FRAMES_PER_SECOND: u32 = 15;

pub const SIM_TICK_HZ: u32 = 45;

pub fn ra2_speed_to_leptons_per_frame(raw_speed: i32) -> i32 {
    (raw_speed.clamp(0, 100) * 256 / 100).min(255)
}

#[cfg(test)]
pub fn ra2_speed_to_leptons_per_second(raw_speed: i32) -> SimFixed {

    let leptons_per_tick = ra2_speed_to_leptons_per_frame(raw_speed);
    SimFixed::from_num(leptons_per_tick * 15)
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn test_read_double_precision_matches_gamemd() {
        let rows = [
            "0", "1", "7", "0.5", ".9", "0.016", "100%", "50%", "12.5%",
            "-50%",
            "10%0",

        ];
        for s in rows {
            let reference = crate::rules::ini_value::parse_read_double(s);
            let from_f64 = SimFixed::from_num(reference);
            let from_f32 = SimFixed::from_num(reference as f32);

            assert_eq!(
                from_f64, from_f32,
                "path divergence for {s:?}: f64={from_f64} f32={from_f32}"
            );
        }
    }

    #[test]
    fn leptons_per_frame_clamps_scales_and_caps() {

        for (speed, leptons) in [
            (-5, 0),
            (0, 0),
            (1, 2),
            (4, 10),
            (99, 253),
            (100, 255),
            (120, 255),
        ] {
            assert_eq!(
                ra2_speed_to_leptons_per_frame(speed),
                leptons,
                "Speed={speed}"
            );
        }
    }

    #[test]
    fn test_lepton_speed_harvester() {

        let speed: f32 = ra2_speed_to_leptons_per_second(4).to_num();
        assert!(
            (speed - 150.0).abs() < 1.0,
            "Speed=4: got {speed}, expected ~150"
        );
    }
}
