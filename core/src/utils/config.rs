use anyhow::{Context, Result, bail};
use serde::Deserialize;
use std::{collections::HashMap, fs, path::Path};

#[derive(Debug, Deserialize)]
pub struct CommonConfig {
    pub age_notice_days: Option<std::num::NonZeroU32>,
    pub articles_per_page: u64,
    pub site_name: Option<String>,
    pub description: Option<String>,
    pub default_icatch_path: Option<String>,
    pub favicon_path: Option<String>,
    #[serde(default)]
    pub timezone: chrono_tz::Tz,
    pub public_url: Option<String>,
}

#[derive(Debug, Deserialize)]
pub struct CommonConfigMap {
    pub map: HashMap<String, String>,
}

#[derive(Deserialize)]
struct Top {
    #[serde(flatten)]
    tables: HashMap<String, HashMap<String, toml::Value>>,
}

impl CommonConfigMap {
    pub fn from_toml_file_key(path: impl AsRef<Path>, key: &str) -> Result<Self> {
        let s = fs::read_to_string(&path)
            .with_context(|| format!("failed to read {:?}", path.as_ref()))?;
        let mut top: Top = toml::from_str(&s)
            .with_context(|| format!("failed to parse TOML {:?}", path.as_ref()))?;

        if let Some(map) = top.tables.remove(key) {
            let map = map
                .into_iter()
                .map(|(key, value)| {
                    let value = match value {
                        toml::Value::String(value) => value,
                        value => value.to_string(),
                    };
                    (key, value)
                })
                .collect();
            Ok(CommonConfigMap { map })
        } else {
            let keys: Vec<_> = top.tables.keys().cloned().collect();
            bail!("table {:?} not found. available: {:?}", key, keys)
        }
    }
}

pub fn load_config() -> HashMap<String, String> {
    let path =
        std::env::var("RUST_BLOG_CONFIG_PATH").unwrap_or_else(|_| "blog_config.toml".to_string());
    load_config_from_file(path)
}

pub fn age_notice_days(map: &HashMap<String, String>) -> Result<Option<std::num::NonZeroU32>> {
    map.get("age_notice_days")
        .map(|s| {
            s.parse()
                .context("age_notice_days must be a positive integer")
        })
        .transpose()
}

impl CommonConfig {
    pub fn age_notice(
        &self,
        article: &crate::entity::article::Model,
        now: chrono::DateTime<chrono::Utc>,
    ) -> Option<serde_json::Value> {
        let days = self.age_notice_days?.get();
        if article.deprecated {
            return None;
        }
        let due = article
            .created_at
            .checked_add_signed(chrono::TimeDelta::days(i64::from(days)))?;
        Some(serde_json::json!({"days":days,"at":due.timestamp_millis(),"visible":now >= due}))
    }
}

pub fn articles_per_page(map: &HashMap<String, String>) -> u64 {
    map.get("articles_per_page")
        .and_then(|value| value.parse().ok())
        .filter(|value| *value > 0)
        .unwrap_or(10)
}

pub fn load_config_from_file(toml_path: impl AsRef<Path>) -> HashMap<String, String> {
    load_config_from_path(toml_path.as_ref().to_string_lossy().as_ref())
}

fn with_defaults(mut map: HashMap<String, String>) -> HashMap<String, String> {
    if !map.contains_key("site_name") {
        map.insert("site_name".to_string(), "My Blog".to_string());
    }
    if !map.contains_key("default_icatch_path") {
        map.insert("default_icatch_path".to_string(), "".to_string());
    }
    if !map.contains_key("favicon_path") {
        map.insert(
            "favicon_path".to_string(),
            "/icon/rust-logo-128x128-blk.png".to_string(),
        );
    }
    map
}

fn load_config_from_path(toml_path: &str) -> HashMap<String, String> {
    let common_config = CommonConfigMap::from_toml_file_key(toml_path, "common")
        .with_context(|| format!("failed to read common config: {}", toml_path));
    let map = match common_config {
        Ok(config) => config.map,
        Err(_) => HashMap::new(),
    };
    let mut map = map;
    if let Ok(contents) = fs::read_to_string(toml_path) {
        match toml::from_str::<toml::Value>(&contents) {
            Ok(value) => {
                for key in ["navigation", "adsense"] {
                    if let Some(section) = value.get(key) {
                        map.insert(
                            key.into(),
                            toml::to_string(section)
                                .unwrap_or_else(|error| format!("invalid {key}: {error}")),
                        );
                    }
                }
            }
            Err(error) => {
                map.insert("navigation".into(), format!("invalid config: {error}"));
            }
        }
    }
    with_defaults(map)
}

pub fn timezone(map: &HashMap<String, String>) -> Result<chrono_tz::Tz> {
    let name = map.get("timezone").map(String::as_str).unwrap_or("UTC");
    name.parse().map_err(|_| {
        anyhow::anyhow!(
            "invalid [common].timezone {name:?}; use an IANA timezone such as UTC or Asia/Tokyo"
        )
    })
}

