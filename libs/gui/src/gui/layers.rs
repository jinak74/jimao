use crate::node::{NodeId, NodeKind, Prop, Refused};
use crate::origin::{Origin, others_share};

use super::Gui;

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub enum Layer {
    Field,
    Panels,
    Overlay,

    Modal,

    System,
}

impl Layer {

    pub fn host_only(self) -> bool {
        self >= Layer::Modal
    }

    pub const ALL: [Layer; 5] = [Layer::Field, Layer::Panels, Layer::Overlay, Layer::Modal, Layer::System];
}

#[derive(Clone, Copy, Debug)]
pub(crate) struct Meta {
    pub origin: Origin,
    pub layer: Layer,

    pub root: NodeId,

    pub revision: u64,
}

impl Gui {

    pub fn revision(&self) -> u64 {
        self.revision
    }

    pub fn root_revision(&self, id: NodeId) -> Result<u64, Refused> {
        self.tree.node(id)?;
        let root = self.meta.get(&id).ok_or(Refused::NotFound)?.root;
        Ok(self.meta.get(&root).ok_or(Refused::NotFound)?.revision)
    }

    pub fn create_root(&mut self, layer: Layer, origin: Origin, kind: NodeKind) -> Result<NodeId, Refused> {
        self.admit(layer, origin)?;
        let id = self.tree.create(kind, None)?;
        self.revision += 1;
        self.meta.insert(id, Meta { origin, layer, root: id, revision: self.revision });
        self.roots[layer as usize].push(id);
        Ok(id)
    }

    pub fn create_by(&mut self, kind: NodeKind, parent: Option<NodeId>, origin: Origin) -> Result<NodeId, Refused> {
        let Some(parent) = parent else {
            return self.create_root(Layer::Modal, origin, kind);
        };
        self.tree.node(parent)?;
        let Meta { layer, root, .. } = *self.meta.get(&parent).ok_or(Refused::NotFound)?;
        self.admit(layer, origin)?;
        let id = self.tree.create(kind, Some(parent))?;
        self.meta.insert(id, Meta { origin, layer, root, revision: 0 });
        self.touch(id);
        Ok(id)
    }

    fn admit(&self, layer: Layer, origin: Origin) -> Result<(), Refused> {
        if origin == Origin::Host {
            return Ok(());
        }
        if layer.host_only() {
            return Err(Refused::Denied);
        }
        if self.tree.live_count() >= others_share(self.tree.max_nodes()) {
            return Err(Refused::Limit);
        }
        Ok(())
    }

    pub(crate) fn touch(&mut self, id: NodeId) {
        self.revision += 1;
        let Some(root) = self.meta.get(&id).map(|m| m.root) else { return };
        if let Some(meta) = self.meta.get_mut(&root) {
            meta.revision = self.revision;
        }
    }

    pub fn clear(&mut self, id: NodeId, prop: Prop) -> Result<(), Refused> {
        if self.tree.clear(id, prop)? {
            self.touch(id);
        }
        Ok(())
    }

    pub fn origin(&self, id: NodeId) -> Result<Origin, Refused> {
        self.tree.node(id)?;
        Ok(self.meta.get(&id).ok_or(Refused::NotFound)?.origin)
    }

    pub fn layer(&self, id: NodeId) -> Result<Layer, Refused> {
        self.tree.node(id)?;
        Ok(self.meta.get(&id).ok_or(Refused::NotFound)?.layer)
    }

    pub fn remove(&mut self, id: NodeId) -> Result<(), Refused> {
        self.tree.node(id)?;
        self.remove_all(&[id]);
        Ok(())
    }

