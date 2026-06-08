use std::cmp::Reverse;

use crate::render::batch::SpriteInstance;
use crate::render::tactical_draw_plan::RenderZPolicy;

pub(crate) fn cell_sweep_key(rx: u16, ry: u16) -> (Reverse<u32>, u16) {
    (Reverse(u32::from(rx) + u32::from(ry)), rx)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum CellBodyAtlas {

    Overlay,

    Bridge,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct CellBodyDraw {
    pub atlas: CellBodyAtlas,
    pub render_z: RenderZPolicy,
}

pub(crate) struct CellBody {
    pub cell: (u16, u16),
    pub draw: CellBodyDraw,
    pub instance: SpriteInstance,
}

pub(crate) fn submit_cell_body_sweep(
    mut bodies: Vec<CellBody>,
    instances: &mut Vec<SpriteInstance>,
    draws: &mut Vec<CellBodyDraw>,
) {

    bodies.sort_unstable_by_key(|body| cell_sweep_key(body.cell.0, body.cell.1));
    let unshaped = |body: &&CellBody| body.draw.render_z == RenderZPolicy::None;
    let painted = bodies.iter().rev().filter(unshaped);
    let swept = bodies.iter().filter(|body| !unshaped(body));
    for body in painted.chain(swept) {
        instances.push(body.instance);
        draws.push(body.draw);
    }
}

#[cfg(all(test, tests_app_presentation_instances))]
mod tests {
    use super::*;

    fn body(cell: (u16, u16), atlas: CellBodyAtlas, render_z: RenderZPolicy) -> CellBody {
        CellBody {
            cell,
            draw: CellBodyDraw { atlas, render_z },
            instance: SpriteInstance {
                position: [f32::from(cell.0), f32::from(cell.1)],
                ..Default::default()
            },
        }
    }

    fn cells(instances: &[SpriteInstance]) -> Vec<[u16; 2]> {
        instances
            .iter()
            .map(|instance| instance.position.map(|v| v as u16))
            .collect()
    }

    #[test]
    fn unshaped_bodies_paint_back_to_front_before_the_sweep() {
        use CellBodyAtlas::{Bridge, Overlay};
        use RenderZPolicy::{None, ReadWrite};
        let (mut instances, mut draws) = (Vec::new(), Vec::new());
        submit_cell_body_sweep(
            vec![
                body((4, 4), Overlay, None),
                body((5, 5), Overlay, ReadWrite),
                body((6, 6), Overlay, None),
                body((3, 3), Bridge, ReadWrite),
            ],
            &mut instances,
            &mut draws,
        );
        assert_eq!(cells(&instances), [[4, 4], [6, 6], [5, 5], [3, 3]]);
        assert_eq!(
            draws.iter().map(|draw| draw.render_z).collect::<Vec<_>>(),
            [None, None, ReadWrite, ReadWrite]
        );
    }
}
