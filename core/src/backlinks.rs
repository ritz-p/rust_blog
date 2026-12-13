use crate::{
    entity::article,
    utils::{markdown::markdown_parser, url_segment},
};
use chrono::{DateTime, Utc};
use pulldown_cmark::{Event, Tag};
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use url::Url;

#[derive(Serialize)]
pub struct Reference<'a> {
    title: &'a str,
    url: String,
    timestamp: i64,
    pub visible: bool,
}

fn targets(text: &str, source: &Url, public: bool) -> HashSet<String> {
    let events: Vec<_> = markdown_parser(text).collect();
    events
        .iter()
        .enumerate()
        .filter_map(|(i, event)| {
            let href = match event {
                Event::Start(Tag::Link(_, href, _)) => href.to_string(),
                _ => crate::link_cards::standalone_url(&events, i)?.2.to_string(),
            };
            if !public && (href.starts_with("//") || Url::parse(&href).is_ok()) {
                return None;
            }
            let url = source.join(&href).ok()?;
            if url.origin() != source.origin() {
                return None;
            }
            let slug = url.path().trim_end_matches('/').strip_prefix("/posts/")?;
            if slug.is_empty() || slug.contains('/') {
                return None;
            }
            Some(
                percent_encoding::percent_decode_str(slug)
                    .decode_utf8()
                    .ok()?
                    .into_owned(),
            )
        })
        .collect()
}

pub fn index<'a>(
    articles: &'a [article::Model],
    origin: Option<&str>,
    now: DateTime<Utc>,
    is_static: bool,
) -> anyhow::Result<HashMap<String, Vec<Reference<'a>>>> {
    let mut result = HashMap::<String, Vec<Reference>>::new();
    let mut sources: Vec<_> = articles
        .iter()
        .filter(|a| is_static || a.created_at <= now)
        .collect();
    sources.sort_by_key(|a| std::cmp::Reverse((a.created_at, a.id)));
    let origin = crate::discovery::site_origin(origin)?;
    let base = Url::parse(origin.as_deref().unwrap_or("https://local.invalid"))?;
    for article in sources {
        let path = format!("/posts/{}/", url_segment(&article.slug));
        let source = base.join(&path).expect("encoded article URL");
        for slug in targets(&article.content, &source, origin.is_some()) {
            if slug == article.slug {
                continue;
            }
            result.entry(slug).or_default().push(Reference {
                title: &article.title,
                url: if is_static {
                    path.clone()
                } else {
                    path.trim_end_matches('/').into()
                },
                timestamp: crate::utils::publication_millis(article.created_at),
                visible: article.created_at <= now,
            });
        }
    }
    Ok(result)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn resolves_only_body_links_and_deduplicates() {
        let source = Url::parse("https://example.org/posts/one/").unwrap();
        let text = "[relative](../two/) [root](/posts/two?q=1) [absolute](https://example.org/posts/two#x) [foreign](https://other.example/posts/skip) `[code](/posts/skip)`";
        assert!(targets("https://example.org/posts/card", &source, true).contains("card"));
        assert!(index(&[], Some("  "), Utc::now(), true).unwrap().is_empty());
        assert_eq!(targets(text, &source, true), HashSet::from(["two".into()]));
    }
}
