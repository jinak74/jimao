use super::*;

pub struct LayoutArt<T> {
    pub pictures: Vec<(String, [Option<T>; 2])>,
}

impl<T> LayoutArt<T> {
    pub fn entries(&self) -> impl Iterator<Item = &T> {
        self.pictures
            .iter()
            .flat_map(|(_, frames)| frames.iter().flatten())
    }

    pub fn map<U>(&self, mut f: impl FnMut(&T) -> U) -> LayoutArt<U> {
        LayoutArt {
            pictures: self
                .pictures
                .iter()
                .map(|(name, frames)| {
                    (
                        name.clone(),
                        frames.each_ref().map(|entry| entry.as_ref().map(&mut f)),
                    )
                })
                .collect(),
        }
    }

    pub fn frames(&self, name: &str) -> Option<[&T; 2]> {
        let (_, [up, down]) = self
            .pictures
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))?;
        let up = up.as_ref()?;
        Some([up, down.as_ref().unwrap_or(up)])
    }
}

pub(super) fn load(
    route: SidebarSideRoute<'_>,
    palette: &Palette,
    layout: &MatchLayout,
) -> LayoutArt<RenderedChromeEntry> {

    let mut names = route
        .asset_manager
        .get_ref(crate::ui::match_layout::FILE_NAME)
        .map(crate::ui::match_layout::MatchLayoutFile::from_bytes)
        .map(|file| file.art_names())
        .unwrap_or_default();
    for name in layout.art_names() {
        if !names.iter().any(|known| known.eq_ignore_ascii_case(&name)) {
            names.push(name);
        }
    }
    let pictures = names
        .into_iter()
        .map(|name| {
            let frames = render_named(route, palette, &name);
            if frames[0].is_none() {
                log::warn!(
                    "{} Art={name}: no such picture; the button shows its label",
                    crate::ui::match_layout::FILE_NAME
                );
            }
            (name, frames)
        })
        .collect();
    LayoutArt { pictures }
}

