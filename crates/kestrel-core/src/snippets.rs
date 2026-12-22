#[derive(Clone, Copy, Debug)]
pub struct SnippetContext<'a> {
    pub date: &'a str,
    pub time: &'a str,
    pub clipboard: &'a str,
}

#[derive(Debug, PartialEq, Eq)]
pub struct ResolvedSnippet {
    pub text: String,
    pub caret_utf16: usize,
}

#[must_use]
pub fn resolve(body: &str, context: &SnippetContext<'_>) -> ResolvedSnippet {
    let mut text = String::with_capacity(body.len());
    let mut caret = None;
    let mut rest = body;
    while let Some((literal, token)) = rest.split_once('{') {
        text.push_str(literal);
        if let Some(tail) = token.strip_prefix("date}") {
            text.push_str(context.date);
            rest = tail;
        } else if let Some(tail) = token.strip_prefix("time}") {
            text.push_str(context.time);
            rest = tail;
        } else if let Some(tail) = token.strip_prefix("clipboard}") {
            text.push_str(context.clipboard);
            rest = tail;
        } else if let Some(tail) = token.strip_prefix("cursor}") {
            caret.get_or_insert_with(|| text.encode_utf16().count());
            rest = tail;
        } else {
            text.push('{');
            rest = token;
        }
    }
    text.push_str(rest);
    ResolvedSnippet {
        caret_utf16: caret.unwrap_or_else(|| text.encode_utf16().count()),
        text,
    }
}
