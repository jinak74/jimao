use crate::app::match_runtime::sim_host::SimHost;
use crate::render::electric_bolt::{ElectricBoltDraw, ElectricBoltPalette};
use crate::render::surface_line::{SurfaceLine, SurfaceLineViewport};
use crate::sim::combat::electric_bolt::{ElectricBoltBirth, owner_source};
use crate::sim::projectile::ProjectileCoord;
use crate::sim::rng::MainRngDraws;

struct Bolt {
    birth: ElectricBoltBirth,
    owner_source: Option<ProjectileCoord>,
    phase: i32,
    decay: i32,
}

#[derive(Debug, serde::Serialize)]
pub(crate) struct ElectricBoltObservation {
    birth_frame: i32,
    from: [i32; 3],
    to: [i32; 3],
    z_adjust: i32,
    alternate_color: bool,
    phase: i32,
    decay: i32,
}

#[derive(Default)]
pub(crate) struct ElectricBolts {
    live: Vec<Bolt>,
    lines: Vec<SurfaceLine>,

    camera: [i32; 2],
}

impl ElectricBolts {
    pub(crate) fn create(&mut self, mut birth: ElectricBoltBirth) {

        if let Some(owner) = birth.owner
            && self
                .live
                .iter()
                .any(|bolt| bolt.birth.owner.is_some_and(|held| held.unit == owner.unit))
        {
            birth.owner = None;
        }
        self.live.push(Bolt {
            phase: birth.phase,
            owner_source: birth.owner.map(|_| birth.from),
            birth,
            decay: 0x10000,
        });
    }

    pub(crate) fn capture_owner_sources(&mut self, host: &SimHost) {
        let Some(runtime) = host.home_runtime() else {
            return;
        };
        let sim = &runtime.simulation;
        for bolt in &mut self.live {
            if let Some(owner) = bolt.birth.owner {
                bolt.owner_source = owner_source(
                    sim.entities(),
                    sim.interner(),
                    sim.terrain_objects(),
                    sim.resolved_terrain(),
                    sim.session().binary_frame(),
                    &runtime.resources.rules,
                    owner,
                );
            }
        }
    }

    pub(crate) fn follow_owners(&mut self, host: &SimHost) {
        self.capture_owner_sources(host);
        for bolt in self.live.iter_mut().rev() {
            if bolt.birth.owner.is_none() {
                continue;
            }
            match bolt.owner_source {
                Some(source) if source != ProjectileCoord::new(0, 0, 0) => {
                    bolt.birth.from = source;
                }
                Some(_) => {}
                None => bolt.birth.owner = None,
            }
        }
    }

    pub(crate) fn is_empty(&self) -> bool {
        self.live.is_empty()
    }

    pub(crate) fn composite(
        &mut self,
        viewport: SurfaceLineViewport,
        palette: Option<ElectricBoltPalette>,
        main: &mut MainRngDraws,
        mut visible: impl FnMut(&ElectricBoltBirth) -> bool,
    ) -> &[SurfaceLine] {
        self.lines.clear();
        self.camera = viewport.camera;
        for bolt in self.live.iter_mut().rev() {
            if bolt.decay != 0 {
                let draw = ElectricBoltDraw {
                    from: bolt.birth.from,
                    to: bolt.birth.to,
                    z_adjust: bolt.birth.z_adjust,
                    phase: bolt.phase,
                    alternate_color: bolt.birth.alternate_color,
                    colors: bolt.birth.colors,
                };

                let emit = visible(&bolt.birth);
                draw.lines(
                    viewport,
                    palette.expect("loaded tactical PALETTE.PAL"),
                    main,
                    |line| {
                        if emit {
                            self.lines.push(line);
                        }
                    },
                );
                bolt.phase = bolt.phase.wrapping_add(1);
            }
            bolt.decay >>= 1;
        }
        self.live.retain(|bolt| bolt.decay != 0);
        &self.lines
    }

    pub(crate) fn shown(&mut self, camera: [i32; 2]) -> &[SurfaceLine] {
        if camera != self.camera {
            for line in &mut self.lines {
                line.follow_camera(self.camera, camera);
            }
            self.camera = camera;
        }
        &self.lines
    }

    pub(crate) fn observations(&self) -> impl Iterator<Item = ElectricBoltObservation> + '_ {
        self.live.iter().map(|bolt| ElectricBoltObservation {
            birth_frame: bolt.birth.frame,
            from: [bolt.birth.from.x, bolt.birth.from.y, bolt.birth.from.z],
            to: [bolt.birth.to.x, bolt.birth.to.y, bolt.birth.to.z],
            z_adjust: bolt.birth.z_adjust,
            alternate_color: bolt.birth.alternate_color,
            phase: bolt.phase,
            decay: bolt.decay,
        })
    }

    pub(crate) fn clear_on_load(&mut self) {
        self.live.clear();
        self.lines.clear();
    }
}

#[cfg(all(test, tests_app_presentation))]
#[path = "electric_bolt_lifetime_tests.rs"]
mod tests;
