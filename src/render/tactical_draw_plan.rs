use std::cmp::Ordering;

pub type DrawId = u64;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub struct TacticalLayer(pub u8);

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RenderZPolicy {

    None,

    ReadWrite,

    ReadOnly,

    AlphaReadWrite,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SpriteEncoding {
    Plain,
    Rle,
    Voxel,
    Terrain,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlitPolicy {
    pub encoding: SpriteEncoding,
    pub render_z: RenderZPolicy,
    pub translucent: bool,
}

impl BlitPolicy {
    pub const fn opaque(encoding: SpriteEncoding) -> Self {
        Self {
            encoding,
            render_z: RenderZPolicy::ReadWrite,
            translucent: false,
        }
    }

    pub const fn translucent(encoding: SpriteEncoding, render_z: RenderZPolicy) -> Self {
        Self {
            encoding,
            render_z,
            translucent: true,
        }
    }

    pub const fn z_read(encoding: SpriteEncoding) -> Self {
        Self {
            encoding,
            render_z: RenderZPolicy::ReadOnly,
            translucent: false,
        }
    }

    pub const fn ors_colour_word(self, compressed: bool) -> bool {
        let compressed =
            compressed || matches!(self.encoding, SpriteEncoding::Voxel | SpriteEncoding::Rle);
        !self.translucent
            && match self.render_z {
                RenderZPolicy::ReadOnly => true,
                RenderZPolicy::ReadWrite => compressed,
                RenderZPolicy::None | RenderZPolicy::AlphaReadWrite => false,
            }
    }

    pub const fn z_none(encoding: SpriteEncoding) -> Self {
        Self {
            encoding,
            render_z: RenderZPolicy::None,
            translucent: false,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ObjectDraw {
    pub id: DrawId,
    pub layer: TacticalLayer,

    pub display_order: u64,
    pub policy: BlitPolicy,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum BuildingPieceKind {
    BuildupOrSpecial,
    Body,
    Shadow,
    Bib,

    BibShadow,

    UnderDoor,
    PoweredOrActiveOverlay,
    SplitBack,
    SplitFront,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BuildingPiece {
    pub id: DrawId,
    pub kind: BuildingPieceKind,
    pub z_bias: i32,
    pub policy: BlitPolicy,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BuildingOwnedPlan {
    pub parent: ObjectDraw,
    pub pieces: Vec<BuildingPiece>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum LayerEntry {
    Object(ObjectDraw),
    Building(BuildingOwnedPlan),
}

impl LayerEntry {
    pub fn object(&self) -> ObjectDraw {
        match self {
            Self::Object(object) => *object,
            Self::Building(building) => building.parent,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ObjectLayerPass {
    pub layer: TacticalLayer,
    pub entries: Vec<LayerEntry>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TacticalDrawInput {
    Object(ObjectDraw),
    Building(BuildingOwnedPlan),
}

#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct TacticalDrawPlan {
    pub object_layers: Vec<ObjectLayerPass>,
}

impl TacticalDrawPlan {

    pub fn build(inputs: impl IntoIterator<Item = TacticalDrawInput>) -> Self {
        let mut plan = Self::default();
        let inputs: Vec<_> = inputs.into_iter().collect();
        let mut entries = Vec::with_capacity(inputs.len());

        for input in inputs {
            match input {
                TacticalDrawInput::Object(object) => entries.push(LayerEntry::Object(object)),
                TacticalDrawInput::Building(building) => {
                    let mut building = building;
                    building
                        .pieces
                        .sort_by_key(|piece| building_piece_order(piece.kind));
                    entries.push(LayerEntry::Building(building))
                }
            }
        }

        entries.sort_by(native_layer_order);
        for entry in entries {
            let object = entry.object();
            if let Some(last) = plan
                .object_layers
                .last_mut()
                .filter(|last| last.layer == object.layer)
            {
                last.entries.push(entry);
            } else {
                plan.object_layers.push(ObjectLayerPass {
                    layer: object.layer,
                    entries: vec![entry],
                });
            }
        }

        plan
    }
}

fn building_piece_order(kind: BuildingPieceKind) -> u8 {
    match kind {
        BuildingPieceKind::BuildupOrSpecial => 0,
        BuildingPieceKind::SplitBack => 1,
        BuildingPieceKind::Body => 2,
        BuildingPieceKind::Shadow => 3,
        BuildingPieceKind::Bib => 4,
        BuildingPieceKind::BibShadow => 5,
        BuildingPieceKind::UnderDoor => 6,
        BuildingPieceKind::PoweredOrActiveOverlay => 7,
        BuildingPieceKind::SplitFront => 8,
    }
}

fn native_layer_order(left: &LayerEntry, right: &LayerEntry) -> Ordering {
    let left = left.object();
    let right = right.object();
    left.layer
        .cmp(&right.layer)
        .then_with(|| left.display_order.cmp(&right.display_order))
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    const OPAQUE_SHP: BlitPolicy = BlitPolicy::opaque(SpriteEncoding::Plain);

    fn object(id: DrawId, layer: u8, display_order: u64) -> ObjectDraw {
        ObjectDraw {
            id,
            layer: TacticalLayer(layer),
            display_order,
            policy: OPAQUE_SHP,
        }
    }

    #[test]
    fn object_layers_preserve_display_positions_across_builder_emission_order() {
        let plan = TacticalDrawPlan::build([
            TacticalDrawInput::Object(object(1, 2, 9)),
            TacticalDrawInput::Object(object(2, 2, 2)),
            TacticalDrawInput::Object(object(3, 1, 1)),
            TacticalDrawInput::Object(object(4, 2, 1)),
            TacticalDrawInput::Object(object(5, 2, 0)),
        ]);

        assert_eq!(plan.object_layers.len(), 2);
        assert_eq!(plan.object_layers[0].layer, TacticalLayer(1));
        assert_eq!(
            plan.object_layers[1]
                .entries
                .iter()
                .map(|entry| entry.object().id)
                .collect::<Vec<_>>(),
            [5, 4, 2, 1]
        );
    }

    #[test]
    fn building_pieces_remain_grouped_inside_global_parent_order() {
        let building = BuildingOwnedPlan {
            parent: object(20, 2, 1),
            pieces: vec![
                BuildingPiece {
                    id: 21,
                    kind: BuildingPieceKind::Bib,
                    z_bias: -1,
                    policy: OPAQUE_SHP,
                },
                BuildingPiece {
                    id: 22,
                    kind: BuildingPieceKind::Body,
                    z_bias: 0,
                    policy: OPAQUE_SHP,
                },
                BuildingPiece {
                    id: 23,
                    kind: BuildingPieceKind::Shadow,
                    z_bias: 0,
                    policy: OPAQUE_SHP,
                },
            ],
        };
        let plan = TacticalDrawPlan::build([
            TacticalDrawInput::Object(object(10, 2, 0)),
            TacticalDrawInput::Building(building),
            TacticalDrawInput::Object(object(30, 2, 2)),
        ]);

        let entries = &plan.object_layers[0].entries;
        assert_eq!(
            entries
                .iter()
                .map(|entry| entry.object().id)
                .collect::<Vec<_>>(),
            [10, 20, 30]
        );
        let LayerEntry::Building(building) = &entries[1] else {
            panic!("building stays grouped in the parent slot");
        };
        assert_eq!(
            building
                .pieces
                .iter()
                .map(|piece| piece.kind)
                .collect::<Vec<_>>(),
            [
                BuildingPieceKind::Body,
                BuildingPieceKind::Shadow,
                BuildingPieceKind::Bib
            ]
        );
        let LayerEntry::Building(building) = &entries[1] else {
            panic!("building parent must retain its owned draw group");
        };
        assert_eq!(
            building
                .pieces
                .iter()
                .map(|piece| piece.id)
                .collect::<Vec<_>>(),
            [22, 23, 21]
        );
    }
}
