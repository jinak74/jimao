pub(crate) const DEFAULT_ZOOM: f32 = 2.0;

pub(crate) const EASE_BELOW: f32 = 1.5;

pub(crate) fn env_override() -> Option<(bool, bool)> {
    static ENV: std::sync::OnceLock<Option<(bool, bool)>> = std::sync::OnceLock::new();
    *ENV.get_or_init(|| parse_env(&std::env::var("JIMAO_HD_ART").ok()?))
}

fn parse_env(text: &str) -> Option<(bool, bool)> {
    match text.trim() {
        "0" | "off" => Some((false, false)),
        "1" | "on" => Some((true, false)),
        "debug" => Some((true, true)),
        _ => None,
    }
}

pub(crate) fn capture_zoom() -> Option<f32> {
    static ZOOM: std::sync::OnceLock<Option<f32>> = std::sync::OnceLock::new();
    *ZOOM.get_or_init(|| {
        let percent: f32 = std::env::var("JIMAO_HD_CAPTURE_ZOOM")
            .ok()?
            .trim()
            .parse()
            .ok()?;

        Some((percent / 100.0).clamp(0.5, 4.0))
    })
}

#[cfg(all(test, tests_render_a_r))]
mod tests {
    use super::parse_env;

    #[test]
    fn env_reads_off_on_and_debug_only() {
        assert_eq!(parse_env("0"), Some((false, false)));
        assert_eq!(parse_env(" 1 "), Some((true, false)));
        assert_eq!(parse_env("debug"), Some((true, true)));
        assert_eq!(parse_env("5,6,3"), None);
    }
}
