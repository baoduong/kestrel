use std::{collections::HashSet, fmt};

use serde::{
    Deserialize, Deserializer, Serialize,
    de::{Error, IgnoredAny, SeqAccess, Visitor},
};

#[derive(Debug, Deserialize, Serialize)]
pub struct Item {
    pub id: String,
    pub title: String,
    pub subtitle: Option<String>,
    pub icon: Option<Icon>,
    #[serde(default)]
    pub actions: Vec<Action>,
}

#[derive(Debug, Deserialize, Serialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Icon {
    File { path: String },
    Symbol { name: String },
}

#[derive(Debug, Deserialize, Serialize)]
pub struct Action {
    pub id: String,
    pub title: String,
    #[serde(default)]
    pub primary: bool,
}

impl Item {
    #[must_use]
    pub fn primary_action(&self) -> Option<&Action> {
        self.actions
            .iter()
            .find(|a| a.primary)
            .or_else(|| self.actions.first())
    }
}

#[derive(Debug, Serialize)]
#[serde(transparent)]
pub struct Items(Vec<Item>);

impl Items {
    #[must_use]
    pub fn as_slice(&self) -> &[Item] {
        &self.0
    }
}

impl<'de> Deserialize<'de> for Items {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        struct Limited;
        impl<'de> Visitor<'de> for Limited {
            type Value = Items;
            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("an array of result items")
            }
            fn visit_seq<A: SeqAccess<'de>>(self, mut seq: A) -> Result<Items, A::Error> {
                let mut items = Vec::new();
                let mut ids = HashSet::new();
                while items.len() < 200 {
                    let Some(item) = seq.next_element::<Item>()? else {
                        return Ok(Items(items));
                    };
                    if !ids.insert(item.id.clone()) {
                        return Err(A::Error::custom("duplicate result item ID"));
                    }
                    items.push(item);
                }
                if seq.next_element::<IgnoredAny>()?.is_some() {
                    eprintln!("kestrel: truncated extension results to 200 items");
                    while seq.next_element::<IgnoredAny>()?.is_some() {}
                }
                Ok(Items(items))
            }
        }
        d.deserialize_seq(Limited)
    }
}

#[derive(Debug, Serialize)]
#[serde(tag = "kind", rename_all = "kebab-case")]
pub enum Effect {
    None,
    OpenUrl { url: String },
    OpenPath { path: String },
    CopyText { text: String },
    PasteText { text: String },
    ShowItems { items: Items },
    ShowMessage { message: String },
}

impl<'de> Deserialize<'de> for Effect {
    fn deserialize<D: Deserializer<'de>>(d: D) -> Result<Self, D::Error> {
        // An internally tagged derive buffers every field before dispatch, including all show-items rows.
        #[derive(Deserialize)]
        #[serde(rename_all = "kebab-case")]
        enum Kind {
            None,
            OpenUrl,
            OpenPath,
            CopyText,
            PasteText,
            ShowItems,
            ShowMessage,
        }
        #[derive(Deserialize)]
        struct Fields {
            kind: Kind,
            url: Option<String>,
            path: Option<String>,
            text: Option<String>,
            items: Option<Items>,
            message: Option<String>,
        }
        let f = Fields::deserialize(d)?;
        Ok(match f.kind {
            Kind::None => Self::None,
            Kind::OpenUrl => Self::OpenUrl {
                url: f.url.ok_or_else(|| D::Error::missing_field("url"))?,
            },
            Kind::OpenPath => Self::OpenPath {
                path: f.path.ok_or_else(|| D::Error::missing_field("path"))?,
            },
            Kind::CopyText => Self::CopyText {
                text: f.text.ok_or_else(|| D::Error::missing_field("text"))?,
            },
            Kind::PasteText => Self::PasteText {
                text: f.text.ok_or_else(|| D::Error::missing_field("text"))?,
            },
            Kind::ShowItems => Self::ShowItems {
                items: f.items.ok_or_else(|| D::Error::missing_field("items"))?,
            },
            Kind::ShowMessage => Self::ShowMessage {
                message: f
                    .message
                    .ok_or_else(|| D::Error::missing_field("message"))?,
            },
        })
    }
}
