use chrono::{DateTime, Utc};

pub mod config;
pub mod fixed_content_matter;
pub mod front_matter;
pub mod markdown;
pub mod metadata;
pub mod search;

pub(crate) fn publication_millis(at: DateTime<Utc>) -> i64 {
    at.timestamp() * 1000 + i64::from(at.timestamp_subsec_nanos().div_ceil(1_000_000))
}

pub fn url_segment(value: &str) -> String {
    use std::fmt::Write;
    let mut result = String::new();
    for byte in value.bytes() {
        if byte.is_ascii_alphanumeric() || b"-._~".contains(&byte) {
            result.push(byte as char);
        } else {
            write!(result, "%{byte:02X}").unwrap();
        }
    }
    result
}

pub fn cut_out_string(base: &str, limit: usize) -> String {
    let l = base.len().min(limit);
    base.chars().take(l).collect()
}

pub fn format_datetime(utc: DateTime<Utc>, timezone: chrono_tz::Tz) -> String {
    utc.with_timezone(&timezone)
        .format("%Y-%m-%d %H:%M:%S")
        .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::utils::markdown::markdown_to_html;

    #[test]
    fn test_cut_out_string_basic() {
        let input = "Rust is awesome!";
        let output = cut_out_string(input, 4);
        assert_eq!(output, "Rust");
    }

    #[test]
    fn test_cut_out_string_length_longer_than_input() {
        let input = "Hi";
        let output = cut_out_string(input, 10);
        assert_eq!(output, "Hi");
    }

    #[test]
    fn test_format_datetime_uses_timezone() {
        use chrono::{TimeZone, Utc};
        let utc_time = Utc.with_ymd_and_hms(2025, 1, 1, 0, 0, 0);
        let jst_string = format_datetime(utc_time.unwrap(), chrono_tz::Asia::Tokyo);
        assert!(
            jst_string.starts_with("2025-01-01 09:00:00"),
            "JST time should be 9 hours ahead of UTC"
        );
    }

    #[test]
    fn test_markdown_to_html_basic() {
        let md = "# Title\nHello **Rust**!";
        let html = markdown_to_html(md);

        assert!(
            html.contains("<h1 id=\"heading-Title\">Title</h1>"),
            "Header should be converted to <h1>"
        );
        assert!(
            html.contains("<strong>Rust</strong>"),
            "Bold text should be <strong>"
        );
    }
}
