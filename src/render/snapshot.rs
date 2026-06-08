use crate::map::entities::EntityCategory;
use crate::sim::intern::InternedId;

pub(crate) trait SnapshotObject: Sync {
    fn stable_id(&self) -> u64;
    fn category(&self) -> EntityCategory;
    fn owner(&self) -> InternedId;
    fn type_ref(&self) -> InternedId;
    fn is_voxel(&self) -> bool;
    fn on_bridge(&self) -> bool;
    fn position(&self) -> &crate::sim::components::Position;
    fn lifecycle(&self) -> &crate::sim::world::ObjectLifecycle;
    fn disguise(&self) -> Option<&crate::sim::cloak_disguise::DisguiseRuntime>;

    fn cloak_state(&self) -> i32;

    fn cloak_depth(&self) -> i32;
    fn veterancy(&self) -> &crate::sim::combat::veterancy::Veterancy;
    fn sinking(&self) -> bool;
    fn building_cloak_stage(&self) -> u8;
    fn is_warped_out(&self) -> bool;
    fn is_warping_in(&self) -> bool;

    fn visual_character(&self) -> u8;

    fn center_xy(&self) -> [i32; 2];

    fn screen_position(&self) -> (f32, f32);

    fn world_z_leptons_off_map(&self) -> i32;

    fn radar(&self) -> &crate::render::radar::RadarFacts;
}

pub(crate) trait SnapshotObjects: Sync {
    type Object: SnapshotObject + Sync;
    fn object(&self, id: u64) -> Option<&Self::Object>;
    fn objects(&self) -> impl Iterator<Item = &Self::Object>;
}
