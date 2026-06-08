use crate::sim::intern::InternedId;
use crate::sim::projectile::launch::{AircraftBulletCourse, aircraft_bullet_velocity};
use crate::sim::projectile::{ProjectileCoord, ProjectileVelocity};
use crate::sim::world::HumanPlayerClients;

#[cfg(all(test, tests_sim_a_b))]
#[path = "fire_at_tests.rs"]
mod tests;

const SHROUD_PROBES: [(i32, i32); 5] = [
    (0, 0),
    (0x200, 0x200),
    (-0x200, -0x200),
    (0x200, -0x200),
    (0x200, -0x200),
];

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct AircraftShot {

    rot: i32,

    velocity: ProjectileVelocity,
}

impl AircraftShot {
    pub(crate) fn new(rot: i32, velocity: ProjectileVelocity) -> Self {
        Self { rot, velocity }
    }
}

pub(crate) trait FireAtHost {

    fn carries_passenger(&mut self) -> bool;

    fn drop_payload(&mut self);

    fn techno_fire_at(&mut self) -> Option<AircraftShot>;

    fn apparent_speed(&mut self) -> i32;

    fn facing(&mut self) -> u16;

    fn coords(&mut self) -> ProjectileCoord;

    fn target_coords(&mut self) -> ProjectileCoord;

    fn weapon0_speed(&mut self) -> i32;

    fn set_velocity(&mut self, velocity: ProjectileVelocity);

    fn player_clients(&mut self) -> HumanPlayerClients;

    fn location(&mut self) -> ProjectileCoord;

    fn is_shrouded(&mut self, client: InternedId, point: ProjectileCoord) -> bool;

    fn reveal_area(&mut self, client: InternedId, final_pass: bool);

    fn destroy_after_firing(&mut self) -> bool;

    fn uninit(&mut self);
}

pub(crate) fn fire_at(host: &mut impl FireAtHost) {
    if host.carries_passenger() {
        host.drop_payload();
        return;
    }
    if let Some(shot) = host.techno_fire_at() {
        let course = match shot.rot {
            0 => Some(AircraftBulletCourse::Level {
                apparent_speed: host.apparent_speed(),
                facing: host.facing(),
            }),
            1 => Some(AircraftBulletCourse::AtTarget {
                from: host.coords(),
                to: host.target_coords(),
                speed: host.weapon0_speed(),
            }),
            _ => None,
        };
        if let Some(course) = course {
            host.set_velocity(aircraft_bullet_velocity(shot.velocity, course));
        }
        for &client in host.player_clients().iter() {
            let location = host.location();
            let shrouded = SHROUD_PROBES.iter().any(|&(dx, dy)| {
                host.is_shrouded(
                    client,
                    ProjectileCoord::new(
                        location.x.wrapping_add(dx),
                        location.y.wrapping_add(dy),
                        location.z,
                    ),
                )
            }) || {
                let target = host.target_coords();
                host.is_shrouded(client, target)
            };
            if shrouded {
                host.reveal_area(client, false);
                host.reveal_area(client, true);
            }
        }
    }
    if host.destroy_after_firing() {
        host.uninit();
    }
}
