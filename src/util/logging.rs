use crate::util::time::{SystemTime, UNIX_EPOCH};
use std::backtrace::Backtrace;
use std::fs::{self, File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, OnceLock};

use log::{LevelFilter, Log, Metadata, Record};

static EXCEPTION_DUMP_ACTIVE: AtomicBool = AtomicBool::new(false);

static LOG_FILE: OnceLock<PathBuf> = OnceLock::new();

#[cfg(feature = "telemetry")]
#[path = "logging_telemetry.rs"]
mod telemetry;
#[cfg(feature = "telemetry")]
pub use telemetry::{enable_telemetry_capture, ring};

pub fn init_file_logger(name: &str) -> io::Result<PathBuf> {

    let mut log_dir = match crate::util::platform_dir::get() {
        Some(dir) => dir.to_path_buf(),
        None => std::env::current_dir()?,
    };
    log_dir.push("logs");
    fs::create_dir_all(&log_dir)?;

    let log_path = log_dir.join(format!("{name}.log"));
    if let Err(error) = archive_live_log(&log_path, name, SystemTime::now()) {
        eprintln!("Could not archive the previous log: {error}");
    }
    prune_old_logs(&log_dir, name, KEPT_LOG_RUNS);

    let file = RollingFile::open(log_path.clone(), name.to_owned(), LOG_ROLL_OVER_BYTES)?;

    install("info,wgpu_hal=error", Destination::File(Mutex::new(file)))
        .map_err(|error| io::Error::other(error.to_string()))?;

    let _ = LOG_FILE.set(log_path.clone());
    Ok(log_path)
}

const LOG_ROLL_OVER_BYTES: u64 = 10 * 1024 * 1024;

const KEPT_LOG_RUNS: usize = 20;

fn archive_live_log(path: &Path, name: &str, now: SystemTime) -> io::Result<Option<PathBuf>> {
    match fs::metadata(path) {
        Ok(meta) if meta.len() > 0 => {}
        Ok(_) => return Ok(None),
        Err(error) if error.kind() == io::ErrorKind::NotFound => return Ok(None),
        Err(error) => return Err(error),
    }
    let stamp: String = utc_timestamp(now)
        .chars()
        .filter(|character| *character != '-' && *character != ':')
        .collect();
    for attempt in 0..1000 {
        let file = if attempt == 0 {
            format!("{name}-{stamp}.log")
        } else {
            format!("{name}-{stamp}-{attempt}.log")
        };
        let archived = path.with_file_name(file);
        if archived.exists() {
            continue;
        }
        fs::rename(path, &archived)?;
        return crate::util::gzip::gzip_file(&archived);
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "no free log archive name",
    ))
}

fn is_log_archive(file: &str, name: &str) -> bool {
    let prefix = format!("{name}-");
    if !file.starts_with(&prefix) {
        return false;
    }
    file.strip_suffix(".gz").unwrap_or(file).ends_with(".log")
}

fn prune_old_logs(dir: &Path, name: &str, keep: usize) {
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    let mut runs: Vec<_> = entries
        .flatten()
        .map(|entry| entry.path())
        .filter(|path| {
            path.file_name()
                .and_then(|file| file.to_str())
                .is_some_and(|file| is_log_archive(file, name))
        })
        .collect();
    if runs.len() <= keep {
        return;
    }
    runs.sort_by_key(|path| path.file_name().map(|name| name.to_owned()));
    for path in &runs[..runs.len() - keep] {
        if let Err(error) = fs::remove_file(path) {
            eprintln!("Could not remove old log {}: {error}", path.display());
        }
    }
}

struct RollingFile {

    file: Option<File>,
    path: PathBuf,
    name: String,
    len: u64,
    limit: u64,

    clock: fn() -> SystemTime,
}

impl RollingFile {
    fn open(path: PathBuf, name: String, limit: u64) -> io::Result<Self> {
        Self::open_with_clock(path, name, limit, SystemTime::now)
    }

    fn open_with_clock(
        path: PathBuf,
        name: String,
        limit: u64,
        clock: fn() -> SystemTime,
    ) -> io::Result<Self> {
        let file = OpenOptions::new().create(true).append(true).open(&path)?;
        let len = file.metadata().map_or(0, |meta| meta.len());
        Ok(Self {
            file: Some(file),
            path,
            name,
            len,
            limit,
            clock,
        })
    }

