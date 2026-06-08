use jimao_gui::{Gui, Layer, NodeId, NodeKind, Origin, Prop, Rect, Rgba, Value};

use crate::render::bit_font::BitFont;
use crate::render::hud_paint::{HudPaint, HudSpace, NodeDraw};

const UNBOUNDED: Rect = Rect::new(i32::MIN / 2, i32::MIN / 2, i32::MAX, i32::MAX);

pub(crate) const PICTURE: &str = "picture";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Rest {

    Remove,

    Hide,
}

pub(crate) struct RetainedHud {
    hud: Gui,

    layer: Layer,
    origin: Origin,
    rest: Rest,

    runs: Vec<Run>,

    run: usize,

    laid_out: Option<u64>,

    viewport: Option<Rect>,

    removed: Vec<NodeId>,
    paint: HudPaint,

    lent: bool,

    tree: Option<u64>,
}

#[derive(Default)]
struct Run {

    entries: Vec<Entry>,

    used: usize,

    part: Option<NodeId>,
}

struct Entry {
    node: NodeId,
    kind: NodeKind,

    name: Option<&'static str>,

    parent: Option<NodeId>,
    shown: bool,

    adopted: bool,
    rect: Option<Rect>,
    color: Option<Rgba>,
    text: String,

    draw: NodeDraw,
}

impl RetainedHud {

    pub(crate) fn new(layer: Layer, origin: Origin, limit: usize, runs: usize, rest: Rest) -> Self {
        Self {
            hud: Gui::new(limit),
            layer,
            origin,
            rest,
            runs: (0..runs.max(1)).map(|_| Run::default()).collect(),
            run: 0,
            laid_out: None,
            viewport: None,
            removed: Vec::new(),
            paint: HudPaint::default(),
            lent: false,
            tree: None,
        }
    }

    pub(crate) fn lent(origin: Origin, runs: usize, rest: Rest) -> Self {
        Self {
            lent: true,
            ..Self::new(Layer::Panels, origin, 0, runs, rest)
        }
    }

    pub(crate) fn begin_in(&mut self, gui: &mut Gui, tree: u64) {
        debug_assert!(self.lent, "a HUD with a tree of its own");
        std::mem::swap(&mut self.hud, gui);
        if self.tree != Some(tree) {
            for run in &mut self.runs {
                run.entries.clear();
            }
            self.laid_out = None;
            self.tree = Some(tree);
        }
        self.begin();
    }

    pub(crate) fn begin(&mut self) {
        for run in &mut self.runs {
            run.used = 0;
            run.part = None;
        }
        self.run = 0;
    }

    pub(crate) fn select(&mut self, run: usize) {
        self.run = run;
    }

    pub(crate) fn part(&mut self, name: Option<&'static str>) {
        debug_assert!(!self.lent, "a lent tree's parts are its own");
        self.runs[self.run].part = None;
        let part = self
            .next(NodeKind::Panel, name, None, NodeDraw::default())
            .map(|at| self.runs[self.run].entries[at].node);
        self.runs[self.run].part = part;
    }

    pub(crate) fn part_node(&mut self, part: Option<NodeId>) {
        self.runs[self.run].part = part;
    }

    pub(crate) fn adopt(&mut self, node: NodeId, rect: Option<Rect>, draw: NodeDraw) {
        let run = self.run;
        let used = self.runs[run].used;
        let same = self.runs[run]
            .entries
            .get(used)
            .is_some_and(|entry| entry.adopted && entry.node == node);
        if !same {
            self.forget_from(run, used);
            self.runs[run].entries.push(Entry {
                node,
                kind: NodeKind::Button,
                name: None,
                parent: None,
                shown: true,
                adopted: true,
                rect: None,
                color: None,
                text: String::new(),
                draw,
            });
        }
        self.runs[run].used += 1;
        let entry = &mut self.runs[run].entries[used];
        entry.draw = draw;
        if let Some(rect) = rect {
            let rect = Rect::new(rect.x, rect.y, rect.w.max(1), rect.h.max(1));
            if entry.rect != Some(rect) {
                entry.rect = Some(rect);
                let _ = self.hud.set(entry.node, Prop::Rect, Value::Rect(rect));
            }
        }
    }

    pub(crate) fn fill(&mut self, rect: Rect, color: Rgba, draw: NodeDraw) {
        if let Some(at) = self.next(NodeKind::Panel, None, Some(rect), draw) {
            self.color(at, Prop::Background, color);
        }
    }

    pub(crate) fn text(&mut self, rect: Rect, text: &str, color: Rgba, draw: NodeDraw) {
        let Some(at) = self.next(NodeKind::Text, None, Some(rect), draw) else {
            return;
        };
        self.color(at, Prop::Color, color);
        let entry = &mut self.runs[self.run].entries[at];
        if entry.text != text {
            text.clone_into(&mut entry.text);
            let _ = self
                .hud
                .set(entry.node, Prop::Text, Value::Text(text.to_owned()));
        }
    }

    pub(crate) fn picture(&mut self, rect: Rect, draw: NodeDraw) {
        self.next(NodeKind::Image, None, Some(rect), draw);
    }

    pub(crate) fn area(&mut self, name: &'static str, rect: Rect, draw: NodeDraw) {
        self.next(NodeKind::External, Some(name), Some(rect), draw);
    }

    pub(crate) fn finish(&mut self, space: HudSpace, font: Option<&BitFont>) -> &HudPaint {
        debug_assert!(!self.lent, "a lent tree is handed back by finish_in");
        self.settle();

        let runs = &self.runs;
        let mut at = 0;
        self.paint
            .build(&self.hud, space, font, |node| seek(runs, &mut at, node));
        &self.paint
    }

