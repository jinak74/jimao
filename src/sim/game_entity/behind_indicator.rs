use super::GameEntity;
use crate::sim::anim_class::AnimId;
use std::hash::{Hash, Hasher};

impl GameEntity {

    pub fn behind_anim(&self) -> Option<AnimId> {
        self.behind_anim
    }

    pub(crate) fn retain_behind_anim(&mut self, anim: AnimId) {
        self.behind_anim = Some(anim);
    }

    pub(crate) fn expire_behind_anim(&mut self, anim: AnimId) {
        if self.behind_anim == Some(anim) {
            self.behind_anim = None;
        }
    }

    pub(crate) fn take_behind_anim(&mut self) -> Option<AnimId> {
        self.behind_anim.take()
    }

    pub(crate) fn hash_behind_anim(&self, hasher: &mut impl Hasher) {
        if let Some(anim) = self.behind_anim {
            b"behind-anim".hash(hasher);
            anim.hash(hasher);
        }
    }
}
