use crate::{
    domain::page::{Page, PageInfo},
    entity::article,
    utils::{config::CommonConfig, url_segment},
};
use chrono::{DateTime, Utc};
use sea_orm::{
    ColumnTrait, DatabaseConnection, EntityTrait, PaginatorTrait, QueryFilter, QueryOrder,
    QuerySelect, sea_query::Expr,
};
use serde_json::json;

pub async fn listing(
    db: &DatabaseConnection,
    config: &CommonConfig,
    number: u64,
    now: DateTime<Utc>,
    is_static: bool,
) -> anyhow::Result<(tera::Context, PageInfo)> {
    let query = article::Entity::find()
        .filter(article::Column::CreatedAt.lte(now))
        .filter(Expr::col(article::Column::UpdatedAt).gt(Expr::col(article::Column::CreatedAt)));
    let page = PageInfo::new(
        Page {
            number,
            per: config.articles_per_page.max(1),
        },
        query.clone().count(db).await?,
    );
    let records = query
        .order_by_desc(article::Column::UpdatedAt)
        .order_by_desc(article::Column::CreatedAt)
        .order_by_desc(article::Column::Id)
        .offset((page.current_page - 1) * page.per)
        .limit(page.per)
        .all(db)
        .await?;
    let url = |number| {
        if !is_static {
            format!("/all/updated?page={number}")
        } else if number == 1 {
            "/all/updated/".into()
        } else {
            format!("/all/updated/page/{number}/")
        }
    };
    let mut ctx = tera::Context::new();
    let articles: Vec<_> = records.into_iter().map(|a|json!({
        "title": a.title,"url":format!("/posts/{}{}",url_segment(&a.slug), if is_static {"/"} else {""}),
        "created_at": a.created_at.with_timezone(&config.timezone).to_rfc3339(),
        "updated_at": a.updated_at.with_timezone(&config.timezone).to_rfc3339()
    })).collect();
    ctx.insert("articles", &articles);
    ctx.insert("site_name", &config.site_name);
    ctx.insert("favicon_path", &config.favicon_path);
    ctx.insert("page", &page.current_page);
    ctx.insert("total_pages", &page.total_pages);
    ctx.insert("has_prev", &page.has_prev);
    ctx.insert("has_next", &page.has_next);
    ctx.insert("prev_url", &url(page.prev_page));
    ctx.insert("next_url", &url(page.next_page));
    ctx.insert("pagination", &page.navigation(url));
    Ok((ctx, page))
}
