//! File search is opt-in. Prepare a [`SearchScope`] when entering file mode,
//! then keep one [`FileSearch`] on a thread with a running CF run loop. Read
//! snapshots there between keystrokes; dropping the session leaves file mode.

mod volume;
pub use volume::SearchScope;

use objc2_core_foundation::{CFArray, CFRetained, CFString, CFType};
use std::ffi::c_void;
use std::path::PathBuf;
use std::ptr::{self, NonNull};

const WANTS_UPDATES: usize = 4;

// SAFETY: signatures follow MDQuery.h and MDItem.h. Only MDQueryCreate
// supplies query references, and we never install a custom result factory.
#[link(name = "CoreServices", kind = "framework")]
unsafe extern "C-unwind" {
    fn MDQueryCreate(
        allocator: *const c_void,
        expression: &CFString,
        attrs: *const c_void,
        sort: *const c_void,
    ) -> *mut CFType;
    fn MDQuerySetSearchScope(query: &CFType, scope: &CFArray<CFString>, options: u32);
    fn MDQueryExecute(query: &CFType, options: usize) -> u8;
    fn MDQueryStop(query: &CFType);
    fn MDQueryIsGatheringComplete(query: &CFType) -> u8;
    fn MDQueryDisableUpdates(query: &CFType);
    fn MDQueryEnableUpdates(query: &CFType);
    fn MDQueryGetResultCount(query: &CFType) -> isize;
    fn MDQueryGetResultAtIndex(query: &CFType, index: isize) -> *const c_void;
    fn MDItemCopyAttribute(item: NonNull<c_void>, name: &CFString) -> *mut CFType;
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum SearchError {
    InvalidScope,
    IndexUnavailable,
    IndexStatusUnknown,
    InvalidQuery,
    CouldNotStart,
}

#[derive(Debug, PartialEq, Eq)]
pub enum FileResults {
    Idle,
    Gathering,
    Matches(Vec<PathBuf>),
}

/// The TCC-protected folders under the home directory that cannot be read.
///
/// Spotlight filters results by the caller's access, so an app without
/// permission gets zero hits for files that plainly exist. Reporting "no
/// matches" there states something false; naming the folder tells the
/// owner what to grant.
#[must_use]
pub fn unreadable_folders() -> Vec<&'static str> {
    const PROTECTED: [&str; 3] = ["Downloads", "Desktop", "Documents"];

    let Some(home) = std::env::home_dir() else {
        return Vec::new();
    };
    PROTECTED
        .into_iter()
        .filter(|name| {
            let path = home.join(name);
            // A folder that is not there cannot be the reason for a miss.
            path.is_dir() && std::fs::read_dir(&path).is_err()
        })
        .collect()
}

fn expression(input: &str) -> Result<String, SearchError> {
    if input.contains('\0') {
        return Err(SearchError::InvalidQuery);
    }
    let mut query = String::from("kMDItemFSName == \"*");
    for ch in input.chars() {
        if matches!(ch, '\\' | '"' | '\'' | '*' | '?') {
            query.push('\\');
        }
        query.push(ch);
    }
    query.push_str("*\"cdw");
    Ok(query)
}

struct ActiveQuery(CFRetained<CFType>);

impl Drop for ActiveQuery {
    fn drop(&mut self) {
        // SAFETY: only a successfully executed, still-owned MDQuery reaches this guard.
        unsafe { MDQueryStop(&self.0) };
    }
}

struct FrozenResults<'a>(&'a CFType);

impl Drop for FrozenResults<'_> {
    fn drop(&mut self) {
        // SAFETY: this balances exactly one disable while the query owner is borrowed.
        unsafe { MDQueryEnableUpdates(self.0) };
    }
}

pub struct FileSearch {
    scope: CFRetained<CFArray<CFString>>,
    active: Option<ActiveQuery>,
    // An asynchronous MDQuery belongs to the run loop that executed it.
    thread: std::marker::PhantomData<std::rc::Rc<()>>,
}

impl FileSearch {
    #[must_use]
    pub fn new(scope: &SearchScope) -> Self {
        Self {
            scope: CFArray::from_objects(&[&*CFString::from_str(&scope.0)]),
            active: None,
            thread: std::marker::PhantomData,
        }
    }

