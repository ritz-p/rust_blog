use crate::entity;
use crate::entity::article::ActiveModel;
use crate::entity_extension;
use crate::utils;
use chrono::DateTime;
use chrono::NaiveDate;
use chrono::NaiveDateTime;
use chrono::TimeZone;
use chrono::Timelike;
use chrono::Utc;
use chrono_tz::Tz;
use entity::{
    article::Column as ArticleColumn, article::Entity as ArticleEntity,
    article::Model as ArticleModel,
};
use entity_extension::article::ArticleValidator;
use garde::Report;
use garde::Validate;
use sea_orm::{
    ActiveModelTrait, ActiveValue, ColumnTrait, ConnectionTrait, DbErr, EntityTrait,
    IntoActiveModel, QueryFilter, Set,
};
use std::default::Default;
use utils::front_matter::FrontMatter;

pub async fn prepare(
    db: &impl ConnectionTrait,
    front_matter: &FrontMatter,
    body: &str,
    timezone: Tz,
) -> Result<ActiveModel, DbErr> {
    let now = Utc::now().with_nanosecond(0).unwrap_or_else(Utc::now);
    let model: Option<ArticleModel> = ArticleEntity::find()
        .filter(ArticleColumn::Slug.eq(front_matter.slug.clone()))
        .one(db)
        .await?;
    let existing_created_at = model.as_ref().map(|model| model.created_at);
    let mut active_model = match model {
        Some(model) => model.into_active_model(),
        None => Default::default(),
    };
    if let Some(created_at) = resolve_created_at(existing_created_at, front_matter, now, timezone)?
    {
        active_model.created_at.set_if_not_equals(created_at);
    }
    active_model
        .title
        .set_if_not_equals(front_matter.title.clone());
    active_model
        .slug
        .set_if_not_equals(front_matter.slug.clone());
    active_model
        .excerpt
        .set_if_not_equals(front_matter.excerpt.clone());
    active_model
        .icatch_path
        .set_if_not_equals(front_matter.icatch_path.clone());
    active_model.section.set_if_not_equals(
        front_matter
            .section
            .clone()
            .unwrap_or_else(|| "blog".into()),
    );
    active_model
        .successor
        .set_if_not_equals(front_matter.successor.clone());
    active_model
        .series
        .set_if_not_equals(front_matter.series.clone());
    active_model.content.set_if_not_equals(body.to_string());
    active_model
        .table_of_contents
        .set_if_not_equals(front_matter.table_of_contents);
    active_model
        .deprecated
        .set_if_not_equals(front_matter.deprecated);
    active_model
        .adsense_sidebar
        .set_if_not_equals(front_matter.adsense_sidebar);
    active_model
        .adsense_auto_ads
        .set_if_not_equals(front_matter.adsense_auto_ads);
    Ok(active_model)
}

fn resolve_created_at(
    existing_created_at: Option<DateTime<Utc>>,
    front_matter: &FrontMatter,
    now: DateTime<Utc>,
    timezone: Tz,
) -> Result<Option<DateTime<Utc>>, DbErr> {
    match front_matter.created_at.as_deref() {
        Some(raw) => Ok(Some(parse_created_at(raw, timezone)?)),
        None => {
            if existing_created_at.is_some() {
                Ok(None)
            } else {
                Ok(Some(now))
            }
        }
    }
}

pub fn parse_created_at(raw: &str, timezone: Tz) -> Result<DateTime<Utc>, DbErr> {
    if let Ok(dt) = DateTime::parse_from_rfc3339(raw) {
        return Ok(dt.to_utc());
    }
    let local = NaiveDateTime::parse_from_str(raw, "%Y-%m-%d %H:%M:%S")
        .or_else(|_| NaiveDateTime::parse_from_str(raw, "%Y-%m-%dT%H:%M:%S"))
        .or_else(|_| NaiveDate::parse_from_str(raw, "%Y-%m-%d").map(|date| date.and_time(chrono::NaiveTime::MIN)))
        .map_err(|_| DbErr::Custom(format!("invalid created_at format: {raw} (expected RFC3339, YYYY-MM-DD[ T]HH:MM:SS or YYYY-MM-DD)")))?;
    timezone.from_local_datetime(&local).single().map(|date| date.to_utc())
        .ok_or_else(|| DbErr::Custom(format!("created_at {raw:?} is ambiguous or nonexistent in {timezone}; specify an RFC3339 offset")))
}

