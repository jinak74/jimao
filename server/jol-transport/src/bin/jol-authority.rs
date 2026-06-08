use std::{env, ffi::OsString, fs, io, net::SocketAddr, path::PathBuf};

use jimao_jol_transport::{
    Host, JolServer, ServerIdentity, ServerLimits, WEBTRANSPORT_PATH, WebHost,
};
use rustls::pki_types::{CertificateDer, PrivateKeyDer, pem::PemObject};

const USAGE: &str = "Usage: jol-authority <native-address:port|-> <private-key.pem|der> <certificate.pem|der> [intermediate.pem|der ...] [--web <address:port> --origin <page-origin> ...] [--connections <1–64>] [--rooms <1–32>]";
const CLOCK_USAGE: &str = if cfg!(windows) {
    " [--precise-clock | --coarse-clock]\nWindows requests a 1 ms timer period by default and falls back to the system timer if unavailable.\nUse --precise-clock to require 1 ms, or --coarse-clock to keep the system timer period."
} else {
    ""
};

#[tokio::main(flavor = "multi_thread", worker_threads = 4)]
async fn main() -> io::Result<()> {
    let mut args = env::args_os().skip(1);
    let native = args.next().ok_or_else(usage)?;
    if native == "--help" || native == "-h" {
        println!("{USAGE}{CLOCK_USAGE}");
        return Ok(());
    }
    let native = if native == "-" {
        None
    } else {
        Some(address(native.to_str().ok_or_else(usage)?)?)
    };
    let key = load_key(PathBuf::from(args.next().ok_or_else(usage)?))?;
    let mut certificates = Vec::new();
    let mut web = None;
    let mut origins = Vec::new();
    let mut limits = ServerLimits::default();
    #[cfg(windows)]
    let mut clock = ClockMode::Default;
    while let Some(arg) = args.next() {
        match arg.to_str() {
            Some("--web") if web.is_none() => {
                let bind = args.next().ok_or_else(usage)?;
                web = Some(address(bind.to_str().ok_or_else(usage)?)?);
            }
            Some("--origin") => {
                let origin = args.next().ok_or_else(usage)?;
                origins.push(origin.into_string().map_err(|_| usage())?);
            }
            Some("--connections") => limits.connections = limit(args.next(), 64)?,
            Some("--rooms") => limits.rooms = limit(args.next(), 32)?,
            #[cfg(windows)]
            Some("--precise-clock") if clock != ClockMode::Coarse => clock = ClockMode::Precise,
            #[cfg(windows)]
            Some("--coarse-clock") if clock != ClockMode::Precise => clock = ClockMode::Coarse,
            Some(flag) if flag.starts_with("--") => return Err(usage()),
            _ => certificates.extend(load_certificates(PathBuf::from(arg))?),
        }
    }
    if certificates.is_empty()
        || (native.is_none() && web.is_none())
        || (web.is_none() && !origins.is_empty())
    {
        return Err(usage());
    }
    #[cfg(windows)]
    let _period = clock.activate(TimerPeriod::request)?;
    let web = web
        .map(|bind| {
            WebHost::bind(
                bind,
                ServerIdentity::new(certificates.clone(), key.clone_key()),
                origins,
            )
        })
        .transpose()?;
    let native = native
        .map(|bind| Host::bind(bind, ServerIdentity::new(certificates, key)))
        .transpose()?;
    if let Some(host) = &native {
        println!("JOL authority listening on {}", host.local_addr()?);
    }
    if let Some(host) = &web {
        println!(
            "JOL WebTransport listening on {} at {WEBTRANSPORT_PATH}",
            host.local_addr()?
        );
    }
    let _server = match web {
        Some(web) => JolServer::spawn_with_web(native, web, limits),
        None => JolServer::spawn(native.ok_or_else(usage)?, limits),
    };
    std::future::pending().await
}

fn limit(value: Option<OsString>, maximum: usize) -> io::Result<usize> {
    value
        .and_then(|value| value.into_string().ok())
        .and_then(|value| value.parse().ok())
        .filter(|value| (1..=maximum).contains(value))
        .ok_or_else(usage)
}

#[cfg(windows)]
#[link(name = "winmm")]
unsafe extern "system" {
    fn timeBeginPeriod(period_ms: u32) -> u32;
    fn timeEndPeriod(period_ms: u32) -> u32;
}

#[cfg(windows)]
#[derive(Clone, Copy, PartialEq, Eq)]
enum ClockMode {
    Default,
    Precise,
    Coarse,
}

#[cfg(windows)]
impl ClockMode {
    fn activate<T>(self, request: impl FnOnce() -> io::Result<T>) -> io::Result<Option<T>> {
        if self == Self::Coarse {
            return Ok(None);
        }
        match request() {
            Ok(period) => Ok(Some(period)),
            Err(error) if self == Self::Default => {
                eprintln!("JOL authority is using the system timer period: {error}");
                Ok(None)
            }
            Err(error) => Err(error),
        }
    }
}

#[cfg(all(test, windows))]
mod tests {
    use super::*;

    #[test]
    fn default_uses_precision_if_available_and_keeps_serving_on_failure() {
        assert_eq!(ClockMode::Default.activate(|| Ok(1)).unwrap(), Some(1));
        assert_eq!(ClockMode::Default.activate(denied).unwrap(), None);
    }

    #[test]
    fn explicit_clock_modes_respect_the_requested_behavior() {
        assert_eq!(ClockMode::Precise.activate(|| Ok(1)).unwrap(), Some(1));
        assert_eq!(
            ClockMode::Precise.activate(denied).unwrap_err().kind(),
            io::ErrorKind::PermissionDenied
        );
        assert_eq!(
            ClockMode::Coarse
                .activate(|| panic!("should not request a timer period"))
                .unwrap(),
            None::<u32>
        );
    }

    fn denied() -> io::Result<u32> {
        Err(io::ErrorKind::PermissionDenied.into())
    }
}

#[cfg(windows)]
struct TimerPeriod;

#[cfg(windows)]
impl TimerPeriod {
    const MS: u32 = 1;

    fn request() -> io::Result<Self> {
        // SAFETY: WinMM이 허용하는 정수 밀리초 값을 넘기고 성공한 요청만 보관한다.
        if unsafe { timeBeginPeriod(Self::MS) } == 0 {
            Ok(Self)
        } else {
            Err(io::Error::other("Windows refused the 1 ms timer period"))
        }
    }
}

#[cfg(windows)]
impl Drop for TimerPeriod {
    fn drop(&mut self) {
        // SAFETY: 성공한 요청을 같은 밀리초 값으로 한 번 해제한다.
        unsafe { timeEndPeriod(Self::MS) };
    }
}

fn address(value: &str) -> io::Result<SocketAddr> {
    value
        .parse()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidInput, error))
}

fn load_key(path: PathBuf) -> io::Result<PrivateKeyDer<'static>> {
    let bytes = fs::read(path)?;
    if let Ok(key) = PrivateKeyDer::from_pem_slice(&bytes) {
        Ok(key)
    } else {
        PrivateKeyDer::try_from(bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))
    }
}

fn load_certificates(path: PathBuf) -> io::Result<Vec<CertificateDer<'static>>> {
    let bytes = fs::read(path)?;
    let pem = CertificateDer::pem_slice_iter(&bytes)
        .collect::<Result<Vec<_>, _>>()
        .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error))?;
    if pem.is_empty() {
        Ok(vec![CertificateDer::from(bytes)])
    } else {
        Ok(pem)
    }
}

fn usage() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidInput, format!("{USAGE}{CLOCK_USAGE}"))
}
