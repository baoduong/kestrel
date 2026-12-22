use super::SearchError;
use std::ffi::{CStr, CString, OsStr};
use std::mem::MaybeUninit;
use std::os::unix::ffi::OsStrExt;
use std::path::Path;
use std::process::Command;

/// A local directory on a volume reporting indexing enabled at mode entry.
/// Can be prepared off the UI thread, then moved onto the search run loop.
pub struct SearchScope(pub(super) String);

impl SearchScope {
    /// # Errors
    /// Distinguishes a disabled index from a status the system cannot confirm.
    pub fn probe(directory: &Path) -> Result<Self, SearchError> {
        let directory = directory
            .canonicalize()
            .map_err(|_| SearchError::InvalidScope)?;
        if !directory.is_dir() {
            return Err(SearchError::InvalidScope);
        }
        let path = CString::new(directory.as_os_str().as_bytes())
            .map_err(|_| SearchError::InvalidScope)?;
        let mut fs = MaybeUninit::uninit();
        // SAFETY: the NUL-terminated path lives through statfs; the output has room for one struct.
        if unsafe { libc::statfs(path.as_ptr(), fs.as_mut_ptr()) } != 0 {
            return Err(SearchError::InvalidScope);
        }
        // SAFETY: statfs succeeded and initialized its output, including the mount point.
        let fs = unsafe { fs.assume_init() };
        if fs.f_flags & libc::MNT_LOCAL.cast_unsigned() == 0 {
            return Err(SearchError::InvalidScope);
        }
        // SAFETY: statfs supplies f_mntonname as a NUL-terminated file system name.
        let mount = unsafe { CStr::from_ptr(fs.f_mntonname.as_ptr()) };
        let output = Command::new("/usr/bin/mdutil")
            .env("LC_ALL", "C")
            .arg("-s")
            .arg(OsStr::from_bytes(mount.to_bytes()))
            .output()
            .map_err(|_| SearchError::IndexStatusUnknown)?;
        index_status(output.status.success(), &output.stdout)?;
        Ok(Self(
            directory
                .into_os_string()
                .into_string()
                .map_err(|_| SearchError::InvalidScope)?,
        ))
    }
}

pub(super) fn index_status(success: bool, report: &[u8]) -> Result<(), SearchError> {
    // The header names the volume. Only the final status line describes its index.
    match report
        .trim_ascii_end()
        .rsplit(|&b| b == b'\n')
        .next()
        .map(<[u8]>::trim_ascii)
    {
        Some(b"Indexing enabled.") if success => Ok(()),
        Some(
            b"Indexing disabled."
            | b"Indexing and searching disabled."
            | b"Spotlight server is disabled.",
        ) => Err(SearchError::IndexUnavailable),
        _ => Err(SearchError::IndexStatusUnknown),
    }
}
