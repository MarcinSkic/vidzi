use chrono::{DateTime, Utc};
use regex::Regex;
use rusqlite::types::Value;
use serde::Deserialize;

use crate::error::AppError;
use crate::time::format_utc;

/// The filter set shared by every statistics query.
/// Dates are instants: JSON may carry any offset, serde normalises them to UTC. The UI turns
/// a local choice ("from the start of the day") into such an instant.
///
/// `deny_unknown_fields`: a filter under a wrong name is an error. Ignoring it would choose more
/// scrobbles than the window shows, also when they are to be deleted.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Filters {
    /// Matches the file name or, for a file, its path.
    pub file_regex: Option<String>,
    pub from_date: Option<DateTime<Utc>>,
    pub to_date: Option<DateTime<Utc>>,
    pub exclude_imported: Option<bool>,
}

/// A `WHERE …` fragment (empty when there are no filters) and its `?` parameters, in order.
#[derive(Debug)]
pub struct WhereClause {
    pub sql: String,
    pub params: Vec<Value>,
}

fn compile_file_regex(pattern: &str) -> Result<Regex, AppError> {
    // `?` turns the error of the `regex` crate into `AppError::Regex`.
    Ok(Regex::new(pattern)?)
}

/// Why [`build_where`] would reject this pattern, `None` when it would not. For showing the
/// problem next to the field before anything is loaded.
pub fn file_regex_error(pattern: &str) -> Option<String> {
    // `err` drops the compiled regex and keeps only the error, if there is one.
    let error = compile_file_regex(pattern).err()?;
    Some(error.to_string())
}

/// Turns [`Filters`] into SQL. Every statistics query goes through this one function, so all
/// of them honour the same filters.
pub fn build_where(filters: &Filters) -> Result<WhereClause, AppError> {
    let mut conditions: Vec<&str> = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if let Some(pattern) = &filters.file_regex {
        // Compile once up front so a bad pattern is a clear `AppError::Regex`, not an error
        // from inside SQLite's REGEXP function.
        compile_file_regex(pattern)?;
        // The brackets keep the OR apart from the other conditions. Addresses of streams and discs
        // are left out on purpose. A missing source or path gives NULL, which never matches.
        conditions.push("(file_name REGEXP ? OR (source = 'file' AND location REGEXP ?))");
        // Twice, once for each `?`.
        params.push(Value::Text(pattern.clone()));
        params.push(Value::Text(pattern.clone()));
    }

    if filters.exclude_imported == Some(true) {
        // Imported rows have no played_at and no scrobble_duration.
        conditions.push(
            "played_at IS NOT NULL AND scrobble_duration IS NOT NULL AND scrobble_duration <> 0",
        );
    }

    // Text comparison works because the column and the parameter are formatted by the same
    // fixed-width function, whose text order is time order. Rows without played_at never match.
    if let Some(from) = filters.from_date {
        conditions.push("played_at >= ?");
        params.push(Value::Text(format_utc(from)));
    }

    if let Some(to) = filters.to_date {
        conditions.push("played_at <= ?");
        params.push(Value::Text(format_utc(to)));
    }

    let sql = if conditions.is_empty() {
        String::new()
    } else {
        format!(" WHERE {}", conditions.join(" AND "))
    };
    Ok(WhereClause { sql, params })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::time::parse_utc;

    #[test]
    fn no_filters_means_no_where() {
        let clause = build_where(&Filters::default()).unwrap();
        assert_eq!(clause.sql, "");
        assert!(clause.params.is_empty());
    }

    #[test]
    fn exclude_imported_false_is_the_same_as_unset() {
        let filters = Filters {
            exclude_imported: Some(false),
            ..Filters::default()
        };
        assert_eq!(build_where(&filters).unwrap().sql, "");
    }

    #[test]
    fn invalid_regex_is_rejected_before_sql() {
        let filters = Filters {
            // lookahead: common in other regex engines, not supported by the `regex` crate (D5)
            file_regex: Some("OP(?=1)".to_string()),
            ..Filters::default()
        };
        assert!(matches!(build_where(&filters), Err(AppError::Regex(_))));
    }

    #[test]
    fn regex_check_agrees_with_build_where() {
        for pattern in ["", "(?i)one piece", "OP(?=1)", "(", r"(a)\1"] {
            let filters = Filters {
                file_regex: Some(pattern.to_string()),
                ..Filters::default()
            };
            let expected = build_where(&filters).err().map(|error| error.to_string());
            assert_eq!(file_regex_error(pattern), expected, "{pattern}");
        }
        assert_eq!(file_regex_error("(?i)one piece"), None);
        let message = file_regex_error("(").unwrap();
        assert!(message.starts_with("invalid regex"), "{message}");
    }

    #[test]
    fn dates_are_sent_in_the_storage_format() {
        let filters = Filters {
            from_date: Some(parse_utc("2026-12-01T00:00:00Z").unwrap()),
            to_date: Some(parse_utc("2026-12-01T23:59:59.5Z").unwrap()),
            ..Filters::default()
        };
        let clause = build_where(&filters).unwrap();
        assert_eq!(clause.sql, " WHERE played_at >= ? AND played_at <= ?");
        assert_eq!(
            clause.params,
            [
                Value::Text("2026-12-01T00:00:00.000Z".to_string()),
                Value::Text("2026-12-01T23:59:59.500Z".to_string())
            ]
        );
    }

    #[test]
    fn filters_deserialize_from_camel_case_json_with_any_offset() {
        let filters: Filters = serde_json::from_str(
            r#"{"fileRegex":"OP","fromDate":"2026-12-01T00:00:00+01:00","excludeImported":true}"#,
        )
        .unwrap();
        assert_eq!(filters.file_regex.as_deref(), Some("OP"));
        assert_eq!(
            filters.from_date,
            Some(parse_utc("2026-11-30T23:00:00Z").unwrap())
        );
        assert_eq!(filters.to_date, None);
        assert_eq!(filters.exclude_imported, Some(true));
        // the name from before the regex also looked at the path
        assert!(serde_json::from_str::<Filters>(r#"{"fileNameRegex":"OP"}"#).is_err());
    }
}