    pub fn remove_all(&mut self, ids: &[NodeId]) {
        if ids.is_empty() {
            return;
        }

        let mut gone = std::mem::take(&mut self.gone);
        gone.clear();
        let mut layers = [false; 5];
        for &id in ids {
            let parent = match self.tree.node(id) {
                Ok(node) => node.parent,
                Err(_) => continue,
            };
            match parent {
                Some(parent) => self.touch(parent),
                None => {
                    if let Some(meta) = self.meta.get(&id) {
                        layers[meta.layer as usize] = true;
                    }
                }
            }
            let mut at = gone.len();
            gone.push(id);
            while at < gone.len() {
                if let Ok(children) = self.tree.children(gone[at]) {
                    gone.extend_from_slice(children);
                }
                at += 1;
            }
        }
        if gone.is_empty() {
            self.gone = gone;
            return;
        }
        match ids {
            [id] => {
                let _ = self.tree.remove(*id);
            }
            _ => self.tree.remove_all(ids),
        }
        self.revision += 1;
        for id in &gone {
            self.meta.remove(id);
        }
        self.gone = gone;
        let tree = &self.tree;
        for (roots, touched) in self.roots.iter_mut().zip(layers) {
            if touched {
                roots.retain(|id| tree.node(*id).is_ok());
            }
        }
        self.prune_dialogs();
    }

    pub fn remove_origin(&mut self, origin: Origin) {

        let mut made = Vec::new();
        self.visit(|id| {
            if self.meta.get(&id).is_some_and(|m| m.origin == origin) {
                made.push(id);
            }
        });
        self.remove_all(&made);
    }

    pub fn find(&self, from: Origin, name: &str) -> Option<NodeId> {
        let mut best: Option<(bool, Origin, NodeId)> = None;
        self.visit(|id| {
            let Ok(node) = self.tree.node(id) else { return };
            if !node.text_prop(Prop::Name).is_some_and(|n| n.eq_ignore_ascii_case(name)) {
                return;
            }
            let Some(meta) = self.meta.get(&id) else { return };
            if meta.layer.host_only() && from != Origin::Host {
                return;
            }
            let foreign = meta.origin != from;
            if best.is_none_or(|(f, o, _)| (foreign, meta.origin) < (f, o)) {
                best = Some((foreign, meta.origin, id));
            }
        });
        best.map(|(_, _, id)| id)
    }

    pub fn find_by(&self, origin: Origin, name: &str) -> Option<NodeId> {
        let mut found = None;
        self.visit(|id| {
            if found.is_some() || self.meta.get(&id).is_none_or(|m| m.origin != origin) {
                return;
            }
            if self.tree.node(id).is_ok_and(|n| n.text_prop(Prop::Name).is_some_and(|n| n.eq_ignore_ascii_case(name))) {
                found = Some(id);
            }
        });
        found
    }

    pub fn roots(&self, layer: Layer) -> &[NodeId] {
        &self.roots[layer as usize]
    }

    pub fn node_limit(&self) -> usize {
        self.tree.max_nodes()
    }

    pub fn shown(&self, id: NodeId) -> bool {
        self.tree.effective(id, Prop::Visible)
    }

    pub fn enabled(&self, id: NodeId) -> bool {
        self.tree.effective(id, Prop::Enabled)
    }

    pub fn top_at(&self, layers: &[Layer], x: i32, y: i32, accept: impl Fn(NodeId) -> bool) -> Option<NodeId> {
        for &layer in layers {
            for &root in self.roots[layer as usize].iter().rev() {
                let mut hit = None;
                self.tree.walk_visible(root, |id| {
                    if self.tree.screen_hit_rect(id).is_ok_and(|r| r.contains(x, y)) && accept(id) {
                        hit = Some(id);
                    }
                });
                if hit.is_some() {
                    return hit;
                }
            }
        }
        None
    }

    pub(crate) fn visit(&self, mut f: impl FnMut(NodeId)) {
        let mut stack: Vec<NodeId> = Vec::new();
        for roots in &self.roots {
            for root in roots {
                stack.push(*root);
                while let Some(id) = stack.pop() {
                    f(id);
                    if let Ok(children) = self.tree.children(id) {
                        stack.extend(children.iter().rev());
                    }
                }
            }
        }
    }
}
