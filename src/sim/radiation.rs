use std::collections::BTreeMap;
use std::hash::{Hash, Hasher};

use serde::{Deserialize, Serialize};

use crate::map::lighting::{self, LIGHT_CLAMP_MAX, LIGHT_UNIT, PointLight};
use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::phobos_radiation::{EffectiveRadiation, effective_radiation};
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::light_sources::{LightingEvent, LightingSources};
use crate::sim::timer::CdTimer;
use crate::util::native_x87::sqrt_approx_length;
use crate::util::native_x87::{
    MaskedX87Chop53 as X87, MaskedX87Ordering, MaskedX87Value, NativeF64Bits,
};

const LEPTONS_PER_CELL: i32 = crate::util::lepton::LEPTONS_PER_CELL_I32;

const FALLBACK_BOUNDS: (u16, u16) = (
    crate::map::cell_index::CELL_ROW_STRIDE as u16,
    crate::map::cell_index::CELL_ROW_STRIDE as u16,
);

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct RadSite {
    center: (u16, u16),

    spread: i32,

    radius_leptons: i32,

    level: i32,

    level_steps: i32,

    duration: i32,

    remaining: i32,

    level_timer: CdTimer,

    light: RadiationLight,

    rad_type: Option<String>,

    #[serde(default)]
    firing_house: Option<InternedId>,

    #[serde(default)]
    invoker: Option<u64>,
}

impl RadSite {
    pub const fn center(&self) -> (u16, u16) {
        self.center
    }

    pub const fn spread(&self) -> i32 {
        self.spread
    }

    pub const fn radius_leptons(&self) -> i32 {
        self.radius_leptons
    }

    pub const fn level(&self) -> i32 {
        self.level
    }

    pub const fn level_steps(&self) -> i32 {
        self.level_steps
    }

    pub const fn duration(&self) -> i32 {
        self.duration
    }

    pub const fn remaining(&self) -> i32 {
        self.remaining
    }

