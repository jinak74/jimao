use std::ffi::{OsStr, OsString};
use std::path::{Path, PathBuf};

use anyhow::{Context, Result, bail, ensure};

pub(crate) mod canvas;
mod pictures;
mod placement;
pub(crate) mod session;

pub(crate) use pictures::drawing_map;
#[cfg(not(target_os = "android"))]
pub(crate) use pictures::poll;
#[cfg(target_os = "android")]
pub(crate) use pictures::poll_helper;
pub(crate) use pictures::{MapPictures, picture_for_map, stop_for_exit};

const FLAG: &str = "--map-picture";

pub(crate) const HELPER_REQUEST: &str = "tmp/mappic-request";

const HELPER_LOCK: &str = "tmp/mappic.lock";

const LIFETIME: std::time::Duration = std::time::Duration::from_secs(150);

const GENERATION_LEN: usize = 16;

const PICTURE_VERSION: u32 = 1;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct MapPictureRequest {

    map: String,

    sha256: String,

    output: PathBuf,
    area: PictureArea,

    max_size: (u32, u32),

    markers: Option<PathBuf>,

    pub(crate) prepared_mod: Option<PathBuf>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum PictureArea {

    Preview,

    View,
}

impl MapPictureRequest {

    fn for_menus(map: String, sha256: String, output: PathBuf) -> Self {
        Self {
            map,
            sha256,
            output,
            area: PictureArea::Preview,
            max_size: canvas::MAX_PICTURE,
            markers: None,
            prepared_mod: None,
        }
    }
}

impl MapPictureRequest {

    pub fn map(&self) -> &str {
        &self.map
    }

    pub(crate) fn take_mod_switch(
        &mut self,
        switch: Option<crate::app::mods::ModSwitch>,
    ) -> Result<Option<crate::app::mods::ModSwitch>> {
        use crate::app::mods::ModSwitch;
        let Some(prepared) = self.prepared_mod.take() else {
            return Ok(switch);
        };
        let Some(ModSwitch::Use(folder)) = switch else {
            bail!("--prepared-mod needs a selected mod");
        };
        Ok(Some(ModSwitch::Picture { folder, prepared }))
    }
}

#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "only Android has the map-picture helper")
)]
pub(crate) fn start_helper(request: &MapPictureRequest, mod_args: &[OsString]) -> Result<()> {
    let path = Path::new(HELPER_REQUEST);
    if let Some(parent) = path.parent() {
        std::fs::create_dir_all(parent).with_context(|| format!("create {}", parent.display()))?;
    }
    let ra2 = crate::util::ra2_launch::enabled();
    write_request_file(path, &request.run_args(mod_args, ra2))?;
    ensure!(
        crate::util::mappic::start(),
        "the map-picture helper could not be started"
    );
    Ok(())
}

fn write_request_file(path: &Path, args: &[OsString]) -> Result<()> {
    let mut text = String::new();
    for arg in args {
        let arg = arg
            .to_str()
            .context("a map-picture argument is not valid UTF-8")?;
        ensure!(
            !arg.contains(['\n', '\r']),
            "a map-picture argument holds a line break"
        );
        text.push_str(arg);
        text.push('\n');
    }
    std::fs::write(path, text).with_context(|| format!("write {}", path.display()))
}

pub(crate) fn take_request_file(path: &Path) -> Result<Vec<OsString>> {
    let text = std::fs::read_to_string(path).with_context(|| format!("read {}", path.display()))?;
    if let Err(error) = std::fs::remove_file(path) {

        log::warn!(
            "The map-picture helper cannot take {}: {error}",
            path.display()
        );
    }
    Ok(text.lines().map(OsString::from).collect())
}

pub(crate) fn hold_helper_lock() {
    match open_helper_lock().and_then(|file| file.lock().map(|()| file)) {

        Ok(file) => std::mem::forget(file),
        Err(error) => log::warn!("The map-picture helper cannot hold {HELPER_LOCK}: {error}"),
    }
}

