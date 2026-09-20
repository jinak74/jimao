use crate::map::houses::HouseColorMap;
use crate::render::snapshot::SnapshotObject;
use crate::rules::house_colors::HouseColorRamps;
use crate::rules::ruleset::RuleSet;
use crate::sim::intern::InternedId;
use crate::sim::vision::FogState;
use crate::sim::world::ControlProjection;
use crate::util::lookup_hash::{LookupMap, LookupSet};

use super::geometry::NativeRadarSurfaceGeometry;
use super::helpers::owner_dot_color;
use super::visibility::{RadarRegistrationVisibilityFacts, radar_cell_shrouded};

const TRACKER_BUCKET_COUNT: usize = 256;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RadarTrackerEntry {
    pub stable_id: u64,
    pub x: i32,
    pub y: i32,
}

#[derive(Debug, Clone, Copy)]
pub(super) struct RadarProjectionFacts {
    pub native_surface: Option<NativeRadarSurfaceGeometry>,
    pub world_origin_x: f32,
    pub world_origin_y: f32,
    pub world_width: f32,
    pub world_height: f32,
    pub map_offset_x: f32,
    pub map_offset_y: f32,
    pub map_pixel_w: f32,
    pub map_pixel_h: f32,
}

impl RadarProjectionFacts {
    pub fn cell_axis_scale(self) -> f32 {
        if let Some(surface) = self.native_surface {
            return surface.zoom();
        }

        let x_scale =
            self.map_pixel_w / self.world_width.max(1.0) * (crate::map::terrain::TILE_WIDTH * 0.5);
        let y_scale = self.map_pixel_h / self.world_height.max(1.0)
            * (crate::map::terrain::TILE_HEIGHT * 0.5);
        x_scale.abs().min(y_scale.abs()).max(f32::EPSILON)
    }

    pub fn mapless_pixel_to_cell(self, x: i32, y: i32) -> Option<(u16, u16)> {
        debug_assert!(self.native_surface.is_none());
        let normalized_x = (x as f32 - self.map_offset_x) / self.map_pixel_w.max(1.0);
        let normalized_y = (y as f32 - self.map_offset_y) / self.map_pixel_h.max(1.0);
        let screen_x = self.world_origin_x + normalized_x * self.world_width;
        let screen_y = self.world_origin_y + normalized_y * self.world_height;

        let rx = screen_x / crate::map::terrain::TILE_WIDTH
            + screen_y / crate::map::terrain::TILE_HEIGHT;
        let ry = screen_y / crate::map::terrain::TILE_HEIGHT
            - screen_x / crate::map::terrain::TILE_WIDTH;
        let rx = rx.round() as i32;
        let ry = ry.round() as i32;
        (rx >= 0 && ry >= 0 && rx <= i32::from(u16::MAX) && ry <= i32::from(u16::MAX))
            .then_some((rx as u16, ry as u16))
    }
}

pub(super) fn radar_entity_owner_color(
    entity: &impl crate::render::snapshot::SnapshotObject,
    interner: Option<&crate::sim::intern::StringInterner>,
    house_colors: &HouseColorMap,
    ramps: &HouseColorRamps,
    owner_allied_with_observer: bool,
) -> [u8; 4] {

    let color_owner = if entity.disguise().is_some_and(|d| d.is_disguised()) {

        entity.radar().disguise_house[usize::from(owner_allied_with_observer)]
    } else {
        Some(entity.owner())
    };
    let Some(color_owner) = color_owner else {

        let rgb = crate::render::native_surface_format::RGB565.unpack_rgb8(16);
        return crate::render::native_surface_format::ACTIVE_RETAIL_RGB565_PRESENTATION
            .quantize_rgba8([rgb[0], rgb[1], rgb[2], 255]);
    };
    let owner_str = interner.map_or("", |interner| interner.resolve(color_owner));

    owner_dot_color(owner_str, house_colors, ramps)
}

