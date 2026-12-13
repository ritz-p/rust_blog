mod output;

use std::{
    collections::HashMap,
    fs,
    path::{Path, PathBuf},
};

use crate::entity::{article, category, tag};
use anyhow::{Context as AnyhowContext, Result};
use chrono::{Datelike, Utc};
use sea_orm::{DatabaseConnection, EntityTrait, QueryOrder};
use serde_json::json;
use tera::{Context, Tera};
use walkdir::WalkDir;

use crate::{
    domain::page::Page,
    repository::{
        article::{
            ArticlePeriod, get_all_articles, get_article_by_category_slug, get_article_periods,
            get_articles_by_tag_slug, get_latest_articles,
        },
        category::{get_all_categories, get_categories_by_article},
        fixed_content::get_all_fixed_contents,
        tag::{get_all_tags, get_tags_by_article},
    },
    utils::{
        config::CommonConfig,
        cut_out_string, format_datetime,
        markdown::{markdown_to_html, markdown_to_text, toc},
    },
};

const BULMA_CSS: &[u8] =
    include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/bulma.min.css"));
const SITE_CSS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/site.css"));
const NAV_JS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/nav.js"));
const SEARCH_JS: &[u8] = include_bytes!(concat!(env!("CARGO_MANIFEST_DIR"), "/assets/search.js"));

#[derive(Debug, Clone)]
pub struct ExportPaths {
    pub templates_dir: PathBuf,
    pub content_dir: PathBuf,
}

pub async fn export_site(
    db: &DatabaseConnection,
    config_map: &HashMap<String, String>,
    out_dir: impl AsRef<Path>,
    paths: &ExportPaths,
) -> Result<()> {
    let timezone = crate::utils::config::timezone(config_map)?;
    let export_started = Utc::now();
    let out_dir = out_dir.as_ref();
    validate_content_slugs(db).await?;
    let redirects = crate::redirects::RedirectMap::load(config_map)?;
    if !redirects.articles.is_empty() || !redirects.pages.is_empty() {
        redirects.validate_database(db).await?;
    }
    let origin = crate::discovery::site_origin(config_map.get("public_url").map(String::as_str))?;
    let sitemap = match origin.as_deref() {
        Some(origin) => Some(crate::discovery::sitemap(db, origin, true).await?),
        None => None,
    };
    let feed = match origin.as_deref() {
        Some(origin) => Some(
            crate::feed::atom(
                db,
                origin,
                config_map
                    .get("site_name")
                    .map(String::as_str)
                    .unwrap_or("Blog"),
                true,
            )
            .await?,
        ),
        None => None,
    };
    let cache_dir = out_dir.with_file_name(".link-card-cache");
    let output = output::StagedOutput::new(out_dir)?;
    let out_dir = output.path();
    write_static_assets(out_dir, &paths.content_dir, config_map)?;

    let config = CommonConfig {
        age_notice_days: crate::utils::config::age_notice_days(config_map)?,
        articles_per_page: crate::utils::config::articles_per_page(config_map),
        site_name: config_map.get("site_name").cloned(),
        description: config_map.get("description").cloned(),
        timezone,
        default_icatch_path: config_map.get("default_icatch_path").cloned(),
        favicon_path: config_map.get("favicon_path").cloned(),
        public_url: config_map.get("public_url").cloned(),
    };
    let mut tera = load_templates(&paths.templates_dir)?;
    let navigation = crate::sections::Navigation::from_config(config_map)?;
    navigation.validate_database(db).await?;
    crate::sections::install_navigation(&mut tera, &navigation, true)?;

    let next_publication = export_search_index(db, &config, out_dir, export_started).await?;
    tera.register_function(
        "next_publication",
        move |_: &HashMap<String, serde_json::Value>| Ok(json!(next_publication)),
    );

    let all_index_url = if navigation.home == "all" {
        "/"
    } else {
        "/all/"
    };
    export_index_pages(&tera, db, &config, out_dir, all_index_url).await?;
    let mut number = 1;
    loop {
        let (listing, page) =
            crate::updated::listing(db, &config, number, export_started, true).await?;
        let mut ctx = base_context(&config);
        ctx.extend(listing);
        let directory = out_dir.join("all/updated");
        let directory = if number == 1 {
            directory
        } else {
            directory.join(format!("page/{number}"))
        };
        render_to_path(&tera, "updated", &ctx, &directory.join("index.html"))?;
        if !page.has_next {
            break;
        }
        number = page.next_page;
    }
    let adsense = crate::adsense::AdSense::from_config(config_map)?;
    if let Some(body) = adsense.ads_txt() {
        fs::write(out_dir.join("ads.txt"), body)?;
    }
    let has_ads = export_article_pages(
        &tera,
        db,
        &config,
        &navigation,
        &adsense,
        &cache_dir,
        out_dir,
    )
    .await?;
    export_fixed_content_pages(&tera, db, &config, out_dir).await?;
    export_tag_pages(&tera, db, &config, out_dir).await?;
    export_category_pages(&tera, db, &config, out_dir).await?;
    export_error_page(&tera, &config, out_dir, "404", "404.html")?;
    crate::sections::export(&tera, db, &navigation, &config, out_dir).await?;
    add_home_metadata(&tera, &config, &out_dir.join("index.html"))?;
    write_cloudflare_support_files(out_dir, has_ads)?;
    if !redirects.articles.is_empty() || !redirects.pages.is_empty() {
        redirects.write_static(db, out_dir).await?;
    }
    fs::write(
        out_dir.join("robots.txt"),
        crate::discovery::robots(origin.as_deref()),
    )?;
    if let Some(sitemap) = sitemap {
        fs::write(out_dir.join("sitemap.xml"), sitemap)?;
    }
    if let Some(feed) = feed {
        fs::write(out_dir.join("feed.xml"), feed)?;
    }

    output.publish()
}

async fn validate_content_slugs(db: &DatabaseConnection) -> Result<()> {
    use crate::{
        entity::article,
        slug::{SlugRegistry, validate, validate_fixed},
    };
    use sea_orm::EntityTrait;
    let mut articles = SlugRegistry::default();
    for model in article::Entity::find().all(db).await? {
        validate(&model.slug, 100).with_context(|| format!("article {}", model.id))?;
        articles.insert(&model.slug, format!("article {}", model.id))?;
    }
    let mut fixed = SlugRegistry::default();
    for model in get_all_fixed_contents(db).await? {
        validate_fixed(&model.slug).with_context(|| format!("fixed page {}", model.id))?;
        fixed.insert(&model.slug, format!("fixed page {}", model.id))?;
    }
    Ok(())
}

#[cfg(test)]
mod slug_tests {
    use super::*;
    use crate::entity::article;
    use sea_orm::{ActiveModelTrait, ConnectionTrait, Database, Schema, Set};

    #[rocket::async_test]
    async fn rejects_unsafe_database_slug_before_resetting_output() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        let backend = db.get_database_backend();
        db.execute(backend.build(&Schema::new(backend).create_table_from_entity(article::Entity)))
            .await
            .unwrap();
        article::ActiveModel {
            title: Set("Test".into()),
            slug: Set("../escape".into()),
            content: Set("body".into()),
            created_at: Set(Utc::now()),
            updated_at: Set(Utc::now()),
            table_of_contents: Set(false),
            deprecated: Set(false),
            series: Set(None),
            successor: Set(None),
            ..Default::default()
        }
        .insert(&db)
        .await
        .unwrap();
        let root = std::env::temp_dir().join(format!(
            "slug-export-{}-{}",
            std::process::id(),
            Utc::now().timestamp_nanos_opt().unwrap()
        ));
        fs::create_dir_all(&root).unwrap();
        fs::write(root.join("keep.txt"), "previous export").unwrap();
        let paths = ExportPaths {
            templates_dir: root.join("templates"),
            content_dir: root.join("content"),
        };
        let error = export_site(&db, &HashMap::new(), &root, &paths)
            .await
            .unwrap_err();
        assert!(format!("{error:#}").contains("slug"));
        assert_eq!(
            fs::read_to_string(root.join("keep.txt")).unwrap(),
            "previous export"
        );
        fs::remove_dir_all(root).unwrap();
    }
}

