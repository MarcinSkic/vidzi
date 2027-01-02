//! Pagination and sorting done by the database (F3 point 8): the window asks for one page of
//! a table at a time instead of getting thousands of rows.

use serde::{Deserialize, Serialize};

pub const DEFAULT_PAGE_SIZE: u32 = 100;
/// Upper limit of `pageSize`, so a buggy or hostile call cannot ask for the whole table.
pub const MAX_PAGE_SIZE: u32 = 1000;

/// Which page to return. `#[serde(default)]`: a missing field takes its value from
/// [`Default`] below, so `{}` means the first page of 100 rows.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PageRequest {
    /// 0-based.
    pub page_index: u32,
    /// Clamped to `1..=MAX_PAGE_SIZE`.
    pub page_size: u32,
}

impl Default for PageRequest {
    fn default() -> Self {
        Self {
            page_index: 0,
            page_size: DEFAULT_PAGE_SIZE,
        }
    }
}

impl PageRequest {
    /// `(LIMIT, OFFSET)` for SQL. `u32 × u32` always fits in `i64`, so this cannot overflow.
    pub fn limit_offset(&self) -> (i64, i64) {
        let size = i64::from(self.page_size.clamp(1, MAX_PAGE_SIZE));
        (size, i64::from(self.page_index) * size)
    }
}

/// One page of rows and the number of all rows matching the filters (for the page count).
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PageResult<T> {
    pub items: Vec<T>,
    pub total: i64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SortDirection {
    Asc,
    Desc,
}

impl SortDirection {
    pub fn sql(self) -> &'static str {
        match self {
            SortDirection::Asc => "ASC",
            SortDirection::Desc => "DESC",
        }
    }
}

/// A sort column plus direction. `C` is the column enum of one table
/// (`HistoryColumn`, `FilesColumn` or `FoldersColumn` in `scrobbles.rs`), so each table accepts only its own
/// columns — anything else is rejected by serde before it gets near SQL.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Sort<C> {
    pub column: C,
    pub direction: SortDirection,
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn missing_fields_take_the_defaults() {
        let page: PageRequest = serde_json::from_str("{}").unwrap();
        assert_eq!(page, PageRequest::default());
        let page: PageRequest = serde_json::from_str(r#"{"pageIndex":3}"#).unwrap();
        assert_eq!(page.limit_offset(), (100, 300));
    }

    #[test]
    fn page_size_is_clamped() {
        let page = |page_size| PageRequest {
            page_index: 2,
            page_size,
        };
        assert_eq!(page(0).limit_offset(), (1, 2));
        assert_eq!(page(25).limit_offset(), (25, 50));
        assert_eq!(page(5000).limit_offset(), (1000, 2000));
        let last = PageRequest {
            page_index: u32::MAX,
            page_size: u32::MAX,
        };
        assert_eq!(
            last.limit_offset(),
            (1000, i64::from(u32::MAX) * 1000),
            "no overflow"
        );
    }

    #[test]
    fn negative_numbers_are_rejected() {
        assert!(serde_json::from_str::<PageRequest>(r#"{"pageIndex":-1}"#).is_err());
    }
}
