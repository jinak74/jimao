use crate::rules::ini_parser::{IniFile, IniSection};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ImageTheater {
    Uninitialized,
    Temperate,
    Snow,
    Urban,
    Desert,
    NewUrban,
    Lunar,
}

impl ImageTheater {

    pub(crate) fn from_name(name: &str) -> Self {
        if name.eq_ignore_ascii_case("SNOW") {
            Self::Snow
        } else if name.eq_ignore_ascii_case("TEMPERATE") {
            Self::Temperate
        } else {
            [
                ("URBAN", Self::Urban),
                ("DESERT", Self::Desert),
                ("NEWURBAN", Self::NewUrban),
                ("LUNAR", Self::Lunar),
            ]
            .into_iter()
            .find(|(candidate, _)| name.eq_ignore_ascii_case(candidate))
            .map_or(Self::Uninitialized, |(_, theater)| theater)
        }
    }

    pub(crate) const fn native_index(self) -> i32 {
        match self {
            Self::Uninitialized => -1,
            Self::Temperate => 0,
            Self::Snow => 1,
            Self::Urban => 2,
            Self::Desert => 3,
            Self::NewUrban => 4,
            Self::Lunar => 5,
        }
    }

    pub(crate) const fn letter(self) -> Option<char> {
        match self {
            Self::Uninitialized => None,
            Self::Temperate => Some('T'),
            Self::Snow => Some('A'),
            Self::Urban => Some('U'),
            Self::Desert => Some('D'),
            Self::NewUrban => Some('N'),
            Self::Lunar => Some('L'),
        }
    }

    pub(crate) fn from_map(map: &IniFile) -> Self {
        Self::from_name(&read_map_theater(map))
    }
}

