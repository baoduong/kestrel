//! What the file-search empty state tells the owner, and why it is never one
//! message (T137, research.md D-07).
//!
//! `kestrel_platform::spotlight` reports four causes that all look like "no
//! rows to show": gathering is still running, gathering finished with
//! nothing, the volume's index is off, and the probe that would have told us
//! which of those is true could not get an answer. The first two are normal
//! search traffic; the second two mean search cannot work here at all until
//! the owner does something outside Kestrel. Collapsing them into "No
//! results" would send the owner looking for a better query when the real
//! problem is a volume setting, or the reverse — worse, it would make a
//! disabled index indistinguishable from a query that simply missed.

use kestrel_platform::spotlight::{FileResults, SearchError};

/// One of the distinct situations the file-search empty state can show.
///
/// `Unsearchable` is not one of the four states research.md D-07 and the task
/// call out by name, but folds in the mechanical failures of
/// [`SearchError`] that are neither "disabled" nor "inconclusive": a scope
/// that is not a local directory, and a query the index refused to even
/// start. Both need their own message because neither a different query nor
/// a Spotlight setting fixes them.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum FileEmptyState {
    /// The query is still running; more rows may still arrive.
    Gathering,
    /// Gathering finished and nothing matched.
    NoMatches,
    /// `mdutil` reported indexing off for this volume.
    IndexDisabled,
    /// The index status could not be confirmed either way.
    ProbeInconclusive,
    /// The scope itself cannot be searched, or the index refused this query
    /// outright. Not a Spotlight setting and not the query's wording.
    Unsearchable,
}

impl FileEmptyState {
    /// The short line naming the situation.
    #[must_use]
    pub const fn headline(self) -> &'static str {
        match self {
            Self::Gathering => "Searching files…",
            Self::NoMatches => "No files match this search",
            Self::IndexDisabled => "Spotlight indexing is off for this location",
            Self::ProbeInconclusive => "Can't tell if file search works here",
            Self::Unsearchable => "This location can't be searched",
        }
    }

    /// The second line: what, if anything, the owner can do about it.
    ///
    /// Gathering and a plain miss need no remedy — the search already did the
    /// only thing it can do. The other two are exactly the cases research.md
    /// D-07 requires a *distinct* message for, because the fix lives outside
    /// Kestrel and retyping the query will never find it.
    #[must_use]
    pub const fn remedy(self) -> &'static str {
        match self {
            Self::Gathering | Self::NoMatches => "",
            Self::IndexDisabled => {
                "Turn on indexing for this volume in System Settings → Spotlight, then search again."
            }
            Self::ProbeInconclusive => {
                "Try again in a moment, or check Spotlight in System Settings."
            }
            Self::Unsearchable => "Choose a different folder to search in.",
        }
    }
}

/// Maps a failure from preparing file-search mode for a location
/// (`SearchScope::probe`) to what the owner sees.
#[must_use]
pub const fn empty_state_for_scope(error: SearchError) -> FileEmptyState {
    match error {
        SearchError::IndexUnavailable => FileEmptyState::IndexDisabled,
        SearchError::IndexStatusUnknown => FileEmptyState::ProbeInconclusive,
        SearchError::InvalidScope | SearchError::InvalidQuery | SearchError::CouldNotStart => {
            FileEmptyState::Unsearchable
        }
    }
}

/// Maps one keystroke's query outcome to what the owner sees.
///
/// `outcome` is `Err` when `FileSearch::set_query` rejected the keystroke
/// outright (it never reached `results()`), and `Ok` with whatever
/// `FileSearch::results()` then returned. `None` means there are rows to
/// show instead of a message: nothing typed yet, or a non-empty match list.
#[must_use]
pub const fn empty_state_for_query(
    outcome: Result<&FileResults, SearchError>,
) -> Option<FileEmptyState> {
    match outcome {
        Err(error) => Some(empty_state_for_scope(error)),
        Ok(FileResults::Gathering) => Some(FileEmptyState::Gathering),
        Ok(FileResults::Matches(paths)) if paths.is_empty() => Some(FileEmptyState::NoMatches),
        Ok(FileResults::Idle | FileResults::Matches(_)) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::{FileEmptyState, empty_state_for_query, empty_state_for_scope};
    use kestrel_platform::spotlight::{FileResults, SearchError};
    use std::path::PathBuf;

    #[test]
    fn a_disabled_index_reads_differently_from_a_plain_miss() {
        let disabled = empty_state_for_scope(SearchError::IndexUnavailable);
        let miss = empty_state_for_query(Ok(&FileResults::Matches(Vec::new()))).expect("a message");
        assert_eq!(disabled, FileEmptyState::IndexDisabled);
        assert_eq!(miss, FileEmptyState::NoMatches);
        assert_ne!(disabled.headline(), miss.headline());
        assert!(
            !disabled.remedy().is_empty(),
            "a disabled index must name its fix"
        );
        assert!(
            miss.remedy().is_empty(),
            "a plain miss has no Spotlight remedy to name"
        );
    }

    #[test]
    fn an_inconclusive_probe_is_not_the_same_state_as_disabled() {
        let inconclusive = empty_state_for_scope(SearchError::IndexStatusUnknown);
        let disabled = empty_state_for_scope(SearchError::IndexUnavailable);
        assert_ne!(inconclusive, disabled);
        assert_eq!(inconclusive, FileEmptyState::ProbeInconclusive);
    }

    #[test]
    fn gathering_is_distinct_from_every_other_state() {
        let gathering = empty_state_for_query(Ok(&FileResults::Gathering)).expect("a message");
        assert_eq!(gathering, FileEmptyState::Gathering);
        for other in [
            FileEmptyState::NoMatches,
            FileEmptyState::IndexDisabled,
            FileEmptyState::ProbeInconclusive,
            FileEmptyState::Unsearchable,
        ] {
            assert_ne!(gathering, other);
        }
    }

    #[test]
    fn idle_and_nonempty_matches_mean_there_is_nothing_to_say_here() {
        assert_eq!(empty_state_for_query(Ok(&FileResults::Idle)), None);
        let paths = vec![PathBuf::from("/Users/owner/report.pdf")];
        assert_eq!(
            empty_state_for_query(Ok(&FileResults::Matches(paths))),
            None
        );
    }

    #[test]
    fn a_query_the_index_refused_is_unsearchable_not_a_silent_miss() {
        for error in [SearchError::InvalidQuery, SearchError::CouldNotStart] {
            assert_eq!(
                empty_state_for_query(Err(error)),
                Some(FileEmptyState::Unsearchable)
            );
        }
    }

    #[test]
    fn every_search_error_variant_maps_to_exactly_one_state() {
        // Exhaustiveness is enforced by the compiler in `empty_state_for_scope`;
        // this walks every variant so a newly added one is exercised here too.
        for error in [
            SearchError::InvalidScope,
            SearchError::IndexUnavailable,
            SearchError::IndexStatusUnknown,
            SearchError::InvalidQuery,
            SearchError::CouldNotStart,
        ] {
            let _state = empty_state_for_scope(error);
        }
    }

    #[test]
    fn every_state_has_a_nonempty_headline() {
        for state in [
            FileEmptyState::Gathering,
            FileEmptyState::NoMatches,
            FileEmptyState::IndexDisabled,
            FileEmptyState::ProbeInconclusive,
            FileEmptyState::Unsearchable,
        ] {
            assert_ne!(state.headline(), "");
        }
    }
}
