use anyhow::{Context, Result, ensure};
use futures::{StreamExt, stream};
use pulldown_cmark::{Event, Options, Parser, Tag};
use rust_blog::{link_cards::check_external_link, seed::markdown::split_front_matter};
use std::{
    collections::{BTreeMap, BTreeSet},
    fs,
    path::{Path, PathBuf},
};
use url::Url;

fn collect(
    path: &Path,
    text: &str,
    site: Option<&Url>,
    urls: &mut BTreeMap<Url, BTreeSet<(PathBuf, usize)>>,
) -> Result<()> {
    let (_, body) = split_front_matter(text)?;
    let offset = text.len() - body.len();
    let lines: Vec<_> = text.match_indices('\n').map(|(i, _)| i).collect();
    let mut code = false;
    let mut in_link = false;
    for (event, range) in
        Parser::new_ext(body, Options::ENABLE_TABLES | Options::ENABLE_FOOTNOTES).into_offset_iter()
    {
        let href = match event {
            Event::Start(Tag::CodeBlock(_)) => {
                code = true;
                continue;
            }
            Event::End(Tag::CodeBlock(_)) => {
                code = false;
                continue;
            }
            Event::Start(Tag::Link(_, href, _)) => {
                in_link = true;
                href
            }
            Event::End(Tag::Link(..)) => {
                in_link = false;
                continue;
            }
            Event::Text(text)
                if !code
                    && !in_link
                    && text.trim().starts_with("http")
                    && !text.trim().contains(char::is_whitespace) =>
            {
                text
            }
            _ => continue,
        };
        let Ok(mut url) = Url::parse(href.trim()) else {
            continue;
        };
        if !matches!(url.scheme(), "http" | "https")
            || site.is_some_and(|s| s.origin() == url.origin())
        {
            continue;
        }
        url.set_fragment(None);
        urls.entry(url).or_default().insert((
            path.into(),
            1 + lines.partition_point(|i| *i < offset + range.start),
        ));
    }
    Ok(())
}

fn display_url(mut url: Url) -> String {
    let _ = url.set_username("");
    let _ = url.set_password(None);
    if url.query().is_some() {
        url.set_query(Some("REDACTED"));
    }
    url.to_string()
}

#[rocket::main]
async fn main() -> Result<()> {
    let roots: Vec<_> = std::env::args_os().skip(1).map(PathBuf::from).collect();
    ensure!(
        !roots.is_empty(),
        "usage: check_external_links FILE_OR_DIRECTORY ..."
    );
    let config = rust_blog::utils::config::load_config();
    let site = config
        .get("public_url")
        .filter(|s| !s.trim().is_empty())
        .map(|s| Url::parse(s))
        .transpose()?;
    let mut urls = BTreeMap::new();
    for root in roots {
        for entry in walkdir::WalkDir::new(root) {
            let entry = entry?;
            let path = entry.path();
            if entry.file_type().is_file() && path.extension().is_some_and(|ext| ext == "md") {
                collect(path, &fs::read_to_string(path)?, site.as_ref(), &mut urls)
                    .with_context(|| path.display().to_string())?;
            }
        }
    }
    let mut results = stream::iter(urls)
        .map(|(url, refs)| async move {
            let result = check_external_link(url.clone()).await;
            (display_url(url), refs, result)
        })
        .buffered(4);
    let mut broken = false;
    while let Some((url, refs, result)) = results.next().await {
        for (path, line) in refs {
            println!("{}:{line}  {result}  {url}", path.display());
        }
        broken |= result.starts_with("リンク切れ候補");
    }
    ensure!(!broken, "リンク切れ候補があります");
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn deduplicates_and_excludes_front_matter_internal_and_code() {
        let mut urls = BTreeMap::new();
        let text = "---\ntitle: https://ignored.example\n---\n[a](https://outside.org/?token=password#one)\n[b](https://outside.org/?token=password#two)\n[c](https://inside.org/)\n```\nhttps://ignored.example\n```";
        collect(
            Path::new("a.md"),
            text,
            Some(&Url::parse("https://inside.org").unwrap()),
            &mut urls,
        )
        .unwrap();
        assert_eq!(urls.len(), 1);
        let (url, refs) = urls.pop_first().unwrap();
        assert_eq!(refs.iter().map(|(_, n)| *n).collect::<Vec<_>>(), vec![4, 5]);
        assert!(!display_url(url).contains("password"));
    }
}
