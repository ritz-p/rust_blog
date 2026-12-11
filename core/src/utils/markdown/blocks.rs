use pulldown_cmark::{Event, Tag};
use std::borrow::Cow;

pub(crate) fn expand(input: &str) -> Cow<'_, str> {
    details(input, true)
}

pub(crate) fn details(input: &str, html: bool) -> Cow<'_, str> {
    if !input.contains(":::details ") {
        return Cow::Borrowed(input);
    }
    let mut protected = super::markdown_parser(input)
        .into_offset_iter()
        .filter_map(|(event, range)| {
            matches!(event, Event::Start(Tag::CodeBlock(_)) | Event::Code(_)).then_some(range)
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