    fn write_line(&mut self, line: &[u8]) -> io::Result<()> {
        if let Some(file) = self.file.as_mut() {
            file.write_all(line)?;
            self.len += line.len() as u64;
            if self.len <= self.limit {
                return Ok(());
            }
            let _ = file.flush();
        }

        self.file = None;
        if let Err(error) = archive_live_log(&self.path, &self.name, (self.clock)()) {
            eprintln!("Could not slice the live log: {error}");
        }

        self.file = OpenOptions::new()
            .create(true)
            .append(true)
            .open(&self.path)
            .ok();
        self.len = 0;
        Ok(())
    }
}

pub fn log_file() -> Option<&'static Path> {
    LOG_FILE.get().map(PathBuf::as_path)
}

pub fn init_stderr_logger(default_filter: &str) -> Result<(), log::SetLoggerError> {
    install(default_filter, Destination::Stderr)
}

fn install(default_filter: &str, destination: Destination) -> Result<(), log::SetLoggerError> {
    let spec = std::env::var("RUST_LOG").unwrap_or_else(|_| default_filter.to_owned());
    let filter = Filter::parse(&spec);
    let max_level = filter.max_level();
    log::set_logger(Box::leak(Box::new(Logger {
        filter,
        destination,
    })))?;
    log::set_max_level(max_level);
    Ok(())
}

enum Destination {
    Stderr,

    File(Mutex<RollingFile>),
}

struct Logger {
    filter: Filter,
    destination: Destination,
}

impl Log for Logger {
    fn enabled(&self, metadata: &Metadata<'_>) -> bool {
        metadata.level() <= self.filter.level_for(metadata.target())
    }

    fn log(&self, record: &Record<'_>) {
        if !self.enabled(record.metadata()) {
            return;
        }
        let message = record.args().to_string();
        if let Some(text) = &self.filter.message_contains
            && !message.contains(text.as_str())
        {
            return;
        }
        #[cfg(feature = "telemetry")]
        telemetry::record(record.level(), record.target(), &message);
        let line = format!(
            "[{} {:<5} {}] {message}\n",
            utc_timestamp(SystemTime::now()),
            record.level(),
            record.target()
        );

        let _ = match &self.destination {
            Destination::Stderr => io::stderr().lock().write_all(line.as_bytes()),
            Destination::File(file) => match file.lock() {
                Ok(mut file) => file.write_line(line.as_bytes()),
                Err(_) => Ok(()),
            },
        };
    }

    fn flush(&self) {
        let _ = match &self.destination {
            Destination::Stderr => io::stderr().flush(),
            Destination::File(file) => file.lock().map_or(Ok(()), |mut rolling| {
                rolling.file.as_mut().map_or(Ok(()), |file| file.flush())
            }),
        };
    }
}

struct Filter {

    directives: Vec<(Option<String>, LevelFilter)>,
    message_contains: Option<String>,
}

impl Filter {
    fn parse(spec: &str) -> Self {
        let (directives_text, message_contains) = match spec.split_once('/') {
            Some((directives, text)) => (directives, Some(text.to_owned())),
            None => (spec, None),
        };
        let mut directives: Vec<(Option<String>, LevelFilter)> = Vec::new();
        for directive in directives_text.split(',').map(str::trim) {
            if directive.is_empty() {
                continue;
            }
            let (target, level) = match directive.split_once('=') {
                None => match directive.parse() {
                    Ok(level) => (None, level),
                    Err(_) => (Some(directive), LevelFilter::Trace),
                },
                Some((target, level)) if level.trim().is_empty() => {
                    (Some(target.trim()), LevelFilter::Trace)
                }
                Some((target, level)) => match level.trim().parse() {
                    Ok(level) => (Some(target.trim()), level),
                    Err(_) => {
                        eprintln!("warning: invalid logging spec '{level}', ignoring it");
                        continue;
                    }
                },
            };
            let target = target.map(str::to_owned);

            directives.retain(|(existing, _)| *existing != target);
            directives.push((target, level));
        }
        if directives.is_empty() {
            directives.push((None, LevelFilter::Error));
        }
        directives.sort_by_key(|(target, _)| target.as_ref().map_or(0, String::len));
        Self {
            directives,
            message_contains,
        }
    }

    fn level_for(&self, target: &str) -> LevelFilter {
        let level = self
            .directives
            .iter()
            .rev()
            .find(|(prefix, _)| {
                prefix
                    .as_deref()
                    .is_none_or(|prefix| target.starts_with(prefix))
            })
            .map_or(LevelFilter::Off, |&(_, level)| level);

        if matches!(
            target.split("::").next(),
            Some("ureq" | "ureq_proto")
        ) {
            level.min(LevelFilter::Info)
        } else {
            level
        }
    }

    fn max_level(&self) -> LevelFilter {
        self.directives
            .iter()
            .map(|&(_, level)| level)
            .max()
            .unwrap_or(LevelFilter::Off)
    }
}

