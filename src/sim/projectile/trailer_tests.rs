use super::*;
use crate::rules::{ini_parser::IniFile, projectile_type::ProjectileType};
use crate::sim::world::effective_shared_cell_dummy;
use serde_json::{Value, json};

fn scalable_kind(name: &str, base: i32) -> ProjectileType {
    let ini = IniFile::from_str(&format!("[{name}]\nImage=SUBT\nScalable=yes\n"));
    let art = IniFile::from_str(&format!("[SUBT]\nTrailer=BBBLELRG\nSpawnDelay={base}\n"));
    ProjectileType::from_ini_section(name, ini.section(name).unwrap(), art.section("SUBT"))
}

fn supplied_scalable_bullet(store: &mut ProjectileStore, id: u64, type_id: InternedId) {
    let mut spawn = super::tests::spawn(ProjectileTarget::Cell { rx: 16, ry: 20 });
    spawn.origin = ProjectileCoord::new(2688, 5248, 624);
    spawn.payload = ProjectilePayload::new(0, InternedId::from_index(0), Some(type_id), false);
    store.spawn(id, spawn);
}

#[test]
fn scalable_expiry_removes_one_duplicate_per_present_bullet_callback() {
    let kind = scalable_kind("Torpedo", 3);
    let type_id = InternedId::from_index(1);
    let mut store = ProjectileStore::new();
    supplied_scalable_bullet(&mut store, 1, type_id);
    supplied_scalable_bullet(&mut store, 2, type_id);
    assert!(
        store.scalable_members().is_empty(),
        "generic construction does not enroll"
    );
    for _ in 0..3 {
        store.init_scalable(1, &kind);
    }
    assert_eq!(store.scalable_members(), [1, 1, 1]);
    assert_eq!(
        store
            .pointer_expired(999, 1, ProjectileTarget::None, true)
            .map(|(_, remaining)| remaining),
        None
    );
    assert_eq!(
        store.scalable_members(),
        [1, 1, 1],
        "no subscriber means no callback"
    );
    assert_eq!(
        store
            .pointer_expired(1, 1, ProjectileTarget::None, false)
            .map(|(_, remaining)| remaining),
        Some(false)
    );
    assert_eq!(store.scalable_members(), [1, 1, 1]);
    assert_eq!(
        store
            .pointer_expired(1, 1, ProjectileTarget::None, true)
            .map(|(_, remaining)| remaining),
        Some(true)
    );
    assert_eq!(store.scalable_members(), [1, 1]);
    assert_eq!(
        store
            .pointer_expired(2, 1, ProjectileTarget::None, true)
            .map(|(_, remaining)| remaining),
        Some(true)
    );
    assert_eq!(store.scalable_members(), [1]);
    assert_eq!(
        store.scaled_spawn_delay(type_id),
        3,
        "expiry does not recompute type cadence"
    );
    let mut no_longer_scalable = kind.clone();
    no_longer_scalable.scalable = false;
    let head = store.begin_ai_visit(1).unwrap();
    assert!(
        store.trailer(&head, &no_longer_scalable, 3).is_some(),
        "header reads retained override without a Scalable flag gate"
    );
}

#[test]
fn scalable_expiry_last_match_receipt_keeps_later_subscriber_repairs() {
    let kind = scalable_kind("Torpedo", 3);
    let type_id = InternedId::from_index(1);
    let mut store = ProjectileStore::new();
    supplied_scalable_bullet(&mut store, 1, type_id);
    store.init_scalable(1, &kind);
    for id in 2..=64 {
        supplied_scalable_bullet(&mut store, id, type_id);
        let bullet = store.get_mut(id).unwrap();
        bullet.source_id = 1;
        bullet.target = ProjectileTarget::Entity(1);
    }
    let mut pending = true;
    for receiver in 1..=64 {
        (_, pending) = store
            .pointer_expired(
                receiver,
                1,
                ProjectileTarget::Cell { rx: 10, ry: 20 },
                pending,
            )
            .unwrap();
        assert!(
            !pending,
            "the sole match was removed at the first actual subscriber"
        );
        if receiver != 1 {
            let bullet = store.get(receiver).unwrap();
            assert_eq!(bullet.source_id, crate::sim::combat::RAD_NO_ATTACKER);
            assert_eq!(bullet.target, ProjectileTarget::Cell { rx: 10, ry: 20 });
        }
    }
    assert!(store.scalable_members().is_empty());
    assert_eq!(store.scaled_spawn_delay(type_id), 3);
}