#[cfg_attr(
    not(target_os = "android"),
    expect(dead_code, reason = "only Android has the map-picture helper")
)]
pub(crate) fn helper_done_with_request() -> bool {
    !Path::new(HELPER_REQUEST).exists() && helper_ended()
}

pub(crate) fn helper_ended() -> bool {
    match open_helper_lock() {
        Ok(file) => !matches!(file.try_lock(), Err(std::fs::TryLockError::WouldBlock)),

        Err(_) => true,
    }
}

fn open_helper_lock() -> std::io::Result<std::fs::File> {
    std::fs::OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(HELPER_LOCK)
}

pub fn is_invocation<I>(args: I) -> bool
where
    I: IntoIterator<Item = OsString>,
{
    args.into_iter().next().is_some_and(|arg| arg == FLAG)
}

pub fn watch_lifetime() {
    std::thread::spawn(|| {
        std::thread::sleep(LIFETIME);
        log::error!("The map picture run ran for {LIFETIME:?}; ending it");
        log::logger().flush();
        std::process::exit(3);
    });
}

pub(crate) fn parse_args(args: Vec<OsString>) -> Result<MapPictureRequest> {
    let mut args = args.into_iter();
    ensure!(
        args.next().as_deref() == Some(OsStr::new(FLAG)),
        "a map-picture run starts with {FLAG}"
    );
    let map = args
        .next()
        .context("missing map after --map-picture")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("the map name is not valid UTF-8"))?;
    let (mut sha256, mut output, mut area, mut max_size, mut markers, mut prepared_mod) =
        (None, None, None, None, None, None);
    while let Some(flag) = args.next() {

        if flag.eq_ignore_ascii_case("-ra2") {
            continue;
        }
        let value = args
            .next()
            .with_context(|| format!("missing value after {}", flag.to_string_lossy()))?;
        let slot = match flag.to_str() {
            Some("--sha256") => &mut sha256,
            Some("--output") => &mut output,
            Some("--area") => &mut area,
            Some("--max-size") => &mut max_size,
            Some("--markers") => &mut markers,
            Some("--prepared-mod") => &mut prepared_mod,
            _ => bail!("unknown map-picture option {}", flag.to_string_lossy()),
        };
        ensure!(
            slot.replace(value).is_none(),
            "duplicate map-picture option {}",
            flag.to_string_lossy()
        );
    }
    let sha256 = sha256
        .context("missing --sha256")?
        .into_string()
        .map_err(|_| anyhow::anyhow!("--sha256 is not valid UTF-8"))?;
    ensure!(
        crate::map::source::valid_source_sha256(&sha256),
        "--sha256 is not a SHA-256"
    );
    let area = match area.as_ref().map(|area| area.to_str()) {
        None | Some(Some("preview")) => PictureArea::Preview,
        Some(Some("view")) => PictureArea::View,
        Some(_) => bail!("--area is preview or view"),
    };

    ensure!(
        markers.is_none() || area == PictureArea::View,
        "--markers needs --area view"
    );
    let max_size = match max_size {
        None => canvas::MAX_PICTURE,
        Some(size) => size
            .to_str()
            .and_then(|size| size.split_once('x'))
            .and_then(|(width, height)| Some((width.parse().ok()?, height.parse().ok()?)))
            .filter(|&(width, height): &(u32, u32)| width > 0 && height > 0)
            .context("--max-size is <width>x<height>")?,
    };
    Ok(MapPictureRequest {
        map,
        sha256,
        output: output.context("missing --output")?.into(),
        area,
        max_size,
        markers: markers.map(PathBuf::from),
        prepared_mod: prepared_mod.map(PathBuf::from),
    })
}