async fn export_search_index(
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
    export_started: chrono::DateTime<Utc>,
) -> Result<Option<i64>> {
    let mut articles = article::Entity::find().all(db).await?;
    articles.sort_by_key(|article| std::cmp::Reverse((article.created_at, article.id)));
    let mut records = Vec::with_capacity(articles.len());
    for article in &articles {
        let date = article.created_at.with_timezone(&config.timezone);
        let tags: Vec<_> = get_tags_by_article(db, article)
            .await?
            .into_iter()
            .map(|tag| json!({"name": tag.name, "url": static_tag_url(&tag.slug, "created_at", 1)}))
            .collect();
        let categories: Vec<_> = get_categories_by_article(db, article).await?.into_iter().map(|category| json!({"name": category.name, "url": static_category_url(&category.slug, "created_at", 1)})).collect();
        records.push(json!({
            "was_updated": article.updated_at > article.created_at,
            "published_at": crate::utils::publication_millis(article.created_at),
            "updated_at_ms": article.updated_at.timestamp_millis(),
            "section": article.section,
            "tags": tags,
            "categories": categories,
            "title": article.title,
            "url": static_article_url(&article.slug),
            "excerpt": article.excerpt.as_deref().map(markdown_to_text).unwrap_or_else(|| cut_out_string(&markdown_to_text(&article.content), 100)),
            "text": crate::utils::search::article_text(article),
            "body": markdown_to_text(&article.content),
            "icatch_path": article.icatch_path.as_ref().or(config.default_icatch_path.as_ref()),
            "created_at": article.created_at.with_timezone(&config.timezone).to_rfc3339(),
            "updated_at": article.updated_at.with_timezone(&config.timezone).to_rfc3339(),
            "year": date.year(),
            "month": date.month(),
        }));
    }
    fs::write(
        out_dir.join("search-index.json"),
        serde_json::to_vec(&records)?,
    )?;
    Ok(articles
        .iter()
        .rev()
        .find(|article| article.created_at > export_started)
        .map(|article| crate::utils::publication_millis(article.created_at)))
}

async fn export_index_pages(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
    all_index_url: &str,
) -> Result<()> {
    let periods = get_article_periods(db, config.timezone).await?;
    export_index_variant(tera, db, config, out_dir, None, &periods, all_index_url).await?;
    for period in &periods {
        export_index_variant(
            tera,
            db,
            config,
            out_dir,
            Some(*period),
            &periods,
            all_index_url,
        )
        .await?;
    }
    Ok(())
}

async fn export_index_variant(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
    period: Option<ArticlePeriod>,
    all_periods: &[ArticlePeriod],
    all_index_url: &str,
) -> Result<()> {
    let (_, first_page_info) = get_all_articles(
        db,
        Page {
            number: 1,
            per: config.articles_per_page,
        },
        period,
        config.timezone,
    )
    .await?;

    for page_number in 1..=first_page_info.total_pages {
        let page = Page {
            number: page_number,
            per: config.articles_per_page,
        };
        let (models, page_info) = get_all_articles(db, page, period, config.timezone).await?;
        let default_icatch_path = config.default_icatch_path.clone().unwrap_or_default();
        let period_links: Vec<_> = all_periods
            .iter()
            .map(|p| {
                json!({
                    "label": format!("{}/{:02}", p.year, p.month),
                    "href": static_index_url(1, Some(*p), all_index_url),
                    "is_selected": period == Some(*p),
                })
            })
            .collect();
        let articles: Vec<_> = models
            .into_iter()
            .map(|m| {
                let excerpt = match m.excerpt.as_ref() {
                    Some(value) => crate::utils::markdown::markdown_to_text(value),
                    None => cut_out_string(&markdown_to_text(&m.content), 100),
                };
                let icatch_path = m
                    .icatch_path
                    .clone()
                    .unwrap_or_else(|| default_icatch_path.clone());
                json!({
                    "title": m.title,
                    "slug": m.slug.clone(),
                    "url": static_article_url(&m.slug),
                    "excerpt": excerpt,
                    "icatch_path": icatch_path,
                    "created_at": m.created_at.with_timezone(&config.timezone).to_rfc3339(),
                    "updated_at": m.updated_at.with_timezone(&config.timezone).to_rfc3339(),
                })
            })
            .collect();

        let mut ctx = base_context(config);
        ctx.insert("active_tab", "all");
        ctx.insert("search_url", "/search/");
        ctx.insert("search_query", "");
        ctx.insert("static_search", &true);
        ctx.insert("search_year", &period.map(|period| period.year));
        ctx.insert("search_month", &period.map(|period| period.month));
        ctx.insert("all_periods_url", all_index_url);
        ctx.insert(
            "clear_search_url",
            &static_index_url(1, period, all_index_url),
        );
        ctx.insert("articles", &articles);
        ctx.insert("page", &page_info.current_page);
        ctx.insert("per", &page_info.per);
        ctx.insert("total_pages", &page_info.total_pages);
        ctx.insert("has_prev", &page_info.has_prev);
        ctx.insert("has_next", &page_info.has_next);
        ctx.insert("prev_page", &page_info.prev_page);
        ctx.insert("next_page", &page_info.next_page);
        ctx.insert(
            "prev_url",
            &static_index_url(page_info.prev_page, period, all_index_url),
        );
        ctx.insert(
            "next_url",
            &static_index_url(page_info.next_page, period, all_index_url),
        );
        ctx.insert(
            "pagination",
            &page_info.navigation(|number| static_index_url(number, period, all_index_url)),
        );
        ctx.insert(
            "selected_period",
            &period.map(|p| format!("{}/{:02}", p.year, p.month)),
        );
        ctx.insert("period_links", &period_links);

        render_to_path(
            tera,
            "index",
            &ctx,
            &out_dir.join(static_index_output_path(page_info.current_page, period)),
        )?;
        if period.is_none() && page_info.current_page == 1 {
            render_to_path(tera, "index", &ctx, &out_dir.join("search/index.html"))?;
        }
    }

    Ok(())
}

async fn export_article_pages(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    navigation: &crate::sections::Navigation,
    adsense: &crate::adsense::AdSense,
    cache_dir: &Path,
    out_dir: &Path,
) -> Result<bool> {
    let mut articles = article::Entity::find().all(db).await?;
    articles.sort_by_key(|a| std::cmp::Reverse((a.created_at, a.id)));
    let latest_articles = latest_articles_json(db).await?;
    let has_ads = adsense.ads_txt().is_some()
        && articles
            .iter()
            .any(|a| a.adsense_auto_ads || a.adsense_sidebar);
    let published: Vec<_> = articles
        .iter()
        .filter(|article| article.created_at <= Utc::now())
        .cloned()
        .collect();
    let references =
        crate::backlinks::index(&articles, config.public_url.as_deref(), Utc::now(), true)?;
    let previews = crate::link_cards::ExportPreviews::new(cache_dir);
    for article in &articles {
        let current_index = published.iter().position(|a| a.id == article.id);
        let adjacent: Vec<_> = current_index.into_iter().flat_map(|i| [
            ("前の記事", published.get(i + 1)), ("次の記事", i.checked_sub(1).and_then(|j| published.get(j)))
        ]).filter_map(|(label, item)| item.map(|a| json!({"label": label, "title": a.title, "url": static_article_url(&a.slug)}))).collect();
        let surrounding: Vec<_> = current_index
            .map(|index| crate::repository::article::surrounding_articles(&published, index))
            .unwrap_or_default()
            .into_iter()
            .map(|a| json!({"title": a.title, "url": static_article_url(&a.slug)}))
            .collect();
        let tags: Vec<_> = get_tags_by_article(db, article)
            .await?
            .into_iter()
            .map(|tag| {
                let slug = tag.slug;
                json!({ "name": tag.name, "slug": slug.clone(), "url": static_tag_url(&slug, "created_at", 1) })
            })
            .collect();
        let categories: Vec<_> = get_categories_by_article(db, article)
            .await?
            .into_iter()
            .map(|category| {
                let slug = category.slug;
                json!({ "name": category.name, "slug": slug.clone(), "url": static_category_url(&slug, "created_at", 1) })
            })
            .collect();

        let mut ctx = base_context(config);
        let article_ads = adsense
            .article_ads(article.adsense_auto_ads, article.adsense_sidebar)
            .with_context(|| format!("article {}", article.slug))?;
        if has_ads {
            ctx.insert("nav_integrity", crate::adsense::NAV_INTEGRITY.as_str());
            if article_ads.is_none() {
                ctx.insert("article_meta_csp", crate::adsense::DEFAULT_FETCH_CSP);
            }
        }
        ctx.insert("article_ads", &article_ads);
        ctx.insert("title", &article.title);
        ctx.insert(
            "metadata",
            &crate::utils::metadata::article_metadata(article, config, true),
        );
        let content = previews.article_html(&article.content).await;
        let content = if article.table_of_contents {
            toc(&content)
        } else {
            content
        };
        ctx.insert("markdown_source", &article.content);
        ctx.insert("content_html", &content);
        ctx.insert(
            "listing",
            &navigation.article_listing(&article.section, true),
        );
        let successor = article
            .successor
            .as_deref()
            .and_then(|slug| published.iter().find(|a| a.slug == slug))
            .map(|a| json!({"title": a.title, "url": static_article_url(&a.slug)}));
        if successor.is_none()
            && let Some(slug) = article.successor.as_deref()
        {
            ctx.insert("pending_successor_url", &static_article_url(slug));
        }
        ctx.insert(
            "series",
            &crate::series::contents(article, &articles, Utc::now(), true),
        );
        let backlinks = references
            .get(&article.slug)
            .map(Vec::as_slice)
            .unwrap_or_default();
        ctx.insert("backlinks", backlinks);
        ctx.insert("has_backlinks", &backlinks.iter().any(|r| r.visible));
        ctx.insert("successor", &successor);
        ctx.insert("age_notice", &config.age_notice(article, Utc::now()));
        ctx.insert("deprecated", &article.deprecated);
        ctx.insert(
            "created_at",
            &format_datetime(article.created_at, config.timezone),
        );
        ctx.insert(
            "updated_at",
            &format_datetime(article.updated_at, config.timezone),
        );
        ctx.insert("tags", &tags);
        ctx.insert("categories", &categories);
        ctx.insert("latest_articles", &latest_articles);
        ctx.insert("adjacent", &adjacent);
        ctx.insert("surrounding_articles", &surrounding);

        render_to_path(
            tera,
            "article_detail",
            &ctx,
            &out_dir.join(format!("posts/{}/index.html", article.slug)),
        )?;
    }
    Ok(has_ads)
}