pub(super) fn radar_combat_flash_inverts(
    entity: &impl crate::render::snapshot::SnapshotObject,
    current_player: Option<InternedId>,
    rules: Option<&RuleSet>,
) -> bool {
    let Some(period) = rules
        .map(|rules| rules.general.flash_frame_time)
        .filter(|&period| period != 0)
    else {
        return false;
    };

    let remaining = entity.radar().combat_flash_remaining;
    remaining > 0 && (remaining - 1) / period % 2 == 1 && current_player == Some(entity.owner())
}

pub(super) fn radar_pixel_candidate_eligible(
    entry: RadarTrackerEntry,
    frame: &impl crate::render::snapshot::SnapshotObjects,
    houses: &crate::sim::houses::Houses,
    local_owner: Option<InternedId>,
    fog: &FogState,
    alliances: &crate::sim::house_diplomacy::HouseAlliances,
    full_visibility: bool,
    control: &ControlProjection<'_>,
    rules: Option<&RuleSet>,
    interner: Option<&crate::sim::intern::StringInterner>,
    pixel_cell: Option<(u16, u16)>,
    cells: Option<&crate::map::resolved_terrain::NativeCellQuery<'_>>,
) -> bool {
    let Some(entity) = frame.object(entry.stable_id) else {
        return false;
    };
    let object = rules
        .zip(interner)
        .and_then(|(rules, interner)| interner.object_type(entity.type_ref(), rules));

    if let Some(local_owner) = local_owner {
        if !full_visibility {
            let (rx, ry) = pixel_cell.unwrap_or((entity.position().rx(), entity.position().ry()));
            let owner_is_human = control.native_player_on(entity.owner(), Some(local_owner));
            if radar_cell_shrouded(fog, cells, local_owner, (rx, ry)) && !owner_is_human {
                return false;
            }
        }

        if object.is_some_and(|object| object.radar_invisible)
            && entity.owner() != local_owner
            && !interner
                .is_some_and(|interner| alliances.is_allied(interner, local_owner, entity.owner()))
        {
            return false;
        }
    }

    if object.is_some_and(|object| object.insignificant && !object.radar_visible)
        && !houses
            .get(&entity.owner())
            .is_some_and(|house| !house.multiplay_passive())
    {
        return false;
    }

    true
}