fn utc_timestamp(time: SystemTime) -> String {
    let seconds = time
        .duration_since(UNIX_EPOCH)
        .map_or(0, |since| since.as_secs());
    let (days, second_of_day) = (seconds / 86_400, seconds % 86_400);

    let shifted = days + 719_468;
    let era = shifted / 146_097;
    let day_of_era = shifted % 146_097;
    let year_of_era =
        (day_of_era - day_of_era / 1_460 + day_of_era / 36_524 - day_of_era / 146_096) / 365;
    let day_of_year = day_of_era - (365 * year_of_era + year_of_era / 4 - year_of_era / 100);
    let month_index = (5 * day_of_year + 2) / 153;
    let day = day_of_year - (153 * month_index + 2) / 5 + 1;
    let month = if month_index < 10 {
        month_index + 3
    } else {
        month_index - 9
    };
    let year = year_of_era + era * 400 + u64::from(month <= 2);
    format!(
        "{year:04}-{month:02}-{day:02}T{:02}:{:02}:{:02}Z",
        second_of_day / 3_600,
        second_of_day / 60 % 60,
        second_of_day % 60
    )
}

pub fn install_panic_hook(
    log_path: Option<&Path>,
    notify: Option<fn(&std::panic::PanicHookInfo<'_>)>,
) {
    let prev_hook = std::panic::take_hook();
    let log_path = log_path.map(Path::to_owned);

    std::panic::set_hook(Box::new(move |info| {
        let Some(_guard) = claim_exception_dump(&EXCEPTION_DUMP_ACTIVE) else {
            prev_hook(info);
            return;
        };

        let backtrace = Backtrace::force_capture();

        if let Some(log_path) = &log_path
            && let Ok(mut file) = OpenOptions::new().append(true).open(log_path)
        {
            let _ = writeln!(file, "\n========== PANIC ==========");
            let _ = writeln!(file, "{info}");
            let _ = writeln!(file, "\n{backtrace}");
            let _ = writeln!(file, "===========================");
            let _ = file.flush();
        }

        let _ = write_exception_dump(info, &backtrace);

        prev_hook(info);

        if let Some(notify) = notify {
            notify(info);
        }
    }));
}

struct ExceptionDumpGuard<'a> {
    active: &'a AtomicBool,
}

impl Drop for ExceptionDumpGuard<'_> {
    fn drop(&mut self) {
        self.active.store(false, Ordering::Release);
    }
}

#[inline]
fn claim_exception_dump(active: &AtomicBool) -> Option<ExceptionDumpGuard<'_>> {
    active
        .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
        .ok()
        .map(|_| ExceptionDumpGuard { active })
}

fn write_exception_dump(
    info: &std::panic::PanicHookInfo<'_>,
    backtrace: &Backtrace,
) -> io::Result<()> {
    let report = normalize_crlf(&format!(
        "{info}\nInternal Version {}\n\n{backtrace}\n",
        crate::util::version::retail_internal_version()
    ));

    let mut options = OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        options.share_mode(0).attributes(0x80);
    }

    let mut file = options.open("except.txt")?;
    file.write_all(report.as_bytes())?;
    file.flush()
}

fn normalize_crlf(text: &str) -> String {
    text.replace("\r\n", "\n").replace('\n', "\r\n")
}

#[cfg(all(test, tests_util))]
mod tests {
    use std::sync::atomic::AtomicBool;
    use std::time::{Duration, SystemTime, UNIX_EPOCH};

    use log::LevelFilter;

    use super::{
        Filter, RollingFile, archive_live_log, claim_exception_dump, prune_old_logs, utc_timestamp,
    };

    fn pinned_time() -> SystemTime {
        UNIX_EPOCH + Duration::from_secs(1_792_355_076)
    }

