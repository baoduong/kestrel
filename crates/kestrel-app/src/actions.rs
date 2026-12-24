use super::{Activation, Command, Hit, extensions};
use kestrel_ui::actions::ActionMenu;

#[derive(Clone, Copy)]
pub(super) enum Choice {
    Shortcut(Command),
    Declared(usize),
}

pub(super) struct ExtensionItem {
    pub(super) ext: String,
    pub(super) cmd: String,
    item: String,
    actions: Vec<(String, String)>,
}

impl ExtensionItem {
    pub(super) fn new(ext: &str, cmd: &str, item: &kestrel_ext::protocol::Item) -> Self {
        let primary = item.primary_action();
        let actions = primary
            .into_iter()
            .chain(
                item.actions
                    .iter()
                    .filter(|action| !primary.is_some_and(|first| std::ptr::eq(first, *action))),
            )
            .map(|action| (action.title.clone(), action.id.clone()))
            .collect();
        Self {
            ext: ext.to_owned(),
            cmd: cmd.to_owned(),
            item: item.id.clone(),
            actions,
        }
    }

    pub(super) fn activation(&self, index: usize) -> Activation {
        let Some((_, action)) = self.actions.get(index) else {
            return Activation::StayOpen;
        };
        Activation::RunExtensionAction {
            ext: self.ext.clone(),
            cmd: self.cmd.clone(),
            invocation: extensions::Invocation::Action {
                item: self.item.clone(),
                action: action.clone(),
            },
        }
    }
}

impl Hit {
    pub(super) fn has_actions(&self) -> bool {
        match self {
            Self::Header => false,
            Self::ExtensionItem(item) => !item.actions.is_empty(),
            _ => true,
        }
    }

    pub(super) fn action_menu(&self, pinned: Option<bool>) -> Option<ActionMenu<Choice>> {
        let shortcut = |title: &str, key| (title.to_owned(), Choice::Shortcut(key));
        let entries = match self {
            Self::Header => Vec::new(),
            Self::ExtensionItem(item) => item
                .actions
                .iter()
                .enumerate()
                .map(|(i, (title, _))| (title.clone(), Choice::Declared(i)))
                .collect(),
            Self::Calculation { .. } => vec![
                shortcut("Copy", Command::CopyAnswer),
                shortcut("Replace Selection", Command::ReplaceSelection),
            ],
            Self::File(_)
            | Self::SearchFiles
            | Self::Preferences
            | Self::Application(_)
            | Self::Quicklink { .. }
            | Self::Snippet { .. }
            | Self::SystemCommand(_)
            | Self::ExtensionCommand { .. } => {
                let mut entries = vec![shortcut("Open", Command::Activate)];
                if let Some(pinned) = pinned {
                    entries.push(shortcut(
                        if pinned { "Unpin" } else { "Pin" },
                        Command::ToggleFavorite,
                    ));
                }
                entries
            }
        };
        ActionMenu::new(entries)
    }
}
