use nucleo_matcher::{
    Utf32String,
    pattern::{Atom, AtomKind, CaseMatching, Normalization},
};

use crate::{
    corpus::{Corpus, ItemId},
    ranking::{self, UsageHistory},
};

#[derive(Clone, Copy, Debug, Eq, Ord, PartialEq, PartialOrd)]
pub enum MatchTier {
    Scattered,
    WordBoundary,
    Prefix,
    Alias,
    Exact,
}

#[derive(Debug)]
pub struct MatchResult {
    pub item_id: ItemId,
    pub tier: MatchTier,
    pub score: f32,
    pub final_score: f32,
    /// Title grapheme positions. A keyword or alias alone has no visible highlight.
    pub indices: Vec<u32>,
}

#[derive(Default)]
pub struct Matcher(nucleo_matcher::Matcher);

impl Matcher {
    /// `alias` is the target of an exact alias lookup for this query, if any.
    pub fn search(
        &mut self,
        corpus: &Corpus,
        query: &str,
        usage: &UsageHistory,
        now: i64,
        alias: Option<&ItemId>,
    ) -> Vec<MatchResult> {
        let fuzzy = Atom::new(
            query,
            CaseMatching::Ignore,
            Normalization::Smart,
            AtomKind::Fuzzy,
            false,
        );
        let mut prefix = fuzzy.clone();
        prefix.kind = AtomKind::Prefix;
        let mut rows = Vec::new();
        for item in corpus.items() {
            let hit = if query.is_empty() {
                // A neutral, positive base lets global usage order the unfiltered corpus.
                Some((MatchTier::Scattered, 1, Vec::new()))
            } else {
                let mut best = self.match_text(&item.title, &prefix, &fuzzy);
                for keyword in &item.keywords {
                    let Some((tier, score, _)) = self.match_text(keyword, &prefix, &fuzzy) else {
                        continue;
                    };
                    if best
                        .as_ref()
                        .is_none_or(|(t, s, _)| (tier, score) > (*t, *s))
                    {
                        best = Some((tier, score, Vec::new()));
                    }
                }
                if alias == Some(&item.id) {
                    let (tier, score, indices) = best.unwrap_or((MatchTier::Alias, 1, Vec::new()));
                    Some((tier.max(MatchTier::Alias), score, indices))
                } else {
                    best
                }
            };
            if let Some((tier, score, indices)) = hit {
                rows.push((
                    item.title.as_str(),
                    MatchResult {
                        item_id: item.id.clone(),
                        tier,
                        score: f32::from(score),
                        final_score: 0.0,
                        indices,
                    },
                ));
            }
        }
        ranking::rank(&mut rows, usage, query, now);
        rows.into_iter().map(|(_, result)| result).collect()
    }

    fn match_text(
        &mut self,
        text: &str,
        prefix: &Atom,
        fuzzy: &Atom,
    ) -> Option<(MatchTier, u16, Vec<u32>)> {
        let text = Utf32String::from(text);
        let text = text.slice(..);
        let mut indices = Vec::new();
        if let Some(score) = prefix.indices(text, &mut self.0, &mut indices) {
            if indices.first() == Some(&0) {
                let tier = if indices.len() == text.len() {
                    MatchTier::Exact
                } else {
                    MatchTier::Prefix
                };
                return Some((tier, score, indices));
            }
            indices.clear();
        }
        let score = fuzzy.indices(text, &mut self.0, &mut indices)?;
        // Each new run must start a word; gaps inside words are scattered matches.
        let boundary = indices.iter().enumerate().all(|(n, &i)| {
            i == 0
                || (n > 0 && indices[n - 1] == i - 1)
                || !text.get(i - 1).is_alphanumeric()
                || (text.get(i - 1).is_lowercase() && text.get(i).is_uppercase())
        });
        Some((
            if boundary {
                MatchTier::WordBoundary
            } else {
                MatchTier::Scattered
            },
            score,
            indices,
        ))
    }
}