    pub const fn level_timer(&self) -> CdTimer {
        self.level_timer
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn firing_house(&self) -> Option<InternedId> {
        self.firing_house
    }

    #[cfg(feature = "phobos")]
    pub(crate) const fn invoker(&self) -> Option<u64> {
        self.invoker
    }

    pub fn light_source(&self) -> Option<PointLight> {
        self.light.source.clone()
    }

    pub fn rad_type(&self) -> Option<&str> {
        self.rad_type.as_deref()
    }

    fn activate_light(
        &mut self,
        frame: u32,
        theater: &str,
        effective: &EffectiveRadiation,
        ares: bool,
    ) -> bool {
        let light = &mut self.light;
        light.timer = CdTimer::started(frame as i32, effective.light_delay);
        if self.duration < 1 {
            return light.source.take().is_some();
        }

        let scaled = |value: i32, factor: crate::util::fixed_math::SimFixed| {
            (i64::from(value) * i64::from(factor.to_bits()) / 65_536)
                .clamp(i64::from(i32::MIN), i64::from(LIGHT_CLAMP_MAX)) as i32
        };
        let intensity = scaled(self.level, effective.light_factor);

        let channels = if !crate::rules::PHOBOS_ENABLED
            && !ares
            && crate::rules::object_image::ImageTheater::from_name(theater)
                == crate::rules::object_image::ImageTheater::Snow
        {
            [-128, i32::from(effective.color.1), -128]
        } else {
            [effective.color.0, effective.color.1, effective.color.2].map(i32::from)
        };
        light.base_tint =
            channels.map(|channel| scaled(channel * LIGHT_UNIT / 255, effective.tint_factor));

        light.decrement = intensity / (self.duration / effective.light_delay.max(1)).max(1);
        match &mut light.source {
            Some(source) => source.update_parameters(intensity, light.base_tint),
            None => {
                light.source = Some(lighting::radiation_point_light(
                    self.center.0,
                    self.center.1,
                    self.radius_leptons,
                    intensity,
                    light.base_tint,
                ));
                true
            }
        }
    }

    pub(crate) fn hash_into(&self, hasher: &mut impl Hasher) {
        self.center.hash(hasher);
        self.spread.hash(hasher);
        self.radius_leptons.hash(hasher);
        self.level.hash(hasher);
        self.level_steps.hash(hasher);
        self.duration.hash(hasher);
        self.remaining.hash(hasher);
        self.level_timer.start_frame().hash(hasher);
        self.level_timer.duration().hash(hasher);
        self.light.hash(hasher);
        self.rad_type.hash(hasher);
        self.firing_house.hash(hasher);
        self.invoker.hash(hasher);
    }
}

#[derive(Debug, Clone, Default, Hash, Serialize, Deserialize)]
struct RadiationLight {
    timer: CdTimer,
    base_tint: [i32; 3],
    decrement: i32,
    source: Option<PointLight>,
}

impl RadiationLight {
    fn advance(
        &mut self,
        frame: u32,
        remaining: i32,
        duration: i32,
        effective: &EffectiveRadiation,
    ) -> bool {
        if !self.timer.expired(frame as i32) {
            return false;
        }
        self.timer.start(frame as i32, effective.light_delay);
        let Some(source) = &mut self.source else {
            return false;
        };

        source.update_parameters(
            source.intensity.wrapping_sub(self.decrement),
            fade_rad_tint(self.base_tint, remaining, duration),
        )
    }
}

fn fade_rad_tint(base: [i32; 3], remaining: i32, duration: i32) -> [i32; 3] {
    base.map(|channel| channel.wrapping_mul(remaining) / duration)
}

fn bound_radiation_type(rules: &RuleSet, requested: Option<&str>) -> Option<String> {
    #[cfg(feature = "phobos")]
    {
        rules
            .radiation
            .radiation_types
            .bound_entry(requested)
            .map(|entry| entry.name().to_owned())
    }
    #[cfg(not(feature = "phobos"))]
    {
        let _ = (rules, requested);
        None
    }
}

pub(crate) fn clamp_level(level: f64, level_max: i32) -> i32 {
    let level = X87::load_f64(NativeF64Bits::from_bits(level.to_bits()));
    let max = X87::load_i32(level_max);
    let clamped = match X87::compare(level, max) {
        MaskedX87Ordering::Less | MaskedX87Ordering::Unordered => level,
        MaskedX87Ordering::Equal | MaskedX87Ordering::Greater => max,
    };
    X87::ftol_i32_low_masked(clamped)
}

#[cfg(not(feature = "phobos"))]
type CellRadiation = f64;
#[cfg(feature = "phobos")]
type CellRadiation = BTreeMap<(u16, u16), f64>;
type RadCells = BTreeMap<(u16, u16), CellRadiation>;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct RadiationState {
    cells: RadCells,

    sites: BTreeMap<(u16, u16), RadSite>,

    creation_order: Vec<(u16, u16)>,
}

#[derive(Debug, Clone)]
pub struct RadDetonation {
    pub rx: u16,
    pub ry: u16,

    pub rad_level: i32,

    pub spread: i32,

    pub rad_type: Option<String>,

    pub firing_house: Option<InternedId>,

    pub invoker: Option<u64>,
}

fn cell_distance_leptons(
    terrain: Option<&ResolvedTerrainGrid>,
    centre: (u16, u16),
    cell: (u16, u16),
) -> i32 {
    let lookup = |(rx, ry): (u16, u16)| {
        crate::sim::cell_rect::get_cellclass_fallback(terrain, i32::from(rx), i32::from(ry))
    };
    let (from, to) = (lookup(centre), lookup(cell));
    let (from, to) = (from.get_coords(), to.get_coords());
    sqrt_approx_length([from.x - to.x, from.z - to.z, from.y - to.y])
}

fn falloff_at(
    site: &RadSite,
    terrain: Option<&ResolvedTerrainGrid>,
    cell: (u16, u16),
) -> MaskedX87Value {
    let dist = cell_distance_leptons(terrain, site.center, cell);
    let radius = site.radius_leptons;
    if dist <= radius {
        X87::mul(
            X87::div(
                X87::load_i32(radius.wrapping_sub(dist)),
                X87::load_i32(radius),
            ),
            X87::load_i32(site.level),
        )
    } else {
        X87::load_i32(0)
    }
}

fn for_each_square_cell(
    center: (u16, u16),
    spread: i32,
    bounds: (u16, u16),
    mut f: impl FnMut((u16, u16)),
) {
    let (cx, cy) = (center.0 as i32, center.1 as i32);
    let (x0, x1) = (cx - spread, cx + spread);
    let (y0, y1) = (cy - spread, cy + spread);
    let x_lo = x0.max(0);
    let y_lo = y0.max(0);
    let x_hi = x1.min(i32::from(bounds.0).saturating_sub(1));
    let y_hi = y1.min(i32::from(bounds.1).saturating_sub(1));
    if x_lo > x_hi || y_lo > y_hi {
        return;
    }
    for y in y_lo..=y_hi {
        for x in x_lo..=x_hi {
            f((x as u16, y as u16));
        }
    }
}

impl RadiationState {
    pub(crate) fn restart_timers_after_load(&mut self, frame: u32) {
        for site in self.sites.values_mut() {
            site.level_timer.start(frame as i32, 0);
            site.light.timer.start(frame as i32, 0);
        }
    }

