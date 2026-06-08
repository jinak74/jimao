use crate::assets::asset_manager::AssetManager;
use crate::assets::mix_hash::mix_hash;

pub struct Resolved<'a> {
    pub bytes: &'a [u8],
    pub source_archive: String,
    pub entry_id: i32,

    pub via_catalog: bool,
}

impl Resolved<'_> {

    pub fn catalog_warning(&self) -> Option<String> {
        self.via_catalog.then(|| {
            format!(
                "found in \"{}\", a catalogued archive outside the name-lookup index — the \
                 engine's own lookup would not resolve this name",
                self.source_archive
            )
        })
    }
}

pub fn locate<'a>(asset_manager: &'a AssetManager, name: &str) -> Option<Resolved<'a>> {
    if let Some(resolved) = asset_manager.resolve_ref(name) {
        return Some(Resolved {
            bytes: resolved.bytes,
            source_archive: resolved.source_archive.to_string(),
            entry_id: resolved.entry_id,
            via_catalog: false,
        });
    }

    let entry_id = mix_hash(name);
    let mut holder: Option<String> = None;
    asset_manager.visit_archives(|archive_name, archive| {
        if holder.is_none() && archive.get_by_id(entry_id).is_some() {
            holder = Some(archive_name.to_string());
        }
    });

    let source_archive = holder?;
    let bytes = asset_manager
        .archive(&source_archive)?
        .get_by_id(entry_id)?;
    Some(Resolved {
        bytes,
        source_archive,
        entry_id,
        via_catalog: true,
    })
}
