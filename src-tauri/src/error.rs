use serde::{Serialize, Serializer};

/// The one error type of the app. Each `#[from]` generates an `impl From<…> for AppError`,
/// which is what lets `?` convert e.g. a `rusqlite::Error` into `AppError::Db` automatically.
#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("database error: {0}")]
    Db(#[from] rusqlite::Error),

    #[error("I/O error: {0}")]
    Io(#[from] std::io::Error),

    #[error("JSON error: {0}")]
    Json(#[from] serde_json::Error),

    #[error("CSV error: {0}")]
    Csv(#[from] csv::Error),

    /// Patterns use the Rust `regex` syntax, which — unlike .NET — has no lookaround and no
    /// backreferences, so a filter that worked in the C# version can be rejected here.
    #[error("invalid file name regex (lookaround and backreferences are not supported): {0}")]
    Regex(#[from] regex::Error),

    /// A CSV row that parsed but holds a value we cannot use (bad date, negative count…).
    #[error("CSV import, row {row}: {message}")]
    CsvValue { row: u64, message: String },

    /// An EF database last opened by an older C# version (before all 7 migrations).
    #[error(
        "database schema is from an older C# version (missing columns: {0}) — run the C# app once to migrate it"
    )]
    OutdatedSchema(String),
}

/// Tauri commands (F3) return `Result<T, AppError>`; Tauri needs the error to be `Serialize`
/// to send it to the frontend. We send just the message text.
impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}
