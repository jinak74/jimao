use crate::sim::world::Simulation;
use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};

use super::follow_ups::AnimFollowUp;
use super::{AnimId, AnimObject, AnimRemap};
use crate::sim::intern::InternedId;
use crate::sim::touch_log::{TouchLogs, Touched};
use crate::util::lookup_hash::LookupMap;

pub struct AnimStore {
    pub(super) anims: BTreeMap<AnimId, AnimObject>,

    owner_counts: LookupMap<u64, u32>,

    touched: TouchLogs<{ AnimTouchReader::COUNT }>,

    looks: TouchLogs<1>,

    local: BTreeMap<AnimId, AnimObject>,

    next_local: AnimId,

    local_deletes: Vec<AnimId>,

    follow_ups: Vec<AnimFollowUp>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct EffectAnims {
    presentation: bool,
}

const LOCAL_ANIM_ID_BASE: AnimId = 1 << 56;

pub(crate) fn is_local_anim_id(id: u64) -> bool {
    id >= LOCAL_ANIM_ID_BASE
}

#[derive(Debug, Clone, Copy)]
pub(crate) enum AnimTouchReader {

    ExpiryListeners = 0,
}

impl AnimTouchReader {
    const COUNT: usize = 1;
}

impl AnimStore {
    pub fn get(&self, id: AnimId) -> Option<&AnimObject> {
        if is_local_anim_id(id) {
            return self.local.get(&id);
        }
        self.anims.get(&id)
    }

    pub fn get_mut(&mut self, id: AnimId) -> Option<&mut AnimObject> {
        let stored = self.anims.len();
        let anim = if is_local_anim_id(id) {
            self.local.get_mut(&id)?
        } else {
            self.anims.get_mut(&id)?
        };
        self.touched.note(id, stored);
        Some(anim)
    }

    pub fn set_anim_house_remap(&mut self, id: AnimId, house: InternedId) -> bool {
        self.set_anim_remap(id, AnimRemap::House(house))
    }

    pub fn set_anim_remap(&mut self, id: AnimId, remap: AnimRemap) -> bool {
        let Some(anim) = self.get_mut(id) else {
            return false;
        };
        anim.remap = Some(remap);
        self.looks.note(id, self.anims.len());
        true
    }

    pub(crate) fn clear_anim_remap(&mut self, id: AnimId) -> bool {
        let Some(anim) = self.get_mut(id) else {
            return false;
        };
        anim.remap = None;
        true
    }

    pub(crate) fn insert(&mut self, object: AnimObject) -> Option<AnimObject> {
        self.touched.note(object.stable_id, self.anims.len());
        self.looks.note(object.stable_id, self.anims.len());
        if is_local_anim_id(object.stable_id) {
            debug_assert!(object.owner_entity.is_none());
            return self.local.insert(object.stable_id, object);
        }
        count_owner(&mut self.owner_counts, object.owner_entity);
        let replaced = self.anims.insert(object.stable_id, object);
        if let Some(replaced) = &replaced {
            uncount_owner(&mut self.owner_counts, replaced.owner_entity);
        }
        replaced
    }

    pub(crate) fn remove(&mut self, id: AnimId) -> Option<AnimObject> {
        if is_local_anim_id(id) {
            let removed = self.local.remove(&id);
            if removed.is_some() {
                self.touched.note(id, self.anims.len());
            }
            return removed;
        }
        let removed = self.anims.remove(&id);
        if let Some(removed) = &removed {
            uncount_owner(&mut self.owner_counts, removed.owner_entity);
            self.touched.note(id, self.anims.len());
        }
        removed
    }

    pub(crate) fn set_owner_entity(
        &mut self,
        id: AnimId,
        owner: Option<u64>,
    ) -> Option<Option<u64>> {

        if is_local_anim_id(id) {
            let anim = self.local.get_mut(&id)?;
            debug_assert!(anim.presentation.is_some() || owner.is_none());
            return Some(std::mem::replace(&mut anim.owner_entity, owner));
        }
        let stored = self.anims.len();
        let anim = self.anims.get_mut(&id)?;
        self.touched.note(id, stored);
        let replaced = std::mem::replace(&mut anim.owner_entity, owner);
        uncount_owner(&mut self.owner_counts, replaced);
        count_owner(&mut self.owner_counts, owner);
        Some(replaced)
    }