impl MapPictureRequest {
    fn args(&self) -> Vec<OsString> {
        let mut args: Vec<OsString> = vec![
            FLAG.into(),
            self.map.clone().into(),
            "--sha256".into(),
            self.sha256.clone().into(),
            "--output".into(),
            self.output.clone().into(),
        ];
        if self.area == PictureArea::View {
            args.extend(["--area".into(), "view".into()]);
        }
        if self.max_size != canvas::MAX_PICTURE {
            let (width, height) = self.max_size;
            args.extend(["--max-size".into(), format!("{width}x{height}").into()]);
        }
        if let Some(markers) = &self.markers {
            args.extend(["--markers".into(), markers.clone().into()]);
        }
        if let Some(prepared) = &self.prepared_mod {
            args.extend(["--prepared-mod".into(), prepared.clone().into()]);
        }
        args
    }

    pub(crate) fn run_args(&self, mod_args: &[OsString], ra2: bool) -> Vec<OsString> {
        let mut args = self.args();
        args.extend_from_slice(mod_args);
        if ra2 {
            args.push("-ra2".into());
        }
        args
    }
}

fn picture_path(folder: &Path, sha256: &str) -> PathBuf {
    folder.join(format!("{sha256}.png"))
}

fn generation_folder(pictures: &Path, ra2_dir: &Path, mod_dir: Option<&Path>) -> PathBuf {
    let mut key = format!("{PICTURE_VERSION}\0{}", ra2_dir.to_string_lossy());
    if let Some(mod_dir) = mod_dir {
        key.push('\0');
        key.push_str(&mod_dir.to_string_lossy());
    }
    if crate::util::ra2_launch::enabled() {
        key.push_str("\0ra2");
    }
    let name = crate::util::sha256::sha256_hex(key.as_bytes())[..GENERATION_LEN].to_owned();
    for entry in std::fs::read_dir(pictures).into_iter().flatten().flatten() {
        let other = entry.file_name().to_str().is_some_and(|other| {
            other != name
                && other.len() == GENERATION_LEN
                && other.bytes().all(|byte| byte.is_ascii_hexdigit())
        });
        if other
            && entry.file_type().is_ok_and(|kind| kind.is_dir())
            && let Err(error) = std::fs::remove_dir_all(entry.path())
        {
            log::debug!("Could not remove {}: {error}", entry.path().display());
        }
    }
    pictures.join(name)
}

fn write_png(path: &Path, width: u32, height: u32, rgb: &[u8]) -> Result<()> {
    use image::ImageEncoder;
    let mut png = Vec::new();
    image::codecs::png::PngEncoder::new(&mut png).write_image(
        rgb,
        width,
        height,
        image::ExtendedColorType::Rgb8,
    )?;
    if let Some(folder) = path.parent() {
        std::fs::create_dir_all(folder).with_context(|| format!("create {}", folder.display()))?;
    }
    let part = path.with_extension(format!("png.{}.part", std::process::id()));
    std::fs::write(&part, &png).with_context(|| format!("write {}", part.display()))?;
    if let Err(error) = std::fs::rename(&part, path) {
        let _ = std::fs::remove_file(&part);
        return Err(error).with_context(|| format!("keep {}", path.display()));
    }
    Ok(())
}

