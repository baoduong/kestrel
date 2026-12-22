use std::collections::HashSet;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ItemId {
    App(String),
    Command(String),
    Snippet(String),
    Quicklink(String),
    File(String),
    Extension { ext: String, cmd: String },
}

#[derive(Clone, Debug)]
pub struct SearchableItem {
    pub id: ItemId,
    pub title: String,
    pub subtitle: Option<String>,
    pub keywords: Vec<String>,
}

#[derive(Debug, Default)]
pub struct Corpus(Vec<SearchableItem>);

#[derive(Debug, PartialEq, Eq)]
pub enum CorpusError {
    EmptyTitle(ItemId),
    DuplicateId(ItemId),
}

impl TryFrom<Vec<SearchableItem>> for Corpus {
    type Error = CorpusError;

    fn try_from(items: Vec<SearchableItem>) -> Result<Self, Self::Error> {
        let mut ids = HashSet::new();
        for item in &items {
            // data-model.md: SearchableItem.title must be non-empty.
            if item.title.is_empty() {
                return Err(CorpusError::EmptyTitle(item.id.clone()));
            }
            // data-model.md: SearchableItem.id must be unique within this corpus.
            if !ids.insert(&item.id) {
                return Err(CorpusError::DuplicateId(item.id.clone()));
            }
        }
        Ok(Self(items))
    }
}

impl Corpus {
    #[must_use]
    pub fn items(&self) -> &[SearchableItem] {
        &self.0
    }
}

/// What the owner has chosen never to see in results (FR-014).
///
/// Matching is on strings rather than paths so this crate stays free of the
/// filesystem and remains testable with no machine state.
#[derive(Debug, Default, Clone)]
pub struct Exclusions {
    ids: HashSet<String>,
    folders: Vec<String>,
}

impl Exclusions {
    #[must_use]
    pub fn new(ids: Vec<String>, folders: Vec<String>) -> Self {
        Self {
            ids: ids.into_iter().collect(),
            // A trailing separator keeps "/Applications/Old" from excluding
            // "/Applications/Older", which a bare prefix test would.
            folders: folders
                .into_iter()
                .map(|f| if f.ends_with('/') { f } else { format!("{f}/") })
                .collect(),
        }
    }

    #[must_use]
    pub fn is_empty(&self) -> bool {
        self.ids.is_empty() && self.folders.is_empty()
    }

    /// `location` is where the item lives, used only for folder matching.
    #[must_use]
    pub fn excludes(&self, id: &ItemId, location: &str) -> bool {
        let named = match id {
            ItemId::App(name)
            | ItemId::Command(name)
            | ItemId::Snippet(name)
            | ItemId::Quicklink(name)
            | ItemId::File(name) => name.as_str(),
            ItemId::Extension { ext, .. } => ext.as_str(),
        };

        self.ids.contains(named)
            || self
                .folders
                .iter()
                .any(|f| location.starts_with(f.as_str()))
    }
}

#[cfg(test)]
mod exclusion_tests {
    use super::{Exclusions, ItemId};

    #[test]
    fn excludes_by_identifier() {
        let rules = Exclusions::new(vec!["com.example.hidden".into()], Vec::new());
        assert!(rules.excludes(
            &ItemId::App("com.example.hidden".into()),
            "/Applications/X.app"
        ));
        assert!(!rules.excludes(
            &ItemId::App("com.example.shown".into()),
            "/Applications/X.app"
        ));
    }

    #[test]
    fn excludes_by_folder_without_catching_siblings() {
        let rules = Exclusions::new(Vec::new(), vec!["/Applications/Old".into()]);
        assert!(rules.excludes(&ItemId::App("a".into()), "/Applications/Old/Thing.app"));
        assert!(
            !rules.excludes(&ItemId::App("b".into()), "/Applications/Older/Thing.app"),
            "a bare prefix test would wrongly exclude the sibling folder"
        );
    }

    #[test]
    fn empty_rules_exclude_nothing() {
        let rules = Exclusions::default();
        assert!(rules.is_empty());
        assert!(!rules.excludes(&ItemId::App("anything".into()), "/Applications/X.app"));
    }
}