    pub(crate) fn set_owner_terrain(
        &mut self,
        id: AnimId,
        owner: Option<u64>,
    ) -> Option<Option<u64>> {
        let stored = self.anims.len();
        let anim = self.anims.get_mut(&id)?;
        self.touched.note(id, stored);
        Some(std::mem::replace(&mut anim.owner_terrain, owner))
    }

    pub(crate) fn another_owned_by_terrain(&self, id: AnimId, owner: u64) -> bool {
        self.anims
            .iter()
            .any(|(&other, anim)| other != id && anim.owner_terrain == Some(owner))
    }

    pub(crate) fn owned_by_terrain(&self, owner: u64) -> Vec<AnimId> {
        self.anims
            .iter()
            .filter(|(_, anim)| anim.owner_terrain == Some(owner))
            .map(|(&id, _)| id)
            .collect()
    }

    pub(crate) fn clear_loops_for_terrain_owner(&mut self, owner: u64) {
        let stored = self.anims.len();
        for (&id, anim) in self.anims.iter_mut() {
            if anim.owner_terrain == Some(owner) {
                anim.end_loops();
                self.touched.note(id, stored);
            }
        }
    }

    pub(crate) fn owner_terrain(&self, id: AnimId) -> Option<u64> {
        self.anims.get(&id).and_then(|anim| anim.owner_terrain)
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn set_owner_entity_for_test(&mut self, id: AnimId, owner: Option<u64>) {
        self.set_owner_entity(id, owner)
            .expect("the fixture's anim is stored");
    }

    pub(crate) fn another_owned_by(&self, id: AnimId, owner: u64) -> bool {
        let own = u32::from(self.get(id).and_then(|anim| anim.owner_entity) == Some(owner));
        let another = self
            .owner_counts
            .get(&owner)
            .is_some_and(|&count| count > own);
        debug_assert!(
            !crate::sim::touch_log::live_read_check_enabled()
                || another
                    == self
                        .anims
                        .iter()
                        .any(|(&other, anim)| other != id && anim.owner_entity == Some(owner)),
            "the Anim owner counts disagree with the Anim array for owner {owner}"
        );
        another
    }

    pub(super) fn set_attached_bullet(&mut self, id: AnimId, bullet: Option<u64>) -> bool {
        let Some(anim) = self.get_mut(id) else {
            return false;
        };
        anim.attached_bullet = bullet;
        true
    }

    fn from_anims(anims: BTreeMap<AnimId, AnimObject>) -> Self {
        let mut owner_counts = LookupMap::default();
        for anim in anims.values() {
            count_owner(&mut owner_counts, anim.owner_entity);
        }
        Self {
            anims,
            owner_counts,
            touched: TouchLogs::everything(),
            looks: TouchLogs::everything(),
            local: BTreeMap::new(),
            next_local: LOCAL_ANIM_ID_BASE,
            local_deletes: Vec::new(),
            follow_ups: Vec::new(),
        }
    }

    pub(crate) fn allocate_local_id(&mut self) -> AnimId {
        let id = self.next_local;
        self.next_local += 1;
        id
    }

    #[cfg(test)]
    pub(crate) fn local_ids(&self) -> Vec<AnimId> {
        self.local.keys().copied().collect()
    }

    pub(crate) fn local_id_end(&self) -> AnimId {
        self.next_local
    }

    pub(crate) fn local_ids_after(
        &self,
        after: Option<AnimId>,
        end: AnimId,
        ids: &mut [AnimId],
    ) -> usize {
        let from = after.map_or(std::ops::Bound::Unbounded, std::ops::Bound::Excluded);
        let stretch = self.local.range((from, std::ops::Bound::Excluded(end)));
        let mut count = 0;
        for (slot, (&id, _)) in ids.iter_mut().zip(stretch) {
            *slot = id;
            count += 1;
        }
        count
    }

    pub(crate) fn local_iter(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.local.iter()
    }

    pub(crate) fn conceal_presentation(&mut self, id: AnimId) {
        if let Some(anim) = self.local.get_mut(&id)
            && anim.presentation.is_some()
        {
            anim.presentation = Some(None);
        }
    }

    pub(crate) fn presentation_iter(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.local.iter().filter(|(_, anim)| anim.is_presentation())
    }

    pub(crate) fn queue_local_delete(&mut self, id: AnimId) {
        if !self.local_deletes.contains(&id) {
            self.local_deletes.push(id);
        }
    }

    pub(crate) fn local_delete_queued(&self, id: AnimId) -> bool {
        self.local_deletes.contains(&id)
    }

    pub(crate) fn drain_local_deletes(&mut self) -> Vec<AnimId> {
        let drained = std::mem::take(&mut self.local_deletes);
        for &id in &drained {
            self.remove(id);
        }
        drained
    }

    pub(crate) fn push_follow_up(&mut self, follow_up: AnimFollowUp) {
        self.follow_ups.push(follow_up);
    }

    #[inline]
    pub(crate) fn has_follow_ups(&self) -> bool {
        !self.follow_ups.is_empty()
    }

    pub(crate) fn take_follow_ups(&mut self) -> Vec<AnimFollowUp> {
        std::mem::take(&mut self.follow_ups)
    }

    pub fn iter(&self) -> impl Iterator<Item = (&AnimId, &AnimObject)> {
        self.anims.iter()
    }

    pub(crate) fn values_mut(&mut self) -> impl Iterator<Item = &mut AnimObject> {
        self.touched.note_all();
        self.looks.note_all();
        self.anims.values_mut()
    }

    pub fn contains_key(&self, id: AnimId) -> bool {
        if is_local_anim_id(id) {
            return self.local.contains_key(&id);
        }
        self.anims.contains_key(&id)
    }

    pub(crate) fn len(&self) -> usize {
        self.anims.len()
    }

    pub(crate) fn key_at(&self, index: usize) -> Option<AnimId> {
        self.anims.keys().nth(index).copied()
    }

    pub(crate) fn take_touched(&mut self, reader: AnimTouchReader) -> Touched {
        self.touched.take(reader as usize)
    }

    pub(crate) fn take_looks(&mut self) -> Touched {
        self.looks.take(0)
    }

    pub(crate) fn note_look(&mut self, id: AnimId) {
        self.looks.note(id, self.anims.len());
    }
}

impl Default for AnimStore {
    fn default() -> Self {
        Self::from_anims(BTreeMap::new())
    }
}

impl Clone for AnimStore {