async fn export_fixed_content_pages(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
) -> Result<()> {
    let latest_articles = latest_articles_json(db).await?;
    let fixed_contents = get_all_fixed_contents(db).await?;
    for fixed_content in fixed_contents {
        let excerpt = match fixed_content.excerpt.as_ref() {
            Some(value) => crate::utils::markdown::markdown_to_text(value),
            None => cut_out_string(&markdown_to_text(&fixed_content.content), 100),
        };

        let mut ctx = base_context(config);
        ctx.insert("title", &fixed_content.title);
        ctx.insert("excerpt", &excerpt);
        ctx.insert("content_html", &markdown_to_html(&fixed_content.content));
        ctx.insert(
            "updated_at",
            &format_datetime(fixed_content.updated_at, config.timezone),
        );
        ctx.insert("latest_articles", &latest_articles);

        render_to_path(
            tera,
            "about",
            &ctx,
            &out_dir.join(format!("{}/index.html", fixed_content.slug)),
        )?;
    }
    Ok(())
}

async fn export_tag_pages(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
) -> Result<()> {
    let published = get_all_tags(db).await?;
    let tags = tag::Entity::find()
        .order_by_asc(tag::Column::Id)
        .all(db)
        .await?;
    let tag_items: Vec<_> = published
        .iter()
        .map(|tag| {
            let slug = tag.slug.clone();
            json!({ "name": tag.name, "slug": slug.clone(), "url": static_tag_url(&slug, "created_at", 1) })
        })
        .collect();

    let mut list_ctx = base_context(config);
    list_ctx.insert("tags", &tag_items);
    render_to_path(tera, "tags", &list_ctx, &out_dir.join("tags/index.html"))?;

    for tag in tags {
        for sort_key in ["created_at", "updated_at"] {
            export_tag_variant(tera, db, config, out_dir, &tag.slug, sort_key).await?;
        }
    }

    Ok(())
}

async fn export_tag_variant(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
    slug: &str,
    sort_key: &str,
) -> Result<()> {
    let (_, first_page_info) = get_articles_by_tag_slug(
        db,
        Page {
            number: 1,
            per: config.articles_per_page,
        },
        slug,
        sort_key,
    )
    .await?;

    for page_number in 1..=first_page_info.total_pages {
        let (articles, page_info) = get_articles_by_tag_slug(
            db,
            Page {
                number: page_number,
                per: config.articles_per_page,
            },
            slug,
            sort_key,
        )
        .await?;
        let default_icatch_path = config.default_icatch_path.clone().unwrap_or_default();

        let article_items: Vec<_> = articles
            .iter()
            .map(|article| {
                let icatch_path = article
                    .icatch_path
                    .clone()
                    .unwrap_or_else(|| default_icatch_path.clone());
                let excerpt = match article.excerpt.as_ref() {
                    Some(value) => crate::utils::markdown::markdown_to_text(value),
                    None => cut_out_string(&markdown_to_text(&article.content), 100),
                };
                let slug = article.slug.clone();
                json!({
                    "title": article.title.clone(),
                    "slug": slug.clone(),
                    "url": static_article_url(&slug),
                    "icatch_path": icatch_path,
                    "excerpt": excerpt,
                    "created_at": article.created_at.with_timezone(&config.timezone).to_rfc3339(),
                    "updated_at": article.updated_at.with_timezone(&config.timezone).to_rfc3339(),
                })
            })
            .collect();

        let mut ctx = base_context(config);
        ctx.insert("tag_slug", &slug);
        ctx.insert("sort_key", &sort_key);
        ctx.insert("sort_created_url", &static_tag_url(slug, "created_at", 1));
        ctx.insert("sort_updated_url", &static_tag_url(slug, "updated_at", 1));
        ctx.insert("articles", &article_items);
        ctx.insert("page", &page_info.current_page);
        ctx.insert("per", &page_info.per);
        ctx.insert("total_pages", &page_info.total_pages);
        ctx.insert("has_prev", &page_info.has_prev);
        ctx.insert("has_next", &page_info.has_next);
        ctx.insert("prev_page", &page_info.prev_page);
        ctx.insert("next_page", &page_info.next_page);
        ctx.insert(
            "prev_url",
            &static_tag_url(slug, sort_key, page_info.prev_page),
        );
        ctx.insert(
            "next_url",
            &static_tag_url(slug, sort_key, page_info.next_page),
        );
        ctx.insert(
            "pagination",
            &page_info.navigation(|number| static_tag_url(slug, sort_key, number)),
        );

        render_to_path(
            tera,
            "tag",
            &ctx,
            &out_dir.join(static_tag_output_path(
                slug,
                sort_key,
                page_info.current_page,
            )),
        )?;
    }
    Ok(())
}

async fn export_category_pages(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
) -> Result<()> {
    let published = get_all_categories(db).await?;
    let categories = category::Entity::find()
        .order_by_asc(category::Column::Id)
        .all(db)
        .await?;
    let category_items: Vec<_> = published
        .iter()
        .map(|category| {
            let slug = category.slug.clone();
            json!({ "name": category.name, "slug": slug.clone(), "url": static_category_url(&slug, "created_at", 1) })
        })
        .collect();

    let mut list_ctx = base_context(config);
    list_ctx.insert("categories", &category_items);
    render_to_path(
        tera,
        "categories",
        &list_ctx,
        &out_dir.join("categories/index.html"),
    )?;

    for category in categories {
        for sort_key in ["created_at", "updated_at"] {
            export_category_variant(tera, db, config, out_dir, &category.slug, sort_key).await?;
        }
    }

    Ok(())
}

