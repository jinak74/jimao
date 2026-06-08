use super::{
    Palette, RenderedChromeEntry, SidebarChromeAssetIdentity, SidebarSideRoute, SidebarThemeRoute,
};

pub(super) fn load_backgrounds(
    route: SidebarThemeRoute<'_>,
    names: (&str, &str, &str),
    palette_name: &str,
) -> Option<(
    [Option<RenderedChromeEntry>; 3],
    [SidebarChromeAssetIdentity; 3],
    SidebarChromeAssetIdentity,
)> {
    let (palette, source_archive) = route.palette(palette_name)?;
    let names = [names.0, names.1, names.2];
    let art = names.map(|name| route.render(name, &palette, 0));
    let identities = std::array::from_fn(|index| SidebarChromeAssetIdentity {
        logical_name: names[index].to_owned(),
        source_archive: art[index].as_ref().map(|(_, source)| (*source).to_owned()),
    });
    Some((
        art.map(|entry| entry.map(|(rendered, _)| rendered)),
        identities,
        SidebarChromeAssetIdentity {
            logical_name: palette_name.to_string(),
            source_archive: Some(source_archive.to_owned()),
        },
    ))
}

pub struct InGameShellArt<T> {

    pub panel_tile: Option<T>,

    pub buttons: [Option<T>; 3],
}

impl<T> InGameShellArt<T> {
    pub fn entries(&self) -> impl Iterator<Item = &T> {
        self.panel_tile.iter().chain(self.buttons.iter().flatten())
    }

    pub fn map<U>(&self, mut f: impl FnMut(&T) -> U) -> InGameShellArt<U> {
        InGameShellArt {
            panel_tile: self.panel_tile.as_ref().map(&mut f),
            buttons: self
                .buttons
                .each_ref()
                .map(|entry| entry.as_ref().map(&mut f)),
        }
    }
}

pub(super) fn load(
    route: SidebarSideRoute<'_>,
    palette: &Palette,
) -> InGameShellArt<RenderedChromeEntry> {
    InGameShellArt {
        panel_tile: route.render("SIDE2B.SHP", palette, 0),
        buttons: std::array::from_fn(|frame| route.render("SIDEBTTN.SHP", palette, frame)),
    }
}
