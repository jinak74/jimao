use std::path::{Path, PathBuf};

pub fn find(directory: &Path, name: &str) -> Option<PathBuf> {
    crate::util::file_system::read_dir(directory)
        .ok()?
        .filter_map(Result::ok)
        .filter(|entry| {
            entry
                .file_name()
                .to_string_lossy()
                .eq_ignore_ascii_case(name)
        })
        .map(|entry| entry.path())
        .min()
}

pub fn native_listing(directory: &Path) -> std::io::Result<Vec<PathBuf>> {
    native_listing_over(&[directory])
}

pub fn native_listing_over<P: AsRef<Path>>(directories: &[P]) -> std::io::Result<Vec<PathBuf>> {
    let mut entries: Vec<PathBuf> = Vec::new();
    let mut missing = None;
    let mut listed_any = false;
    for directory in directories {
        let listed = match crate::util::file_system::read_dir(directory.as_ref()) {
            Ok(listed) => listed,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
                missing = Some(error);
                continue;
            }
            Err(error) => return Err(error),
        };
        listed_any = true;
        let over: Vec<PathBuf> = listed
            .filter_map(Result::ok)
            .map(|entry| entry.path())
            .collect();

        let mut named: Vec<usize> = over
            .iter()
            .enumerate()
            .filter_map(|(index, path)| path.file_name().map(|_| index))
            .collect();
        named.sort_unstable_by(|&left, &right| {
            cmp_listing_fold(
                over[left]
                    .file_name()
                    .unwrap_or_default()
                    .as_encoded_bytes(),
                over[right]
                    .file_name()
                    .unwrap_or_default()
                    .as_encoded_bytes(),
            )
        });
        entries.retain(|kept| {
            let Some(name) = kept.file_name() else {
                return true;
            };
            named
                .binary_search_by(|&index| {
                    cmp_listing_fold(
                        over[index]
                            .file_name()
                            .unwrap_or_default()
                            .as_encoded_bytes(),
                        name.as_encoded_bytes(),
                    )
                })
                .is_err()
        });
        entries.extend(over);
    }
    if let Some(error) = missing.filter(|_| !listed_any) {
        return Err(error);
    }
    entries.sort_by(|left, right| {
        cmp_listing_name(
            left.file_name().unwrap_or_default().as_encoded_bytes(),
            right.file_name().unwrap_or_default().as_encoded_bytes(),
        )
    });
    Ok(entries)
}

fn cmp_listing_fold(left: &[u8], right: &[u8]) -> std::cmp::Ordering {
    let shared = left.len().min(right.len());
    for index in 0..shared {
        let order = left[index]
            .to_ascii_uppercase()
            .cmp(&right[index].to_ascii_uppercase());
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len())
}

fn cmp_listing_name(left: &[u8], right: &[u8]) -> std::cmp::Ordering {
    let shared = left.len().min(right.len());
    for index in 0..shared {
        let order = left[index]
            .to_ascii_uppercase()
            .cmp(&right[index].to_ascii_uppercase());
        if order != std::cmp::Ordering::Equal {
            return order;
        }
    }
    left.len().cmp(&right.len()).then_with(|| left.cmp(right))
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn finds_a_file_whatever_its_case() {
        let dir = std::env::temp_dir().join(format!("jimao-case-path-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("Ra2.Ico"), b"icon").unwrap();

        assert_eq!(find(&dir, "RA2.ICO"), Some(dir.join("Ra2.Ico")));
        assert_eq!(find(&dir, "RA2MD.ICO"), None);
        assert_eq!(find(&dir.join("missing"), "RA2.ICO"), None);

        std::fs::remove_dir_all(&dir).unwrap();
    }

    #[test]
    fn several_spellings_resolve_to_the_first_in_byte_order() {
        let dir = std::env::temp_dir().join(format!("jimao-case-spellings-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        for name in ["ra2.ico", "Ra2.Ico", "RA2.ICO"] {
            std::fs::write(dir.join(name), b"icon").unwrap();
        }

        if std::fs::read_dir(&dir).unwrap().count() == 3 {
            assert_eq!(find(&dir, "ra2.ico"), Some(dir.join("RA2.ICO")));
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
