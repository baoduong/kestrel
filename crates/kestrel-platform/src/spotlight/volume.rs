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

#[cfg(test)]
mod tests {
    use super::*;

    /// Exactly what `mdutil -s /` prints on macOS: a header line naming the
    /// volume, then a tab-indented status line with a trailing space.
    /// Captured from the real tool rather than written from memory, because
    /// the indentation and that trailing space are what the parser has to
    /// survive.
    const REAL_ENABLED: &[u8] = b"/:\n\tIndexing enabled. \n";

    #[test]
    fn the_real_mdutil_output_is_read_as_an_enabled_index() {
        assert!(index_status(true, REAL_ENABLED).is_ok());
    }

    #[test]
    fn a_disabled_index_is_told_apart_from_an_unreadable_one() {
        // These are different situations for the owner: one is a setting they
        // chose, the other is Kestrel not knowing. Collapsing them would send
        // someone to the wrong remedy.
        for report in [
            &b"/:\n\tIndexing disabled. \n"[..],
            &b"/:\n\tIndexing and searching disabled. \n"[..],
            &b"/:\n\tSpotlight server is disabled. \n"[..],
        ] {
            assert_eq!(
                index_status(true, report),
                Err(SearchError::IndexUnavailable)
            );
        }
    }

    #[test]
    fn an_unrecognised_report_is_unknown_rather_than_assumed_working() {
        for report in [&b""[..], &b"/:\n"[..], &b"something else entirely\n"[..]] {
            assert_eq!(
                index_status(true, report),
                Err(SearchError::IndexStatusUnknown)
            );
        }
    }

    #[test]
    fn a_failed_invocation_is_never_read_as_enabled() {
        // mdutil can print the enabled line and still exit non-zero; trusting
        // the text alone would report a working index on a failed probe.
        assert_eq!(
            index_status(false, REAL_ENABLED),
            Err(SearchError::IndexStatusUnknown)
        );
    }

    #[test]
    fn only_the_final_line_decides() {
        // A volume name can contain anything, including the word "disabled".
        let report = b"/Volumes/Indexing disabled:\n\tIndexing enabled. \n";
        assert!(index_status(true, report).is_ok());
    }
}
