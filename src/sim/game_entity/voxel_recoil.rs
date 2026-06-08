use super::GameEntity;
use crate::rules::recoil::{RecoilConfig, RecoilControl};

#[derive(Debug, Clone, Copy, serde::Serialize, serde::Deserialize)]
struct Recoil {
    control: RecoilControl,
    step: f32,
    travel: f32,
    state: i32,
    left: i32,
}

impl Recoil {
    fn new(control: RecoilControl) -> Self {
        Self {
            control,
            step: 0.0,
            travel: 0.0,
            state: 0,
            left: 0,
        }
    }

    fn fire(&mut self) {
        let [travel, compress, _, _] = self.control.parameters();
        if travel != 0 {
            self.state = 1;
            self.left = compress.max(1);
            self.step = (f64::from(travel) / f64::from(self.left)) as f32;
        }
    }

    fn update(&mut self) {
        if self.state == 0 {
            return;
        }
        self.left = self.left.wrapping_sub(1);
        self.travel += self.step;
        if self.left > 0 {
            return;
        }
        let [travel, _, recover, hold] = self.control.parameters();
        match self.state {
            1 => {
                self.state = 2;
                self.left = hold;
                self.step = 0.0;
                if hold > 1 {
                    return;
                }
            }
            2 => {}
            3 => {
                self.state = 0;
                self.travel = 0.0;
                return;
            }
            _ => return,
        }
        self.state = 3;
        self.left = recover.max(1);
        self.step = (-f64::from(travel) / f64::from(self.left)) as f32;
    }
}

#[derive(Debug, Clone, serde::Serialize, serde::Deserialize)]
pub(super) struct VoxelRecoil {
    parts: [Recoil; 2],
}

impl GameEntity {
    pub(crate) fn initialize_voxel_recoil(&mut self, config: RecoilConfig) {
        self.voxel_recoil = config.enabled().then(|| VoxelRecoil {
            parts: config.controls().map(Recoil::new),
        });
    }

    pub(crate) fn fire_voxel_recoil(&mut self, has_turret: bool) {
        if has_turret && let Some(recoil) = self.voxel_recoil.as_mut() {
            for part in &mut recoil.parts {
                part.fire();
            }
        }
    }

    pub(crate) fn voxel_recoil_moves(&self) -> bool {
        self.voxel_recoil
            .as_ref()
            .is_some_and(|recoil| recoil.parts.iter().any(|part| part.state != 0))
    }

    pub(crate) fn update_voxel_recoil(&mut self) {
        if let Some(recoil) = self.voxel_recoil.as_mut() {
            for part in &mut recoil.parts {
                part.update();
            }
        }
    }

    pub fn voxel_recoil(&self) -> ([f32; 2], bool) {
        self.voxel_recoil
            .as_ref()
            .map_or(([0.0; 2], false), |recoil| {
                (
                    recoil.parts.each_ref().map(|part| part.travel),
                    recoil.parts.iter().any(|part| part.state != 0),
                )
            })
    }
}

#[cfg(all(test, tests_sim_c_g))]
#[path = "voxel_recoil_tests.rs"]
mod tests;
