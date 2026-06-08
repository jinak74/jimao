use crate::sim::world::Simulation;

fn weapon_wave_visible(
    sim: &Simulation,
    observer: Option<crate::sim::intern::InternedId>,
    wave: &crate::sim::wave::Wave,
) -> bool {
    let Some(observer) = observer else {
        return true;
    };
    let cell = |point: crate::sim::projectile::ProjectileCoord| {
        Some((
            u16::try_from(point.x.div_euclid(256)).ok()?,
            u16::try_from(point.y.div_euclid(256)).ok()?,
        ))
    };
    let (Some((sx, sy)), Some((tx, ty))) = (cell(wave.source()), cell(wave.target())) else {
        return false;
    };
    wave.visible_through_fog(
        sim.session().game_options().fog_of_war,
        !sim.fog().is_cell_revealed(observer, sx, sy),
        !sim.fog().is_cell_revealed(observer, tx, ty),
    )
}

pub(crate) fn ares_wave_blend(
    sim: &Simulation,
    frame: &crate::app::presentation::frame::PresentationFrame,
    rules: &crate::rules::ruleset::RuleSet,
    house_colors: &crate::map::houses::HouseColorMap,
    wave: &crate::sim::wave::Wave,
) -> crate::render::wave_geometry::WaveBlend {
    use crate::render::wave_geometry::{WaveBlend, WaveColor};
    let Some(weapon) = sim.ares_wave_weapon(wave, rules) else {
        return WaveBlend::Native;
    };
    let owner_rgb = wave
        .owner_id()
        .and_then(|owner| frame.object(owner))
        .map(|owner| {
            let index = house_colors
                .get(sim.interner().resolve(owner.owner()))
                .copied()
                .unwrap_or(crate::rules::house_colors::NO_REMAP);
            crate::render::palette_light::house_color_rgb(&rules.house_color_ramps, index)
        });
    match weapon
        .ares_visuals
        .wave_color_data(weapon.is_mag_beam, weapon.is_sonic, owner_rgb)
    {
        Some((intensity, color)) => WaveBlend::Ares(WaveColor { intensity, color }),
        None => WaveBlend::AresDisabled,
    }
}

pub(crate) fn build_weapon_wave_draws(
    sim: &Simulation,
    observer: Option<crate::sim::intern::InternedId>,
    camera: [i32; 2],
    ares: bool,
    blend: impl Fn(&crate::sim::wave::Wave) -> crate::render::wave_geometry::WaveBlend,
) -> Vec<(u64, crate::render::wave_geometry::WaveDraw)> {
    use crate::render::wave_geometry::{WaveClipPath, WaveDraw, WavePolygon};

    sim.waves()
        .iter()
        .filter_map(|(&id, wave)| {
            let (polygon, source_point) = match wave.wave_type() {
                0 => {
                    let geometry = wave.sonic_draw_geometry(camera)?;
                    (WavePolygon::Sonic(geometry.polygon), geometry.source_point)
                }

                1 | 2 => {
                    let geometry = wave.sonic_draw_geometry(camera)?;
                    (WavePolygon::Laser(geometry.polygon), geometry.source_point)
                }
                3 => {
                    let geometry = wave.magnetic_draw_geometry(camera)?;
                    (
                        WavePolygon::Magnetic(geometry.polygon),
                        geometry.source_point,
                    )
                }
                _ => return None,
            };
            if !weapon_wave_visible(sim, observer, wave) {
                return None;
            }
            Some((
                id,
                WaveDraw {
                    polygon,
                    source_point,
                    source_z: wave.source().z,
                    phase: match polygon {
                        WavePolygon::Laser(_) => wave.intensity(),
                        _ => wave.lifetime(),
                    },
                    direction: u8::try_from(wave.direction_octant()).ok()?,

                    clip_path: WaveClipPath::Fast,
                    blend: blend(wave),
                    ares,
                },
            ))
        })
        .collect()
}

#[cfg(all(test, tests_app_presentation))]
mod tests {
    use super::*;

}
