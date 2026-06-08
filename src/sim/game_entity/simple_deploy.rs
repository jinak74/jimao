use super::GameEntity;
use crate::sim::anim_class::AnimId;
use std::hash::{Hash, Hasher};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub(crate) struct DeployAttachment {
    deploy_anim: Option<AnimId>,
    landing_for_deploy: bool,
}

impl GameEntity {

    pub fn unit_deploying(&self) -> bool {
        self.mission_leaf.as_unit().is_some_and(|leaf| {
            leaf.deploy_begin_active() != 0 || leaf.deploy_reverse_active() != 0
        })
    }

    pub fn deploy_anim(&self) -> Option<AnimId> {
        self.seldom.deploy_attachment.deploy_anim
    }

    pub(crate) fn retain_deploy_anim(&mut self, anim: AnimId) {
        self.seldom.deploy_attachment.deploy_anim = Some(anim);
    }

    pub(crate) fn expire_deploy_anim(&mut self, anim: AnimId) {
        if self.seldom.deploy_attachment.deploy_anim == Some(anim) {
            self.seldom.deploy_attachment.deploy_anim = None;
        }
    }

    pub(crate) fn take_deploy_anim(&mut self) -> Option<AnimId> {
        self.seldom.deploy_attachment.deploy_anim.take()
    }

    pub fn landing_for_deploy(&self) -> bool {
        self.seldom.deploy_attachment.landing_for_deploy
    }

    pub(crate) fn request_landing_for_deploy(&mut self) {
        self.seldom.deploy_attachment.landing_for_deploy = true;
    }

    pub(crate) fn clear_landing_for_deploy(&mut self) {
        self.seldom.deploy_attachment.landing_for_deploy = false;
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn set_landing_for_deploy(&mut self, landing: bool) {
        self.seldom.deploy_attachment.landing_for_deploy = landing;
    }

    pub(crate) fn hash_deploy_attachment(&self, hasher: &mut impl Hasher) {
        self.seldom.deploy_attachment.deploy_anim.hash(hasher);
        self.seldom
            .deploy_attachment
            .landing_for_deploy
            .hash(hasher);
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_unit_simple_deploy_for_test(&mut self, deployed: bool, begin: bool, reverse: bool) {
        self.mission_leaf.set_unit_deployed(u8::from(deployed));
        self.mission_leaf
            .set_unit_deploy_begin_active(u8::from(begin));
        self.mission_leaf
            .set_unit_deploy_reverse_active(u8::from(reverse));
    }
}
