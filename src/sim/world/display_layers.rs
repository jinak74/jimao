use serde::{Deserialize, Serialize};
use std::hash::{Hash, Hasher};

use crate::util::lookup_hash::LookupMap;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DisplayLayer(u8);

impl DisplayLayer {

    pub const UNDERGROUND: Self = Self(0);
    pub const SURFACE: Self = Self(1);
    pub const GROUND: Self = Self(2);
    pub const AIR: Self = Self(3);
    pub const TOP: Self = Self(4);

    pub(crate) fn for_object(
        in_air: bool,
        height: impl FnOnce() -> i32,
        cruise_height: i32,
    ) -> Self {
        if !in_air {
            return Self::GROUND;
        }
        let height = height();
        if height == 0 {
            Self::GROUND
        } else if height < cruise_height {
            Self::AIR
        } else {
            Self::TOP
        }
    }

    pub fn from_index(index: u8) -> Option<Self> {
        (index < 5).then_some(Self(index))
    }

    pub fn index(self) -> u8 {
        self.0
    }
}

#[derive(Debug, Clone, Copy)]
struct Registration {
    layer: DisplayLayer,
    order: u64,
}

#[derive(Debug, Default, Clone)]
pub struct DisplayLayers {
    layers: [Vec<u64>; 5],

    registered: LookupMap<u64, Registration>,

    submissions: u64,

    ground_index: LookupMap<u64, u32>,

    local_ground: Vec<u64>,
}

impl DisplayLayers {

    pub fn members(&self, layer: DisplayLayer) -> &[u64] {
        &self.layers[usize::from(layer.0)]
    }

    pub fn local_ground(&self) -> &[u64] {
        &self.local_ground
    }

    fn walk(&self) -> impl Iterator<Item = (DisplayLayer, &[u64])> {
        let ground = usize::from(DisplayLayer::GROUND.0);
        self.layers
            .iter()
            .enumerate()
            .flat_map(move |(index, members)| {
                let local: &[u64] = if index == ground {
                    &self.local_ground
                } else {
                    &[]
                };
                [members.as_slice(), local].map(|slice| (DisplayLayer(index as u8), slice))
            })
    }

    pub fn layer_of(&self, id: u64) -> Option<DisplayLayer> {
        self.registered
            .get(&id)
            .map(|registration| registration.layer)
    }

    pub fn submission_order(&self, id: u64) -> Option<u64> {
        self.registered
            .get(&id)
            .map(|registration| registration.order)
    }

    pub fn unshared_order(&self) -> u64 {
        self.submissions.saturating_mul(2)
    }

    pub fn ordered_ids(&self) -> impl Iterator<Item = &u64> {
        self.walk().flat_map(|(_, members)| members)
    }

    pub fn members_in_order(&self) -> impl Iterator<Item = (DisplayLayer, u64)> + '_ {
        self.walk()
            .flat_map(|(layer, members)| members.iter().map(move |&id| (layer, id)))
    }

    pub fn submit(&mut self, id: u64, layer: Option<DisplayLayer>) -> bool {
        if id == 0 {
            return false;
        }
        self.remove(id);
        let Some(layer) = layer else {
            return false;
        };
        let members = &mut self.layers[usize::from(layer.0)];
        if members.try_reserve(1).is_err() || self.registered.try_reserve(1).is_err() {
            return false;
        }
        let local = crate::sim::anim_class::is_local_anim_id(id);
        let order = self.submissions.saturating_mul(2) | u64::from(!local);
        if layer == DisplayLayer::GROUND && local {
            if self.local_ground.try_reserve(1).is_err() {
                return false;
            }
            self.local_ground.push(id);
        } else {
            if layer == DisplayLayer::GROUND {
                if self.ground_index.try_reserve(1).is_err() {
                    return false;
                }
                self.ground_index.insert(id, members.len() as u32);
            }
            members.push(id);
        }
        self.registered.insert(id, Registration { layer, order });
        if !local {
            self.submissions += 1;
        }
        true
    }

    pub fn remove(&mut self, id: u64) -> bool {
        let Some(Registration { layer, .. }) = self.registered.remove(&id) else {
            return false;
        };
        if !self.erase(usize::from(layer.0), id) {
            for layer in 0..self.layers.len() {
                self.erase(layer, id);
            }
        }
        true
    }

    fn erase(&mut self, layer: usize, id: u64) -> bool {
        if layer == usize::from(DisplayLayer::GROUND.0) {
            if crate::sim::anim_class::is_local_anim_id(id) {
                let Some(index) = self.local_ground.iter().position(|&member| member == id) else {
                    return false;
                };
                self.local_ground.remove(index);
                return true;
            }
            let Some(index) = self.ground_index.remove(&id) else {
                return false;
            };
            let members = &mut self.layers[layer];
            members.swap_remove(index as usize);
            if let Some(&moved) = members.get(index as usize) {
                self.ground_index.insert(moved, index);
            }
            return true;
        }
        let members = &mut self.layers[layer];
        let Some(index) = position_of(members, id) else {
            return false;
        };
        members.remove(index);
        true
    }

    fn shared_layers(&self) -> std::borrow::Cow<'_, [Vec<u64>; 5]> {
        use crate::sim::anim_class::is_local_anim_id;
        if !self.layers.iter().flatten().any(|&id| is_local_anim_id(id)) {
            return std::borrow::Cow::Borrowed(&self.layers);
        }
        std::borrow::Cow::Owned(self.layers.clone().map(|mut members| {
            members.retain(|&id| !is_local_anim_id(id));
            members
        }))
    }

    pub(crate) fn fold_hash(&self, hasher: &mut impl Hasher) {
        self.shared_layers().hash(hasher);
    }
}

