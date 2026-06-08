use std::path::Path;

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct NativeFileName(Vec<u8>);

impl NativeFileName {
    pub fn from_bytes(bytes: &[u8]) -> Self {
        Self(
            bytes
                .iter()
                .copied()
                .take_while(|byte| *byte != 0)
                .collect(),
        )
    }
    pub fn truncated(&self, limit: usize) -> Self {
        Self(self.0.iter().copied().take(limit).collect())
    }
    #[cfg(test)]
    pub fn bytes(&self) -> &[u8] {
        &self.0
    }
    pub fn display_text(&self) -> String {
        super::native_string::acp_decode(&self.0)
    }
    pub fn is_ascii_name(&self, name: &[u8]) -> bool {
        self.0.eq_ignore_ascii_case(name)
    }
    #[cfg(windows)]
    fn full_path(&self, directory: &Path) -> std::io::Result<std::ffi::CString> {
        let mut bytes = super::native_string::acp_encode(&directory.to_string_lossy());
        if !bytes.ends_with(b"\\") && !bytes.ends_with(b"/") {
            bytes.push(b'\\');
        }
        bytes.extend_from_slice(&self.0);
        std::ffi::CString::new(bytes)
            .map_err(|_| std::io::Error::new(std::io::ErrorKind::InvalidInput, "NUL in filename"))
    }
}
impl From<&str> for NativeFileName {
    fn from(text: &str) -> Self {
        Self::from_bytes(&super::native_string::acp_encode(text))
    }
}
impl From<String> for NativeFileName {
    fn from(text: String) -> Self {
        Self::from(text.as_str())
    }
}
impl std::fmt::Display for NativeFileName {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.display_text())
    }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateFileA(
        name: *const i8,
        access: u32,
        sharing: u32,
        security: *const std::ffi::c_void,
        creation: u32,
        attributes: u32,
        template: *mut std::ffi::c_void,
    ) -> *mut std::ffi::c_void;
    fn MoveFileExA(from: *const i8, to: *const i8, flags: u32) -> i32;
    fn DeleteFileA(name: *const i8) -> i32;
    fn FindFirstFileA(pattern: *const i8, data: *mut FindData) -> *mut std::ffi::c_void;
    fn FindNextFileA(handle: *mut std::ffi::c_void, data: *mut FindData) -> i32;
    fn FindClose(handle: *mut std::ffi::c_void) -> i32;
}

#[cfg(windows)]
fn open_read(directory: &Path, name: &NativeFileName) -> std::io::Result<std::fs::File> {
    use std::os::windows::io::FromRawHandle;
    let path = name.full_path(directory)?;

    let handle = unsafe {
        CreateFileA(
            path.as_ptr(),
            0x80000000,
            3,
            std::ptr::null(),
            3,
            0x08000080,
            std::ptr::null_mut(),
        )
    };
    if handle as isize == -1 {
        return Err(std::io::Error::last_os_error());
    }

    Ok(unsafe { std::fs::File::from_raw_handle(handle) })
}

#[cfg(windows)]
pub fn available(directory: &Path, name: &NativeFileName) -> bool {
    use std::os::windows::io::FromRawHandle;
    let Ok(path) = name.full_path(directory) else {
        return false;
    };

    let handle = unsafe {
        CreateFileA(
            path.as_ptr(),
            0x80000000,
            1,
            std::ptr::null(),
            3,
            0x80,
            std::ptr::null_mut(),
        )
    };
    if handle as isize == -1 {
        return false;
    }

    drop(unsafe { std::fs::File::from_raw_handle(handle) });
    true
}
#[cfg(not(windows))]
pub fn available(directory: &Path, name: &NativeFileName) -> bool {
    super::file_system::exists(directory.join(name.display_text()))
}