async fn export_category_variant(
    tera: &Tera,
    db: &DatabaseConnection,
    config: &CommonConfig,
    out_dir: &Path,
    slug: &str,
    sort_key: &str,
) -> Result<()> {
    let (_, first_page_info) = get_article_by_category_slug(
        db,
        Page {
            number: 1,
            per: config.articles_per_page,
        },
        slug,
        sort_key,
    )
    .await?;

    for page_number in 1..=first_page_info.total_pages {
        let (articles, page_info) = get_article_by_category_slug(
            db,
            Page {
                number: page_number,
                per: config.articles_per_page,
            },
            slug,
            sort_key,
        )
        .await?;
        let default_icatch_path = config.default_icatch_path.clone().unwrap_or_default();

        let article_items: Vec<_> = articles
            .iter()
            .map(|article| {
                let icatch_path = article
                    .icatch_path
                    .clone()
                    .unwrap_or_else(|| default_icatch_path.clone());
                let excerpt = match article.excerpt.as_ref() {
                    Some(value) => crate::utils::markdown::markdown_to_text(value),
                    None => cut_out_string(&markdown_to_text(&article.content), 100),
                };
                let slug = article.slug.clone();
                json!({
                    "title": article.title.clone(),
                    "slug": slug.clone(),
                    "url": static_article_url(&slug),
                    "icatch_path": icatch_path,
                    "excerpt": excerpt,
                    "created_at": article.created_at.with_timezone(&config.timezone).to_rfc3339(),
                    "updated_at": article.updated_at.with_timezone(&config.timezone).to_rfc3339(),
                })
            })
            .collect();

        let mut ctx = base_context(config);
        ctx.insert("category_slug", &slug);
        ctx.insert("sort_key", &sort_key);
        ctx.insert(
            "sort_created_url",
            &static_category_url(slug, "created_at", 1),
        );
        ctx.insert(
            "sort_updated_url",
            &static_category_url(slug, "updated_at", 1),
        );
        ctx.insert("articles", &article_items);
        ctx.insert("page", &page_info.current_page);
        ctx.insert("per", &page_info.per);
        ctx.insert("total_pages", &page_info.total_pages);
        ctx.insert("has_prev", &page_info.has_prev);
        ctx.insert("has_next", &page_info.has_next);
        ctx.insert("prev_page", &page_info.prev_page);
        ctx.insert("next_page", &page_info.next_page);
        ctx.insert(
            "prev_url",
            &static_category_url(slug, sort_key, page_info.prev_page),
        );
        ctx.insert(
            "next_url",
            &static_category_url(slug, sort_key, page_info.next_page),
        );
        ctx.insert(
            "pagination",
            &page_info.navigation(|number| static_category_url(slug, sort_key, number)),
        );

        render_to_path(
            tera,
            "category",
            &ctx,
            &out_dir.join(static_category_output_path(
                slug,
                sort_key,
                page_info.current_page,
            )),
        )?;
    }
    Ok(())
}

fn export_error_page(
    tera: &Tera,
    config: &CommonConfig,
    out_dir: &Path,
    template_name: &str,
    output_name: &str,
) -> Result<()> {
    let ctx = base_context(config);
    render_to_path(tera, template_name, &ctx, &out_dir.join(output_name))
}

async fn latest_articles_json(db: &DatabaseConnection) -> Result<Vec<serde_json::Value>> {
    Ok(get_latest_articles(db, 5)
        .await?
        .into_iter()
        .map(|model| {
            let slug = model.slug;
            json!({
                "title": model.title,
                "slug": slug.clone(),
                "url": static_article_url(&slug),
            })
        })
        .collect())
}

fn base_context(config: &CommonConfig) -> Context {
    let mut ctx = Context::new();
    ctx.insert(
        "feed_url",
        &crate::discovery::site_origin(config.public_url.as_deref())
            .ok()
            .flatten()
            .map(|_| "/feed.xml"),
    );
    ctx.insert("site_name", &config.site_name);
    ctx.insert("static_listings", &true);
    ctx.insert(
        "search_integrity",
        crate::adsense::SEARCH_INTEGRITY.as_str(),
    );
    ctx.insert("listing_per", &config.articles_per_page);
    ctx.insert("favicon_path", &config.favicon_path);
    ctx.insert("year", &Utc::now().with_timezone(&config.timezone).year());
    ctx.insert("tags_url", "/tags/");
    ctx.insert("categories_url", "/categories/");
    ctx.insert("about_url", "/about/");
    ctx
}

fn add_home_metadata(tera: &Tera, config: &CommonConfig, path: &Path) -> Result<()> {
    use lol_html::{RewriteStrSettings, element, html_content::ContentType, rewrite_str};
    let mut ctx = base_context(config);
    ctx.insert("metadata", &crate::utils::metadata::site_metadata(config));
    let tags = tera.render("partial/share_metadata", &ctx)?;
    let html = fs::read_to_string(path)?;
    let html = rewrite_str(
        &html,
        RewriteStrSettings::new().append_element_content_handler(element!("head", |head| {
            head.append(&tags, ContentType::Html);
            Ok(())
        })),
    )?;
    fs::write(path, html)?;
    Ok(())
}

fn render_to_path(tera: &Tera, template: &str, ctx: &Context, output: &Path) -> Result<()> {
    let rendered = tera
        .render(template, ctx)
        .with_context(|| format!("failed to render template {template}"))?;
    if let Some(parent) = output.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(output, rendered).with_context(|| format!("failed to write {:?}", output))?;
    Ok(())
}

fn load_templates(root: &Path) -> Result<Tera> {
    let mut templates = Vec::new();
    for entry in WalkDir::new(root) {
        let entry = entry?;
        if !entry.file_type().is_file() {
            continue;
        }
        let path = entry.path();
        let relative = path
            .strip_prefix(root)
            .with_context(|| format!("failed to strip prefix for {:?}", path))?;
        let name = normalize_template_name(relative);
        let contents =
            fs::read_to_string(path).with_context(|| format!("failed to read {:?}", path))?;
        templates.push((name, contents));
    }
    let mut tera = Tera::default();
    tera.register_function(
        "next_publication",
        |_: &HashMap<String, serde_json::Value>| Ok(serde_json::Value::Null),
    );
    tera.add_raw_templates(templates)
        .context("failed to register templates")?;
    Ok(tera)
}

fn normalize_template_name(path: &Path) -> String {
    let raw = path.to_string_lossy().replace('\\', "/");
    raw.strip_suffix(".html.tera")
        .or_else(|| raw.strip_suffix(".tera"))
        .unwrap_or(&raw)
        .to_string()
}

fn write_static_assets(
    out_dir: &Path,
    content_dir: &Path,
    config_map: &HashMap<String, String>,
) -> Result<()> {
    write_embedded_asset_file(out_dir.join("css/bulma.min.css"), BULMA_CSS)?;
    write_embedded_asset_file(out_dir.join("css/site.css"), SITE_CSS)?;
    write_embedded_asset_file(
        out_dir.join("js/adsense.js"),
        crate::adsense::SCRIPT.as_bytes(),
    )?;
    write_embedded_asset_file(out_dir.join("js/nav.js"), NAV_JS)?;
    write_embedded_asset_file(out_dir.join("js/search.js"), SEARCH_JS)?;
    for (key, directory) in [("image_dir", "image"), ("icon_dir", "icon")] {
        let source = config_map
            .get(key)
            .map(PathBuf::from)
            .unwrap_or_else(|| content_dir.join(directory));
        copy_dir_recursive(&source, &out_dir.join(directory))?;
    }
    Ok(())
}

fn write_cloudflare_support_files(out_dir: &Path, has_ads: bool) -> Result<()> {
    fs::write(out_dir.join("_headers"), build_headers_file(has_ads))
        .with_context(|| format!("failed to write {:?}", out_dir.join("_headers")))?;
    fs::write(out_dir.join("_redirects"), build_redirects_file(out_dir)?)
        .with_context(|| format!("failed to write {:?}", out_dir.join("_redirects")))?;
    Ok(())
}

fn build_headers_file(has_ads: bool) -> String {
    let mut headers = [
        "/*",
        &format!(
            "  Content-Security-Policy: {}",
            crate::adsense::DEFAULT_CSP.as_str()
        ),
        "  Referrer-Policy: strict-origin-when-cross-origin",
        "  X-Content-Type-Options: nosniff",
        "  X-Frame-Options: DENY",
        "  Permissions-Policy: geolocation=(), microphone=(), camera=()",
        "  Strict-Transport-Security: max-age=31536000; includeSubDomains",
        "",
        "/css/*",
        "  Cache-Control: public, max-age=31556952, immutable",
        "",
        "/js/*",
        "  Cache-Control: public, max-age=0, must-revalidate",
        "",
        "/image/*",
        "  Cache-Control: public, max-age=31556952, immutable",
        "",
        "/icon/*",
        "  Cache-Control: public, max-age=31556952, immutable",
        "",
        "/feed.xml",
        "  Content-Type: application/atom+xml; charset=utf-8",
        "  Cache-Control: public, max-age=0, must-revalidate",
        "",
    ]
    .join("\n");
    if has_ads {
        headers.push_str(&format!(
            "\n/posts/*\n  ! Content-Security-Policy\n  Content-Security-Policy: {}\n",
            *crate::adsense::AD_CSP
        ));
    }
    headers
}

