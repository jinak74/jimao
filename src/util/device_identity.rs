use std::sync::OnceLock;

pub struct Hooks {

    pub handle_suffix: fn() -> Option<String>,
}

static HOOKS: OnceLock<Hooks> = OnceLock::new();

pub fn install(hooks: Hooks) {
    let _ = HOOKS.set(hooks);
}

pub fn handle_suffix() -> Option<String> {
    HOOKS
        .get()
        .and_then(|hooks| (hooks.handle_suffix)())
        .map(|suffix| suffix.trim().to_owned())
        .filter(|suffix| !suffix.is_empty())
}

pub fn suffixed_handle(base: &[u8], suffix: Option<&str>, limit: usize) -> Vec<u8> {
    let Some(suffix) = suffix.map(str::trim).filter(|suffix| !suffix.is_empty()) else {
        return base.to_vec();
    };
    let mut bytes = base.to_vec();
    bytes.push(b'-');
    bytes.extend_from_slice(suffix.as_bytes());
    bytes.truncate(limit);
    if bytes.len() > base.len() {
        bytes
    } else {
        base.to_vec()
    }
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::suffixed_handle;

    const STOCK: &[u8] = b"[New Player]";
    const LIMIT: usize = 19;

    #[test]
    fn a_device_suffix_makes_the_stock_handle_unique() {
        let handle = suffixed_handle(STOCK, Some("8ED"), LIMIT);
        assert_eq!(handle, b"[New Player]-8ED".to_vec());

        assert_eq!(handle.len(), 16);
    }

    #[test]
    fn without_a_suffix_the_stock_handle_is_unchanged() {
        assert_eq!(suffixed_handle(STOCK, None, LIMIT), STOCK.to_vec());
        assert_eq!(suffixed_handle(STOCK, Some("  "), LIMIT), STOCK.to_vec());
    }

    #[test]
    fn a_long_suffix_is_cut_to_the_handle_limit() {
        let handle = suffixed_handle(STOCK, Some("ABCDEFGHIJKLMNOP"), LIMIT);
        assert_eq!(handle.len(), LIMIT);
        assert_eq!(handle, b"[New Player]-ABCDEF".to_vec());
    }
}