pub fn validate(front_matter: &FrontMatter, body: &str) -> Result<(), Report> {
    let now = Utc::now().with_nanosecond(0).unwrap_or_else(Utc::now);

    let validator = ArticleValidator {
        title: front_matter.title.clone(),
        slug: front_matter.slug.clone(),
        excerpt: front_matter.excerpt.clone(),
        icatch_path: front_matter.icatch_path.clone(),
        content: body.to_string(),
        created_at: now,
        updated_at: now,
    };
    validator.validate()
}

pub async fn upsert(
    db: &impl ConnectionTrait,
    mut active_model: ActiveModel,
) -> Result<i32, DbErr> {
    if active_model.is_changed()
        && let Some(utc) = Utc::now().with_nanosecond(0)
    {
        active_model.updated_at = Set(utc);
    }
    let saved: ActiveModel = active_model.save(db).await?;
    match saved.id {
        ActiveValue::Set(id) | ActiveValue::Unchanged(id) => Ok(id),
        ActiveValue::NotSet => Err(DbErr::Custom("article id not set".into())),
    }
}

#[cfg(test)]
mod tests {
    use super::parse_created_at;
    use super::resolve_created_at;
    use crate::utils::front_matter::FrontMatter;
    use chrono::{TimeZone, Utc};

    fn front_matter_with_created_at(created_at: Option<&str>) -> FrontMatter {
        FrontMatter::new(
            "title".to_string(),
            "slug".to_string(),
            false,
            created_at.map(str::to_string),
            Some("excerpt".to_string()),
            None,
            vec![],
            vec![],
        )
    }

    #[test]
    fn resolve_created_at_uses_front_matter_value_when_present() {
        let fm = front_matter_with_created_at(Some("2026-01-01T12:34:56Z"));
        let now = Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        let result = resolve_created_at(None, &fm, now, chrono_tz::Asia::Tokyo)
            .expect("created_at should parse");
        assert_eq!(
            result,
            Some(Utc.with_ymd_and_hms(2026, 1, 1, 12, 34, 56).unwrap())
        );
    }

    #[test]
    fn resolve_created_at_uses_now_for_new_article_when_missing() {
        let fm = front_matter_with_created_at(None);
        let now = Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        let result =
            resolve_created_at(None, &fm, now, chrono_tz::Asia::Tokyo).expect("should use now");
        assert_eq!(result, Some(now));
    }

    #[test]
    fn resolve_created_at_keeps_existing_for_existing_article_when_missing() {
        let fm = front_matter_with_created_at(None);
        let now = Utc.with_ymd_and_hms(2026, 2, 1, 0, 0, 0).unwrap();
        let existing = Utc.with_ymd_and_hms(2025, 2, 1, 0, 0, 0).unwrap();
        let result = resolve_created_at(Some(existing), &fm, now, chrono_tz::Asia::Tokyo)
            .expect("should keep existing");
        assert_eq!(result, None);
    }

    #[test]
    fn local_times_use_utc_or_the_configured_zone_and_reject_ambiguous_times() {
        let ny = chrono_tz::America::New_York;
        assert_eq!(
            parse_created_at("2026-07-01", chrono_tz::UTC)
                .unwrap()
                .to_rfc3339(),
            "2026-07-01T00:00:00+00:00"
        );
        assert_eq!(
            parse_created_at("2026-07-01T09:00:00", ny)
                .unwrap()
                .to_rfc3339(),
            "2026-07-01T13:00:00+00:00"
        );
        assert!(parse_created_at("2026-03-08T02:30:00", ny).is_err());
        assert!(parse_created_at("2026-11-01T01:30:00", ny).is_err());
        assert_eq!(
            parse_created_at("2026-11-01T01:30:00-05:00", chrono_tz::UTC)
                .unwrap()
                .to_rfc3339(),
            "2026-11-01T06:30:00+00:00"
        );
    }

    #[test]
    fn parse_created_at_treats_naive_datetime_as_jst() {
        let parsed =
            parse_created_at("2026-02-18 09:30:00", chrono_tz::Asia::Tokyo).expect("must parse");
        assert_eq!(parsed, Utc.with_ymd_and_hms(2026, 2, 18, 0, 30, 0).unwrap());
    }

    #[test]
    fn parse_created_at_treats_date_only_as_jst_midnight() {
        let parsed = parse_created_at("2026-02-18", chrono_tz::Asia::Tokyo).expect("must parse");
        assert_eq!(parsed, Utc.with_ymd_and_hms(2026, 2, 17, 15, 0, 0).unwrap());
    }

    #[test]
    fn front_matter_deserializes_date_as_created_at() {
        let fm: FrontMatter = serde_yaml::from_str(
            r#"
title: title
slug: slug
date: 2026-02-18
tags: []
categories: []
"#,
        )
        .expect("front matter should deserialize");

        assert_eq!(fm.created_at, Some("2026-02-18".to_string()));
    }
}
