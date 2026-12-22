use kestrel_core::corpus::{Corpus, Exclusions, IconRef, ItemId, ItemSource, SearchableItem};
use kestrel_core::matcher::Matcher;
use kestrel_core::ranking::UsageHistory;
use kestrel_core::snippets::{SnippetContext, resolve};
use kestrel_store::Store;

fn main() {
    let store = Store::open().expect("store");
    let snippets = store.list_snippets().expect("list");
    println!("{} snippets stored", snippets.len());

    let items: Vec<SearchableItem> = snippets
        .iter()
        .map(|s| SearchableItem {
            id: ItemId::Snippet(s.id.clone()),
            title: s.name.clone(),
            subtitle: None,
            keywords: s.keyword.clone().into_iter().collect(),
            icon: IconRef::SystemSymbol("doc.text".into()),
            source: ItemSource::Snippet,
            actions: Vec::new(),
        })
        .collect();
    let corpus = Corpus::try_from(items).expect("corpus");
    let mut m = Matcher::default();
    let usage = UsageHistory::new();

    for q in ["ema", "chao", "@@"] {
        let hits = m.search(&corpus, q, &usage, 0, None);
        let names: Vec<_> = hits
            .iter()
            .filter_map(|h| {
                let ItemId::Snippet(id) = &h.item_id else {
                    return None;
                };
                snippets
                    .iter()
                    .find(|s| &s.id == id)
                    .map(|s| s.name.as_str())
            })
            .collect();
        println!("  '{q}' -> {names:?}");
    }

    let ctx = SnippetContext {
        date: "22 Dec 2026",
        time: "11:30",
        clipboard: "CLIP",
    };
    for s in &snippets {
        let r = resolve(&s.body, &ctx);
        println!(
            "  {:<10} caret@{:<3} {:?}",
            s.name,
            r.caret_utf16,
            r.text.lines().next().unwrap_or("")
        );
    }
    let _ = Exclusions::default();
}
