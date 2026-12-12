use pulldown_cmark::{Event, Tag};
use std::borrow::Cow;

pub(crate) fn expand(input: &str) -> Cow<'_, str> {
    let details = details(input, true);
    if !details.contains("[!") {
        return details;
    }
    let mut changes = Vec::new();
    let mut events = super::markdown_parser(&details)
        .into_offset_iter()
        .peekable();
    while let Some((event, range)) = events.next() {
        if !matches!(event, Event::Start(Tag::BlockQuote))
            || !matches!(events.peek(), Some((Event::Start(Tag::Paragraph), _)))
        {
            continue;
        }
        let line = details[range.start..].lines().next().unwrap_or_default();
        let Some(marker) = line.trim().strip_prefix('>').map(str::trim) else {
            continue;
        };
        let Some(kind) = marker.strip_prefix("[!").and_then(|s| s.strip_suffix(']')) else {
            continue;
        };
        if matches!(kind, "NOTE" | "TIP" | "IMPORTANT" | "WARNING" | "CAUTION") {
            let offset = range.start + line.find(marker).expect("marker in quote line");
            changes.push((
                offset..offset + marker.len(),
                format!(
                    r#"<span class="alert-label alert-{}">{kind}</span>"#,
                    kind.to_ascii_lowercase()
                ),
            ));
        }
    }
    if changes.is_empty() {
        return details;
    }
    let mut result = details.into_owned();
    for (range, label) in changes.into_iter().rev() {
        result.replace_range(range, &label);
    }
    Cow::Owned(result)
}

fn literal_html(html: &str, end: &mut Option<&'static str>) -> bool {
    let protected = end.is_some();
    if !html.contains('<') && *end != Some("-->") {
        return protected;
    }
    let lower = html.to_ascii_lowercase();
    let mut rest = lower.as_str();
    loop {
        if let Some(close) = *end {
            let Some((_, tail)) = rest.split_once(close) else {
                return true;
            };
            *end = None;
            rest = tail;
        }
        let Some((_, tag)) = rest.split_once('<') else {
            return protected;
        };
        rest = tag;
        if let Some(tail) = tag.strip_prefix("!--") {
            *end = Some("-->");
            rest = tail;
            continue;
        }
        let name = tag
            .split(|c: char| c.is_ascii_whitespace() || c == '>')
            .next();
        *end = match name {
            Some("pre") => Some("</pre>"),
            Some("script") => Some("</script>"),
            Some("style") => Some("</style>"),
            Some("textarea") => Some("</textarea>"),
            _ => None,
        };
    }
}

pub(crate) fn details(input: &str, html: bool) -> Cow<'_, str> {
    if !input.contains(":::details ") {
        return Cow::Borrowed(input);
    }
    let mut html_end = None;
    let mut protected = super::markdown_parser(input)
        .into_offset_iter()
        .filter_map(|(event, range)| match event {
            Event::Start(Tag::CodeBlock(_)) | Event::Code(_) => Some(range),
            Event::Html(raw) if literal_html(&raw, &mut html_end) => Some(range),
            _ => None,
        })
        .peekable();
    let mut starts = Vec::new();
    let mut replacements = Vec::new();
    let mut offset = 0;
    for line in input.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        while protected.peek().is_some_and(|r| r.end <= start) {
            protected.next();
        }
        if protected
            .peek()
            .is_some_and(|r| r.start <= start && start < r.end)
        {
            continue;
        }
        let marker = line.trim_end();
        if let Some(title) = marker
            .strip_prefix(":::details ")
            .map(str::trim)
            .filter(|s| !s.is_empty())
        {
            starts.push((start..offset, title));
        } else if marker == ":::"
            && let Some((range, title)) = starts.pop()
        {
            replacements.push((
                range,
                if html {
                    format!(
                        "\n<details><summary>{}</summary>\n\n",
                        html_escape::encode_text(title)
                    )
                } else {
                    format!("\n{title}\n\n")
                },
            ));
            replacements.push((
                start..offset,
                if html { "\n</details>\n\n" } else { "\n" }.into(),
            ));
        }
    }
    if replacements.is_empty() {
        return Cow::Borrowed(input);
    }
    replacements.sort_by_key(|(range, _)| range.start);
    let mut output = String::new();
    let mut cursor = 0;
    for (range, replacement) in replacements {
        output.push_str(&input[cursor..range.start]);
        output.push_str(&replacement);
        cursor = range.end;
    }
    output.push_str(&input[cursor..]);
    Cow::Owned(output)
}

#[cfg(test)]
mod tests {
    #[test]
    fn details_ignore_markers_inside_literal_html_only() {
        for raw in [
            "<!--\n:::\n-->",
            "<pre class=\"example\">\n:::details nested\n</pre>",
            "<div><PRE>\n:::\n</PRE></div>",
            "<textarea>\n:::\n</textarea>",
            "<script>\n:::\n</script>",
            "<style>\n:::\n</style>",
        ] {
            let input = format!(":::details A\n\n{raw}\nbody\n:::\n\nafter");
            let expanded = super::expand(&input);
            let (inside, outside) = expanded.split_once("</details>").unwrap();
            assert!(inside.contains(raw) && inside.trim_end().ends_with("body"));
            assert_eq!(outside.trim(), "after");
            let plain = super::details(&input, false);
            assert!(plain.contains(raw));
            assert_eq!(plain.matches(":::").count(), raw.matches(":::").count());
        }
    }

    #[test]
    fn details_preserve_markdown_code_and_unclosed_blocks() {
        let html = super::super::markdown_to_html(
            ":::details A\n- [link](/test)\n\n```text\n:::\n```\n:::\n:::details B\nsecond\n:::\n:::details unclosed\nlast",
        );
        assert!(super::expand(":::details A\n\n<div>body</div>\n:::\n").contains("</details>"));
        assert!(!super::super::markdown_to_text(":::details A\n\nbody\n:::\n").contains(":::"));
        assert_eq!(html.matches("<details>").count(), 2);
        assert!(html.contains("<summary>A</summary>") && html.contains("<li>"));
        assert!(
            html.contains(":::\n</code>")
                && html.contains("last")
                && html.contains(":::details unclosed")
        );
    }
}

#[cfg(test)]
mod alert_tests {
    use super::super::markdown_to_html;
    #[test]
    fn recognizes_only_supported_labels_in_real_quotes() {
        assert!(!markdown_to_html(">     [!NOTE]\n>     code").contains("alert-label"));
        for kind in ["NOTE", "TIP", "IMPORTANT", "WARNING", "CAUTION"] {
            let html = markdown_to_html(&format!("> [!{kind}]\n> First\n>\n> - `second`"));
            assert!(
                html.contains("alert-label")
                    && html.contains("<li>")
                    && html.contains("<code>second")
            );
        }
        assert!(
            !markdown_to_html("> [!OTHER]\n> ordinary\n\n```\n> [!NOTE]\n```")
                .contains("alert-label")
        );
    }
}
