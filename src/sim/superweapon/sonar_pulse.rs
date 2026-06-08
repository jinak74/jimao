use crate::map::resolved_terrain::ResolvedTerrainGrid;
use crate::rules::ruleset::RuleSet;
use crate::rules::superweapon_type::SuperWeaponType;
use crate::sim::house_diplomacy::HouseAlliances;
use crate::sim::intern::InternedId;
use crate::sim::intern::StringInterner;
use crate::sim::superweapon::targeting::ares_house_relation;
use crate::sim::terrain_object::TerrainObjectStore;
use crate::sim::world::FrameChannel;
use crate::sim::world::SimSoundEvent;

pub(super) fn launch(
    substrate: &mut crate::sim::world::ObjectSubstrate,
    interner: &StringInterner,
    terrain_objects: &TerrainObjectStore,
    alliances: &HouseAlliances,
    sounds: &mut FrameChannel<SimSoundEvent>,
    terrain: Option<&ResolvedTerrainGrid>,
    binary_frame: u32,
    rules: &RuleSet,
    owner: InternedId,
    sw: &SuperWeaponType,
    cell: (u16, u16),
) {
    let Some(metadata) = rules.super_weapon_metadata(&sw.id) else {
        return;
    };
    let launch = metadata.launch();
    let targeting = metadata.targeting();
    let range = launch.range_or_radius(10);
    let technos: Vec<u64> = if range.0 < 0.0 {
        let entities = &substrate.entities;
        (0..entities.techno_registry_len())
            .filter_map(|index| entities.techno_registry_at(index))
            .collect()
    } else {
        super::protect::area_technos(
            &substrate.occupancy,
            &substrate.entities,
            terrain_objects,
            terrain,
            range,
            cell,
        )
    };
    let frame = binary_frame as i32;
    for id in technos {
        let Some(entity) = substrate.entities.get(id) else {
            continue;
        };
        let relation = ares_house_relation(interner, alliances, owner, entity.owner());
        if !targeting.affects_house().intersects(relation)
            || !super::protect::techno_affected(terrain, entity, targeting.affects_target())
        {
            continue;
        }
        let object = interner.object_type(entity.type_ref(), rules);
        let speed = object.map_or(0, |object| object.cloaking_speed);
        let stages = object.map_or(rules.general.cloaking_stages, |object| {
            object.cloaking_stages(rules.general.cloaking_stages)
        });
        if let Some(entity) = substrate.entities.get_mut(id) {
            let left = entity.seldom.ares.sonar_timer.remaining(frame);
            entity
                .seldom
                .ares
                .sonar_timer
                .start(frame, left.max(launch.sonar_delay()));
        }
        substrate.update_cloak(id, |cloak| {
            if cloak.state() != 0 {
                cloak.start_uncloaking(frame, speed, stages, true);
            }
        });
    }
    if range.0 >= 0.0 && launch.radar_event() {
        sounds.emit(SimSoundEvent::RadarEvent {
            radar: crate::sim::radar::RadarEventRequest::new(
                crate::sim::radar::RadarEventType::ImpactSilent,
                cell.0,
                cell.1,
            ),
        });
    }
}
