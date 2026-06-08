use crate::render::laser::{LaserDraw, LaserDrawColor};
use crate::sim::combat::laser::{LaserBirth, LaserColor};
use crate::sim::rng::MainRngDraws;
use crate::sim::timer::CdTimer;

struct Laser {
    birth: LaserBirth,

    color: LaserDrawColor,
    age: i32,
    timer: CdTimer,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct LaserObservation {
    birth_frame: i32,
    from: [i32; 3],
    to: [i32; 3],
    z_adjust: i32,
    width: i32,
    supported: bool,
    house_color: bool,
    rgb: [u8; 3],
    outer: [u8; 3],
    spread: [u8; 3],
    fade_end_bits: u32,
    duration: i32,
    age: i32,
    timer_start: i32,
    timer_duration: i32,
}

#[derive(Default)]
pub(crate) struct Lasers {
    live: Vec<Laser>,
}

impl Lasers {

    pub(crate) fn create(
        &mut self,
        mut birth: LaserBirth,
        house_rgb: impl FnOnce(crate::sim::intern::InternedId) -> [u8; 3],
    ) {
        let color = match birth.color {
            LaserColor::House(owner) => LaserDrawColor::House(house_rgb(owner)),
            LaserColor::Explicit { inner, outer, .. } => LaserDrawColor::Explicit {
                inner,
                outer: (outer != [0; 3]).then_some(outer),
            },
            LaserColor::HouseWithHalfOuter { owner, spread } => {

                let inner = house_rgb(owner);
                let outer = inner.map(|value| value >> 1);
                birth.color = LaserColor::Explicit {
                    inner,
                    outer,
                    spread,
                };
                LaserDrawColor::Explicit {
                    inner,
                    outer: (outer != [0; 3]).then_some(outer),
                }
            }
        };
        self.live.push(Laser {
            birth,
            color,
            age: 0,
            timer: CdTimer::started(birth.frame, 1),
        });
    }

    pub(crate) fn composite(&mut self, main: &mut MainRngDraws) {
        for laser in self.live.iter_mut().rev() {
            if laser.birth.duration <= 0 {
                continue;
            }
            let LaserColor::Explicit { outer, spread, .. } = laser.birth.color else {
                continue;
            };
            if outer == [0; 3] {
                continue;
            }
            let sampled = std::array::from_fn(|channel| {
                let amount = i32::from(spread[channel]);
                (i32::from(outer[channel]) + main.ranged(-amount, amount)).clamp(0, 255) as u8
            });
            let LaserDrawColor::Explicit { outer, .. } = &mut laser.color else {
                unreachable!("resolved General birth retains its draw-color arm");
            };
            *outer = Some(sampled);
        }
    }

    pub(crate) fn update(&mut self, frame: i32) {
        for laser in self.live.iter_mut().rev() {
            if laser.timer.expired(frame) {
                laser.age = laser.age.wrapping_add(1);
                laser.timer.start(frame, 1);
            }
        }
        self.live.retain(|laser| laser.age < laser.birth.duration);
    }

    pub(crate) fn draws(&self) -> impl Iterator<Item = LaserDraw> + '_ {
        self.live.iter().rev().map(|laser| LaserDraw {
            from: laser.birth.from,
            to: laser.birth.to,
            z_adjust: laser.birth.z_adjust,
            width: laser.birth.width,
            supported: laser.birth.supported,
            color: laser.color,
            age: laser.age,
            duration: laser.birth.duration,
            fade_start: laser.birth.fade_start,
            fade_end: laser.birth.fade_end,
        })
    }

    pub(crate) fn observations(&self) -> impl Iterator<Item = LaserObservation> + '_ {
        self.live.iter().map(|laser| {
            let (outer, spread) = match laser.birth.color {
                LaserColor::Explicit { outer, spread, .. } => (outer, spread),
                _ => ([0; 3], [0; 3]),
            };
            LaserObservation {
                birth_frame: laser.birth.frame,
                from: [laser.birth.from.x, laser.birth.from.y, laser.birth.from.z],
                to: [laser.birth.to.x, laser.birth.to.y, laser.birth.to.z],
                z_adjust: laser.birth.z_adjust,
                width: laser.birth.width,
                supported: laser.birth.supported,
                house_color: matches!(laser.birth.color, LaserColor::House(_)),
                rgb: laser.color.inner(),
                outer,
                spread,
                fade_end_bits: laser.birth.fade_end.bits(),
                duration: laser.birth.duration,
                age: laser.age,
                timer_start: laser.timer.start_frame(),
                timer_duration: laser.timer.duration(),
            }
        })
    }

    pub(crate) fn clear_on_load(&mut self) {
        self.live.clear();
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.is_empty()
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "laser_lifetime_tests.rs"]
mod tests;
