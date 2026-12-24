use std::collections::HashSet;
use std::path::PathBuf;

#[derive(Clone, Debug, Eq, Hash, Ord, PartialEq, PartialOrd)]
pub enum ItemId {
    App(String),
    Command(String),
    Snippet(String),
    Quicklink(String),
    File(String),
    Extension { ext: String, cmd: String },
}

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
pub enum Action {
    Open,
    Run,
    Insert,
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum ItemSource {
    Application,
    System,
    Snippet,
    Quicklink,
    Extension(String),
}

#[derive(Clone, Debug, Eq, PartialEq)]
pub enum IconRef {
    BundlePath(PathBuf),
    CachedFile(PathBuf),
    SystemSymbol(String),
    ExtensionProvided(PathBuf),
}

#[derive(Clone, Debug)]
pub struct SearchableItem {
    pub id: ItemId,
    pub title: String,
    pub subtitle: Option<String>,
    pub keywords: Vec<String>,
    pub icon: IconRef,
    pub source: ItemSource,
    /// Return invokes the first action; the menu offers the remaining actions in order.
    pub actions: Vec<Action>,
}

impl SearchableItem {
    #[must_use]
    /// A command an extension declared.
    ///
    /// `subtitle` and `keywords` come from the manifest, which has always
    /// carried them: the contract calls keywords "additional match text"
    /// and the parser validates them. This threw both away, so an
    /// extension could declare every keyword it liked and none of them
    /// ever matched anything.
    pub fn extension_command(
        ext: &str,
        cmd: &str,
        title: &str,
        subtitle: Option<String>,
        keywords: Vec<String>,
    ) -> Self {
        Self {
            id: ItemId::Extension {
                ext: ext.to_owned(),
                cmd: cmd.to_owned(),
            },
            title: title.to_owned(),
            subtitle,
            keywords,
            icon: IconRef::SystemSymbol("puzzlepiece.extension".into()),
            source: ItemSource::Extension(ext.to_owned()),
            actions: vec![Action::Run],
        }
    }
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
mod tests {
    use super::{Action, Corpus, ItemId, ItemSource, SearchableItem};
    use crate::{matcher::Matcher, ranking::UsageHistory};

    #[test]
    fn an_extension_commands_declared_keywords_are_what_find_it() {
        // The manifest has always carried keywords and a subtitle, the
        // contract calls keywords "additional match text", and the parser
        // validates them. This constructor dropped both on the floor, so a
        // command could declare every keyword it liked and be findable by
        // none of them — which is how a note command declaring "ghi" lost
        // to "Toggle Hidden Files".
        let corpus = Corpus::try_from(vec![SearchableItem::extension_command(
            "dev.example.notes",
            "new-note",
            "New Note",
            Some("Write what you type".to_owned()),
            vec!["ghi".to_owned(), "jot".to_owned()],
        )])
        .unwrap();

        for query in ["ghi", "jot"] {
            let hits = Matcher::default().search(&corpus, query, &UsageHistory::new(), 0, None);
            assert_eq!(
                hits.len(),
                1,
                "a declared keyword must find the command that declared it: {query}"
            );
        }
        assert_eq!(
            corpus.items()[0].subtitle.as_deref(),
            Some("Write what you type")
        );
    }

    #[test]
    fn an_extension_command_identifies_its_owner_and_runs_on_return() {
        let item = SearchableItem::extension_command(
            "vn.example.weather",
            "forecast",
            "Dự báo",
            None,
            Vec::new(),
        );

        assert_eq!(
            item.source,
            ItemSource::Extension("vn.example.weather".into())
        );
        assert_eq!(item.actions.first(), Some(&Action::Run));
    }

    #[test]
    fn both_extensions_remain_findable_when_their_commands_share_a_vietnamese_title_and_id() {
        let owners = ["vn.example.weather", "vn.example.calendar"];
        let title = "Dự báo thời tiết";
        let corpus = Corpus::try_from(
            owners
                .map(|ext| {
                    SearchableItem::extension_command(ext, "forecast", title, None, Vec::new())
                })
                .to_vec(),
        )
        .unwrap();

        let hits = Matcher::default().search(&corpus, title, &UsageHistory::new(), 0, None);

        assert_eq!(hits.len(), 2);
        for ext in owners {
            let id = ItemId::Extension {
                ext: ext.into(),
                cmd: "forecast".into(),
            };
            assert!(hits.iter().any(|hit| hit.item_id == id));
            assert_eq!(
                corpus
                    .items()
                    .iter()
                    .find(|item| item.id == id)
                    .unwrap()
                    .title,
                title
            );
        }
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