    /// Replaces the previous search even if the new text is empty or rejected.
    ///
    /// # Errors
    /// Reports a malformed expression or refusal to start separately from zero hits.
    pub fn set_query(&mut self, input: &str) -> Result<(), SearchError> {
        drop(self.active.take());
        if input.is_empty() {
            return Ok(());
        }
        let text = CFString::from_str(&expression(input)?);
        // SAFETY: null selects the default allocator and no sorting or value lists.
        let raw = unsafe { MDQueryCreate(ptr::null(), &text, ptr::null(), ptr::null()) };
        let raw = NonNull::new(raw).ok_or(SearchError::InvalidQuery)?;
        // SAFETY: MDQuery is a CF type; Create transferred a +1 reference.
        let query = unsafe { CFRetained::from_raw(raw) };
        // SAFETY: this fresh query has not run and scope contains an absolute directory.
        unsafe { MDQuerySetSearchScope(&query, &self.scope, 0) };
        // SAFETY: first execution of this owned query, on the session's run loop.
        if unsafe { MDQueryExecute(&query, WANTS_UPDATES) } == 0 {
            return Err(SearchError::CouldNotStart);
        }
        self.active = Some(ActiveQuery(query));
        Ok(())
    }

    /// Reads up to `limit` paths from the current keystroke. No worker or
    /// notification handler can publish a snapshot from a retired query.
    #[must_use]
    pub fn results(&self, limit: std::num::NonZeroUsize) -> FileResults {
        let Some(ActiveQuery(query)) = &self.active else {
            return FileResults::Idle;
        };
        // SAFETY: the session retains the running query throughout this snapshot.
        if unsafe { MDQueryIsGatheringComplete(query) } == 0 {
            return FileResults::Gathering;
        }
        // SAFETY: disabling updates pins the count and item references while iterating.
        unsafe { MDQueryDisableUpdates(query) };
        let _frozen = FrozenResults(query);
        // SAFETY: the query is live and its result list frozen.
        let count = unsafe { MDQueryGetResultCount(query) };
        let path_key = CFString::from_static_str("kMDItemPath");
        let paths = (0..count)
            .filter_map(|index| {
                // SAFETY: index is within the frozen count; default results are MDItems.
                let item = unsafe { MDQueryGetResultAtIndex(query, index) };
                let item = NonNull::new(item.cast_mut())?;
                // SAFETY: the frozen list owns item and the key lives throughout the call.
                let raw = unsafe { MDItemCopyAttribute(item, &path_key) };
                // SAFETY: Copy transfers a +1 reference when the attribute is present.
                let path = unsafe { CFRetained::from_raw(NonNull::new(raw)?) };
                Some(PathBuf::from(path.downcast::<CFString>().ok()?.to_string()))
            })
            .take(limit.get())
            .collect();
        FileResults::Matches(paths)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_the_launchers_outer_stars_are_wildcards() {
        assert_eq!(
            expression(r#"cà phê "O'Brien"\*?"#).unwrap(),
            r#"kMDItemFSName == "*cà phê \"O\'Brien\"\\\*\?*"cdw"#
        );
    }

    #[test]
    fn an_unconfirmed_volume_is_not_reported_as_searchable() {
        for (success, report, expected) in [
            (true, "/:\n\tIndexing enabled.\n", Ok(())),
            (
                true,
                "/:\n\tIndexing disabled.",
                Err(SearchError::IndexUnavailable),
            ),
            (
                false,
                "/:\n\tIndexing and searching disabled.",
                Err(SearchError::IndexUnavailable),
            ),
            (
                true,
                "Error: unknown indexing state.",
                Err(SearchError::IndexStatusUnknown),
            ),
            (
                false,
                "Indexing enabled.",
                Err(SearchError::IndexStatusUnknown),
            ),
        ] {
            assert_eq!(volume::index_status(success, report.as_bytes()), expected);
        }
    }

    #[test]
    fn clearing_or_rejecting_text_retires_the_previous_query() {
        let mut search = FileSearch::new(&SearchScope("/".into()));
        for (replacement, expected) in [("", Ok(())), ("cà\0phê", Err(SearchError::InvalidQuery))]
        {
            search.set_query("cà phê").unwrap();
            assert_eq!(search.set_query(replacement), expected);
            assert_eq!(
                search.results(std::num::NonZeroUsize::MIN),
                FileResults::Idle
            );
        }
    }
}
