use super::*;
use crate::render::radiation_beam::tests as native;


#[test]
fn eruptions_cull_below_the_requested_rate_and_draw_twenty_lepton_segments() {
    use crate::sim::projectile::ProjectileCoord;
    let birth = RadiationBeamBirth {
        frame: 0,
        from: ProjectileCoord::new(2048, 2048, 0),
        to: ProjectileCoord::new(3048, 2048, 0),
        z_adjust: 0,
        color: [0, 255, 0],
        house: None,
        house_color: crate::sim::combat::radiation_beam::BeamHouseColor::None,
        duration: 10,
        amplitude: crate::util::native_x87::NativeF64Bits::from_bits(300.0_f64.to_bits()),
        eruption: true,
    };
    let viewport = SurfaceLineViewport {
        camera: [0, 0],
        clip: [-8192, -8192, 16384, 16384],
        z_origin_y: 0,
        zoom: 1.0,
    };
    let length = f64::from_bits(BeamGeometry::new(birth.from, birth.to).length().bits());
    let main = crate::sim::rng::MainRng::new(5);
    let mut reference = crate::sim::rng::SimRng::new(5);
    let mut beams = RadiationBeams::default();
    beams.create(birth, |_, _| [0; 3]);
    beams.composite(30, viewport, &main.draws(), |_| true);
    reference.next_range_i32_inclusive(0, 99);
    assert_eq!(main.logical_state(), reference.logical_state());
    assert_eq!(beams.draws().len(), (length / 20.0) as usize);
    beams.composite(0, viewport, &main.draws(), |_| true);
    reference.next_range_i32_inclusive(0, 99);
    assert!(beams.draws().is_empty());
    for _ in 2..birth.duration {
        beams.composite(0, viewport, &main.draws(), |_| true);
    }
    assert_eq!(main.logical_state(), reference.logical_state());
    assert!(beams.live.is_empty());
}