    #[test]
    fn the_live_log_is_sliced_to_a_dated_gz_and_old_slices_are_pruned() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("jimao-log-archive-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        std::fs::write(&live, b"previous run").unwrap();

        let archived = archive_live_log(&live, "ra2", pinned_time())
            .unwrap()
            .unwrap();
        assert_eq!(archived, dir.join("ra2-20261018T202436Z.log.gz"));
        assert!(!live.exists(), "the live path is freed for the new run");
        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archived).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, b"previous run");

        std::fs::write(&live, b"").unwrap();
        assert_eq!(archive_live_log(&live, "ra2", pinned_time()).unwrap(), None);
        assert!(live.exists());
        std::fs::remove_file(&live).unwrap();
        assert_eq!(archive_live_log(&live, "ra2", pinned_time()).unwrap(), None);

        let older = dir.join("ra2-20260101T000000Z.log.gz");
        let newer = dir.join("ra2-20260102T000000Z.log.gz");
        std::fs::write(&older, b"old").unwrap();
        std::fs::write(&newer, b"new").unwrap();
        std::fs::write(&live, b"live run").unwrap();
        prune_old_logs(&dir, "ra2", 2);
        assert!(!older.exists());
        assert!(newer.exists());
        assert!(archived.exists());
        assert_eq!(std::fs::read(&live).unwrap(), b"live run");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn a_full_live_log_is_sliced_and_writing_continues_in_a_fresh_one() {
        use std::io::Read;
        let dir = std::env::temp_dir().join(format!("jimao-log-live-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let live = dir.join("ra2.log");
        let mut file =
            RollingFile::open_with_clock(live.clone(), "ra2".to_owned(), 8, pinned_time).unwrap();
        file.write_line(b"12345678").unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"12345678");

        file.write_line(b"9").unwrap();
        let archive = dir.join("ra2-20261018T202436Z.log.gz");
        assert!(archive.exists());
        assert!(std::fs::read(&live).unwrap().is_empty());
        file.write_line(b"next").unwrap();
        assert_eq!(std::fs::read(&live).unwrap(), b"next");

        let mut decoder = flate2::read::GzDecoder::new(std::fs::File::open(&archive).unwrap());
        let mut decoded = Vec::new();
        decoder.read_to_end(&mut decoded).unwrap();
        assert_eq!(decoded, b"123456789");
        std::fs::remove_dir_all(dir).unwrap();
    }

    #[test]
    fn rust_log_directives_pick_the_longest_matching_target() {
        let filter =
            Filter::parse("info,wgpu_hal=error, jimao_core::sim=debug,jimao_core::sim::miner");
        assert_eq!(filter.level_for("jimao::app"), LevelFilter::Info);
        assert_eq!(filter.level_for("wgpu_hal::metal"), LevelFilter::Error);
        assert_eq!(
            filter.level_for("jimao_core::sim::world"),
            LevelFilter::Debug
        );
        assert_eq!(
            filter.level_for("jimao_core::sim::miner::system"),
            LevelFilter::Trace
        );
        assert_eq!(filter.max_level(), LevelFilter::Trace);
        assert_eq!(filter.message_contains, None);

        let only_rules = Filter::parse("jimao_core::rules=warn/refused");
        assert_eq!(
            only_rules.level_for("jimao_core::rules::ini"),
            LevelFilter::Warn
        );
        assert_eq!(only_rules.level_for("jimao_core::sim"), LevelFilter::Off);
        assert_eq!(only_rules.message_contains.as_deref(), Some("refused"));

        assert_eq!(
            Filter::parse("debug,warn").level_for("any"),
            LevelFilter::Warn
        );
        assert_eq!(Filter::parse("").level_for("any"), LevelFilter::Error);
        assert_eq!(Filter::parse("off").max_level(), LevelFilter::Off);
    }

    #[test]
    fn http_wire_logging_cannot_expose_credentials_even_with_explicit_trace() {
        let filter = Filter::parse("trace,ureq=trace,ureq_proto::client=trace");
        assert_eq!(filter.level_for("ureq::request"), LevelFilter::Info);
        assert_eq!(filter.level_for("ureq_proto::client"), LevelFilter::Info);
        assert_eq!(filter.level_for("jimao::app"), LevelFilter::Trace);
        assert_eq!(Filter::parse("off").level_for("ureq"), LevelFilter::Off);
    }

    #[test]
    fn timestamps_are_utc_calendar_dates() {
        let at = |seconds| utc_timestamp(UNIX_EPOCH + Duration::from_secs(seconds));
        assert_eq!(at(0), "1970-01-01T00:00:00Z");
        assert_eq!(at(951_782_400), "2000-02-29T00:00:00Z");
        assert_eq!(at(1_792_355_076), "2026-10-18T20:24:36Z");
        assert_eq!(at(4_107_542_399), "2100-02-28T23:59:59Z");
        assert_eq!(at(4_107_542_400), "2100-03-01T00:00:00Z");
    }

    #[test]
    fn exception_dump_guard_blocks_recursion_then_rearms() {
        let active = AtomicBool::new(false);
        let outer = claim_exception_dump(&active).expect("first handler entry");
        assert!(
            claim_exception_dump(&active).is_none(),
            "recursive handler entry must not overwrite the active report"
        );

        drop(outer);
        assert!(
            claim_exception_dump(&active).is_some(),
            "a later independent handler entry must replace except.txt"
        );
    }
}
