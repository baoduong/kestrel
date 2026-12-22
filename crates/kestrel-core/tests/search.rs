use kestrel_core::{
    corpus::{Corpus, CorpusError, IconRef, ItemId, ItemSource, SearchableItem},
    matcher::{MatchTier, Matcher},
    ranking::{UsageHistory, UsageRecord, bump, decay},
};

fn item(title: &str) -> SearchableItem {
    SearchableItem {
        id: ItemId::Command(title.into()),
        title: title.into(),
        subtitle: None,
        keywords: Vec::new(),
        icon: IconRef::SystemSymbol("gear".into()),
        source: ItemSource::System,
        actions: Vec::new(),
    }
}

#[test]
fn tier_wins_even_when_the_scattered_result_has_the_highest_score() {
    let scattered = item("Calendar");
    let alias = item("Planner");
    let corpus = Corpus::try_from(vec![
        scattered.clone(),
        item("Color Lab"),
        item("Clock"),
        alias.clone(),
        item("CL"),
    ])
    .unwrap();
    let history = UsageHistory::from([(
        String::new(),
        [(
            scattered.id,
            UsageRecord {
                score: 1_000_000.0,
                last_used_at: 10,
            },
        )]
        .into(),
    )]);
    let hits = Matcher::default().search(&corpus, "cl", &history, 10, Some(&alias.id));
    assert_eq!(
        hits.iter().map(|hit| hit.tier).collect::<Vec<_>>(),
        [
            MatchTier::Exact,
            MatchTier::Alias,
            MatchTier::Prefix,
            MatchTier::WordBoundary,
            MatchTier::Scattered
        ]
    );
    assert!(hits[4].final_score > hits[0].final_score);
    assert_eq!(hits[4].indices, [0, 2]);
    assert_eq!(hits[1].indices, [0_u32; 0]);
}

#[test]
fn decay_and_selection_use_elapsed_unix_seconds() {
    let start = 1_800_000_000;
    for (elapsed, expected) in [(-1, 8.0), (0, 8.0), (604_800, 4.0), (1_209_600, 2.0)] {
        assert!((decay(8.0, start, start + elapsed) - expected).abs() < f32::EPSILON);
        assert!((bump(8.0, start, start + elapsed) - (expected + 1.0)).abs() < f32::EPSILON);
    }
}

#[test]
fn empty_query_returns_every_item_with_stable_title_ties() {
    let mut second = item("A");
    second.id = ItemId::App("a.bundle".into());
    let corpus = Corpus::try_from(vec![item("Z"), second.clone(), item("A")]).unwrap();
    let hits = Matcher::default().search(&corpus, "", &UsageHistory::new(), 0, None);
    assert!(hits.iter().all(|h| h.indices.is_empty()));
    assert_eq!(
        hits.into_iter().map(|h| h.item_id).collect::<Vec<_>>(),
        [second.id, item("A").id, item("Z").id]
    );
}

#[test]
fn changing_queries_replaces_highlights_even_for_unicode_and_hidden_keywords() {
    let mut entry = item("🦀 Éditeur");
    entry.keywords.push("Writer".into());
    entry.subtitle = Some("Invisible".into());
    let corpus = Corpus::try_from(vec![entry]).unwrap();
    let history = UsageHistory::new();
    let mut matcher = Matcher::default();
    let unicode = matcher.search(&corpus, "édi", &history, 0, None);
    assert_eq!(unicode[0].indices, [2, 3, 4]);
    assert_eq!(unicode[0].tier, MatchTier::WordBoundary);
    let keyword = matcher.search(&corpus, "writ", &history, 0, None);
    assert_eq!(keyword[0].tier, MatchTier::Prefix);
    assert_eq!(keyword[0].indices, [0_u32; 0]);
    assert!(
        matcher
            .search(&corpus, "invisible", &history, 0, None)
            .is_empty()
    );
}

#[test]
fn exact_query_pins_the_latest_selection_only_within_its_tier() {
    let global = item("Cart");
    let learned = item("Cargo");
    let corpus = Corpus::try_from(vec![learned.clone(), global.clone(), item("Ca")]).unwrap();
    let frequent = UsageRecord {
        score: 500.0,
        last_used_at: 10,
    };
    let recent = UsageRecord {
        score: 1.0,
        last_used_at: 11,
    };
    let history = UsageHistory::from([
        (String::new(), [(global.id.clone(), frequent)].into()),
        (
            "ca".into(),
            [(global.id.clone(), frequent), (learned.id.clone(), recent)].into(),
        ),
    ]);
    let mut matcher = Matcher::default();
    let hits = matcher.search(&corpus, "ca", &history, 11, None);
    assert_eq!(hits[0].tier, MatchTier::Exact);
    assert_eq!(hits[1].item_id, learned.id);
    assert_eq!(
        matcher.search(&corpus, "car", &history, 11, None)[0].item_id,
        global.id
    );
}

#[test]
fn invalid_items_cannot_enter_the_corpus() {
    assert_eq!(
        Corpus::try_from(vec![item("")]).unwrap_err(),
        CorpusError::EmptyTitle(item("").id)
    );
    assert_eq!(
        Corpus::try_from(vec![item("A"), item("A")]).unwrap_err(),
        CorpusError::DuplicateId(item("A").id)
    );
}