    #[cfg(any(test, feature = "test-support"))]
    pub(crate) fn from_retained_site_for_test(
        center: (u16, u16),
        level: i32,
        duration: i32,
        remaining: i32,
    ) -> Self {
        let site = RadSite {
            center,
            spread: 0,
            radius_leptons: 128,
            level,
            level_steps: 0,
            duration,
            remaining,
            level_timer: CdTimer::default(),
            light: RadiationLight::default(),
            rad_type: None,
            firing_house: None,
            invoker: None,
        };
        Self {
            creation_order: vec![site.center],
            sites: BTreeMap::from([(site.center, site)]),
            cells: BTreeMap::new(),
        }
    }

    pub fn cell_level(&self, cell: (u16, u16)) -> f64 {
        let Some(level) = self.cells.get(&cell) else {
            return 0.0;
        };
        #[cfg(not(feature = "phobos"))]
        {
            *level
        }
        #[cfg(feature = "phobos")]
        {
            level.values().sum()
        }
    }

    #[cfg(feature = "phobos")]
    pub(crate) fn cell_site_levels(
        &self,
        cell: (u16, u16),
    ) -> impl Iterator<Item = ((u16, u16), f64)> {
        self.cells
            .get(&cell)
            .into_iter()
            .flatten()
            .map(|(&site, &level)| (site, level))
    }

    pub fn damaging_level(&self, cell: (u16, u16), level_max: i32) -> i32 {
        clamp_level(self.cell_level(cell), level_max)
    }
    pub fn site_at(&self, center: (u16, u16)) -> Option<&RadSite> {
        self.sites.get(&center)
    }

    pub fn sites(&self) -> impl Iterator<Item = &RadSite> {
        self.sites.values()
    }

    pub(crate) fn sites_in_update_order(&self) -> impl Iterator<Item = &RadSite> {
        self.creation_order.iter().rev().map(|center| {
            self.sites
                .get(center)
                .expect("radiation order must refer to a retained site")
        })
    }

    pub(crate) fn validate_site_order(&self) -> Result<(), &'static str> {
        let mut seen = std::collections::BTreeSet::new();
        for center in &self.creation_order {
            if !seen.insert(*center) {
                return Err("duplicate radiation site in update order");
            }
            if !self
                .sites
                .get(center)
                .is_some_and(|site| site.center == *center)
            {
                return Err("radiation update order has no matching site");
            }
        }
        if seen.len() != self.sites.len() {
            return Err("radiation site is missing from update order");
        }
        Ok(())
    }

    pub fn iter_cells(&self) -> impl Iterator<Item = ((u16, u16), f64)> {
        self.cells.iter().map(|(cell, level)| {
            #[cfg(not(feature = "phobos"))]
            let level = *level;
            #[cfg(feature = "phobos")]
            let level = level.values().sum();
            (*cell, level)
        })
    }

    #[cfg(any(test, feature = "test-support"))]
    pub fn is_empty(&self) -> bool {
        self.cells.is_empty() && self.sites.is_empty()
    }

    pub fn current_site_level(site: &RadSite) -> i32 {
        if site.duration < 1 {
            return 0;
        }
        site.remaining.wrapping_mul(site.level) / site.duration
    }

    fn spread_site(&mut self, center: (u16, u16), terrain: Option<&ResolvedTerrainGrid>) {
        let Some(site) = self.sites.get(&center) else {
            return;
        };
        let cells = &mut self.cells;
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        for_each_square_cell(site.center, site.spread, bounds, |cell| {
            let stored = X87::store_f64_masked_chop(falloff_at(&site, terrain, cell));
            add_cell(cells, cell, center, f64::from_bits(stored.bits()));
        });
    }

