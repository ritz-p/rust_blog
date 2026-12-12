pub mod article;
pub mod config;
mod file_timestamp;
pub mod fixed_content;
pub mod markdown;
mod taxonomy;

use anyhow::{Context, Result, ensure};
use article::{delete_article_by_slug, seed_article_in_timezone, seed_category, seed_tag};
use config::{PathConfig, env::load_env};
use fixed_content::seed_fixed_content;
use markdown::{
    markdown_files, parse_markdown_to_fixed_content_matter, parse_markdown_to_front_matter,
};
use sea_orm::{DatabaseConnection, TransactionTrait};
use std::path::Path;

pub async fn run_all(db: DatabaseConnection) -> Result<()> {
    run_with_config(
        &db,
        &load_env(),
        std::env::var("RUST_BLOG_REQUIRE_CREATED_AT").as_deref() == Ok("1"),
        std::env::var("RUST_BLOG_FILE_TIMESTAMPS").as_deref() == Ok("1"),
    )
    .await
}

async fn run_with_config(
    db: &DatabaseConnection,
    config: &PathConfig,
    require_created_at: bool,
    file_timestamps: bool,
) -> Result<()> {
    let timezone = crate::utils::config::timezone(&crate::utils::config::load_config())?;
    let mut errors = Vec::new();
    let mut succeeded = 0;
    let mut slug_errors = validate_input_slugs(config);
    let mut live = std::collections::HashSet::new();
    let mut series_orders = std::collections::HashMap::new();
    let mut series_titles = std::collections::HashMap::new();
    let mut successors = Vec::new();
    for path in markdown_files(&config.article_path).flatten() {
        if let Ok((matter, _)) = parse_markdown_to_front_matter(&path)
            && !matter.deleted
        {
            if let Some(series) = matter.series {
                if series.id.trim().is_empty() || series.title.trim().is_empty() {
                    slug_errors.insert(path.clone(), "series id and title must be nonempty".into());
                }
                if let Some(first) =
                    series_orders.insert((series.id.clone(), series.order), path.clone())
                {
                    let message =
                        format!("duplicate order {} for series {}", series.order, series.id);
                    slug_errors.insert(first, message.clone());
                    slug_errors.insert(path.clone(), message);
                }
                let (title, first) = series_titles
                    .entry(series.id)
                    .or_insert_with(|| (series.title.clone(), path.clone()));
                if series.title != *title {
                    slug_errors.insert(first.clone(), "conflicting series titles".into());
                    slug_errors.insert(path.clone(), "conflicting series titles".into());
                }
            }
            if let Some(target) = matter.successor {
                successors.push((path, matter.slug.clone(), target));
            }
            live.insert(matter.slug);
        }
    }
    for (path, source, target) in successors {
        if target == source {
            slug_errors.insert(path, format!("{source}: successor points to itself"));
        } else if !live.contains(&target) {
            slug_errors.insert(
                path,
                format!("{source}: successor {target:?} does not exist"),
            );
        }
    }
    if let Err(error) = taxonomy::normalize(db).await {
        errors.push(format!("taxonomy normalization: {error:#}"));
    }
    for (dir, article) in [
        (&config.fixed_content_path, false),
        (&config.article_path, true),
    ] {
        for entry in markdown_files(dir) {
            let path = match entry {
                Ok(path) => path,
                Err(error) => {
                    errors.push(format!(
                        "{}: traversal: {error}",
                        error.path().unwrap_or(Path::new(dir)).display()
                    ));
                    continue;
                }
            };
            if let Some(error) = slug_errors.get(&path) {
                errors.push(format!("{}: {error}", path.display()));
                continue;
            }
            let result = if article {
                seed_article_file(db, &path, require_created_at, file_timestamps, timezone).await
            } else {
                seed_fixed_file(db, &path, file_timestamps).await
            };
            match result {
                Ok(()) => succeeded += 1,
                Err(error) => errors.push(format!("{}: {error:#}", path.display())),
            }
        }
    }
    println!(
        "Seed completed: {succeeded} file(s) succeeded, {} error(s)",
        errors.len()
    );
    ensure!(errors.is_empty(), "Seed errors:\n{}", errors.join("\n"));
    taxonomy::prune(db)
        .await
        .context("remove unused taxonomy")?;
    Ok(())
}

