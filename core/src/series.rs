use crate::entity::article;
use chrono::{DateTime, Utc};
use sea_orm::FromJsonQueryResult;
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::num::NonZeroU32;

#[derive(Clone, Debug, Deserialize, Eq, FromJsonQueryResult, PartialEq, Serialize)]
pub struct Series {
    pub id: String,
    pub title: String,
    pub order: NonZeroU32,
}

pub fn contents(
    current: &article::Model,
    articles: &[article::Model],
    now: DateTime<Utc>,
    is_static: bool,
) -> Option<Value> {
    let series = current.series.as_ref()?;
    let mut members: Vec<_> = articles
        .iter()
        .filter_map(|a| {
            let part = a.series.as_ref()?;
            (part.id == series.id && (is_static || a.created_at <= now)).then_some((part.order, a))
        })
        .collect();
    members.sort_by_key(|(order, _)| *order);
    let item = |a: &article::Model| {
        json!({
            "title": a.title, "url": format!("/posts/{}{}", crate::utils::url_segment(&a.slug), if is_static { "/" } else { "" }),
            "order": a.series.as_ref().map(|s| s.order), "time": crate::utils::publication_millis(a.created_at), "visible": a.created_at <= now, "current": a.id == current.id
        })
    };
    Some(json!({
        "title": series.title, "order": series.order,
        "items": members.iter().map(|(_, a)| item(a)).collect::<Vec<_>>(),
        "previous": members.iter().rev().find(|(o,a)| *o < series.order && a.created_at <= now).map(|(_,a)|item(a)),
        "next": members.iter().find(|(o,a)| *o > series.order && a.created_at <= now).map(|(_,a)|item(a))
    }))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn navigation_follows_series_order_and_publication_time() {
        let now = DateTime::from_timestamp(100, 0).unwrap();
        let make = |id: i32, order: u32, timestamp: i64| {
            serde_json::from_value(json!({
            "id": id, "title": format!("Part {order}"), "slug": format!("part-{order}"),
            "section":"blog","content":"","created_at":DateTime::from_timestamp(timestamp,0).unwrap(),
            "updated_at":now,"table_of_contents":false,"deprecated":false,"adsense_auto_ads":false,
            "adsense_sidebar":false,"series":{"id":"tutorial","title":"Tutorial","order":order}
        })).unwrap()
        };
        let parts = [make(1, 3, 100), make(2, 1, 90), make(3, 2, 101)];
        for is_static in [false, true] {
            let nav = contents(&parts[0], &parts, now, is_static).unwrap();
            assert_eq!(nav["previous"]["order"], 1);
            assert_eq!(nav["items"][0]["order"], 1);
            let later = contents(
                &parts[0],
                &parts,
                now + chrono::Duration::seconds(1),
                is_static,
            )
            .unwrap();
            assert_eq!(later["previous"]["order"], 2);
            assert!(later["next"].is_null());
        }
    }
}