    fn decrease_site_levels(
        &mut self,
        center: (u16, u16),
        terrain: Option<&ResolvedTerrainGrid>,
        effective: &EffectiveRadiation,
    ) {
        let Some(site) = self.sites.get(&center) else {
            return;
        };
        let cells = &mut self.cells;
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        let steps_ahead = X87::load_i32((site.remaining / effective.level_delay).wrapping_add(1));
        for_each_square_cell(site.center, site.spread, bounds, |cell| {
            let falloff = falloff_at(&site, terrain, cell);

            let amount = X87::mul(
                X87::div(falloff, X87::load_i32(site.level_steps)),
                steps_ahead,
            );
            sub_cell(
                cells,
                cell,
                center,
                f64::from_bits(X87::store_f64_masked_chop(amount).bits()),
            );
        });
    }

    fn activate_site(
        &mut self,
        center: (u16, u16),
        frame: u32,
        theater: &str,
        effective: &EffectiveRadiation,
        ares: bool,
    ) -> bool {
        if let Some(site) = self.sites.get_mut(&center) {
            site.level_steps = site.duration / effective.level_delay;
            site.level_timer = CdTimer::started(frame as i32, effective.level_delay);
            site.activate_light(frame, theater, effective, ares)
        } else {
            false
        }
    }

    pub fn apply_detonation(
        &mut self,
        det: RadDetonation,
        frame: u32,
        theater: &str,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
        lights: &mut LightingSources,
    ) {
        let center = (det.rx, det.ry);

        let bound = self
            .sites
            .get(&center)
            .and_then(|site| site.rad_type.clone())
            .or_else(|| bound_radiation_type(rules, det.rad_type.as_deref()));
        let effective = effective_radiation(rules, bound.as_deref());
        let merged = self.sites.get(&center).map(|site| {
            let current = X87::ftol_i32_low_masked(X87::div(
                X87::mul(X87::load_i32(site.level), X87::load_i32(site.remaining)),
                X87::load_i32(site.duration),
            ));
            current.wrapping_add(det.rad_level)
        });
        match merged {
            None => {
                let level = if crate::rules::PHOBOS_ENABLED {
                    det.rad_level.min(effective.level_max)
                } else {
                    det.rad_level
                };
                let duration = effective.duration_multiple.wrapping_mul(level);

                #[cfg(feature = "phobos")]
                log::info!(
                    "radiation site ({}, {}) type={:?} level={} duration={} color={:?} \
                     level_factor={} light_factor={} tint_factor={}",
                    center.0,
                    center.1,
                    bound.as_deref().unwrap_or("<no catalog>"),
                    level,
                    duration,
                    effective.color,
                    effective.level_factor,
                    effective.light_factor.to_num::<f64>(),
                    effective.tint_factor.to_num::<f64>(),
                );
                self.sites.insert(
                    center,
                    RadSite {
                        center,
                        spread: det.spread,
                        radius_leptons: det.spread * LEPTONS_PER_CELL + 128,
                        level,
                        level_steps: 0,
                        duration,
                        remaining: duration,
                        level_timer: CdTimer::started(frame as i32, effective.level_delay),
                        light: RadiationLight::default(),
                        rad_type: bound,

                        firing_house: if effective.has_owner {
                            det.firing_house
                        } else {
                            None
                        },
                        invoker: if effective.has_invoker {
                            det.invoker
                        } else {
                            None
                        },
                    },
                );
                self.creation_order.push(center);
            }
            Some(merged) => {
                self.decrease_site_levels(center, terrain, &effective);
                let site = self
                    .sites
                    .get_mut(&center)
                    .expect("site present in merge branch");
                site.level = merged;
                let duration = effective.duration_multiple.wrapping_mul(merged);
                site.duration = duration;
                site.remaining = duration;
            }
        }
        let light_changed = self.activate_site(center, frame, theater, &effective, rules.ares());
        self.spread_site(center, terrain);

        let source = self.sites.get(&center).and_then(RadSite::light_source);
        if light_changed {
            lights.publish(LightingEvent::Radiation { center, source });
        }
    }