fn validate_input_slugs(
    config: &PathConfig,
) -> std::collections::HashMap<std::path::PathBuf, String> {
    use std::{collections::HashMap, path::PathBuf};
    let mut errors = HashMap::new();
    for (directory, fixed) in [
        (&config.fixed_content_path, true),
        (&config.article_path, false),
    ] {
        let mut groups: HashMap<String, Vec<PathBuf>> = HashMap::new();
        for path in markdown_files(directory).flatten() {
            let slug = markdown::parse_markdown_slug(&path);
            if let Ok(slug) = slug {
                let validation = if fixed {
                    crate::slug::validate_fixed(&slug)
                } else {
                    crate::slug::validate(&slug, 100)
                };
                if let Err(error) = validation {
                    errors.insert(path, error.to_string());
                } else {
                    groups
                        .entry(crate::slug::collision_key(&slug))
                        .or_default()
                        .push(path);
                }
            }
        }
        for (slug, paths) in groups {
            if paths.len() > 1 {
                let names = paths
                    .iter()
                    .map(|path| path.display().to_string())
                    .collect::<Vec<_>>()
                    .join(", ");
                for path in paths {
                    errors.insert(path, format!("duplicate slug {slug:?}: {names}"));
                }
            }
        }
    }
    errors
}

async fn seed_article_file(
    db: &DatabaseConnection,
    path: &Path,
    require_created_at: bool,
    file_timestamps: bool,
    timezone: chrono_tz::Tz,
) -> Result<()> {
    let (mut matter, body) =
        parse_markdown_to_front_matter(path).map_err(|error| anyhow::anyhow!("parse: {error}"))?;
    if matter.deleted {
        delete_article_by_slug(db, &matter.slug)
            .await
            .context("delete article")?;
        return Ok(());
    }
    let navigation = crate::sections::Navigation::load()?;
    let section = matter
        .section
        .get_or_insert(navigation.default_section.clone());
    navigation.validate_section(section)?;
    ensure!(
        !require_created_at || matter.created_at.is_some(),
        "static export requires created_at (or date) in article front matter"
    );
    let timestamp = file_timestamps
        .then(|| file_timestamp::updated_at(path))
        .transpose()?;
    let tx = db.begin().await.context("begin article transaction")?;
    let result: Result<()> = async {
        let db = &tx;
        let id = seed_article_in_timezone(db, &matter, &body, timezone)
            .await
            .context("save article")?;
        let mut errors = Vec::new();
        if let Err(error) = seed_tag(db, &matter, id).await {
            errors.push(format!("save tags: {error:#}"));
        }
        if let Err(error) = seed_category(db, &matter, id).await {
            errors.push(format!("save categories: {error:#}"));
        }
        ensure!(errors.is_empty(), "{}", errors.join("; "));
        if let Some(timestamp) = timestamp {
            use sea_orm::{EntityTrait, Set};
            crate::entity::article::Entity::update(crate::entity::article::ActiveModel {
                id: Set(id),
                updated_at: Set(timestamp),
                ..Default::default()
            })
            .exec(db)
            .await?;
        }
        Ok(())
    }
    .await;
    match result {
        Ok(()) => tx.commit().await.context("commit article transaction"),
        Err(error) => {
            tx.rollback()
                .await
                .with_context(|| format!("rollback article transaction after {error:#}"))?;
            Err(error)
        }
    }
}