fn render_named(
    route: SidebarSideRoute<'_>,
    palette: &Palette,
    name: &str,
) -> [Option<RenderedChromeEntry>; 2] {
    let is_pcx = name
        .rsplit_once('.')
        .is_some_and(|(_, extension)| extension.eq_ignore_ascii_case("pcx"));
    if is_pcx {
        let up = crate::render::sidebar_cameo_atlas::load_native_pcx(route.asset_manager, name)
            .map(|image| RenderedChromeEntry {
                indices: vec![0; (image.width * image.height) as usize],
                rgba: image.rgba,
                width: image.width,
                height: image.height,
            });
        return [up, None];
    }
    let decode = |asset: ShellUiAssetRef<'_>| parse_sidebar_shape(route.asset_manager, asset.bytes);
    let shp = ui_art_candidates(route.asset_manager, name)
        .find_map(decode)
        .or_else(|| route.decode(name, decode));
    std::array::from_fn(|frame| shp.as_ref().and_then(|shp| render_shp(shp, palette, frame)))
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct PictureSource {

    pub theme: SidebarTheme,

    pub ares: bool,
}

#[derive(Default)]
pub struct NamedPictures {

    source: Option<PictureSource>,

    rendered: LayoutArt<RenderedChromeEntry>,

    packed: LayoutArt<SidebarChromeEntry>,
    texture: Option<BatchTexture>,
}

impl<T> Default for LayoutArt<T> {
    fn default() -> Self {
        Self {
            pictures: Vec::new(),
        }
    }
}

impl NamedPictures {

    pub fn art(&self) -> &LayoutArt<SidebarChromeEntry> {
        &self.packed
    }

    pub fn texture(&self) -> Option<&BatchTexture> {
        self.texture.as_ref()
    }

    pub fn ask(
        &mut self,
        gpu: &GpuContext,
        batch: &BatchRenderer,
        asset_manager: &AssetManager,
        source: PictureSource,
        names: impl IntoIterator<Item = String>,
    ) {
        let found = self.render(asset_manager, source, names);
        if !found {
            return;
        }
        let (rgba, [width, height], packed) = pack(&self.rendered);
        self.packed = packed;
        self.texture = Some(batch.create_texture(gpu, &rgba, width, height));
    }

    fn render(
        &mut self,
        asset_manager: &AssetManager,
        source: PictureSource,
        names: impl IntoIterator<Item = String>,
    ) -> bool {
        let mut names: Vec<String> = names.into_iter().collect();
        let redraw = self.source.is_some_and(|known| known != source);
        if redraw {
            let known = std::mem::take(&mut self.rendered.pictures);
            names.splice(0..0, known.into_iter().map(|(name, _)| name));
        }
        self.source = Some(source);
        names.retain(|name| !name.is_empty());
        let fresh: Vec<String> = names
            .into_iter()
            .filter(|name| self.rendered.frames_named(name).is_none())
            .fold(Vec::new(), |mut fresh, name| {
                if !fresh
                    .iter()
                    .any(|seen: &String| seen.eq_ignore_ascii_case(&name))
                {
                    fresh.push(name);
                }
                fresh
            });
        if fresh.is_empty() {
            return redraw;
        }
        let route = if source.ares {
            SidebarSideRoute::for_registered_group(asset_manager)
        } else {
            SidebarSideRoute::for_theme(asset_manager, source.theme)
        };
        let palette = route.decode(SIDEBAR_PALETTE, |asset| {
            decode_sidebar_palette(asset.bytes).ok()
        });
        let mut found = redraw;
        for name in fresh {
            let frames = match palette.as_ref() {
                Some(palette) => render_named(route, palette, &name),
                None => [None, None],
            };
            if frames[0].is_some() {
                found = true;
            } else {
                log::warn!("Art={name}: no such picture; the node shows none");
            }
            self.rendered.pictures.push((name, frames));
        }
        found
    }
}

impl<T> LayoutArt<T> {

    fn frames_named(&self, name: &str) -> Option<&[Option<T>; 2]> {
        self.pictures
            .iter()
            .find(|(known, _)| known.eq_ignore_ascii_case(name))
            .map(|(_, frames)| frames)
    }
}

fn pack(
    rendered: &LayoutArt<RenderedChromeEntry>,
) -> (Vec<u8>, [u32; 2], LayoutArt<SidebarChromeEntry>) {
    let width = rendered
        .entries()
        .map(|e| e.width)
        .max()
        .unwrap_or(1)
        .max(1);
    let height = rendered
        .entries()
        .map(|e| e.height + CHROME_PADDING)
        .sum::<u32>()
        .max(1);
    let mut rgba = vec![0u8; (width * height * 4) as usize];
    let mut y = 0u32;
    let packed = rendered.map(|entry| {
        let uv = blit_entry(&mut rgba, width, height, y, entry);
        y += entry.height + CHROME_PADDING;
        uv
    });
    (rgba, [width, height], packed)
}

#[cfg(all(test, tests_render_s_z))]
mod tests {
    use super::*;

    #[test]
    fn a_picture_is_found_by_name_and_one_frame_serves_both_states() {
        let art = LayoutArt {
            pictures: vec![
                ("One.shp".to_owned(), [Some(1), None]),
                ("Two.SHP".to_owned(), [Some(2), Some(3)]),
                ("gone.shp".to_owned(), [None, None]),
            ],
        };
        assert_eq!(art.frames("one.SHP"), Some([&1, &1]));
        assert_eq!(art.frames("two.shp"), Some([&2, &3]));

        assert_eq!(art.frames("gone.shp"), None);
        assert_eq!(art.frames("other.shp"), None);
        assert_eq!(art.entries().count(), 3);
    }

    fn entry(width: u32, height: u32, value: u8) -> RenderedChromeEntry {
        RenderedChromeEntry {
            rgba: vec![value; (width * height * 4) as usize],
            indices: vec![value; (width * height) as usize],
            width,
            height,
        }
    }

    #[test]
    fn named_pictures_pack_one_under_another() {
        let rendered = LayoutArt {
            pictures: vec![
                (
                    "a.shp".to_owned(),
                    [Some(entry(4, 2, 1)), Some(entry(4, 2, 2))],
                ),
                ("gone.shp".to_owned(), [None, None]),
                ("b.pcx".to_owned(), [Some(entry(2, 3, 3)), None]),
            ],
        };
        let (rgba, [width, height], packed) = pack(&rendered);
        assert_eq!([width, height], [4, 2 + 2 + 2 + 2 + 3 + 2]);
        assert_eq!(rgba.len(), (width * height * 4) as usize);
        let [up, down] = packed.frames("A.SHP").unwrap();
        assert_eq!(up.pixel_size, [4.0, 2.0]);
        assert_eq!(up.uv_origin, [0.0, 0.0]);
        assert_eq!(down.uv_origin, [0.0, 4.0 / height as f32]);
        let [one, same] = packed.frames("b.pcx").unwrap();
        assert_eq!(one.pixel_size, [2.0, 3.0]);
        assert_eq!(one.uv_origin, same.uv_origin);
        assert!(packed.frames("gone.shp").is_none());

        assert_eq!(rgba[(8 * width * 4) as usize], 3);
    }

    #[test]
    fn a_name_is_looked_for_once_per_source() {
        let install =
            crate::assets::asset_manager::test_support::audio_test_install("named-pictures");
        let assets = AssetManager::new(
            install.path(),
            crate::assets::asset_manager::MediaArchiveMode::STOCK_DIGITAL,
        )
        .unwrap();
        let mut pictures = NamedPictures::default();
        let allied = PictureSource {
            theme: SidebarTheme::Allied,
            ares: false,
        };

        assert!(!pictures.render(&assets, allied, ["x.shp".to_owned(), String::new()]));
        assert!(!pictures.render(&assets, allied, ["X.SHP".to_owned(), "y.pcx".to_owned()]));
        let names: Vec<_> = pictures
            .rendered
            .pictures
            .iter()
            .map(|(name, _)| name.as_str())
            .collect();
        assert_eq!(names, ["x.shp", "y.pcx"]);
        assert!(!pictures.render(&assets, allied, std::iter::empty()));
        let soviet = PictureSource {
            theme: SidebarTheme::Soviet,
            ares: false,
        };
        assert!(pictures.render(&assets, soviet, std::iter::empty()));
        assert_eq!(pictures.rendered.pictures.len(), 2);
    }
}
