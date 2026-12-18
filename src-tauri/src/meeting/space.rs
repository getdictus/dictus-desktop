//! The free-space check before a meeting starts. Two 16 kHz 16-bit tracks take about
//! 230 MB per hour, so 500 MB leaves room for a long meeting and for the rest of the system.

use super::MeetingError;
use std::path::Path;

pub const MIN_FREE_BYTES: u64 = 500 * 1024 * 1024;

const MB: u64 = 1024 * 1024;

/// Refuses to start below [`MIN_FREE_BYTES`] on the volume that holds `dir`, which must exist.
pub fn ensure_free_space(dir: &Path) -> Result<(), MeetingError> {
    let available = available_bytes(dir).map_err(|e| MeetingError::Io {
        message: format!("cannot read free space on {}: {e}", dir.display()),
    })?;
    check(available, MIN_FREE_BYTES)
}

fn check(available: u64, required: u64) -> Result<(), MeetingError> {
    if available >= required {
        Ok(())
    } else {
        Err(MeetingError::LowDiskSpace {
            available_mb: available / MB,
            required_mb: required / MB,
        })
    }
}

/// Bytes the current user can still write on the volume that holds `dir`.
#[cfg(unix)]
fn available_bytes(dir: &Path) -> std::io::Result<u64> {
    use std::os::unix::ffi::OsStrExt;
    let path = std::ffi::CString::new(dir.as_os_str().as_bytes())?;
    let mut stat = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SAFETY: `path` is a valid C string and `stat` is a valid out pointer for statvfs.
    if unsafe { libc::statvfs(path.as_ptr(), stat.as_mut_ptr()) } != 0 {
        return Err(std::io::Error::last_os_error());
    }
    // SAFETY: statvfs returned 0, so it filled `stat`.
    let stat = unsafe { stat.assume_init() };
    #[allow(clippy::unnecessary_cast)] // The field types differ between platforms.
    Ok(stat.f_bavail as u64 * stat.f_frsize as u64)
}

#[cfg(windows)]
fn available_bytes(dir: &Path) -> std::io::Result<u64> {
    use windows::core::HSTRING;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    let mut available = 0u64;
    // SAFETY: the path is a valid wide string and `available` a valid out pointer.
    unsafe {
        GetDiskFreeSpaceExW(
            &HSTRING::from(dir.as_os_str()),
            Some(&mut available),
            None,
            None,
        )
    }
    .map_err(std::io::Error::other)?;
    Ok(available)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn starts_only_with_enough_free_space() {
        assert_eq!(check(MIN_FREE_BYTES, MIN_FREE_BYTES), Ok(()));
        assert_eq!(
            check(MIN_FREE_BYTES - 1, MIN_FREE_BYTES),
            Err(MeetingError::LowDiskSpace {
                available_mb: 499,
                required_mb: 500
            })
        );
    }

    #[test]
    fn reads_the_free_space_of_a_real_folder() {
        let dir = tempfile::tempdir().unwrap();
        assert!(available_bytes(dir.path()).unwrap() > 0);
        assert!(available_bytes(&dir.path().join("missing")).is_err());
    }
}
