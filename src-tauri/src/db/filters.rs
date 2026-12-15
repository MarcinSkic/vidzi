use chrono::NaiveDateTime;
use regex::Regex;
use rusqlite::types::Value;
use serde::Deserialize;

use super::format_ef_datetime;
use crate::error::AppError;

/// The filter set shared by every statistics query — `Models/Api/Core/Filters.cs`.
/// Dates are local time, compared with the `Date` column (also local).
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Filters {
    pub file_name_regex: Option<String>,
    pub from_date: Option<NaiveDateTime>,
    pub to_date: Option<NaiveDateTime>,
    pub exclude_imported: Option<bool>,
}

/// A `WHERE …` fragment (empty when there are no filters) and its `?` parameters, in order.
#[derive(Debug)]
pub struct WhereClause {
    pub sql: String,
    pub params: Vec<Value>,
}

/// Turns [`Filters`] into SQL — the Rust side of `GetFilteredQuery` in `ScrobblesService.cs`,
/// with the same semantics, so every query honours the same filters.
pub fn build_where(filters: &Filters) -> Result<WhereClause, AppError> {
    let mut conditions: Vec<&str> = Vec::new();
    let mut params: Vec<Value> = Vec::new();

    if let Some(pattern) = &filters.file_name_regex {
        // Compile once up front so a bad pattern is a clear `AppError::Regex`, not an error
        // from inside SQLite's REGEXP function.
        Regex::new(pattern)?;
        conditions.push("FileName REGEXP ?");
        params.push(Value::Text(pattern.clone()));
    }

    if filters.exclude_imported == Some(true) {
        // Imported rows have no Date and no ScrobbleDuration.
        conditions
            .push("Date IS NOT NULL AND ScrobbleDuration IS NOT NULL AND ScrobbleDuration <> 0");
    }

    // Text comparison works because the column and the parameter share the EF format,
    // which sorts the same way as the dates themselves. Rows without a Date never match.
    if let Some(from) = filters.from_date {
        conditions.push("Date >= ?");
        params.push(Value::Text(format_ef_datetime(from)));
    }

    if let Some(to) = filters.to_date {
        conditions.push("Date <= ?");
        params.push(Value::Text(format_ef_datetime(to)));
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
            // lookahead works in .NET, not in the `regex` crate (D5)
            file_name_regex: Some("OP(?=1)".to_string()),
            ..Filters::default()
        };
        assert!(matches!(build_where(&filters), Err(AppError::Regex(_))));
    }

    #[test]
    fn dates_are_sent_in_ef_format() {
        let filters = Filters {
            from_date: Some("2026-12-01T00:00:00".parse().unwrap()),
            to_date: Some("2026-12-01T23:59:59.5".parse().unwrap()),
            ..Filters::default()
        };
        let clause = build_where(&filters).unwrap();
        assert_eq!(clause.sql, " WHERE Date >= ? AND Date <= ?");
        assert_eq!(
            clause.params,
            [
                Value::Text("2026-12-01 00:00:00".to_string()),
                Value::Text("2026-12-01 23:59:59.5".to_string())
            ]
        );
    }

    #[test]
    fn filters_deserialize_from_camel_case_json() {
        let filters: Filters = serde_json::from_str(
            r#"{"fileNameRegex":"OP","fromDate":"2026-12-01T00:00:00","excludeImported":true}"#,
        )
        .unwrap();
        assert_eq!(filters.file_name_regex.as_deref(), Some("OP"));
        assert!(filters.from_date.is_some());
        assert_eq!(filters.to_date, None);
        assert_eq!(filters.exclude_imported, Some(true));
    }
}
