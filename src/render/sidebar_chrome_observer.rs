use super::*;

const FLAG_NAMES: [Option<&str>; 13] = [
    Some("OBSI.SHP"),
    Some("RANI.SHP"),
    None,
    Some("USAI.SHP"),
    Some("JAPI.SHP"),
    Some("FRAI.SHP"),
    Some("GERI.SHP"),
    Some("GBRI.SHP"),
    Some("DJBI.SHP"),
    Some("ARBI.SHP"),
    Some("LATI.SHP"),
    Some("RUSI.SHP"),
    Some("YRII.SHP"),
];

const YURI_FLAG: i32 = 9;

pub struct ObserverArt<T> {

    pub backgrounds: [Option<T>; 3],

    pub flags: [Option<T>; 13],
}

impl<T> ObserverArt<T> {
    pub fn entries(&self) -> impl Iterator<Item = &T> {
        self.backgrounds.iter().chain(&self.flags).flatten()
    }

    pub fn map<U>(&self, mut f: impl FnMut(&T) -> U) -> ObserverArt<U> {
        ObserverArt {
            backgrounds: self.backgrounds.each_ref().map(|e| e.as_ref().map(&mut f)),
            flags: self.flags.each_ref().map(|e| e.as_ref().map(&mut f)),
        }
    }

    pub fn background(&self, side: i32) -> Option<&T> {
        self.backgrounds.get(usize::try_from(side).ok()?)?.as_ref()
    }

    pub fn flag(&self, country: i32) -> Option<&T> {
        self.flags
            .get(usize::try_from(country.checked_add(3)?).ok()?)?
            .as_ref()
    }
}

pub(super) fn load(route: SidebarThemeRoute<'_>) -> ObserverArt<RenderedChromeEntry> {
    let palette = |name: &str| route.palette(name).map(|(palette, _)| palette);
    let (observer, yuri) = (palette("OBSERVER.PAL"), palette("YRII.PAL"));
    let picture = |name: &str, palette: Option<&Palette>| {
        let palette = palette?;
        ui_art_candidates(route.assets, name).find_map(|asset| {
            let shp = parse_sidebar_shape(route.assets, asset.bytes)?;
            render_shp(&shp, palette, 0)
        })
    };
    ObserverArt {
        backgrounds: ["OBSALLI.SHP", "OBSSOVI.SHP", "OBSYURI.SHP"]
            .map(|name| picture(name, observer.as_ref())),
        flags: std::array::from_fn(|slot| {
            let palette = if slot as i32 - 3 == YURI_FLAG {
                yuri.as_ref()
            } else {
                observer.as_ref()
            };
            FLAG_NAMES[slot].and_then(|name| picture(name, palette))
        }),
    }
}