#[derive(Debug, Clone)]
struct RadarObjectCache {
    cached_x: i32,
    cached_y: i32,
    registered: bool,
    discovered: bool,
    owner: InternedId,
    local_front: bool,
    pixels: Vec<(i32, i32)>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct RadarObjectUpdate {
    pub stable_id: u64,
    pub owner: InternedId,
    pub origin: (i32, i32),
    pub event_source_cell: Option<(u16, u16)>,
    pub enemy_sensed_prefilter: bool,

    pub sensor_array_warn: bool,
    pub foundation: Option<(u32, u32)>,
    pub radar_scale: f32,
    pub discovery_observed: bool,
    pub visibility: RadarRegistrationVisibilityFacts,
    pub local_front: bool,

    pub surface_edge: Option<RadarSurfaceEdge>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RadarSurfaceEdge {
    pub size: (i32, i32),
    pub in_playfield_origin: Option<(i32, i32)>,
}

impl RadarSurfaceEdge {
    pub fn contains(self, pixel: (i32, i32)) -> bool {
        (0..self.size.0).contains(&pixel.0) && (0..self.size.1).contains(&pixel.1)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct RadarSensedPresentationEvent {
    pub stable_id: u64,
    pub out_code: u8,
    pub cell: (u16, u16),
}

#[derive(Debug, Clone)]
pub(super) struct RetainedRadarTracker {
    buckets: Vec<Vec<RadarTrackerEntry>>,

    objects: LookupMap<u64, RadarObjectCache>,
    action40_building_tail_pending: bool,
}

impl Default for RetainedRadarTracker {
    fn default() -> Self {
        Self {
            buckets: vec![Vec::new(); TRACKER_BUCKET_COUNT],
            objects: LookupMap::default(),
            action40_building_tail_pending: false,
        }
    }
}

impl RetainedRadarTracker {

    pub fn reset_for_action40(&mut self) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        for cache in self.objects.values_mut() {
            cache.registered = false;
            cache.pixels.clear();
        }
        self.action40_building_tail_pending = true;
    }

    pub fn reset_for_load_or_view(&mut self) {
        for bucket in &mut self.buckets {
            bucket.clear();
        }
        self.objects.clear();
        self.action40_building_tail_pending = false;
    }

    pub fn take_action40_building_tail_pending(&mut self) -> bool {
        std::mem::take(&mut self.action40_building_tail_pending)
    }

    pub fn remove_absent_or_ineligible(
        &mut self,
        frame: &impl crate::render::snapshot::SnapshotObjects,
    ) {
        let stale: Vec<u64> = self
            .objects
            .keys()
            .copied()
            .filter(|&stable_id| {
                frame.object(stable_id).is_none_or(|entity| {
                    entity.lifecycle().in_limbo() || !entity.lifecycle().object_alive()
                })
            })
            .collect();
        for stable_id in stale {
            self.unregister(stable_id);
            self.objects.remove(&stable_id);
        }
    }

    pub fn update_object(
        &mut self,
        update: RadarObjectUpdate,
        force_building_coord: bool,
    ) -> Option<RadarSensedPresentationEvent> {
        let existing = self.objects.get(&update.stable_id);
        let old_origin = existing.map(|cache| (cache.cached_x, cache.cached_y));
        let origin = if update.foundation.is_some() && !force_building_coord {
            old_origin.unwrap_or(update.origin)
        } else {
            update.origin
        };
        let was_registered = existing.is_some_and(|cache| cache.registered);
        let was_discovered = existing.is_some_and(|cache| cache.discovered);
        let discovered = was_discovered || update.discovery_observed;
        let visibility = update.visibility.evaluate(discovered);

        let (origin, visible) = match update.surface_edge {
            Some(edge) if visibility.visible && !edge.contains(origin) => {
                match edge.in_playfield_origin {
                    Some(clamped) => (clamped, true),
                    None => (origin, false),
                }
            }
            _ => (origin, visibility.visible),
        };
        let registration_identity_changed = existing.is_some_and(|cache| {
            cache.owner != update.owner || cache.local_front != update.local_front
        });

        let remove = was_registered
            && (old_origin != Some(origin) || !visible || registration_identity_changed);
        if remove {
            self.unregister(update.stable_id);
        }

        let registered_after_remove = was_registered && !remove;
        self.objects
            .entry(update.stable_id)
            .and_modify(|cache| {
                cache.cached_x = origin.0;
                cache.cached_y = origin.1;
                cache.discovered = discovered;
                cache.owner = update.owner;
                cache.local_front = update.local_front;
            })
            .or_insert(RadarObjectCache {
                cached_x: origin.0,
                cached_y: origin.1,
                registered: false,
                discovered,
                owner: update.owner,
                local_front: update.local_front,
                pixels: Vec::new(),
            });

        if visible && !registered_after_remove {
            if let Some((width, height)) = update.foundation {
                let offsets = radar_foundation_brush(width, height, update.radar_scale);
                let pixels: Vec<(i32, i32)> = offsets
                    .into_iter()
                    .map(|(x, y)| (origin.0.wrapping_add(x), origin.1.wrapping_add(y)))
                    .collect();
                self.register(update.stable_id, &pixels, update.local_front);
            } else {
                self.register_point(
                    update.stable_id,
                    (origin.0, origin.1),
                    update.local_front,
                );
            }
        }
        if visibility.out_code != 0 && update.enemy_sensed_prefilter && update.sensor_array_warn {
            update
                .event_source_cell
                .map(|cell| RadarSensedPresentationEvent {
                    stable_id: update.stable_id,
                    out_code: visibility.out_code,
                    cell,
                })
        } else {
            None
        }
    }

    fn add(&mut self, entry: RadarTrackerEntry, local_front: bool) -> bool {
        let bucket = &mut self.buckets[tracker_bucket(entry.x, entry.y)];
        if bucket.contains(&entry) {
            return false;
        }
        if local_front {
            bucket.insert(0, entry);
        } else {
            bucket.push(entry);
        }
        true
    }

    fn register_point(&mut self, stable_id: u64, pixel: (i32, i32), local_front: bool) {
        let entry = RadarTrackerEntry {
            stable_id,
            x: pixel.0,
            y: pixel.1,
        };
        let inserted = self.add(entry, local_front);
        if let Some(cache) = self.objects.get_mut(&stable_id) {
            cache.registered = true;
            if inserted && !cache.pixels.contains(&pixel) {
                cache.pixels.push(pixel);
            }
        }
    }

    fn register(&mut self, stable_id: u64, pixels: &[(i32, i32)], local_front: bool) {
        let mut inserted = Vec::with_capacity(pixels.len());
        for &(x, y) in pixels {
            let entry = RadarTrackerEntry { stable_id, x, y };
            if self.add(entry, local_front) {
                inserted.push((x, y));
            }
        }
        if let Some(cache) = self.objects.get_mut(&stable_id) {
            cache.registered = true;
            for pixel in inserted {
                if !cache.pixels.contains(&pixel) {
                    cache.pixels.push(pixel);
                }
            }
        }
    }

    fn unregister(&mut self, stable_id: u64) {
        let Some(cache) = self.objects.get_mut(&stable_id) else {
            return;
        };
        for &(x, y) in &cache.pixels {
            let bucket = &mut self.buckets[tracker_bucket(x, y)];
            if let Some(index) = bucket
                .iter()
                .position(|entry| entry.stable_id == stable_id && entry.x == x && entry.y == y)
            {
                bucket.remove(index);
            }
        }
        cache.registered = false;
        cache.pixels.clear();
    }

    pub fn visible_winners(
        &self,
        mut eligible: impl FnMut(RadarTrackerEntry) -> bool,
    ) -> Vec<RadarTrackerEntry> {
        let mut chosen = LookupSet::default();
        let mut winners = Vec::with_capacity(self.buckets.iter().map(Vec::len).sum());
        for bucket in &self.buckets {
            for &entry in bucket {
                let coordinate = u64::from(entry.x as u32) | u64::from(entry.y as u32) << 32;
                if chosen.contains(&coordinate) || !eligible(entry) {
                    continue;
                }
                chosen.insert(coordinate);
                winners.push(entry);
            }
        }
        winners
    }

    pub fn object_at_pixel(&self, x: i32, y: i32) -> Option<u64> {
        self.buckets[tracker_bucket(x, y)]
            .iter()
            .rev()
            .find(|entry| entry.x == x && entry.y == y)
            .map(|entry| entry.stable_id)
    }

    pub fn clickable_pixel(
        &self,
        stable_id: u64,
        mut usable: impl FnMut((i32, i32)) -> bool,
    ) -> Option<(i32, i32)> {
        let cache = self.objects.get(&stable_id)?;
        if !cache.registered {
            return None;
        }
        cache
            .pixels
            .iter()
            .copied()
            .find(|&(x, y)| self.object_at_pixel(x, y) == Some(stable_id) && usable((x, y)))
    }

    #[cfg(test)]
    pub(super) fn is_registered(&self, stable_id: u64) -> bool {
        self.objects
            .get(&stable_id)
            .is_some_and(|cache| cache.registered)
    }

    #[cfg(test)]
    pub(super) fn entries_at(&self, x: i32, y: i32) -> Vec<u64> {
        self.buckets[tracker_bucket(x, y)]
            .iter()
            .filter(|entry| entry.x == x && entry.y == y)
            .map(|entry| entry.stable_id)
            .collect()
    }
}

fn tracker_bucket(x: i32, y: i32) -> usize {
    x.wrapping_sub(y.wrapping_mul(5)) as u32 as usize & 0xff
}

pub(super) fn radar_foundation_brush(
    foundation_width: u32,
    foundation_height: u32,
    radar_scale: f32,
) -> Vec<(i32, i32)> {

    let scaled_dimension = |cells: u32| {
        use crate::util::native_x87::{NativeF32Bits, NativeF64Bits, X87Chop53, X87Ordering};
        let constant = |value: f64| X87Chop53::load_f64(NativeF64Bits::from_bits(value.to_bits()));
        let minimum = if cells == 1 { 1 } else { 2 };
        let (Ok(scale), Ok(half), Ok(floor)) = (
            X87Chop53::load_f32(NativeF32Bits::from_bits(radar_scale.to_bits())),
            constant(0.5),
            constant(f64::from(minimum)),
        ) else {
            return minimum;
        };
        let scaled = if cells == 1 {
            scale
        } else {
            X87Chop53::mul(X87Chop53::load_i32(cells as i32), scale)
        };
        let value = X87Chop53::add(scaled, half);
        let value = if X87Chop53::compare(floor, value) == X87Ordering::Greater {
            floor
        } else {
            value
        };
        X87Chop53::ftol_i32_low_masked(value)
    };
    let width = scaled_dimension(foundation_width);
    let height = scaled_dimension(foundation_height);
    let mut pixels = Vec::new();
    for row in 0..width.wrapping_add(height).wrapping_sub(1) {
        let start = if row < height {
            -row
        } else {
            row.wrapping_sub(height.wrapping_mul(2)).wrapping_add(2)
        };
        let end = if row < width {
            row
        } else {
            width.wrapping_mul(2).wrapping_sub(row).wrapping_sub(2)
        };
        for x in start..=end {
            pixels.push((x, row));
        }
    }
    pixels
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::*;
    use crate::render::radar::visibility::RadarMobileVisibilityFacts;
    use crate::sim::intern::test_intern;

    fn visible_mobile_facts() -> RadarMobileVisibilityFacts {
        RadarMobileVisibilityFacts {
            type_invisible: false,
            sinking: false,
            object_alive: true,
            in_limbo: false,
            owner_is_human_player: false,
            fresh_in_playfield: true,
            shrouded: false,
            cloak_state: 0,
            has_sensor: false,
            allied_with_current_player: false,
            height_leptons: 0,
            veteran_radar_invisible: false,
        }
    }

    fn update(stable_id: u64, local_front: bool) -> RadarObjectUpdate {
        RadarObjectUpdate {
            stable_id,
            owner: test_intern(if local_front { "Local" } else { "Enemy" }),
            origin: (40, 60),
            event_source_cell: Some((10, 20)),
            enemy_sensed_prefilter: true,
            sensor_array_warn: true,
            foundation: None,
            radar_scale: 1.0,
            discovery_observed: true,
            visibility: RadarRegistrationVisibilityFacts::Mobile(visible_mobile_facts()),
            local_front,
            surface_edge: None,
        }
    }

    #[test]
    fn radar_tracker_local_front_beats_enemy_despite_opposite_stable_ids() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        tracker.update_object(update(99, true), false);
        assert_eq!(tracker.entries_at(40, 60), vec![99, 1]);
        assert_eq!(tracker.visible_winners(|_| true)[0].stable_id, 99);
    }

    #[test]
    fn radar_tracker_duplicate_insert_is_rejected_and_removal_preserves_order() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        tracker.register(1, &[(40, 60)], false);
        tracker.update_object(update(2, false), false);
        tracker.update_object(update(3, false), false);
        assert_eq!(tracker.entries_at(40, 60), vec![1, 2, 3]);
        tracker.unregister(2);
        assert_eq!(tracker.entries_at(40, 60), vec![1, 3]);
    }

    #[test]
    fn radar_tracker_move_hidden_and_newly_visible_follow_remove_write_add_order() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        let mut moved = update(1, false);
        moved.origin = (41, 61);
        tracker.update_object(moved, false);
        assert!(tracker.entries_at(40, 60).is_empty());
        assert_eq!(tracker.entries_at(41, 61), vec![1]);

        moved.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            shrouded: true,
            ..visible_mobile_facts()
        });
        tracker.update_object(moved, false);
        assert!(!tracker.is_registered(1));
        moved.visibility = RadarRegistrationVisibilityFacts::Mobile(visible_mobile_facts());
        tracker.update_object(moved, false);
        assert!(tracker.is_registered(1));
        assert_eq!(tracker.entries_at(41, 61), vec![1]);
    }

    #[test]
    fn radar_tracker_clamps_an_off_surface_pixel_only_inside_the_playfield() {
        let mut tracker = RetainedRadarTracker::default();
        let mut off = update(1, false);
        off.surface_edge = Some(RadarSurfaceEdge {
            size: (40, 100),
            in_playfield_origin: None,
        });
        tracker.update_object(off, false);
        assert!(!tracker.is_registered(1));
        off.surface_edge = Some(RadarSurfaceEdge {
            size: (40, 100),
            in_playfield_origin: Some((39, 60)),
        });
        tracker.update_object(off, false);
        assert_eq!(tracker.entries_at(39, 60), vec![1]);
    }

    #[test]
    fn radar_tracker_consumes_nonzero_visibility_outcode_as_local_event() {
        let mut tracker = RetainedRadarTracker::default();
        let mut sensed = update(1, false);
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            ..visible_mobile_facts()
        });
        assert_eq!(
            tracker.update_object(sensed, false),
            Some(RadarSensedPresentationEvent {
                stable_id: 1,
                out_code: 1,
                cell: (10, 20),
            })
        );
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            allied_with_current_player: true,
            ..visible_mobile_facts()
        });
        assert_eq!(tracker.update_object(sensed, false), None);
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            allied_with_current_player: false,
            ..visible_mobile_facts()
        });
        sensed.enemy_sensed_prefilter = false;
        assert_eq!(
            tracker.update_object(sensed, false),
            None,
            "native Foot/+0x684 prefilter rejects before CreateRadarEvent"
        );
    }

    #[test]
    fn a_type_that_does_not_warn_raises_no_sensed_event() {
        let mut tracker = RetainedRadarTracker::default();
        let mut sensed = update(1, false);
        sensed.visibility = RadarRegistrationVisibilityFacts::Mobile(RadarMobileVisibilityFacts {
            cloak_state: 2,
            has_sensor: true,
            ..visible_mobile_facts()
        });
        sensed.sensor_array_warn = false;
        assert_eq!(tracker.update_object(sensed, false), None);
    }

    #[test]
    fn radar_brush_scales_foundations_at_x87_precision() {
        let zoom = 140.0_f32 / 200.0;
        let rows = |cells| radar_foundation_brush(cells, 1, zoom).last().unwrap().1 + 1;
        assert_eq!(rows(5), 3);
        assert_eq!(rows(2), 2);
    }

    #[test]
    fn radar_tracker_building_brush_is_native_irregular_diamond() {
        assert_eq!(
            radar_foundation_brush(3, 3, 1.0),
            vec![
                (0, 0),
                (-1, 1),
                (0, 1),
                (1, 1),
                (-2, 2),
                (-1, 2),
                (0, 2),
                (1, 2),
                (2, 2),
                (-1, 3),
                (0, 3),
                (1, 3),
                (0, 4),
            ]
        );
    }

    #[test]
    fn radar_tracker_action40_immediately_repopulates_building_not_mobile() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        let mut building = update(2, false);
        building.foundation = Some((2, 2));
        tracker.update_object(building, false);
        tracker.reset_for_action40();
        assert!(!tracker.is_registered(1));
        assert!(!tracker.is_registered(2));
        assert!(tracker.take_action40_building_tail_pending());

        tracker.update_object(building, true);
        assert!(tracker.is_registered(2));
        assert!(!tracker.is_registered(1));

        tracker.update_object(update(1, false), false);
        assert!(tracker.is_registered(1));
    }

    #[test]
    fn radar_tracker_action40_building_tail_uses_reverse_creation_order() {
        let mut tracker = RetainedRadarTracker::default();
        let mut older = update(1, false);
        older.foundation = Some((1, 1));
        let mut newer = update(2, false);
        newer.foundation = Some((1, 1));
        tracker.reset_for_action40();
        assert!(tracker.take_action40_building_tail_pending());

        tracker.update_object(newer, true);
        tracker.update_object(older, true);
        assert_eq!(tracker.entries_at(40, 60), vec![2, 1]);
    }

    #[test]
    fn radar_click_lookup_reverse_scans_exact_coordinate_bucket() {
        let mut tracker = RetainedRadarTracker::default();
        tracker.update_object(update(1, false), false);
        tracker.update_object(update(2, false), false);
        assert_eq!(tracker.entries_at(40, 60), vec![1, 2]);
        assert_eq!(tracker.object_at_pixel(40, 60), Some(2));
        assert_eq!(tracker.object_at_pixel(41, 60), None);
    }
}
