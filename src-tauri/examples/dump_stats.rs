//! Prints `group_by_file` and `total_time` for a database file as JSON — for checking
//! the statistics outside the app, e.g. comparing two copies of a database.
//! Opens the file read-only. `--from`/`--to` are local times, converted to UTC.
//!
//! cargo run --example dump_stats -- <db-path> [--regex R] [--from YYYY-MM-DDTHH:MM:SS]
//!                                             [--to YYYY-MM-DDTHH:MM:SS] [--exclude-imported]

use std::path::PathBuf;
use std::process::ExitCode;

use chrono::{DateTime, NaiveDateTime, Utc};
use serde::Serialize;
use vidzi_lib::db;
use vidzi_lib::db::filters::Filters;
use vidzi_lib::db::scrobbles::{GroupedByFile, TotalTime, group_by_file, total_time};
use vidzi_lib::time::local_to_utc;

const USAGE: &str = "usage: dump_stats <db-path> [--regex R] [--from YYYY-MM-DDTHH:MM:SS] \
                     [--to YYYY-MM-DDTHH:MM:SS] [--exclude-imported]";

/// `filenames` = the statistics per file, `totalTime` = the totals over all of them.
/// A struct (not `json!`) keeps the fields in this order, so two outputs are easy to diff.
#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct Output {
    filenames: Vec<GroupedByFile>,
    total_time: TotalTime,
}

fn main() -> ExitCode {
    match run() {
        Ok(()) => ExitCode::SUCCESS,
        Err(error) => {
            eprintln!("{error}");
            ExitCode::FAILURE
        }
    }
}

fn run() -> Result<(), Box<dyn std::error::Error>> {
    // Skip the program name; `args` yields the rest one by one.
    let mut args = std::env::args().skip(1);
    let mut db_path: Option<PathBuf> = None;
    let mut filters = Filters::default();

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "--regex" => filters.file_name_regex = Some(value(&mut args, "--regex")?),
            "--from" => filters.from_date = Some(local_arg(&mut args, "--from")?),
            "--to" => filters.to_date = Some(local_arg(&mut args, "--to")?),
            "--exclude-imported" => filters.exclude_imported = Some(true),
            _ if arg.starts_with("--") => {
                return Err(format!("unknown option {arg}\n{USAGE}").into());
            }
            _ if db_path.is_none() => db_path = Some(PathBuf::from(arg)),
            _ => return Err(format!("unexpected argument {arg}\n{USAGE}").into()),
        }
    }
    let db_path = db_path.ok_or(USAGE)?;

    let conn = db::open_read_only(&db_path)?;
    let output = Output {
        filenames: group_by_file(&conn, &filters)?,
        total_time: total_time(&conn, &filters)?,
    };
    println!("{}", serde_json::to_string_pretty(&output)?);
    Ok(())
}

/// A local `YYYY-MM-DDTHH:MM:SS`, converted to UTC.
fn local_arg(
    args: &mut impl Iterator<Item = String>,
    option: &str,
) -> Result<DateTime<Utc>, Box<dyn std::error::Error>> {
    let local: NaiveDateTime = value(args, option)?.parse()?;
    Ok(local_to_utc(local).0)
}

/// The value after an option such as `--regex`.
fn value(args: &mut impl Iterator<Item = String>, option: &str) -> Result<String, String> {
    args.next()
        .ok_or_else(|| format!("{option} needs a value\n{USAGE}"))
}
