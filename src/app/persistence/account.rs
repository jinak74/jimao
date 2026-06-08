use std::collections::BTreeMap;
use std::io;
use std::path::Path;

use serde::{Deserialize, Serialize};

pub(crate) const FILENAME: &str = "Account.json";

#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub(crate) struct Remembered {
    pub(crate) name: String,
    pub(crate) sign_in_token: String,
}

impl std::fmt::Debug for Remembered {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Remembered")
            .field("name", &self.name)
            .finish_non_exhaustive()
    }
}

pub(crate) fn valid_token(token: &str) -> bool {
    token.len() == 43
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

type Accounts = BTreeMap<String, Remembered>;

fn read(directory: &Path) -> io::Result<Accounts> {
    match crate::util::file_system::read(directory.join(FILENAME)) {
        Ok(bytes) => serde_json::from_slice(&bytes)
            .map_err(|error| io::Error::new(io::ErrorKind::InvalidData, error)),
        Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(Accounts::new()),
        Err(error) => Err(error),
    }
}

fn write(directory: &Path, accounts: &Accounts) -> io::Result<()> {
    let bytes = serde_json::to_vec_pretty(accounts).map_err(io::Error::other)?;
    write_private(&directory.join(FILENAME), &bytes)
}

pub(crate) fn load(directory: &Path, lobby: &str) -> Option<Remembered> {
    let mut accounts = read(directory)
        .inspect_err(|error| log::warn!("Could not read {FILENAME}: {error}"))
        .ok()?;
    accounts
        .remove(lobby)
        .filter(|account| valid_token(&account.sign_in_token))
}

pub(crate) fn save(directory: &Path, lobby: &str, account: Remembered) -> io::Result<()> {
    let mut accounts = read(directory)?;
    accounts.insert(lobby.to_owned(), account);
    write(directory, &accounts)
}

pub(crate) fn forget(
    directory: &Path,
    lobby: &str,
    only_name: Option<&str>,
) -> io::Result<Option<Remembered>> {
    let mut accounts = read(directory)?;
    if let (Some(expected), Some(held)) = (only_name, accounts.get(lobby))
        && !held.name.eq_ignore_ascii_case(expected)
    {
        return Ok(None);
    }
    let forgotten = accounts.remove(lobby);
    if forgotten.is_some() {
        write(directory, &accounts)?;
    }
    Ok(forgotten)
}

#[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    use std::io::Write;
    let temporary = path.with_extension("json.tmp");
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options.open(&temporary)?;
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        file.set_permissions(std::fs::Permissions::from_mode(0o600))?;
    }
    file.write_all(bytes)?;
    file.sync_all()?;
    drop(file);
    std::fs::rename(&temporary, path)
}

#[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
fn write_private(path: &Path, bytes: &[u8]) -> io::Result<()> {
    crate::util::file_system::write(path, bytes)
}

#[cfg(all(test, tests_app))]
mod tests {
    use super::*;
    use crate::map::source::test_support::TestDirectory;

    const TOKEN: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA";
    const LOBBY: &str = "";

    fn tanya() -> Remembered {
        Remembered {
            name: "Tanya".into(),
            sign_in_token: TOKEN.into(),
        }
    }

    #[test]
    fn a_remembered_account_stays_on_its_own_lobby_until_forgotten() {
        let directory = TestDirectory::new("account");
        assert_eq!(load(directory.path(), LOBBY), None);
        save(directory.path(), LOBBY, tanya()).unwrap();
        let staging = Remembered {
            sign_in_token: TOKEN.replace('A', "C"),
            ..tanya()
        };
        save(directory.path(), "", staging).unwrap();
        assert_eq!(load(directory.path(), LOBBY), Some(tanya()));
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            let mode = std::fs::metadata(directory.path().join(FILENAME))
                .unwrap()
                .permissions()
                .mode();
            assert_eq!(mode & 0o777, 0o600);
        }
        assert_eq!(
            forget(directory.path(), LOBBY, Some("Boris")).unwrap(),
            None
        );
        assert_eq!(
            forget(directory.path(), LOBBY, Some("tAnYa")).unwrap(),
            Some(tanya())
        );
        assert_eq!(load(directory.path(), LOBBY), None);
        assert!(load(directory.path(), "").is_some());
        assert!(!format!("{:?}", tanya()).contains(TOKEN));
    }

    #[test]
    fn an_unreadable_file_is_never_replaced() {
        let directory = TestDirectory::new("account-unreadable");
        directory.write(FILENAME, b"{not json");
        assert_eq!(load(directory.path(), LOBBY), None);
        assert!(save(directory.path(), LOBBY, tanya()).is_err());
        assert_eq!(
            std::fs::read(directory.path().join(FILENAME)).unwrap(),
            b"{not json"
        );
    }
}
