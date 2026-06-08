pub(crate) fn source(body: &str) -> String {
    super::palette_light::shader_source(&format!(
        "{}\n{}\n{}",
        include_str!("native_z.wgsl"),
        include_str!("native_packed.wgsl"),
        body
    ))
}

pub(crate) const A_SOURCE: &str = include_str!("tactical_a_source.wgsl");

pub(crate) fn world_source(body: &str) -> String {
    source(&format!(
        "{A_SOURCE}\n{}\n{}",
        include_str!("tactical_a.wgsl"),
        body
    ))
}

pub(crate) const PICTURE_HOUSE: &str = include_str!("picture_house.wgsl");

pub(crate) const SPRITE_SOURCE: &str = concat!(
    include_str!("picture_house.wgsl"),
    "\n",
    include_str!("sprite_source.wgsl")
);

pub(crate) fn sprite_source(body: &str) -> String {
    world_source(&format!("{SPRITE_SOURCE}\n{body}"))
}