pub(crate) fn read_map_theater(ini: &IniFile) -> String {
    ini.section_or_empty("Map")
        .read_name("Theater", 0x80)
        .unwrap_or("TEMPERATE")
        .to_uppercase()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum ObjectImageKind {
    Ordinary,
    Animation,
    Terrain,
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(crate) enum AnimImagePhase {
    ReadIni,
    Theater,
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub struct ObjectImageLoad {
    pub image: String,
    pub theater: bool,
    pub new_theater: bool,

    pub(crate) generic_retry: bool,
}

impl ObjectImageLoad {

    pub fn shp_names(&self, theater_ext: &str, theater_name: &str) -> Vec<String> {
        let upper_image = self.image.to_ascii_uppercase();
        let extension = if self.theater {
            theater_ext.to_ascii_uppercase()
        } else {
            "SHP".to_string()
        };
        let primary = format!("{upper_image}.{extension}");
        let [substituted, generic_retry] =
            crate::rules::art_data::theater_shp_names(&primary, theater_name);
        let first = if !self.theater && self.new_theater {
            substituted
        } else {
            primary
        };
        if self.generic_retry {
            vec![first, generic_retry]
        } else {
            vec![first]
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq, Hash, serde::Serialize, serde::Deserialize)]
pub(crate) struct ObjectImageState {
    image: String,
    alternate_arctic_art: bool,

    alternate_theater_art: bool,
    arctic_applied: bool,
    theater: bool,
    new_theater: bool,
    voxel: bool,

    shp_loads: Vec<ObjectImageLoad>,

    anim_bounds_loads: Option<Vec<ObjectImageLoad>>,
    anim_theater_bounds_loads: Option<Vec<ObjectImageLoad>>,
    voxel_load: Option<String>,

    #[serde(default)]
    image_swap: Option<String>,
    #[serde(default)]
    pub(crate) model_slots: super::voxel_model_plan::ModelSlots,
}

impl ObjectImageState {

    pub(crate) fn new(stored_id: &str) -> Self {
        Self {
            image: stored_id.chars().take(24).collect(),
            alternate_arctic_art: false,
            alternate_theater_art: false,
            arctic_applied: false,
            theater: false,
            new_theater: false,
            voxel: false,
            shp_loads: Vec::new(),
            anim_bounds_loads: None,
            anim_theater_bounds_loads: None,
            voxel_load: None,
            image_swap: None,
            model_slots: Default::default(),
        }
    }

    pub(crate) fn read_ini<'a>(
        &mut self,
        input: &IniSection,
        fixed_art: &'a IniFile,
        kind: ObjectImageKind,
        theater: ImageTheater,
    ) -> Option<&'a IniSection> {
        self.read_input(input);

        let art = crate::rules::art_data::sim_art_section(fixed_art, &self.image);
        self.read_art(art);
        self.load_for_read(kind, theater, Some(fixed_art));
        art
    }

    pub(crate) fn read_input(&mut self, input: &IniSection) {
        self.image = input.read_string("Image", &self.image, 25);
        self.image_swap = None;
        self.alternate_arctic_art =
            input.read_bool("AlternateArcticArt", self.alternate_arctic_art);
    }

    pub(crate) fn read_ares_alternate_theater_art(&mut self, input: &IniSection) {
        self.alternate_theater_art =
            input.read_ares_bool("AlternateTheaterArt", self.alternate_theater_art);
    }

    pub(crate) fn read_art(&mut self, art: Option<&IniSection>) {
        if let Some(art) = art {
            (self.theater, self.new_theater) = crate::rules::object_type::read_object_theater_flags(
                art,
                (self.theater, self.new_theater),
            );
            self.voxel = art.read_bool("Voxel", self.voxel);
        }
    }

    pub(crate) fn apply_phobos_art_image_swap(&mut self, fixed_art: &IniFile) {
        let Some(section) = crate::rules::art_data::sim_art_section(fixed_art, &self.image) else {
            return;
        };
        if let Some(image) = section.read_name("Image", 0x40) {

            self.image_swap = Some(image.chars().take(24).collect());
        }
    }

    pub(crate) fn visual_image(&self) -> &str {
        self.image_swap.as_deref().unwrap_or(&self.image)
    }

    pub(crate) fn load_for_read(
        &mut self,
        kind: ObjectImageKind,
        theater: ImageTheater,
        art: Option<&IniFile>,
    ) {
        if !self.voxel && kind != ObjectImageKind::Animation {
            self.load_unowned_shp(kind, theater, art);
        }
    }

    pub(crate) fn load_unowned_shp(
        &mut self,
        kind: ObjectImageKind,
        theater: ImageTheater,
        art: Option<&IniFile>,
    ) {
        if self.alternate_theater_art {
            if let (false, Some(letter), Some(art)) = (self.arctic_applied, theater.letter(), art) {

                let name = format!("{}{letter}", self.image);
                if crate::rules::art_data::sim_art_section(art, &name).is_some() {
                    self.image = name.chars().take(24).collect();
                    self.arctic_applied = true;
                }
            }
        } else if self.alternate_arctic_art && theater == ImageTheater::Snow {
            if !self.arctic_applied {
                self.image = self.image.chars().chain(['A']).take(24).collect();
                self.arctic_applied = true;
            }
        } else {
            self.arctic_applied = false;
        }

        self.shp_loads.clear();
        if kind != ObjectImageKind::Terrain {
            self.shp_loads.push(self.shp_request(true));
        }
    }

    pub(crate) fn load_plain_shp(&mut self) {
        self.shp_loads = vec![ObjectImageLoad {
            image: self.visual_image().to_owned(),
            theater: false,
            new_theater: false,
            generic_retry: false,
        }];
    }

    pub(crate) fn load_anim_shp(
        &mut self,
        stored_id: &str,
        theater: ImageTheater,
        phase: AnimImagePhase,
    ) {
        if self.theater {
            self.load_unowned_shp(ObjectImageKind::Animation, theater, None);
        } else {
            let mut request = self.shp_request(true);
            if request.image.is_empty() {
                request.image = stored_id.to_owned();
            }

            request.new_theater = phase == AnimImagePhase::Theater;
            self.shp_loads = vec![request];
        }
        match phase {
            AnimImagePhase::ReadIni => {
                self.anim_bounds_loads = Some(self.shp_loads.clone());
                self.anim_theater_bounds_loads = None;
            }
            AnimImagePhase::Theater => {
                self.anim_theater_bounds_loads = Some(self.shp_loads.clone())
            }
        }
    }

    pub(crate) fn load_saved_anim_theater_shp(&mut self, stored_id: &str) {
        self.shp_loads = vec![ObjectImageLoad {
            image: stored_id.to_owned(),
            theater: true,
            new_theater: false,
            generic_retry: false,
        }];
    }

    pub(crate) fn init_anim_theater(&mut self, stored_id: &str, theater: ImageTheater) {
        if self.theater {
            self.load_saved_anim_theater_shp(stored_id);
            self.shp_loads.push(ObjectImageLoad {
                image: stored_id.to_owned(),
                theater: false,
                new_theater: false,
                generic_retry: false,
            });
        } else if self.new_theater {
            self.load_anim_shp(stored_id, theater, AnimImagePhase::Theater);
        }
    }

    fn shp_request(&self, generic_retry: bool) -> ObjectImageLoad {
        ObjectImageLoad {
            image: self.visual_image().to_owned(),
            theater: self.theater,
            new_theater: self.new_theater,
            generic_retry,
        }
    }

    pub(crate) fn init_overlay_theater(&mut self) {
        if self.theater || self.new_theater {
            self.shp_loads = vec![self.shp_request(true)];
        }
    }

    pub(crate) fn append_saved_overlay_shp(&mut self) {
        let mut suffix = self.shp_request(false);
        suffix.new_theater = !suffix.theater;
        self.shp_loads.push(suffix);
    }

    pub(crate) fn load_voxel(&mut self) {
        self.voxel_load = Some(self.visual_image().to_owned());
    }

    pub(crate) fn clear_shp(&mut self) {
        self.shp_loads.clear();
    }

    pub(crate) fn replace_image(&mut self, input: &IniSection, default: &str) {
        self.image = input.read_string("Image", default, 25);
        self.image_swap = None;
    }

    pub(crate) fn read_anim_theater_flags(&mut self, own_art: &IniSection) {
        if !self.image.is_empty() {
            (self.theater, self.new_theater) = crate::rules::object_type::read_object_theater_flags(
                own_art,
                (self.theater, self.new_theater),
            );
        }
    }

    pub(crate) fn validate_saved_state(&self) -> Result<(), crate::rules::error::RulesError> {
        let valid_name = |name: &str| name.chars().count() <= 24 && !name.contains('\0');
        if !valid_name(&self.image)
            || self.shp_loads.iter().any(|load| !valid_name(&load.image))
            || self.shp_loads.len() > 2
            || self.anim_bounds_loads.as_ref().is_some_and(|loads| {
                loads.len() > 2 || loads.iter().any(|load| !valid_name(&load.image))
            })
            || self
                .anim_theater_bounds_loads
                .as_ref()
                .is_some_and(|loads| {
                    loads.len() > 2 || loads.iter().any(|load| !valid_name(&load.image))
                })
            || self
                .voxel_load
                .as_deref()
                .is_some_and(|name| !valid_name(name))
            || self
                .image_swap
                .as_deref()
                .is_some_and(|name| !valid_name(name))
        {
            return Err(crate::rules::error::RulesError::InvalidSavedState(
                "invalid retained ObjectType image name",
            ));
        }
        Ok(())
    }

    pub(crate) fn image(&self) -> &str {
        &self.image
    }
    pub(crate) fn theater(&self) -> bool {
        self.theater
    }
    pub(crate) fn new_theater(&self) -> bool {
        self.new_theater
    }
    pub(crate) fn voxel(&self) -> bool {
        self.voxel
    }
    pub(crate) fn shp_loads(&self) -> &[ObjectImageLoad] {
        &self.shp_loads
    }
    pub(crate) fn anim_bounds_loads(&self) -> Option<&[ObjectImageLoad]> {
        self.anim_bounds_loads.as_deref()
    }
    pub(crate) fn anim_theater_bounds_loads(&self) -> Option<&[ObjectImageLoad]> {
        self.anim_theater_bounds_loads.as_deref()
    }
    pub(crate) fn voxel_load(&self) -> Option<&str> {
        self.voxel_load.as_deref()
    }
}

#[cfg(all(test, tests_rules_o_z))]
mod tests {
    use super::*;

    #[test]
    fn phobos_art_image_swap_renames_visual_only() {
        let art = IniFile::from_str("[SAPCX]\nImage=SAPC\nVoxel=yes\nRemapable=yes\n");
        let section = art.section("SAPCX").expect("own ART section");
        let mut image = ObjectImageState::new("SAPCX");
        image.read_art(Some(section));
        image.apply_phobos_art_image_swap(&art);
        assert_eq!(image.image(), "SAPCX");
        assert_eq!(image.visual_image(), "SAPC");
        assert!(image.voxel());
        image.load_voxel();
        assert_eq!(image.voxel_load(), Some("SAPC"));
    }
}