fn build_redirects_file(out_dir: &Path) -> Result<String> {
    let mut redirects = vec![
        "/page/:page /page/:page/ 308".to_string(),
        "/archive/:year/:month /archive/:year/:month/ 308".to_string(),
        "/archive/:year/:month/page/:page /archive/:year/:month/page/:page/ 308".to_string(),
        "/posts/:slug /posts/:slug/ 308".to_string(),
        "/tags /tags/ 308".to_string(),
        "/tag/:slug /tag/:slug/ 308".to_string(),
        "/tag/:slug/updated /tag/:slug/updated/ 308".to_string(),
        "/tag/:slug/page/:page /tag/:slug/page/:page/ 308".to_string(),
        "/tag/:slug/updated/page/:page /tag/:slug/updated/page/:page/ 308".to_string(),
        "/categories /categories/ 308".to_string(),
        "/category/:slug /category/:slug/ 308".to_string(),
        "/category/:slug/updated /category/:slug/updated/ 308".to_string(),
        "/category/:slug/page/:page /category/:slug/page/:page/ 308".to_string(),
        "/category/:slug/updated/page/:page /category/:slug/updated/page/:page/ 308".to_string(),
    ];

    redirects.extend(discover_fixed_content_redirects(out_dir)?);
    redirects.sort();
    redirects.dedup();
    redirects.push(String::new());
    Ok(redirects.join("\n"))
}

fn write_embedded_asset_file(target: PathBuf, contents: &[u8]) -> Result<()> {
    if let Some(parent) = target.parent() {
        fs::create_dir_all(parent)?;
    }
    fs::write(&target, contents).with_context(|| format!("failed to write {:?}", target))?;
    Ok(())
}

fn copy_dir_recursive(source: &Path, target: &Path) -> Result<()> {
    if !source.exists() {
        return Ok(());
    }
    for entry in WalkDir::new(source) {
        let entry = entry?;
        let relative = entry.path().strip_prefix(source)?;
        let destination = target.join(relative);
        if entry.file_type().is_dir() {
            fs::create_dir_all(&destination)?;
        } else {
            if let Some(parent) = destination.parent() {
                fs::create_dir_all(parent)?;
            }
            fs::copy(entry.path(), &destination).with_context(|| {
                format!(
                    "failed to copy static asset from {:?} to {:?}",
                    entry.path(),
                    destination
                )
            })?;
        }
    }
    Ok(())
}

fn static_index_output_path(page: u64, period: Option<ArticlePeriod>) -> PathBuf {
    match period {
        None if page <= 1 => PathBuf::from("index.html"),
        None => PathBuf::from(format!("page/{page}/index.html")),
        Some(period) if page <= 1 => PathBuf::from(format!(
            "archive/{}/{:02}/index.html",
            period.year, period.month
        )),
        Some(period) => PathBuf::from(format!(
            "archive/{}/{:02}/page/{page}/index.html",
            period.year, period.month
        )),
    }
}

fn static_index_url(page: u64, period: Option<ArticlePeriod>, all_index_url: &str) -> String {
    match period {
        None if page <= 1 => all_index_url.to_string(),
        None => format!("/page/{page}/"),
        Some(period) if page <= 1 => format!("/archive/{}/{:02}/", period.year, period.month),
        Some(period) => format!("/archive/{}/{:02}/page/{page}/", period.year, period.month),
    }
}

fn static_article_url(slug: &str) -> String {
    let slug = crate::utils::url_segment(slug);
    format!("/posts/{slug}/")
}

fn static_tag_output_path(slug: &str, sort_key: &str, page: u64) -> PathBuf {
    let sort_segment = if sort_key == "updated_at" {
        "updated/"
    } else {
        ""
    };
    if page <= 1 {
        PathBuf::from(format!("tag/{slug}/{sort_segment}index.html"))
    } else {
        PathBuf::from(format!("tag/{slug}/{sort_segment}page/{page}/index.html"))
    }
}

fn static_tag_url(slug: &str, sort_key: &str, page: u64) -> String {
    let slug = crate::utils::url_segment(slug);
    let sort_segment = if sort_key == "updated_at" {
        "updated/"
    } else {
        ""
    };
    if page <= 1 {
        format!("/tag/{slug}/{sort_segment}")
    } else {
        format!("/tag/{slug}/{sort_segment}page/{page}/")
    }
}

fn static_category_output_path(slug: &str, sort_key: &str, page: u64) -> PathBuf {
    let sort_segment = if sort_key == "updated_at" {
        "updated/"
    } else {
        ""
    };
    if page <= 1 {
        PathBuf::from(format!("category/{slug}/{sort_segment}index.html"))
    } else {
        PathBuf::from(format!(
            "category/{slug}/{sort_segment}page/{page}/index.html"
        ))
    }
}

fn static_category_url(slug: &str, sort_key: &str, page: u64) -> String {
    let slug = crate::utils::url_segment(slug);
    let sort_segment = if sort_key == "updated_at" {
        "updated/"
    } else {
        ""
    };
    if page <= 1 {
        format!("/category/{slug}/{sort_segment}")
    } else {
        format!("/category/{slug}/{sort_segment}page/{page}/")
    }
}

fn discover_fixed_content_redirects(out_dir: &Path) -> Result<Vec<String>> {
    let mut redirects = Vec::new();
    for entry in fs::read_dir(out_dir)? {
        let entry = entry?;
        if !entry.file_type()?.is_dir() {
            continue;
        }
        let name = entry.file_name();
        let name = name.to_string_lossy();
        if is_reserved_root_dir(&name) {
            continue;
        }
        if entry.path().join("index.html").exists() {
            let name = crate::utils::url_segment(&name);
            redirects.push(format!("/{name} /{name}/ 308"));
        }
    }
    Ok(redirects)
}

fn is_reserved_root_dir(name: &str) -> bool {
    matches!(
        name,
        "archive"
            | "category"
            | "categories"
            | "css"
            | "icon"
            | "image"
            | "js"
            | "page"
            | "posts"
            | "search-index.json"
            | "tag"
            | "tags"
    )
}

#[cfg(test)]
mod tests {
    use crate::entity::{article, article_category, article_tag, category, fixed_content, tag};
    use sea_orm::{ConnectionTrait, Database, EntityTrait, Schema};

    async fn empty_site_db() -> sea_orm::DatabaseConnection {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        let backend = db.get_database_backend();
        let schema = Schema::new(backend);
        for table in [
            schema.create_table_from_entity(article::Entity),
            schema.create_table_from_entity(tag::Entity),
            schema.create_table_from_entity(category::Entity),
            schema.create_table_from_entity(article_tag::Entity),
            schema.create_table_from_entity(article_category::Entity),
            schema.create_table_from_entity(fixed_content::Entity),
        ] {
            db.execute(backend.build(&table)).await.unwrap();
        }
        db
    }