fn read_png(path: &Path) -> Option<crate::map::preview::DecodedPreview> {
    let bytes = std::fs::read(path).ok()?;
    let image = image::load_from_memory_with_format(&bytes, image::ImageFormat::Png)
        .inspect_err(|error| log::warn!("Unreadable map picture {}: {error}", path.display()))
        .ok()?
        .into_rgba8();
    Some(crate::map::preview::DecodedPreview {
        width: image.width(),
        height: image.height(),
        rgba: image.into_raw(),
    })
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;

    #[test]
    fn run_arguments_round_trip_and_refuse_a_bad_digest() {
        let menus = MapPictureRequest::for_menus(
            "8_Normandy_2054.yrm".into(),
            "a".repeat(64),
            PathBuf::from("MapPreviews").join("x.png"),
        );
        let args = menus.args();
        assert_eq!(args.len(), 6, "the menus ask for nothing more");
        assert!(is_invocation(args.clone()));
        assert_eq!(parse_args(args.clone()).unwrap(), menus);

        let mut ra2 = args.clone();
        ra2.push("-ra2".into());
        assert_eq!(parse_args(ra2).unwrap(), menus);
        let tool = MapPictureRequest {
            area: PictureArea::View,
            max_size: (1200, 1200),
            markers: Some(PathBuf::from("markers.json")),
            prepared_mod: Some(PathBuf::from("prepared files")),
            ..menus
        };
        assert_eq!(parse_args(tool.args()).unwrap(), tool);
        let preview_markers = MapPictureRequest {
            area: PictureArea::Preview,
            ..tool
        };
        assert!(parse_args(preview_markers.args()).is_err());

        let mut bad = args;
        bad[3] = "not-a-digest".into();
        assert!(parse_args(bad).is_err());
    }

    #[test]
    fn a_helper_request_keeps_the_menus_mod_and_edition() {
        use crate::app::mods::ModSwitch;
        let folder =
            std::env::temp_dir().join(format!("jimao-mappic-request-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("mappic-request");
        let menus = MapPictureRequest::for_menus(
            "8_Normandy_2054.yrm".into(),
            "a".repeat(64),
            PathBuf::from("MapPreviews").join("x.png"),
        );
        let prepared = PathBuf::from("files/Mods/prepared");
        let asked = MapPictureRequest {
            prepared_mod: Some(prepared.clone()),
            ..menus.clone()
        };
        let args = asked.run_args(&["--mod".into(), "Big Mod".into()], true);
        write_request_file(&path, &args).unwrap();

        let read = take_request_file(&path).unwrap();
        assert!(read.iter().any(|arg| arg == "-ra2"), "RA2 Mode was lost");
        let (switch, rest) = crate::app::mods::take_switch(read).unwrap();
        let mut request = parse_args(rest).unwrap();
        assert_eq!(
            request.take_mod_switch(switch).unwrap(),
            Some(ModSwitch::Picture {
                folder: "Big Mod".into(),
                prepared,
            })
        );
        assert_eq!(request, menus);
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn the_helper_takes_its_request() {
        let folder =
            std::env::temp_dir().join(format!("jimao-mappic-take-{}", std::process::id()));
        std::fs::create_dir_all(&folder).unwrap();
        let path = folder.join("mappic-request");
        let args = vec![OsString::from(FLAG), OsString::from("a.map")];
        write_request_file(&path, &args).unwrap();

        assert_eq!(take_request_file(&path).unwrap(), args);
        assert!(
            !path.exists(),
            "the request stayed for the menus to wait on"
        );
        std::fs::remove_dir_all(&folder).unwrap();
    }

    #[test]
    fn each_picture_version_and_game_folder_keeps_its_own_pictures() {
        let pictures =
            std::env::temp_dir().join(format!("jimao-map-pictures-{}", std::process::id()));
        let older = pictures.join("0123456789abcdef");
        let not_ours = pictures.join("Notes");
        std::fs::create_dir_all(&older).unwrap();
        std::fs::create_dir_all(&not_ours).unwrap();
        let folder = generation_folder(&pictures, Path::new("/games/yr"), None);

        assert_eq!(folder, pictures.join("15dae2fa124079a9"));
        assert_ne!(
            folder,
            generation_folder(&pictures, Path::new("/games/modded"), None)
        );

        assert_ne!(
            folder,
            generation_folder(
                &pictures,
                Path::new("/games/yr"),
                Some(Path::new("/mods/a"))
            )
        );
        assert!(!older.exists(), "another version's pictures stayed");
        assert!(not_ours.exists());
        std::fs::remove_dir_all(&pictures).unwrap();
    }
}