    pub(crate) fn tick_decay(
        &mut self,
        frame: u32,
        rules: &RuleSet,
        terrain: Option<&ResolvedTerrainGrid>,
        lights: &mut LightingSources,
    ) {
        if self.sites.is_empty() {
            return;
        }

        let mut index = self.creation_order.len();
        while index > 0 {
            index -= 1;
            let center = self.creation_order[index];

            let (expired, dead) = {
                let Some(site) = self.sites.get_mut(&center) else {
                    continue;
                };
                site.remaining -= 1;
                (site.level_timer.expired(frame as i32), site.remaining < 1)
            };
            if expired {
                self.decay_step(center, terrain);
                if let Some(site) = self.sites.get_mut(&center) {
                    let effective = effective_radiation(rules, site.rad_type.as_deref());
                    site.level_timer = CdTimer::started(frame as i32, effective.level_delay);
                }
            }
            if let Some(site) = self.sites.get_mut(&center) {
                let effective = effective_radiation(rules, site.rad_type.as_deref());
                if site
                    .light
                    .advance(frame, site.remaining, site.duration, &effective)
                {
                    lights.publish(LightingEvent::Radiation {
                        center,
                        source: site.light_source(),
                    });
                }
            }
            if dead {
                self.sites.remove(&center);
                self.creation_order.remove(index);
                lights.publish(LightingEvent::Radiation {
                    center,
                    source: None,
                });
            }
        }
    }

    fn decay_step(&mut self, center: (u16, u16), terrain: Option<&ResolvedTerrainGrid>) {
        let Some(site) = self.sites.get(&center) else {
            return;
        };
        let cells = &mut self.cells;
        let bounds = terrain
            .map(|t| (t.width(), t.height()))
            .unwrap_or(FALLBACK_BOUNDS);
        for_each_square_cell(site.center, site.spread, bounds, |cell| {
            let falloff = falloff_at(&site, terrain, cell);

            let amount = X87::div(falloff, X87::load_i32(site.level_steps));
            sub_cell(
                cells,
                cell,
                center,
                f64::from_bits(X87::store_f64_masked_chop(amount).bits()),
            );
        });
    }
}

fn stored_cell_level(cells: &RadCells, cell: (u16, u16), site: (u16, u16)) -> f64 {
    #[cfg(not(feature = "phobos"))]
    {
        let _ = site;
        cells.get(&cell).copied().unwrap_or(0.0)
    }
    #[cfg(feature = "phobos")]
    {
        cells
            .get(&cell)
            .and_then(|sites| sites.get(&site))
            .copied()
            .unwrap_or(0.0)
    }
}

fn store_cell_level(
    cells: &mut RadCells,
    cell: (u16, u16),
    site: (u16, u16),
    value: NativeF64Bits,
) {
    #[cfg(not(feature = "phobos"))]
    {
        let _ = site;
        if value == NativeF64Bits::POSITIVE_ZERO {
            cells.remove(&cell);
        } else {
            cells.insert(cell, f64::from_bits(value.bits()));
        }
    }
    #[cfg(feature = "phobos")]
    {
        let entry = cells.entry(cell).or_default();
        if value == NativeF64Bits::POSITIVE_ZERO {
            entry.remove(&site);
            if entry.is_empty() {
                cells.remove(&cell);
            }
        } else {
            entry.insert(site, f64::from_bits(value.bits()));
        }
    }
}

fn add_cell(cells: &mut RadCells, cell: (u16, u16), site: (u16, u16), amount: f64) {
    let value = X87::store_f64_masked_chop(X87::add(
        X87::load_f64(NativeF64Bits::from_bits(amount.to_bits())),
        X87::load_f64(NativeF64Bits::from_bits(
            stored_cell_level(cells, cell, site).to_bits(),
        )),
    ));
    store_cell_level(cells, cell, site, value);
}

fn sub_cell(cells: &mut RadCells, cell: (u16, u16), site: (u16, u16), amount: f64) {
    let difference = X87::sub(
        X87::load_f64(NativeF64Bits::from_bits(
            stored_cell_level(cells, cell, site).to_bits(),
        )),
        X87::load_f64(NativeF64Bits::from_bits(amount.to_bits())),
    );
    let value = if X87::compare(X87::load_i32(0), difference) == MaskedX87Ordering::Greater {
        NativeF64Bits::POSITIVE_ZERO
    } else {
        X87::store_f64_masked_chop(difference)
    };
    store_cell_level(cells, cell, site, value);
}

#[cfg(all(test, tests_sim_p_s))]
#[path = "radiation_native_tests.rs"]
mod native_tests;

#[cfg(all(test, tests_sim_p_s))]
mod tests {
    use super::*;