#[cfg(test)]
mod tests {
    #[test]
    fn timezone_defaults_to_utc_and_validates_iana_names() {
        use std::collections::HashMap;
        assert_eq!(super::timezone(&HashMap::new()).unwrap(), chrono_tz::UTC);
        let settings = |name: &str| HashMap::from([("timezone".into(), name.into())]);
        assert_eq!(
            super::timezone(&settings("America/New_York")).unwrap(),
            chrono_tz::America::New_York
        );
        assert!(super::timezone(&settings("invalid")).is_err());
    }

    #[test]
    fn page_size_accepts_integer_and_defaults_for_missing_or_invalid_values() {
        for (setting, expected) in [
            ("", 10),
            ("articles_per_page = 75", 75),
            ("articles_per_page = 0", 10),
            ("articles_per_page = -1", 10),
            ("articles_per_page = \"invalid\"", 10),
        ] {
            let path = write_temp_toml(&format!("[common]\nsite_name = \"Example\"\n{setting}\n"));
            let map = super::load_config_from_file(&path);
            assert_eq!(super::articles_per_page(&map), expected);
            assert_eq!(map.get("site_name").unwrap(), "Example");
            fs::remove_file(path).unwrap();
        }
    }
    use super::CommonConfigMap;
    use std::fs;
    use std::path::PathBuf;
    use std::time::{SystemTime, UNIX_EPOCH};

    fn write_temp_toml(contents: &str) -> PathBuf {
        let ts = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .expect("system time before UNIX_EPOCH")
            .as_nanos();
        let path = std::env::temp_dir().join(format!(
            "common_config_test_{}_{}.toml",
            std::process::id(),
            ts
        ));
        fs::write(&path, contents).expect("failed to write temp toml");
        path
    }

    #[test]
    fn from_toml_file_key_returns_selected_table() {
        let path = write_temp_toml(
            r#"
[common]
site_name = "Blog"
favicon_path = "/favicon.ico"

[seed]
article_path = "content/articles"
"#,
        );
        let cfg = CommonConfigMap::from_toml_file_key(&path, "common")
            .expect("failed to read common table");
        assert_eq!(cfg.map.get("site_name"), Some(&"Blog".to_string()));
        assert_eq!(
            cfg.map.get("favicon_path"),
            Some(&"/favicon.ico".to_string())
        );
        assert_eq!(cfg.map.len(), 2);
        let _ = fs::remove_file(path);
    }

    #[test]
    fn from_toml_file_key_returns_error_for_missing_table() {
        let path = write_temp_toml(
            r#"
[common]
site_name = "Blog"
"#,
        );
        let err =
            CommonConfigMap::from_toml_file_key(&path, "seed").expect_err("should return an error");
        assert!(err.to_string().contains("table \"seed\" not found"));
        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_config_from_path_fills_missing_defaults() {
        let path = write_temp_toml(
            r#"
[common]
site_name = "My Site"
"#,
        );
        let map = super::load_config_from_path(path.to_str().expect("invalid temp path"));
        assert_eq!(map.get("site_name"), Some(&"My Site".to_string()));
        assert_eq!(map.get("default_icatch_path"), Some(&"".to_string()));
        assert_eq!(
            map.get("favicon_path"),
            Some(&"/icon/rust-logo-128x128-blk.png".to_string())
        );
        let _ = fs::remove_file(path);
    }

    #[test]
    fn load_config_from_path_returns_defaults_when_file_missing() {
        let path = std::env::temp_dir().join(format!(
            "missing_common_config_{}_{}.toml",
            std::process::id(),
            SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .expect("system time before UNIX_EPOCH")
                .as_nanos()
        ));
        let map = super::load_config_from_path(path.to_str().expect("invalid temp path"));
        assert_eq!(map.get("site_name"), Some(&"My Blog".to_string()));
        assert_eq!(map.get("default_icatch_path"), Some(&"".to_string()));
        assert_eq!(
            map.get("favicon_path"),
            Some(&"/icon/rust-logo-128x128-blk.png".to_string())
        );
    }
}

#[cfg(test)]
mod age_tests {
    use super::*;
    #[test]
    fn validates_days_and_changes_notice_at_the_threshold() {
        for v in ["0", "-1", "1.5", "ten"] {
            assert!(
                age_notice_days(&HashMap::from([("age_notice_days".into(), v.into())])).is_err()
            );
        }
        let mut config: CommonConfig = toml::from_str("articles_per_page = 10").unwrap();
        let mut article: crate::entity::article::Model = serde_json::from_value(serde_json::json!({
            "id":1,"title":"post","slug":"post","content":"","section":"blog","created_at":"2026-01-01T12:00:00Z","updated_at":"2026-01-01T12:00:00Z","table_of_contents":false,"deprecated":false,"adsense_sidebar":false,"adsense_auto_ads":false
        })).unwrap();
        let due = article.created_at + chrono::TimeDelta::days(1);
        assert!(config.age_notice(&article, due).is_none());
        config.age_notice_days = std::num::NonZeroU32::new(1);
        for (offset, visible) in [(-1, false), (0, true), (1, true)] {
            assert_eq!(
                config
                    .age_notice(&article, due + chrono::TimeDelta::seconds(offset))
                    .unwrap()["visible"],
                visible
            );
        }
        article.deprecated = true;
        assert!(config.age_notice(&article, due).is_none());
    }
}