    pub(crate) fn finish_in(
        &mut self,
        gui: &mut Gui,
        from: &[NodeId],
        space: HudSpace,
        font: Option<&BitFont>,
    ) -> &HudPaint {
        self.settle();
        let runs = &self.runs;
        let mut at = 0;
        self.paint
            .build_from(&self.hud, Some(from), space, font, |node| {
                seek(runs, &mut at, node)
            });
        std::mem::swap(&mut self.hud, gui);
        &self.paint
    }

    fn settle(&mut self) {
        for run in 0..self.runs.len() {
            let used = self.runs[run].used;
            match self.rest {
                Rest::Remove => self.forget_from(run, used),
                Rest::Hide => {
                    for entry in &mut self.runs[run].entries[used..] {
                        if entry.shown && !entry.adopted {
                            entry.shown = false;
                            let _ = self.hud.set(entry.node, Prop::Visible, Value::Bool(false));
                        }
                    }
                }
            }
        }
        let revision = self.hud.revision();
        if self.laid_out != Some(revision) || self.viewport != Some(self.hud.viewport()) {
            self.hud.layout(UNBOUNDED);
            self.laid_out = Some(revision);
            self.viewport = Some(self.hud.viewport());
        }
    }

    pub(crate) fn painted(&self) -> &HudPaint {
        &self.paint
    }

    #[cfg(test)]
    pub(crate) fn find(&self, name: &str) -> Option<NodeId> {
        self.hud.find(self.origin, name)
    }

    #[cfg(test)]
    pub(crate) fn hud_mut(&mut self) -> &mut Gui {
        &mut self.hud
    }

    #[cfg(test)]
    pub(crate) fn rects(&self) -> Vec<Rect> {
        self.runs
            .iter()
            .flat_map(|run| &run.entries[..run.used])
            .filter_map(|entry| entry.rect)
            .collect()
    }

    fn next(
        &mut self,
        kind: NodeKind,
        name: Option<&'static str>,
        rect: Option<Rect>,
        draw: NodeDraw,
    ) -> Option<usize> {
        let run = self.run;
        let (used, parent) = (self.runs[run].used, self.runs[run].part);

        if self.lent && parent.is_none() {
            return None;
        }
        let same = self.runs[run].entries.get(used).is_some_and(|entry| {
            !entry.adopted && entry.kind == kind && entry.name == name && entry.parent == parent
        });
        if !same {
            self.forget_from(run, used);
            let node = match parent {
                Some(part) => self.hud.create_by(kind, Some(part), self.origin).ok()?,
                None => self.hud.create_root(self.layer, self.origin, kind).ok()?,
            };
            if let Some(name) = name {
                let _ = self.hud.set(node, Prop::Name, Value::Text(name.to_owned()));
            }
            let art = match kind {
                NodeKind::Image => Some(PICTURE),
                NodeKind::External => name,
                _ => None,
            };
            if let Some(art) = art {
                let _ = self.hud.set(node, Prop::Art, Value::Text(art.to_owned()));
            }
            self.runs[run].entries.push(Entry {
                node,
                kind,
                name,
                parent,
                shown: true,
                adopted: false,
                rect: None,
                color: None,
                text: String::new(),
                draw,
            });
        }
        self.runs[run].used += 1;
        let entry = &mut self.runs[run].entries[used];
        entry.draw = draw;
        if !entry.shown {
            entry.shown = true;
            let _ = self.hud.set(entry.node, Prop::Visible, Value::Bool(true));
        }
        if let Some(rect) = rect {
            let rect = Rect::new(rect.x, rect.y, rect.w.max(1), rect.h.max(1));
            if entry.rect != Some(rect) {
                entry.rect = Some(rect);
                let _ = self.hud.set(entry.node, Prop::Rect, Value::Rect(rect));
            }
        }
        Some(used)
    }

    fn color(&mut self, at: usize, prop: Prop, color: Rgba) {
        let entry = &mut self.runs[self.run].entries[at];
        if entry.color != Some(color) {
            entry.color = Some(color);
            let _ = self.hud.set(entry.node, prop, Value::Rgba(color));
        }
    }

    fn forget_from(&mut self, run: usize, kept: usize) {
        let entries = &mut self.runs[run].entries;
        if kept >= entries.len() {
            return;
        }
        self.removed.clear();
        self.removed.extend(
            entries[kept..]
                .iter()
                .filter(|entry| !entry.adopted)
                .map(|entry| entry.node),
        );
        entries.truncate(kept);
        self.hud.remove_all(&self.removed);
    }
}

fn seek(runs: &[Run], at: &mut usize, node: NodeId) -> NodeDraw {
    let total: usize = runs.iter().map(|run| run.used).sum();
    for step in 0..total {
        let index = (*at + step) % total;
        let entry = entry_at(runs, index);
        if entry.node == node {
            *at = index;
            return entry.draw;
        }
    }
    NodeDraw::default()
}

fn entry_at(runs: &[Run], mut index: usize) -> &Entry {
    for run in runs {
        if index < run.used {
            return &run.entries[index];
        }
        index -= run.used;
    }
    unreachable!("an index below the runs' total")
}

pub(crate) fn rounded(tint: [f32; 3]) -> Rgba {
    let [r, g, b] = tint.map(|channel| (channel.clamp(0.0, 1.0) * 255.0).round() as u8);
    Rgba(r, g, b, 255)
}

pub(crate) fn rgb(channels: [u8; 3]) -> Rgba {
    Rgba(channels[0], channels[1], channels[2], 255)
}