    fn clone(&self) -> Self {
        Self {
            local: self.local.clone(),
            next_local: self.next_local,
            local_deletes: self.local_deletes.clone(),
            follow_ups: self.follow_ups.clone(),
            ..Self::from_anims(self.anims.clone())
        }
    }
}

impl PartialEq for AnimStore {
    fn eq(&self, other: &Self) -> bool {
        self.anims == other.anims
    }
}

impl Eq for AnimStore {}

impl std::fmt::Debug for AnimStore {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_tuple("AnimStore").field(&self.anims).finish()
    }
}

impl Serialize for AnimStore {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_newtype_struct("AnimStore", &self.anims)
    }
}

impl<'de> Deserialize<'de> for AnimStore {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(rename = "AnimStore")]
        struct Saved(BTreeMap<AnimId, AnimObject>);
        let Saved(anims) = Saved::deserialize(deserializer)?;
        Ok(Self::from_anims(anims))
    }
}

fn count_owner(counts: &mut LookupMap<u64, u32>, owner: Option<u64>) {
    if let Some(owner) = owner {
        *counts.entry(owner).or_default() += 1;
    }
}

fn uncount_owner(counts: &mut LookupMap<u64, u32>, owner: Option<u64>) {
    if let Some(owner) = owner
        && let std::collections::hash_map::Entry::Occupied(mut count) = counts.entry(owner)
    {
        *count.get_mut() -= 1;
        if *count.get() == 0 {
            count.remove();
        }
    }
}

impl Simulation {

    pub fn present_effect_anims(&mut self) {
        present_effect_anims(&mut self.effect_anims)
    }
}

pub fn present_effect_anims(effect_anims: &mut crate::sim::anim_class::EffectAnims) {
    effect_anims.presentation = true;
}

pub(crate) fn effect_anims_presented(effect_anims: &crate::sim::anim_class::EffectAnims) -> bool {
    effect_anims.presentation
}