    #[rocket::async_test]
    async fn fixed_page_dates_ignore_fresh_database_creation_time() {
        let root = temp_export_dir();
        let out = root.join("dist");
        let paths = super::ExportPaths {
            templates_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../templates"),
            content_dir: root.join("content"),
        };
        let mut headers = Vec::new();
        for created in ["2025-01-01T00:00:00Z", "2026-01-01T00:00:00Z"] {
            let db = empty_site_db().await;
            db.execute(sea_orm::Statement::from_sql_and_values(
                db.get_database_backend(),
                "INSERT INTO fixed_content (title, slug, content, created_at, updated_at) VALUES ('About', 'about', 'body', ?, '2020-01-01T00:00:00Z')",
                [created.into()],
            )).await.unwrap();
            super::export_site(&db, &Default::default(), &out, &paths)
                .await
                .unwrap();
            let html = fs::read_to_string(out.join("about/index.html")).unwrap();
            let dates = html
                .split_once(r#"<dl class="article-dates">"#)
                .unwrap()
                .1
                .split_once("</dl>")
                .unwrap()
                .0;
            assert!(!dates.contains("公開日") && !dates.contains("date-separator"));
            assert!(dates.contains("更新日") && dates.contains("2020"));
            headers.push(dates.to_owned());
        }
        assert_eq!(headers[0], headers[1]);
        fs::remove_dir_all(root).unwrap();
    }

    #[rocket::async_test]
    async fn scheduled_articles_are_exported_early_and_discovered_when_due() {
        use crate::{
            seed::article::{seed_article, seed_category, seed_tag},
            utils::front_matter::FrontMatter,
        };
        let db = empty_site_db().await;
        let root = temp_export_dir();
        let out = root.join("dist");
        let paths = super::ExportPaths {
            templates_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../templates"),
            content_dir: root.join("content"),
        };
        let mut matter = FrontMatter::new(
            "Scheduled secret title".into(),
            "scheduled".into(),
            false,
            None,
            None,
            None,
            vec!["Rust".into()],
            vec!["Dev".into()],
        );
        // Moving the date across now exercises the next scheduled export without sleeping.
        for (date, published) in [
            ("2999-01-01T09:00:00+09:00", false),
            ("2020-01-01T09:00:00+09:00", true),
            ("2999-01-01T09:00:00+09:00", false),
        ] {
            matter.created_at = Some(date.into());
            let id = seed_article(&db, &matter, "Scheduled secret body")
                .await
                .unwrap();
            seed_tag(&db, &matter, id).await.unwrap();
            seed_category(&db, &matter, id).await.unwrap();
            assert!(
                article::Entity::find_by_id(id)
                    .one(&db)
                    .await
                    .unwrap()
                    .is_some()
            );
            let config = std::collections::HashMap::from([(
                "public_url".into(),
                "https://example.com".into(),
            )]);
            super::export_site(&db, &config, &out, &paths)
                .await
                .unwrap();
            let recent = fs::read_to_string(out.join("all/updated/index.html")).unwrap();
            assert_eq!(recent.contains("Scheduled secret title"), published);
            let sitemap = fs::read_to_string(out.join("sitemap.xml")).unwrap();
            let feed = fs::read_to_string(out.join("feed.xml")).unwrap();
            assert_eq!(feed.contains("<entry>"), published);
            if published {
                assert!(feed.contains("href=\"https://example.com/posts/scheduled/\""));
            }
            assert_eq!(
                sitemap.contains("<loc>https://example.com/posts/scheduled/</loc>"),
                published
            );
            assert_eq!(
                sitemap.contains("<loc>https://example.com/tag/rust/</loc>"),
                published
            );
            assert_eq!(
                sitemap.contains("<loc>https://example.com/category/dev/</loc>"),
                published
            );
            assert!(
                fs::read_to_string(out.join("robots.txt"))
                    .unwrap()
                    .contains("Sitemap: https://example.com/sitemap.xml")
            );
            assert!(
                fs::read_to_string(out.join("posts/scheduled/index.html"))
                    .unwrap()
                    .contains("Scheduled secret body")
            );
            assert_eq!(out.join("archive/2020/01/index.html").exists(), published);
            assert!(!out.join("archive/2999/01/index.html").exists());
            let home = fs::read_to_string(out.join("index.html")).unwrap();
            assert_eq!(home.contains("Scheduled secret title"), published);
            for path in ["tag/rust/index.html", "category/dev/index.html"] {
                assert!(out.join(path).exists());
                if published {
                    assert!(
                        fs::read_to_string(out.join(path))
                            .unwrap()
                            .contains("Scheduled secret title")
                    );
                }
            }
            let records: serde_json::Value =
                serde_json::from_slice(&fs::read(out.join("search-index.json")).unwrap()).unwrap();
            let timestamp = records[0]["published_at"].as_i64().unwrap();
            assert_eq!(
                timestamp <= chrono::Utc::now().timestamp_millis(),
                published
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    use super::build_redirects_file;
    use std::{
        fs,
        path::PathBuf,
        time::{SystemTime, UNIX_EPOCH},
    };

    fn temp_export_dir() -> PathBuf {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time before unix epoch")
            .as_nanos();
        std::env::temp_dir().join(format!("rust-blog-static-site-{unique}"))
    }

    #[test]
    fn search_terms_are_case_insensitive_and_split_on_whitespace() {
        assert_eq!(
            crate::utils::search::terms(" RUST　所有権\n "),
            vec!["rust", "所有権"]
        );
        assert!(crate::utils::search::terms(" \t ").is_empty());
    }

    #[rocket::async_test]
    async fn search_index_contains_scheduled_records_with_publication_timestamps() {
        use crate::entity::{article, article_category, article_tag, category, tag};
        use sea_orm::{ActiveModelTrait, ConnectionTrait, Database, EntityTrait, Schema, Set};
        let db = Database::connect("sqlite::memory:").await.unwrap();
        let backend = db.get_database_backend();
        db.execute(backend.build(&Schema::new(backend).create_table_from_entity(article::Entity)))
            .await
            .unwrap();
        let schema = Schema::new(backend);
        for table in [
            schema.create_table_from_entity(tag::Entity),
            schema.create_table_from_entity(category::Entity),
            schema.create_table_from_entity(article_tag::Entity),
            schema.create_table_from_entity(article_category::Entity),
        ] {
            db.execute(backend.build(&table)).await.unwrap();
        }
        for (id, title, created_at) in [
            (1, "Rust 入門", "2025-12-31T15:00:00Z"),
            (2, "Future secret", "2099-01-01T00:00:00.000500Z"),
        ] {
            let date = chrono::DateTime::parse_from_rfc3339(created_at)
                .unwrap()
                .with_timezone(&chrono::Utc);
            article::ActiveModel {
                id: Set(id),
                title: Set(title.into()),
                slug: Set(format!("日本語 {id}")),
                excerpt: Set(Some("**概要**".into())),
                content: Set("# 所有権\n\n本文".into()),
                created_at: Set(date),
                updated_at: Set(date),
                icatch_path: Set(None),
                table_of_contents: Set(false),
                deprecated: Set(false),
                series: Set(None),
                successor: Set(None),
                adsense_sidebar: Set(false),
                adsense_auto_ads: Set(false),
                section: Set("blog".into()),
            }
            .insert(&db)
            .await
            .unwrap();
        }
        let root = temp_export_dir();
        fs::create_dir_all(&root).unwrap();
        let config = crate::utils::config::CommonConfig {
            age_notice_days: None,
            articles_per_page: 10,
            site_name: None,
            description: None,
            timezone: chrono_tz::UTC,
            default_icatch_path: None,
            favicon_path: None,
            public_url: Some("https://example.com".into()),
        };
        let now = chrono::DateTime::from_timestamp(4_070_908_800, 0).unwrap();
        let next = super::export_search_index(&db, &config, &root, now)
            .await
            .unwrap();
        let data: serde_json::Value =
            serde_json::from_slice(&fs::read(root.join("search-index.json")).unwrap()).unwrap();
        assert_eq!(data.as_array().unwrap().len(), 2);
        assert_eq!(data[1]["url"], "/posts/%E6%97%A5%E6%9C%AC%E8%AA%9E%201/");
        assert_eq!(data[1]["year"], 2025);
        assert_eq!(data[1]["month"], 12);
        assert!(
            data[1]["text"]
                .as_str()
                .unwrap()
                .contains("rust 入門\n概要\n")
        );
        let due = now.timestamp_millis() + 1;
        assert_eq!(next, Some(due));
        assert_eq!(data[0]["published_at"], due);
        assert_eq!(data[1]["published_at"], 1_767_193_200_000_i64);
        let mut source = article::Entity::find_by_id(2)
            .one(&db)
            .await
            .unwrap()
            .unwrap();
        source.content = "[target](/posts/target/)".into();
        source.series = Some(crate::series::Series {
            id: "intro".into(),
            title: "Intro".into(),
            order: 1.try_into().unwrap(),
        });
        let articles = std::slice::from_ref(&source);
        let series = crate::series::contents(&source, articles, now, true).unwrap();
        let refs = crate::backlinks::index(articles, None, now, true).unwrap();
        assert_eq!(series["items"][0]["time"], due);
        assert_eq!(
            serde_json::to_value(&refs["target"][0]).unwrap()["timestamp"],
            due
        );
        assert!(!refs["target"][0].visible);
        let later = now + chrono::Duration::milliseconds(1);
        assert!(crate::backlinks::index(articles, None, later, true).unwrap()["target"][0].visible);
        article::Entity::delete_many().exec(&db).await.unwrap();
        super::export_search_index(&db, &config, &root, chrono::Utc::now())
            .await
            .unwrap();
        assert_eq!(
            fs::read_to_string(root.join("search-index.json")).unwrap(),
            "[]"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn numbered_static_navigation_uses_static_paths() {
        use crate::domain::page::{Page, PageInfo};
        let info = PageInfo::new(Page { number: 5, per: 1 }, 10);
        let period = crate::repository::article::ArticlePeriod::new(2025, 12).unwrap();
        let variants = [
            info.navigation(|page| super::static_index_url(page, None, "/")),
            info.navigation(|page| super::static_index_url(page, Some(period), "/")),
            info.navigation(|page| super::static_tag_url("rust", "updated_at", page)),
            info.navigation(|page| super::static_category_url("dev", "created_at", page)),
        ];
        let expected = [
            ("/", "/page/10/"),
            ("/archive/2025/12/", "/archive/2025/12/page/10/"),
            ("/tag/rust/updated/", "/tag/rust/updated/page/10/"),
            ("/category/dev/", "/category/dev/page/10/"),
        ];
        for (navigation, (latest, oldest)) in variants.into_iter().zip(expected) {
            let mut context = tera::Context::new();
            context.insert("pagination", &navigation);
            context.insert("total_pages", &10);
            context.insert("page", &5);
            context.insert("has_prev", &true);
            context.insert("has_next", &true);
            context.insert("prev_url", &navigation.pages[2].url);
            context.insert("next_url", &navigation.pages[4].url);
            let html = tera::Tera::one_off(
                include_str!("../../templates/partial/page.html.tera"),
                &context,
                false,
            )
            .unwrap();
            assert!(html.contains(&format!("href=\"{latest}\" aria-label=\"Latest page\"")));
            assert!(html.contains(&format!("href=\"{oldest}\" aria-label=\"Oldest page\"")));
            assert_eq!(html.matches("aria-label=\"Page ").count(), 7);
            assert!(!html.contains("?page="));
        }
    }

    #[test]
    fn special_slugs_are_encoded_in_urls_but_not_output_paths() {
        assert_eq!(
            super::static_article_url("C# 100%"),
            "/posts/C%23%20100%25/"
        );
        assert_eq!(
            super::static_tag_url("c#", "updated_at", 2),
            "/tag/c%23/updated/page/2/"
        );
        assert_eq!(
            super::static_category_url("c#", "created_at", 1),
            "/category/c%23/"
        );
        assert_eq!(
            super::static_tag_output_path("c#", "created_at", 1),
            PathBuf::from("tag/c#/index.html")
        );
    }

    #[test]
    fn assets_use_configured_directories_and_fall_back_to_content_dir() {
        let root = temp_export_dir();
        let content = root.join("content");
        let custom = root.join("custom");
        for directory in [content.join("image"), content.join("icon"), custom.clone()] {
            fs::create_dir_all(&directory).unwrap();
        }
        fs::write(content.join("image/default.png"), b"default image").unwrap();
        fs::write(content.join("icon/default.png"), b"default icon").unwrap();
        fs::write(custom.join("custom.png"), b"custom asset").unwrap();
        let config_path = root.join("blog_config.toml");
        fs::write(
            &config_path,
            format!(
                "[common]\nimage_dir = '{}'\nicon_dir = '{}'\n",
                custom.display(),
                custom.display(),
            ),
        )
        .unwrap();
        let config = crate::utils::config::load_config_from_file(&config_path);
        let out = root.join("configured");
        super::write_static_assets(&out, &content, &config).unwrap();
        for directory in ["image", "icon"] {
            assert_eq!(
                fs::read(out.join(directory).join("custom.png")).unwrap(),
                b"custom asset"
            );
            assert!(!out.join(directory).join("default.png").exists());
        }
        let fallback = root.join("fallback");
        super::write_static_assets(&fallback, &content, &Default::default()).unwrap();
        assert_eq!(
            fs::read(fallback.join("image/default.png")).unwrap(),
            b"default image"
        );
        assert_eq!(
            fs::read(fallback.join("icon/default.png")).unwrap(),
            b"default icon"
        );
        fs::remove_dir_all(root).unwrap();
    }

    #[rocket::async_test]
    async fn article_export_preserves_highlighted_rust_and_writes_matching_css() {
        use super::{SITE_CSS, export_article_pages, load_templates, write_static_assets};
        use crate::{
            entity::{article, category, tag},
            utils::config::CommonConfig,
        };
        use chrono::Utc;
        use sea_orm::{DatabaseBackend, MockDatabase};

        struct TempExport(PathBuf);
        impl Drop for TempExport {
            fn drop(&mut self) {
                let _ = fs::remove_dir_all(&self.0);
            }
        }
        let output = TempExport(temp_export_dir());
        let article = article::Model {
            id: 1,
            title: "Highlighted Rust".to_owned(),
            slug: "highlighted-rust".to_owned(),
            excerpt: None,
            content: "```rust\nfn main() {\n\tlet s = \"<script> & hello\"; // comment\n\tprintln!(\"Hello,World\");\n\tlet n = 42;\n}\n```\n\n```kotlin\nfun main() { println(\"hello\") } // comment\n```\n\n```bash\n# comment\nif true; then echo \"hello\"; fi\n```\n"
                .to_owned(),
            created_at: Utc::now(),
            updated_at: Utc::now(),
            icatch_path: None,
            table_of_contents: false,
            deprecated: false,
            series: None,
            successor: None,
            adsense_sidebar: false,
            adsense_auto_ads: false,
            section: "blog".into(),
        };
        let db = MockDatabase::new(DatabaseBackend::Sqlite)
            .append_query_results([vec![article.clone()]])
            .append_query_results([vec![article]])
            .append_query_results([Vec::<tag::Model>::new()])
            .append_query_results([Vec::<category::Model>::new()])
            .into_connection();
        let config = CommonConfig {
            age_notice_days: None,
            articles_per_page: 10,
            site_name: Some("Test Blog".to_owned()),
            description: None,
            timezone: chrono_tz::UTC,
            default_icatch_path: None,
            favicon_path: None,
            public_url: Some("https://example.com".into()),
        };
        let templates = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../templates");
        let tera = load_templates(&templates).expect("failed to load templates");
        write_static_assets(
            &output.0,
            &output.0.join("empty-content"),
            &Default::default(),
        )
        .expect("failed to export assets");
        export_article_pages(
            &tera,
            &db,
            &config,
            &Default::default(),
            &Default::default(),
            &output.0.join("cache"),
            &output.0,
        )
        .await
        .expect("failed to export article");
        let html = fs::read_to_string(output.0.join("posts/highlighted-rust/index.html"))
            .expect("missing exported article");
        assert!(
            html.replace("&#x2F;", "/")
                .contains("rel=\"canonical\" href=\"https://example.com/posts/highlighted-rust/\"")
        );
        assert!(html.contains("property=\"og:title\" content=\"Highlighted Rust\""));
        assert!(html.contains("href=\"/posts/highlighted-rust/\""));
        assert!(html.contains("href=\"/css/site.css?v=theme-8\""));
        let content = html
            .split("<div class=\"content is-medium\">")
            .nth(1)
            .expect("missing article content")
            .split("</div>")
            .next()
            .unwrap();
        assert!(
            content.contains("<pre><code data-language=") && content.contains("<span"),
            "{content}"
        );
        assert!(content.contains("</code></pre>"));
        assert!(content.contains("&lt;script&gt; &amp; hello"), "{content}");
        assert!(!content.contains("<script>"));
        assert!(!content.contains("&lt;span"));
        assert!(!content.contains("style="));
        let css = fs::read(output.0.join("css/site.css")).expect("missing exported CSS");
        assert_eq!(css, SITE_CSS);
        let css = String::from_utf8(css).expect("CSS is not UTF-8");
        assert!(
            content.split("class=\"").skip(1).all(|attribute| {
                attribute
                    .split('"')
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .all(|class| class.starts_with("syntax-"))
            }),
            "{content}"
        );
        assert!(content.contains("syntax-section"), "{content}");
        assert!(content.contains("syntax-numeric"), "{content}");
        assert!(content.contains("syntax-kotlin"), "{content}");
        assert!(content.contains("syntax-shell"), "{content}");
        for scope in [
            "syntax-keyword",
            "syntax-string",
            "syntax-comment",
            "syntax-constant",
            "syntax-support",
        ] {
            assert!(
                content.split("class=\"").skip(1).any(|attribute| {
                    attribute
                        .split('"')
                        .next()
                        .unwrap()
                        .split_whitespace()
                        .any(|class| class == scope)
                }),
                "missing {scope}: {content}"
            );
            assert!(
                css.contains(&format!(".content pre code .{scope}")),
                "missing CSS for {scope}"
            );
        }
    }

    #[test]
    fn build_redirects_file_uses_pattern_rules_instead_of_per_directory_rules() {
        let out_dir = temp_export_dir();
        fs::create_dir_all(out_dir.join("posts/one")).expect("failed to create posts/one");
        fs::create_dir_all(out_dir.join("posts/two")).expect("failed to create posts/two");
        fs::create_dir_all(out_dir.join("about")).expect("failed to create about");
        fs::create_dir_all(out_dir.join("css")).expect("failed to create css");
        fs::write(out_dir.join("posts/one/index.html"), "").expect("failed to write one");
        fs::write(out_dir.join("posts/two/index.html"), "").expect("failed to write two");
        fs::write(out_dir.join("about/index.html"), "").expect("failed to write about");

        let redirects = build_redirects_file(&out_dir).expect("failed to build redirects");

        assert!(redirects.contains("/posts/:slug /posts/:slug/ 308"));
        assert!(redirects.contains("/about /about/ 308"));
        assert_eq!(
            redirects.matches("/posts/:slug /posts/:slug/ 308").count(),
            1
        );
        assert!(!redirects.contains("/posts/one /posts/one/ 308"));
        assert!(!redirects.contains("/posts/two /posts/two/ 308"));
        assert!(!redirects.contains("/css /css/ 308"));

        fs::remove_dir_all(out_dir).expect("failed to remove temp export dir");
    }
}

#[cfg(test)]
mod home_navigation_tests {
    use super::*;
    use crate::entity::{article, article_category, article_tag, category, fixed_content, tag};
    use sea_orm::{ConnectionTrait, Database, Schema};

    #[rocket::async_test]
    async fn retained_indexes_link_to_all_articles_when_home_changes() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        let backend = db.get_database_backend();
        let schema = Schema::new(backend);
        for table in [
            schema.create_table_from_entity(article::Entity),
            schema.create_table_from_entity(tag::Entity),
            schema.create_table_from_entity(category::Entity),
            schema.create_table_from_entity(article_tag::Entity),
            schema.create_table_from_entity(article_category::Entity),
            schema.create_table_from_entity(fixed_content::Entity),
        ] {
            db.execute(backend.build(&table)).await.unwrap();
        }
        for (id, date) in [(1, "2020-01-01"), (2, "2020-01-01"), (3, "2020-01-01")] {
            let matter = crate::utils::front_matter::FrontMatter::new(
                format!("Article {id}"),
                format!("article-{id}"),
                false,
                Some(date.into()),
                None,
                None,
                vec![],
                vec![],
            );
            crate::seed::article::seed_article(&db, &matter, "body")
                .await
                .unwrap();
        }
        db.execute(sea_orm::Statement::from_string(backend,
            "INSERT INTO fixed_content (title, slug, content, created_at, updated_at) VALUES ('Fixed home', 'about', 'fixed body', '2020-01-01T00:00:00Z', '2020-01-01T00:00:00Z')"
        )).await.unwrap();
        let root = std::env::temp_dir().join(format!(
            "home-index-links-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let out = root.join("dist");
        let paths = ExportPaths {
            templates_dir: PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../templates"),
            content_dir: root.join("content"),
        };
        for (home, first_url) in [("all", "/"), ("blog", "/all/"), ("about", "/all/")] {
            let navigation = format!(
                r#"
                home = "{home}"
                default_section = "blog"
                tabs = [
                    {{kind = "all", id = "all", label = "すべて"}},
                    {{kind = "section", id = "blog", label = "Section home"}},
                    {{kind = "page", id = "about", label = "About", slug = "about"}}
                ]
            "#
            );
            let config = HashMap::from([
                ("articles_per_page".into(), "1".into()),
                ("public_url".into(), "https://example.com".into()),
                ("site_name".into(), "Fixture blog".into()),
                ("description".into(), "About the blog".into()),
                ("default_icatch_path".into(), "/image/share.png".into()),
                ("navigation".into(), navigation),
            ]);
            export_site(&db, &config, &out, &paths).await.unwrap();
            let html = |path: &str| {
                html_escape::decode_html_entities(&fs::read_to_string(out.join(path)).unwrap())
                    .into_owned()
            };
            let home_html = html("index.html");
            for tag in [
                r#"property="og:type" content="website""#,
                r#"property="og:title" content="Fixture blog""#,
                r#"property="og:site_name" content="Fixture blog""#,
                r#"property="og:description" content="About the blog""#,
                r#"property="og:url" content="https://example.com/""#,
                r#"property="og:image" content="https://example.com/image/share.png""#,
                r#"name="twitter:card" content="summary_large_image""#,
            ] {
                assert!(home_html.contains(tag), "{home}: {tag}");
            }
            let (_, footer) = home_html.split_once(r#"<footer class="footer">"#).unwrap();
            assert!(footer.contains(r#"href="/about/">About</a>"#));
            let article = html("posts/article-1/index.html");
            assert!(article.contains(r#"property="og:type" content="article""#));
            assert!(article.contains(r#"name="twitter:card" content="summary_large_image""#));
            let page = html("page/2/index.html");
            for link in [
                format!("class=\"pagination-previous\" href=\"{first_url}\""),
                format!("href=\"{first_url}\" aria-label=\"Latest page\""),
                format!("href=\"{first_url}\" aria-label=\"Page 1\""),
                format!("href=\"{first_url}\" id=\"clear-search\""),
            ] {
                assert!(page.contains(&link), "{home}: {link}");
            }
            assert!(page.contains("href=\"/page/3/\""));
            for path in [
                "page/2/index.html",
                "archive/2020/01/index.html",
                "archive/2020/01/page/2/index.html",
            ] {
                assert!(
                    html(path).contains(&format!(
                        "data-href=\"{first_url}\" data-search-href=\"/search/\""
                    )),
                    "{home}: {path}"
                );
            }
            for tab in ["all", "sections/blog"] {
                let base = format!("/{tab}/");
                let month = format!("{base}archive/2020/01/");
                let tab_page = html(&format!("{tab}/index.html"));
                assert!(tab_page.contains(&format!("data-href=\"{month}\"")));
                let second = html(&format!("{tab}/archive/2020/01/page/2/index.html"));
                let suffix = if tab == "all" { "?from=all" } else { "" };
                assert!(second.contains(&format!("href=\"/posts/article-2/{suffix}\"")));
                assert!(second.contains(&format!("data-href=\"{base}\"")));
                assert!(
                    second.contains(&format!("class=\"pagination-previous\" href=\"{month}\""))
                );
            }
            let archive = html("archive/2020/01/page/2/index.html");
            assert!(archive.contains("class=\"pagination-previous\" href=\"/archive/2020/01/\""));
            let destination = if first_url == "/" {
                "index.html"
            } else {
                "all/index.html"
            };
            assert!(html(destination).contains("href=\"/posts/article-3/?from=all\""));
            assert!(html("page/2/index.html").contains("href=\"/posts/article-2/?from=all\""));
            assert!(html("page/3/index.html").contains("href=\"/posts/article-1/?from=all\""));
            for path in [
                "search/index.html",
                "archive/2020/01/index.html",
                "page/2/index.html",
            ] {
                let page = html(path);
                assert!(page.contains("action=\"/search/\""));
                assert!(page.contains("data-search-url=\"/search/\""));
                assert!(page.contains("data-static-search=\"true\""));
            }
            assert!(html("search/index.html").contains("href=\"/posts/article-3/?from=all\""));
            if home == "about" {
                assert!(
                    html("index.html")
                        .contains("<h1 id=\"post-title\" class=\"title is-2\">Fixed home</h1>")
                );
            }
            if home == "blog" {
                assert!(html("index.html").contains("<h1 class=\"title\">Section home</h1>"));
            }
        }
        fs::remove_dir_all(root).unwrap();
    }
}
