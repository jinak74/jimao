use std::path::PathBuf;

use anyhow::Context;

const USAGE: &str =
    "usage: subtitle-preview --subtitles <UTF-16LE file> --movie <name> [--out <PNG path>]";

fn main() -> anyhow::Result<()> {
    let mut subtitles = None;
    let mut movie = None;
    let mut out = PathBuf::from("target/subtitle-preview.png");
    let mut args = std::env::args_os().skip(1);
    while let Some(arg) = args.next() {
        match arg.to_string_lossy().as_ref() {
            "--subtitles" => {
                let path = args.next().context("--subtitles needs a file path")?;
                subtitles = Some(PathBuf::from(path));
            }
            "--movie" => {
                movie = Some(
                    args.next()
                        .and_then(|name| name.into_string().ok())
                        .filter(|name| !name.trim().is_empty())
                        .context("--movie needs a clip name")?,
                );
            }
            "--out" => {
                out = PathBuf::from(args.next().context("--out needs a path")?);
            }
            "-h" | "--help" => {
                println!("{USAGE}");
                return Ok(());
            }
            other => anyhow::bail!("unknown argument {other}\n{USAGE}"),
        }
    }
    let (Some(subtitles), Some(movie)) = (subtitles, movie) else {
        anyhow::bail!("{USAGE}");
    };
    jimao::subtitle_preview::run(&subtitles, &movie, &out)
}