pub fn read_limited(
    directory: &Path,
    name: &NativeFileName,
    limit: usize,
) -> std::io::Result<Vec<u8>> {
    let too_large =
        || std::io::Error::new(std::io::ErrorKind::InvalidData, "file exceeds size limit");
    #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
    {
        return super::file_system::read_admitted(directory.join(name.display_text()), |len| {
            (len <= limit as u64).then_some(()).ok_or_else(too_large)
        });
    }
    #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
    {
        use std::io::Read;
        #[cfg(windows)]
        let file = open_read(directory, name)?;
        #[cfg(not(windows))]
        let file = std::fs::File::open(directory.join(name.display_text()))?;
        if file.metadata()?.len() > limit as u64 {
            return Err(too_large());
        }
        let mut bytes = Vec::new();
        file.take((limit as u64).saturating_add(1))
            .read_to_end(&mut bytes)?;
        if bytes.len() > limit {
            return Err(too_large());
        }
        Ok(bytes)
    }
}

#[cfg(windows)]
pub fn delete(directory: &Path, name: &NativeFileName) -> std::io::Result<()> {
    let path = name.full_path(directory)?;

    if unsafe { DeleteFileA(path.as_ptr()) } == 0 {
        Err(std::io::Error::last_os_error())
    } else {
        Ok(())
    }
}
#[cfg(not(windows))]
pub fn delete(directory: &Path, name: &NativeFileName) -> std::io::Result<()> {
    super::file_system::remove_file(directory.join(name.display_text()))
}

pub fn write(
    directory: &Path,
    name: &NativeFileName,
    bytes: &[u8],
    overwrite: bool,
) -> std::io::Result<()> {
    #[cfg(not(windows))]
    {
        let path = directory.join(name.display_text());
        if !overwrite {
            return super::file_system::write_new(path, bytes);
        }
        #[cfg(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown"))]
        return super::file_system::write(path, bytes);
        #[cfg(not(all(feature = "wasm", target_arch = "wasm32", target_os = "unknown")))]
        super::file_system::write_staged(directory, bytes, |stage| std::fs::rename(stage, path))
    }
    #[cfg(windows)]
    super::file_system::write_staged(directory, bytes, |stage| {
        let staged =
            std::ffi::CString::new(super::native_string::acp_encode(&stage.to_string_lossy()))?;
        let target = name.full_path(directory)?;

        if unsafe { MoveFileExA(staged.as_ptr(), target.as_ptr(), u32::from(overwrite)) } == 0 {
            return Err(std::io::Error::last_os_error());
        }
        Ok(())
    })
}

#[cfg(windows)]
#[repr(C)]
struct FindData {
    attributes: u32,
    creation: [u32; 2],
    access: [u32; 2],
    write: [u32; 2],
    size_high: u32,
    size_low: u32,
    reserved: [u32; 2],
    name: [u8; 260],
    alternate: [u8; 14],
}

#[cfg(windows)]
pub fn enumerate(directory: &Path, pattern: &str) -> Vec<(NativeFileName, u32, u64)> {
    let Ok(pattern) = NativeFileName::from(pattern).full_path(directory) else {
        return Vec::new();
    };

    let mut data: FindData = unsafe { std::mem::zeroed() };

    let handle = unsafe { FindFirstFileA(pattern.as_ptr(), &mut data) };
    if handle as isize == -1 {
        return Vec::new();
    }
    struct FindHandle(*mut std::ffi::c_void);
    impl Drop for FindHandle {
        fn drop(&mut self) {

            unsafe {
                FindClose(self.0);
            }
        }
    }
    let handle = FindHandle(handle);
    let mut entries = Vec::new();
    loop {
        entries.push((
            NativeFileName::from_bytes(&data.name),
            data.attributes,
            u64::from(data.write[0]) | (u64::from(data.write[1]) << 32),
        ));

        if unsafe { FindNextFileA(handle.0, &mut data) } == 0 {
            break;
        }
    }
    entries
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;
    #[test]
    fn action_limit_preserves_bytes_even_at_a_split_multibyte_character() {
        let mut bytes = vec![b'a'; 31];
        bytes.extend([0x81, 0x40, b'.', b'S', b'E', b'D']);
        let full = NativeFileName::from_bytes(&bytes);
        assert_eq!(full.truncated(32).bytes(), &bytes[..32]);
        assert_eq!(full.bytes(), bytes);
    }
}
