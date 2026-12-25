//! Opening other programs' SQLite databases without disturbing them.

use std::path::Path;

use rusqlite::limits::Limit;
use rusqlite::{Connection, OpenFlags, Row, params};

/// No row with usage is nearly this long, but a damaged file can claim or make one.
const LONGEST: i32 = 256 << 20;

/// Opens a database without ever writing next to it.
pub(super) fn open(path: &Path) -> rusqlite::Result<Connection> {
    let mut wal = path.as_os_str().to_owned();
    wal.push("-wal");
    let live = std::fs::metadata(wal).is_ok_and(|m| m.len() > 0);
    let flags = OpenFlags::SQLITE_OPEN_READ_ONLY | OpenFlags::SQLITE_OPEN_NO_MUTEX;
    let db = if live {
        Connection::open_with_flags(path, flags)?
    } else {
        // Without a log beside it nobody is writing. `immutable` keeps SQLite
        // from creating helper files in the tool's folder.
        let plain = path.to_string_lossy().replace('\\', "/");
        let escaped = plain.replace('%', "%25").replace('?', "%3f").replace('#', "%23");
        let slash = if escaped.starts_with('/') { "" } else { "/" };
        let uri = format!("file:{slash}{escaped}?immutable=1");
        Connection::open_with_flags(uri, flags | OpenFlags::SQLITE_OPEN_URI)?
    };
    db.set_limit(Limit::SQLITE_LIMIT_LENGTH, LONGEST)?;
    db.busy_timeout(std::time::Duration::from_secs(2))?;
    Ok(db)
}

pub(super) fn has_column(db: &Connection, table: &str, column: &str) -> rusqlite::Result<bool> {
    db.query_row(
        // Only tables with pages of their own: a view can go on for ever, and so can
        // a virtual table that reads from one.
        "SELECT EXISTS (SELECT 1 FROM pragma_table_info(?1) WHERE name = ?2)
            AND EXISTS (SELECT 1 FROM sqlite_schema WHERE name = ?1 AND type = 'table' AND rootpage > 0)",
        params![table, column],
        |r| r.get(0),
    )
}

/// The column's name, or `NULL` when this version of the table lacks it.
pub(super) fn column_or_null(db: &Connection, table: &str, column: &str) -> rusqlite::Result<String> {
    Ok(if has_column(db, table, column)? { column } else { "NULL" }.to_owned())
}

/// Reads a count that may be missing or stored as a fraction.
pub(super) fn whole(row: &Row, i: usize) -> rusqlite::Result<u64> {
    Ok(row.get::<_, Option<f64>>(i)?.map_or(0, |v| (v.max(0.0) as u64).min(crate::num::MOST)))
}
