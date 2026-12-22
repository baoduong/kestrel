//! `Snippet.keyword` in data-model.md is optional and unique only when assigned.

use rusqlite::{OptionalExtension, Row, TransactionBehavior, params};

use crate::{Store, StoreError};

// Generate a version 4 UUID, including its version and variant bits, on every insert.
pub(crate) const SCHEMA: &str = "CREATE TABLE snippets (
    id TEXT PRIMARY KEY DEFAULT (lower(hex(randomblob(4)) || '-' || hex(randomblob(2)) ||
        '-4' || substr(hex(randomblob(2)),2) || '-' || substr('89ab',(random() & 3)+1,1) ||
        substr(hex(randomblob(2)),2) || '-' || hex(randomblob(6)))),
    name TEXT NOT NULL CHECK(name <> ''), body TEXT NOT NULL,
    keyword TEXT, group_label TEXT,
    created_at INTEGER NOT NULL DEFAULT (unixepoch()), updated_at INTEGER NOT NULL DEFAULT (unixepoch())
) STRICT;
CREATE UNIQUE INDEX snippets_keyword ON snippets(keyword) WHERE keyword IS NOT NULL";

#[derive(Debug, PartialEq, Eq)]
pub struct Snippet {
    pub id: String,
    pub name: String,
    pub body: String,
    pub keyword: Option<String>,
    pub group_label: Option<String>,
    pub created_at: i64,
    pub updated_at: i64,
}

#[derive(Debug, Clone, Copy)]
pub struct SnippetDraft<'a> {
    pub name: &'a str,
    pub body: &'a str,
    pub keyword: Option<&'a str>,
    pub group_label: Option<&'a str>,
}

impl Snippet {
    fn from_row(row: &Row<'_>) -> rusqlite::Result<Self> {
        Ok(Self {
            id: row.get("id")?,
            name: row.get("name")?,
            body: row.get("body")?,
            keyword: row.get("keyword")?,
            group_label: row.get("group_label")?,
            created_at: row.get("created_at")?,
            updated_at: row.get("updated_at")?,
        })
    }
}

impl Store {
    /// # Errors
    /// Rejects invalid names or keywords, names any conflicting snippet, and reports database errors.
    pub fn create_snippet(&mut self, draft: SnippetDraft<'_>) -> Result<Snippet, StoreError> {
        self.save_snippet(None, draft)
    }

    /// # Errors
    /// As for creation; also rejects a missing snippet.
    pub fn update_snippet(
        &mut self,
        id: &str,
        draft: SnippetDraft<'_>,
    ) -> Result<Snippet, StoreError> {
        self.save_snippet(Some(id), draft)
    }

    fn save_snippet(
        &mut self,
        id: Option<&str>,
        draft: SnippetDraft<'_>,
    ) -> Result<Snippet, StoreError> {
        if draft.name.is_empty() {
            return Err(StoreError::InvalidSnippetName);
        }
        if draft
            .keyword
            .is_some_and(|k| k.chars().nth(1).is_none() || k.contains(char::is_whitespace))
        {
            return Err(StoreError::InvalidSnippetKeyword);
        }
        // Reserve the writer before checking ownership so another save cannot claim the keyword first.
        let tx = self
            .conn
            .transaction_with_behavior(TransactionBehavior::Immediate)?;
        if let Some(keyword) = draft.keyword
            && let Some(name) = tx
                .query_row(
                    "SELECT name FROM snippets WHERE keyword=?1 AND id IS NOT ?2",
                    params![keyword, id],
                    |row| row.get(0),
                )
                .optional()?
        {
            return Err(StoreError::DuplicateSnippetKeyword {
                keyword: keyword.into(),
                name,
            });
        }
        // Expansion fires the moment a keyword completes, so if one keyword is
        // a prefix of another the shorter always wins and the longer can never
        // be typed. Comparison happens here rather than in SQL because LIKE
        // would treat a '%' or '_' inside a keyword as a wildcard.
        if let Some(keyword) = draft.keyword {
            let mut stmt = tx.prepare(
                "SELECT keyword, name FROM snippets WHERE keyword IS NOT NULL AND id IS NOT ?1",
            )?;
            let clash = stmt
                .query_map(params![id], |row| {
                    Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?))
                })?
                .collect::<rusqlite::Result<Vec<_>>>()?
                .into_iter()
                .find(|(existing, _)| {
                    existing.starts_with(keyword) || keyword.starts_with(existing.as_str())
                });
            if let Some((existing, name)) = clash {
                drop(stmt);
                return Err(StoreError::ShadowedSnippetKeyword {
                    keyword: keyword.into(),
                    existing,
                    name,
                });
            }
        }
        let row = if let Some(id) = id {
            tx.query_row(
                "UPDATE snippets SET name=?1,body=?2,keyword=?3,group_label=?4,updated_at=unixepoch() WHERE id=?5 RETURNING *",
                params![draft.name, draft.body, draft.keyword, draft.group_label, id], Snippet::from_row,
            ).optional()?.ok_or_else(|| StoreError::SnippetNotFound(id.into()))?
        } else {
            tx.query_row(
                "INSERT INTO snippets(name,body,keyword,group_label) VALUES(?1,?2,?3,?4) RETURNING *",
                params![draft.name, draft.body, draft.keyword, draft.group_label], Snippet::from_row,
            )?
        };
        tx.commit()?;
        Ok(row)
    }

    /// # Errors
    /// Returns a database error if the snippet cannot be read.
    pub fn snippet(&self, id: &str) -> Result<Option<Snippet>, StoreError> {
        Ok(self
            .conn
            .query_row(
                "SELECT * FROM snippets WHERE id=?1",
                [id],
                Snippet::from_row,
            )
            .optional()?)
    }

    /// # Errors
    /// Returns a database error if the snippets cannot be read.
    pub fn list_snippets(&self) -> Result<Vec<Snippet>, StoreError> {
        let mut stmt = self
            .conn
            .prepare("SELECT * FROM snippets ORDER BY name,id")?;
        Ok(stmt
            .query_map([], Snippet::from_row)?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// Leaves the keyword with the original snippet.
    ///
    /// # Errors
    /// Rejects a missing source and reports database errors.
    pub fn duplicate_snippet(&self, id: &str) -> Result<Snippet, StoreError> {
        self.conn.query_row(
            "INSERT INTO snippets(name,body,group_label) SELECT name,body,group_label FROM snippets WHERE id=?1 RETURNING *",
            [id], Snippet::from_row,
        ).optional()?.ok_or_else(|| StoreError::SnippetNotFound(id.into()))
    }

    /// # Errors
    /// Rejects a missing snippet and reports database errors.
    pub fn delete_snippet(&self, id: &str) -> Result<(), StoreError> {
        if self
            .conn
            .execute("DELETE FROM snippets WHERE id=?1", [id])?
            == 0
        {
            return Err(StoreError::SnippetNotFound(id.into()));
        }
        Ok(())
    }
}