    fn cell_height_leptons(terrain: &ResolvedTerrainGrid, rx: u16, ry: u16) -> i32 {
        crate::sim::cell_rect::get_cellclass_fallback(Some(terrain), i32::from(rx), i32::from(ry))
            .get_coords()
            .z
    }

    fn terrain_cell(
        rx: u16,
        ry: u16,
        level: u8,
        slope_type: u8,
    ) -> crate::map::resolved_terrain::ResolvedTerrainCell {
        crate::map::resolved_terrain::ResolvedTerrainCell {
            level,
            filled_clear: true,
            slope_type,
            accepts_smudge: true,
            ..crate::map::resolved_terrain::test_flat_cell(rx, ry)
        }
    }

    #[test]
    fn gsi_04_03b_radiation_uses_signed_sloped_cell_center_heights() {
        let terrain = ResolvedTerrainGrid::from_cells(
            2,
            1,
            vec![terrain_cell(0, 0, 0xff, 0), terrain_cell(1, 0, 0, 1)],
        );
        assert_eq!(cell_height_leptons(&terrain, 0, 0), -103);
        assert_eq!(cell_height_leptons(&terrain, 1, 0), 52);
        assert_eq!(cell_distance_leptons(Some(&terrain), (0, 0), (1, 0)), 299);
    }

    fn stock_rules() -> crate::rules::ruleset::RuleSet {
        crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
            "[Radiation]\nRadLevelFactor=0.2\nRadColor=0,255,0\nRadSiteWarhead=RadSite\n",
        ))
        .expect("stock radiation rules")
    }

    fn desolator_det(rx: u16, ry: u16) -> RadDetonation {
        RadDetonation {
            rx,
            ry,
            rad_level: 500,
            spread: 10,
            rad_type: None,
            firing_house: None,
            invoker: None,
        }
    }

    #[test]
    fn ares_radiation_keeps_rad_color_on_snow() {
        let _ares = crate::rules::ares_switch::read_ares_way(true);
        let rules =
            crate::rules::ruleset::RuleSet::from_ini(&crate::rules::ini_parser::IniFile::from_str(
                "[Radiation]\nRadLevelFactor=0.2\nRadColor=200,100,0\nRadSiteWarhead=RadSite\n",
            ))
            .expect("amber radiation rules");
        let mut rad = RadiationState::default();
        rad.apply_detonation(
            desolator_det(10, 10),
            0,
            "SNOW",
            &rules,
            None,
            &mut crate::sim::light_sources::LightingSources::default(),
        );
        let tint = rad
            .site_at((10, 10))
            .and_then(RadSite::light_source)
            .expect("an active site's light")
            .tint;
        assert!(tint[0] > tint[1] && tint[1] > 0 && tint[2] == 0, "{tint:?}");
    }

    #[test]
    fn detonation_near_origin_clamps_square() {
        let rules = stock_rules();
        let mut rad = RadiationState::default();
        rad.apply_detonation(
            desolator_det(2, 2),
            0,
            "TEMPERATE",
            &rules,
            None,
            &mut crate::sim::light_sources::LightingSources::default(),
        );
        assert_eq!(rad.cell_level((2, 2)), 500.0);
        assert!(rad.cell_level((0, 0)) > 0.0);
    }

    #[test]
    fn radiation_state_serde_round_trip() {
        let rules = stock_rules();
        let mut rad = RadiationState::default();
        rad.apply_detonation(
            desolator_det(10, 10),
            5,
            "TEMPERATE",
            &rules,
            None,
            &mut crate::sim::light_sources::LightingSources::default(),
        );
        for frame in 6..=130 {
            rad.tick_decay(
                frame,
                &rules,
                None,
                &mut crate::sim::light_sources::LightingSources::default(),
            );
        }
        let bytes = crate::util::save_codec::serialize(&rad).expect("serialize");
        let restored: RadiationState =
            crate::util::save_codec::deserialize(&bytes).expect("deserialize");
        let a: Vec<_> = rad.iter_cells().map(|(c, v)| (c, v.to_bits())).collect();
        let b: Vec<_> = restored
            .iter_cells()
            .map(|(c, v)| (c, v.to_bits()))
            .collect();
        assert_eq!(a, b);
        assert_eq!(
            restored.site_at((10, 10)).map(|s| (s.level, s.remaining)),
            rad.site_at((10, 10)).map(|s| (s.level, s.remaining)),
        );
    }
}
