#[cfg(windows)]
const INSTANCE_MUTEX_NAME: &str = "JIMAO-SINGLE-INSTANCE";

#[cfg(any(windows, test))]
const ERROR_ALREADY_EXISTS: u32 = 0xb7;

#[cfg(windows)]
const SW_RESTORE: i32 = 9;

#[derive(Debug)]
pub enum SingleInstance {

    Acquired(InstanceGuard),

    AlreadyRunning,
}

#[derive(Debug)]
pub struct InstanceGuard {
    #[cfg(windows)]
    handle: *mut core::ffi::c_void,
}

impl Drop for InstanceGuard {
    fn drop(&mut self) {
        #[cfg(windows)]
        if !self.handle.is_null() {

            unsafe { CloseHandle(self.handle) };
        }
    }
}

#[cfg(any(windows, test))]
fn another_copy_owns_gate(last_error: u32) -> bool {
    last_error == ERROR_ALREADY_EXISTS
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(std::iter::once(0)).collect()
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn CreateMutexW(
        attributes: *const core::ffi::c_void,
        initial_owner: i32,
        name: *const u16,
    ) -> *mut core::ffi::c_void;
    fn GetLastError() -> u32;
    fn CloseHandle(object: *mut core::ffi::c_void) -> i32;
}

#[cfg(windows)]
#[link(name = "user32")]
unsafe extern "system" {
    fn FindWindowW(class_name: *const u16, window_name: *const u16) -> *mut core::ffi::c_void;
    fn SetForegroundWindow(window: *mut core::ffi::c_void) -> i32;
    fn ShowWindow(window: *mut core::ffi::c_void, command: i32) -> i32;
}

#[cfg(windows)]
pub fn acquire(window_title: &str) -> SingleInstance {
    let name = wide(INSTANCE_MUTEX_NAME);

    let (handle, last_error) = unsafe {
        let handle = CreateMutexW(std::ptr::null(), 0, name.as_ptr());
        (handle, GetLastError())
    };
    if !another_copy_owns_gate(last_error) {
        return SingleInstance::Acquired(InstanceGuard { handle });
    }

    let title = wide(window_title);

    unsafe {
        let existing = FindWindowW(std::ptr::null(), title.as_ptr());
        if !existing.is_null() {
            SetForegroundWindow(existing);
            ShowWindow(existing, SW_RESTORE);
        }
        if !handle.is_null() {
            CloseHandle(handle);
        }
    }
    SingleInstance::AlreadyRunning
}

#[cfg(not(windows))]
pub fn acquire(_window_title: &str) -> SingleInstance {
    SingleInstance::Acquired(InstanceGuard {})
}

#[cfg(all(test, tests_util))]
mod tests {
    use super::*;

    #[test]
    fn only_error_already_exists_reports_a_running_copy() {
        assert!(another_copy_owns_gate(ERROR_ALREADY_EXISTS));

        assert!(!another_copy_owns_gate(0));
        assert!(!another_copy_owns_gate(5));
        assert!(!another_copy_owns_gate(0xb6));
        assert!(!another_copy_owns_gate(0xb8));
    }
}
