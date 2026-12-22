use std::{collections::HashMap, time::Duration};

use crate::{corpus::ItemId, matcher::MatchResult};

#[must_use]
pub fn decay(score: f32, last_used_at: i64, now: i64) -> f32 {
    // data-model.md: UsageRecord.score is the weight at UsageRecord.last_used_at (Unix seconds).
    // A clock adjustment into the past must not amplify a selection.
    let elapsed = Duration::from_secs(now.max(last_used_at).abs_diff(last_used_at));
    score * (-elapsed.as_secs_f32() / 604_800.0).exp2()
}

#[must_use]
pub fn bump(score: f32, last_used_at: i64, now: i64) -> f32 {
    decay(score, last_used_at, now) + 1.0
}

#[must_use]
pub fn final_score(match_score: f32, usage: f32) -> f32 {
    match_score * (1.0 + usage.ln_1p())
}

#[derive(Clone, Copy, Debug)]
pub struct UsageRecord {
    pub score: f32,
    pub last_used_at: i64,
}

// data-model.md: UsageRecord.query is empty for global frecency; other keys are exact queries.
pub type UsageHistory = HashMap<String, HashMap<ItemId, UsageRecord>>;

pub(crate) fn rank(rows: &mut [(&str, MatchResult)], usage: &UsageHistory, query: &str, now: i64) {
    let global = usage.get("");
    let selections = usage.get(query).filter(|_| !query.is_empty());
    let mut latest = None;
    for (index, (_, result)) in rows.iter_mut().enumerate() {
        let weight = global
            .and_then(|rows| rows.get(&result.item_id))
            .map_or(0.0, |row| decay(row.score, row.last_used_at, now));
        result.final_score = final_score(result.score / f32::from(u16::MAX), weight);
        let Some(row) = selections.and_then(|rows| rows.get(&result.item_id)) else {
            continue;
        };
        if latest.is_none_or(|(time, _)| row.last_used_at > time) {
            latest = Some((row.last_used_at, index));
        }
    }
    if let Some((_, index)) = latest {
        // The learned selection wins within its tier, even against high global usage.
        rows[index].1.final_score = f32::MAX;
    }
    rows.sort_by(|(at, a), (bt, b)| {
        b.tier
            .cmp(&a.tier)
            .then_with(|| b.final_score.total_cmp(&a.final_score))
            .then_with(|| at.cmp(bt))
    });
}