async fn seed_fixed_file(
    db: &DatabaseConnection,
    path: &Path,
    file_timestamps: bool,
) -> Result<()> {
    let (matter, body) = parse_markdown_to_fixed_content_matter(path)
        .map_err(|error| anyhow::anyhow!("parse: {error}"))?;
    let timestamp = file_timestamps
        .then(|| file_timestamp::updated_at(path))
        .transpose()?;
    let id = seed_fixed_content(db, &matter, &body)
        .await
        .context("save fixed page")?;
    if let Some(timestamp) = timestamp {
        use sea_orm::{EntityTrait, Set};
        crate::entity::fixed_content::Entity::update(crate::entity::fixed_content::ActiveModel {
            id: Set(id),
            updated_at: Set(timestamp),
            ..Default::default()
        })
        .exec(db)
        .await?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::entity::{article, article_category, article_tag, category, tag};
    use sea_orm::{ConnectionTrait, Database, EntityTrait, Schema, Statement};

    #[rocket::async_test]
    async fn relation_failure_rolls_back_article_and_all_relations() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        let backend = db.get_database_backend();
        let schema = Schema::new(backend);
        for table in [
            schema.create_table_from_entity(article::Entity),
            schema.create_table_from_entity(tag::Entity),
            schema.create_table_from_entity(category::Entity),
            schema.create_table_from_entity(article_tag::Entity),
            schema.create_table_from_entity(article_category::Entity),
        ] {
            db.execute(backend.build(&table)).await.unwrap();
        }
        let root = std::env::temp_dir().join(format!(
            "seed-rollback-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("article.md");
        let document = |slug: &str, title: &str, tag: &str, category: &str| {
            format!(
                "---\ntitle: {title}\nslug: {slug}\ndate: 2020-01-01\ntags: [{tag}]\ncategories: [{category}]\n---\nbody"
            )
        };
        std::fs::write(
            &path,
            document("existing", "Before", "old-tag", "old-category"),
        )
        .unwrap();
        seed_article_file(&db, &path, true, false, chrono_tz::UTC)
            .await
            .unwrap();
        let before = article::Entity::find().one(&db).await.unwrap().unwrap();
        db.execute(Statement::from_string(backend, "CREATE TRIGGER reject_category BEFORE INSERT ON category WHEN NEW.slug = 'reject' BEGIN SELECT RAISE(FAIL, 'rejected category'); END;")).await.unwrap();
        for slug in ["existing", "new"] {
            std::fs::write(&path, document(slug, "After", "new-tag", "reject")).unwrap();
            let error = seed_article_file(&db, &path, true, true, chrono_tz::UTC)
                .await
                .unwrap_err();
            assert!(format!("{error:#}").contains("rejected category"));
            assert_eq!(
                article::Entity::find().all(&db).await.unwrap(),
                vec![before.clone()]
            );
            assert_eq!(
                tag::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .iter()
                    .map(|tag| tag.slug.as_str())
                    .collect::<Vec<_>>(),
                vec!["old-tag"]
            );
            assert_eq!(
                category::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .iter()
                    .map(|category| category.slug.as_str())
                    .collect::<Vec<_>>(),
                vec!["old-category"]
            );
            assert_eq!(article_tag::Entity::find().all(&db).await.unwrap().len(), 1);
            assert_eq!(
                article_category::Entity::find()
                    .all(&db)
                    .await
                    .unwrap()
                    .len(),
                1
            );
        }
        std::fs::write(
            &path,
            document("later", "Valid", "next-tag", "next-category"),
        )
        .unwrap();
        seed_article_file(&db, &path, true, false, chrono_tz::UTC)
            .await
            .unwrap();
        assert_eq!(article::Entity::find().all(&db).await.unwrap().len(), 2);
        std::fs::remove_dir_all(root).unwrap();
    }

    #[rocket::async_test]
    async fn file_timestamp_survives_fresh_export_databases() {
        let root = std::env::temp_dir().join(format!(
            "seed-file-time-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        std::fs::create_dir_all(&root).unwrap();
        let path = root.join("article.md");
        std::fs::write(
            &path,
            "---\ntitle: Test\nslug: stable\ndate: 2020-01-01\ntags: []\ncategories: []\n---\nbody",
        )
        .unwrap();
        let expected = file_timestamp::updated_at(&path).unwrap();
        for _ in 0..2 {
            let db = Database::connect("sqlite::memory:").await.unwrap();
            let backend = db.get_database_backend();
            let schema = Schema::new(backend);
            for table in [
                schema.create_table_from_entity(article::Entity),
                schema.create_table_from_entity(tag::Entity),
                schema.create_table_from_entity(category::Entity),
                schema.create_table_from_entity(article_tag::Entity),
                schema.create_table_from_entity(article_category::Entity),
            ] {
                db.execute(backend.build(&table)).await.unwrap();
            }
            seed_article_file(&db, &path, true, true, chrono_tz::UTC)
                .await
                .unwrap();
            let saved = article::Entity::find().one(&db).await.unwrap().unwrap();
            assert_eq!(saved.updated_at, expected);
            assert!(saved.created_at < saved.updated_at);
        }
        std::fs::remove_dir_all(root).unwrap();
    }

    #[rocket::async_test]
    async fn collects_errors_and_seeds_later_files() {
        let db = Database::connect("sqlite::memory:").await.unwrap();
        let backend = db.get_database_backend();
        let schema = Schema::new(backend);
        for table in [
            schema.create_table_from_entity(article::Entity),
            schema.create_table_from_entity(tag::Entity),
            schema.create_table_from_entity(category::Entity),
            schema.create_table_from_entity(article_tag::Entity),
            schema.create_table_from_entity(article_category::Entity),
        ] {
            db.execute(backend.build(&table)).await.unwrap();
        }
        db.execute(Statement::from_string(backend, "CREATE TRIGGER reject_article BEFORE INSERT ON article WHEN NEW.slug = 'reject' BEGIN SELECT RAISE(FAIL, 'rejected article'); END;")).await.unwrap();
        let root = std::env::temp_dir().join(format!(
            "seed-errors-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let articles = root.join("articles");
        std::fs::create_dir_all(&articles).unwrap();
        std::fs::write(articles.join("01-broken.md"), "broken").unwrap();
        for (file, slug) in [
            ("00-duplicate-a.md", "Σ"),
            ("00-duplicate-b.md", "ς"),
            ("00-invalid-slug.md", "COM¹"),
        ] {
            std::fs::write(articles.join(file), format!("---\ntitle: Test\nslug: {slug}\ndate: 2026-01-01\ntags: []\ncategories: []\n---\nbody")).unwrap();
        }
        std::fs::write(
            articles.join("00-duplicate-b.md"),
            "---\nslug: ς\ntags: false\ncategories: []\n---\nbody",
        )
        .unwrap();
        std::fs::write(
            articles.join("01-invalid.md"),
            "---\ntitle: ''\nslug: invalid\ndate: 2026-01-01\ntags: []\ncategories: []\n---\nbody",
        )
        .unwrap();
        for (file, slug, date) in [
            ("02-date.md", "no-date", ""),
            ("03-db.md", "reject", "date: 2026-01-01\n"),
            ("04-good.md", "good", "date: 2026-01-01\n"),
        ] {
            std::fs::write(
                articles.join(file),
                format!(
                    "---\ntitle: Test\nslug: {slug}\n{date}tags: []\ncategories: []\n---\nbody"
                ),
            )
            .unwrap();
        }
        let config = PathConfig {
            fixed_content_path: root.join("missing-fixed").to_str().unwrap().into(),
            article_path: articles.to_str().unwrap().into(),
        };
        let error = run_with_config(&db, &config, true, false)
            .await
            .unwrap_err()
            .to_string();
        for expected in [
            "missing-fixed",
            "00-duplicate-a.md",
            "00-duplicate-b.md",
            "duplicate slug",
            "00-invalid-slug.md",
            "01-broken.md",
            "01-invalid.md",
            "02-date.md",
            "03-db.md",
            "rejected article",
        ] {
            assert!(error.contains(expected), "{error}");
        }
        let saved = article::Entity::find().all(&db).await.unwrap();
        assert_eq!(saved.len(), 1);
        assert_eq!(saved[0].slug, "good");
        std::fs::remove_dir_all(root).unwrap();
    }
}

#[cfg(test)]
mod slug_tests {
    use super::*;

    #[test]
    fn preflight_rejects_duplicate_documents_before_seed() {
        let root = std::env::temp_dir().join(format!(
            "slug-input-{}-{}",
            std::process::id(),
            chrono::Utc::now().timestamp_nanos_opt().unwrap()
        ));
        let articles = root.join("articles");
        let fixed = root.join("fixed");
        std::fs::create_dir_all(&articles).unwrap();
        std::fs::create_dir_all(&fixed).unwrap();
        let document = "---\ntitle: Test\nslug: same\ntags: []\ncategories: []\n---\nbody";
        std::fs::write(articles.join("a.md"), document).unwrap();
        std::fs::write(articles.join("b.md"), document).unwrap();
        std::fs::write(fixed.join("a.md"), document).unwrap();
        let config = config::PathConfig {
            article_path: articles.to_str().unwrap().into(),
            fixed_content_path: fixed.to_str().unwrap().into(),
        };
        let error = validate_input_slugs(&config)
            .values()
            .cloned()
            .collect::<Vec<_>>()
            .join("; ");
        assert!(
            error.contains("duplicate slug") && error.contains("a.md") && error.contains("b.md")
        );
        std::fs::remove_file(articles.join("b.md")).unwrap();
        assert!(validate_input_slugs(&config).is_empty());
        for directory in [&articles, &fixed] {
            for invalid in [
                document.replace("title: Test\n", ""),
                document.replace("title: Test", "title: []"),
            ] {
                std::fs::write(directory.join("b.md"), invalid).unwrap();
                let errors = validate_input_slugs(&config);
                for name in ["a.md", "b.md"] {
                    assert!(
                        errors
                            .get(&directory.join(name))
                            .unwrap()
                            .contains("duplicate slug")
                    );
                }
                std::fs::remove_file(directory.join("b.md")).unwrap();
            }
        }
        std::fs::write(
            articles.join("b.md"),
            document.replace("tags: []", "tags: false"),
        )
        .unwrap();
        let errors = validate_input_slugs(&config);
        assert!(errors.contains_key(&articles.join("a.md")));
        assert!(errors.contains_key(&articles.join("b.md")));
        std::fs::remove_file(articles.join("b.md")).unwrap();
        std::fs::write(
            fixed.join("a.md"),
            document.replace("slug: same", "slug: tags"),
        )
        .unwrap();
        assert!(
            validate_input_slugs(&config)
                .values()
                .cloned()
                .collect::<Vec<_>>()
                .join("; ")
                .contains("reserved route")
        );
        std::fs::remove_dir_all(root).unwrap();
    }
}
