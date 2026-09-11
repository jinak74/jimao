use crate::app::presentation::frame::{ObjectRecord, PresentationFrame};
use crate::app::presentation::instances::{AnimDrawPoint, anim_screen_point};
use crate::map::entities::EntityCategory;
use crate::sim::particles::DisplayParticlePlace;
use crate::sim::world::Simulation;
use crate::sim::world::display_layers::DisplayLayer;
use crate::util::lookup_hash::LookupMap;

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct ScreenSpan {
    pub x: f32,
    pub top: f32,
    pub bottom: f32,
}

impl ScreenSpan {
    pub(crate) fn of(record: &ObjectRecord) -> Self {

        let [x, y] = record.pose.screen;
        let lifted = y - record.pose.visual_lift;
        let (top, bottom) = (y.min(lifted), y.max(lifted));
        if record.category() != EntityCategory::Aircraft {
            return Self { x, top, bottom };
        }

        let [world_x, world_y] =
            crate::sim::movement::ground_pose::position_world_xy(&record.position);
        let (_, ground) = crate::util::lepton::absolute_leptons_to_screen(world_x, world_y, 0);
        Self {
            x,
            top: top.min(ground),
            bottom: bottom.max(2.0 * ground - y),
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct ObjectMember {
    pub layer: DisplayLayer,
    pub id: u64,
    pub kind: ObjectKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum ObjectKind {

    Record { slot: usize, span: ScreenSpan },

    Bullet,

    Debris,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) struct EffectMember {
    pub id: u64,
    pub kind: EffectKind,
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum EffectKind {

    Anim(Option<AnimDrawPoint>),
    Spotlight([f32; 2]),

    ParticleSystem(Option<[f32; 2]>),
    Particle(DisplayParticlePlace, Option<[f32; 2]>),
}

impl EffectMember {

    pub(crate) fn point(&self) -> Option<[f32; 2]> {
        match self.kind {
            EffectKind::Anim(draw) => draw.map(|draw| draw.center),
            EffectKind::Spotlight(point) => Some(point),
            EffectKind::ParticleSystem(point) | EffectKind::Particle(_, point) => point,
        }
    }
}

fn screen_point(x: i32, y: i32, z: i32) -> [f32; 2] {
    let (x, y) = crate::util::lepton::absolute_leptons_to_screen(x, y, z);
    [x, y]
}

#[derive(Clone, Debug, Default)]
pub(crate) struct DisplayMembers {
    objects: Vec<ObjectMember>,
    effects: Vec<EffectMember>,

    particles: LookupMap<u64, DisplayParticlePlace>,
}

impl DisplayMembers {

    pub(crate) fn of(frame: &PresentationFrame, sim: &Simulation) -> Self {
        let mut members = None;
        crate::sim::parallel::alongside(|| members = Some(Self::filed(frame, sim)), || {});
        members.expect("filed on the pool")
    }

    fn filed(frame: &PresentationFrame, sim: &Simulation) -> Self {
        let systems = sim.particle_systems();
        let particles: LookupMap<_, _> = systems
            .display_particle_places()
            .chain(systems.presented_particle_places())
            .collect();
        let runs: Vec<_> = frame.display_order().ordered().chunks(FILED_RUN).collect();
        let filed = crate::sim::parallel::map(&runs, |run| file_run(frame, sim, &particles, run));
        let mut objects = Vec::with_capacity(filed.iter().map(|(objects, _)| objects.len()).sum());
        let mut effects = Vec::with_capacity(filed.iter().map(|(_, effects)| effects.len()).sum());
        for (run_objects, run_effects) in filed {
            objects.extend(run_objects);
            effects.extend(run_effects);
        }

        for (id, _) in sim.presentation_anims() {
            if let Some(anim) = sim.anim(id) {
                effects.push(EffectMember {
                    id,
                    kind: EffectKind::Anim(anim_screen_point(frame, anim, id)),
                });
            }
        }

        for (system, body) in systems.presented_systems() {
            let at = body.coords();
            effects.push(EffectMember {
                id: system,
                kind: EffectKind::ParticleSystem(Some(screen_point(at.x, at.y, at.z))),
            });
            for (index, particle) in body.particles().iter().enumerate() {
                let at = particle.coords();
                effects.push(EffectMember {
                    id: particle.stable_id(),
                    kind: EffectKind::Particle(
                        DisplayParticlePlace::InSystem { system, index },
                        Some(screen_point(at.x, at.y, at.z)),
                    ),
                });
            }
        }
        Self {
            objects,
            effects,
            particles,
        }
    }

    pub(crate) fn objects(&self) -> &[ObjectMember] {
        &self.objects
    }

    pub(crate) fn effects(&self) -> &[EffectMember] {
        &self.effects
    }

    pub(crate) fn particle_place(&self, id: u64) -> Option<DisplayParticlePlace> {
        self.particles.get(&id).copied()
    }
}

const FILED_RUN: usize = 512;

fn file_run(
    frame: &PresentationFrame,
    sim: &Simulation,
    particles: &LookupMap<u64, DisplayParticlePlace>,
    run: &[(DisplayLayer, u64)],
) -> (Vec<ObjectMember>, Vec<EffectMember>) {
    let mut objects = Vec::with_capacity(run.len());
    let mut effects = Vec::with_capacity(run.len());

    for &(layer, id) in run {
        let object = |kind| ObjectMember { layer, id, kind };
        let kind = if let Some((slot, span)) = frame.slot_and_span(id) {
            objects.push(object(ObjectKind::Record { slot, span }));
            continue;
        } else if let Some(anim) = sim.anim(id) {
            EffectKind::Anim(anim_screen_point(frame, anim, id))
        } else if sim.terrain_objects().objects().contains_key(&id) {
            continue;
        } else if sim.projectiles().get(id).is_some() {
            objects.push(object(ObjectKind::Bullet));
            continue;
        } else if sim.voxel_anims().get(id).is_some() {
            objects.push(object(ObjectKind::Debris));
            continue;
        } else if let Some(light) = frame.scene.spotlights.get(&id) {
            let [x, y, z] = light.coord;
            EffectKind::Spotlight(screen_point(x, y, z))
        } else if let Some(system) = sim.particle_systems().get(id) {
            let at = system.coords();
            EffectKind::ParticleSystem((!system.in_limbo()).then(|| screen_point(at.x, at.y, at.z)))
        } else if let Some(&place) = particles.get(&id) {
            let point =
                sim.particle_systems()
                    .display_particle_at(id, place)
                    .map(|(_, particle)| {
                        let at = particle.coords();
                        screen_point(at.x, at.y, at.z)
                    });
            EffectKind::Particle(place, point)
        } else {
            continue;
        };
        effects.push(EffectMember { id, kind });
    }
    (objects, effects)
}

#[cfg(all(test, tests_app_presentation))]
#[path = "display_members_tests.rs"]
mod tests;