fn position_of(members: &[u64], id: u64) -> Option<usize> {
    let (blocks, tail) = members.as_chunks::<32>();
    for (block_index, block) in blocks.iter().enumerate() {
        if block
            .iter()
            .fold(false, |found, &member| found | (member == id))
        {
            let index = block.iter().position(|&member| member == id)?;
            return Some(block_index * 32 + index);
        }
    }
    let index = tail.iter().position(|&member| member == id)?;
    Some(blocks.len() * 32 + index)
}

impl Serialize for DisplayLayers {
    fn serialize<S: serde::Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        self.shared_layers().serialize(serializer)
    }
}

impl<'de> Deserialize<'de> for DisplayLayers {
    fn deserialize<D: serde::Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        let layers = <[Vec<u64>; 5]>::deserialize(deserializer)?;
        if crate::util::save_codec::layout::describing() {
            return Ok(Self::default());
        }
        let mut registered = LookupMap::default();
        let mut submissions = 0u64;
        for (layer, members) in layers.iter().enumerate() {
            for &id in members {
                let registration = Registration {
                    layer: DisplayLayer(layer as u8),
                    order: submissions * 2 + 1,
                };
                submissions += 1;
                if id == 0 || registered.insert(id, registration).is_some() {
                    return Err(serde::de::Error::custom(
                        "null or duplicate display identity",
                    ));
                }
            }
        }
        let ground_index = layers[usize::from(DisplayLayer::GROUND.0)]
            .iter()
            .enumerate()
            .map(|(index, &id)| (id, index as u32))
            .collect();
        Ok(Self {
            layers,
            registered,
            submissions,
            ground_index,
            local_ground: Vec::new(),
        })
    }
}

#[cfg(all(test, tests_sim_world_c_o))]
mod tests {
    use super::*;

    #[test]
    fn remove_finds_members_at_block_edges() {
        let mut display = DisplayLayers::default();
        for id in 1..=70 {
            assert!(display.submit(id, Some(DisplayLayer::AIR)));
        }

        let leaving = [70, 65, 64, 33, 32, 1];
        for id in leaving {
            assert!(display.remove(id));
        }
        let staying: Vec<u64> = (1..=70).filter(|id| !leaving.contains(id)).collect();
        assert_eq!(display.members(DisplayLayer::AIR), staying);
    }

    #[test]
    fn local_ground_anims_never_move_shared_members() {
        let local = 1 << 56;
        assert!(crate::sim::anim_class::is_local_anim_id(local));
        let mut here = DisplayLayers::default();
        let mut there = DisplayLayers::default();
        for id in [1, local, 2, 3] {
            here.submit(id, Some(DisplayLayer::GROUND));
        }
        for id in [1, 2, 3] {
            there.submit(id, Some(DisplayLayer::GROUND));
        }
        assert_eq!(here.local_ground(), [local]);
        here.remove(local);
        assert_eq!(here.members(DisplayLayer::GROUND), [1, 2, 3]);
        assert_eq!(
            here.members(DisplayLayer::GROUND),
            there.members(DisplayLayer::GROUND)
        );
    }

    #[test]
    fn restore_preserves_order_and_rebuilds_only_the_lookup() {
        let mut display = DisplayLayers::default();
        for (id, layer) in [
            (3, DisplayLayer::GROUND),
            (1, DisplayLayer::GROUND),
            (4, DisplayLayer::AIR),
            (2, DisplayLayer::TOP),
        ] {
            assert!(display.submit(id, Some(layer)));
        }
        let bytes = crate::util::save_codec::serialize(&display).unwrap();
        let mut restored: DisplayLayers = crate::util::save_codec::deserialize(&bytes).unwrap();
        assert_eq!(
            restored.ordered_ids().copied().collect::<Vec<_>>(),
            [3, 1, 4, 2]
        );
        assert!(restored.remove(3));
        assert!(restored.submit(2, Some(DisplayLayer::GROUND)));
        assert_eq!(restored.members(DisplayLayer::GROUND), [1, 2]);
        assert!(restored.members(DisplayLayer::TOP).is_empty());
        assert!(!restored.submit(1, None));
        assert_eq!(restored.members(DisplayLayer::GROUND), [2]);
        for malformed in [
            "[[],[],[1,1],[],[]]",
            "[[],[],[1],[],[1]]",
            "[[],[],[0],[],[]]",
        ] {
            assert!(serde_json::from_str::<DisplayLayers>(malformed).is_err());
        }
    }
}
