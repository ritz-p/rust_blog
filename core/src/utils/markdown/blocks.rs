use pulldown_cmark::{Event, Tag};
use std::borrow::Cow;

pub(crate) fn expand(input: &str) -> Cow<'_, str> {
    if !input.contains(":::details ") {
        return Cow::Borrowed(input);
    }
    let mut protected = super::markdown_parser(input)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(
                event,
                Event::Start(Tag::CodeBlock(_)) | Event::Code(_) | Event::Html(_)
            )
            .then_some(range)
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
                format!(
                    "\n<details><summary>{}</summary>\n\n",
                    html_escape::encode_text(title)
                ),
            ));
            replacements.push((start..offset, "\n</details>\n\n".into()));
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
    fn details_preserve_markdown_code_and_unclosed_blocks() {
        let html = super::super::markdown_to_html(
            ":::details A\n- [link](/test)\n\n```text\n:::\n```\n:::\n:::details B\nsecond\n:::\n:::details unclosed\nlast",
        );
        assert_eq!(html.matches("<details>").count(), 2);
        assert!(html.contains("<summary>A</summary>") && html.contains("<li>"));
        assert!(
            html.contains(":::\n</code>")
                && html.contains("last")
                && html.contains(":::details unclosed")
        );
    }
}
