use rusqlite::{Connection, Transaction, TransactionBehavior, functions::FunctionFlags, params};

use crate::{Store, StoreError};

pub(crate) const SCHEMA: &str = "CREATE TABLE usage (
    item_id TEXT NOT NULL, query TEXT NOT NULL, score TEXT NOT NULL,
    last_used_at TEXT NOT NULL, PRIMARY KEY(item_id, query)
) STRICT;
CREATE INDEX usage_query ON usage(query)";

#[derive(Debug, PartialEq)]
pub struct UsageRecord {
    pub item_id: String,
    pub query: String,
    pub score: f64,
    pub last_used_at: i64,
}

pub(crate) fn register_decay(conn: &Connection) -> rusqlite::Result<()> {
    conn.create_scalar_function(
        "decayed",
        2,
        FunctionFlags::SQLITE_DETERMINISTIC | FunctionFlags::SQLITE_UTF8,
        |ctx| {
            let score: f64 = ctx.get(0)?;
            let elapsed: f64 = ctx.get(1)?;
            Ok(score * (-elapsed.max(0.0) / 604_800.0).exp2())
        },
    )
}

impl Store {
    /// `now` is Unix time in seconds. The global key also represents an empty query.
    ///
    /// # Errors
    /// Any database failure rolls back both scores and pruning.
    pub fn record_selection(&self, item_id: &str, query: &str, now: i64) -> Result<(), StoreError> {
        // &self through new_unchecked, so the launcher can share one Store
        // behind an Rc the way every window and section already does. What
        // is given up is the compile-time guarantee against nesting, and
        // nothing here opens a second transaction.
        let tx = Transaction::new_unchecked(&self.conn, TransactionBehavior::Deferred)?;
        for key in std::iter::once("").chain((!query.is_empty()).then_some(query)) {
            tx.execute(
                "INSERT INTO usage VALUES(?1,?2,'1',?3)
                ON CONFLICT(item_id,query) DO UPDATE SET
                  score=1 + decayed(CAST(score AS REAL), ?3 - CAST(last_used_at AS INTEGER)),
                  last_used_at=excluded.last_used_at",
                params![item_id, key, now],
            )?;
        }
        tx.execute("DELETE FROM usage WHERE decayed(CAST(score AS REAL), ?1 - CAST(last_used_at AS INTEGER)) < 0.01", [now])?;
        tx.commit()?;
        Ok(())
    }

    /// # Errors
    /// Returns a database error if the exact-query records cannot be read.
    pub fn usage_for_query(&self, query: &str) -> Result<Vec<UsageRecord>, StoreError> {
        let mut stmt = self.conn.prepare("SELECT item_id, query, CAST(score AS REAL), CAST(last_used_at AS INTEGER) FROM usage WHERE query=?1")?;
        Ok(stmt
            .query_map([query], |r| {
                Ok(UsageRecord {
                    item_id: r.get(0)?,
                    query: r.get(1)?,
                    score: r.get(2)?,
                    last_used_at: r.get(3)?,
                })
            })?
            .collect::<rusqlite::Result<_>>()?)
    }

    /// # Errors
    /// Returns a database error if the reset cannot be committed.
    pub fn clear_usage(&self) -> Result<(), StoreError> {
        self.conn.execute("DELETE FROM usage", [])?;
        Ok(())
    }
}
