//! [sqlite-sync](https://github.com/sqliteai/sqlite-sync): an SQLite extension
//! that keeps copies of a table in several databases in step. It records who
//! changed which value of a row last, gives a database's changes as *payloads*,
//! and merges those of others so that every copy ends the same, in whatever
//! order they arrive.
//!
//! It is built from the sources in `vendor/`, without the part that talks to a
//! server: what carries the payloads is up to the caller. [`load`] adds it to
//! one connection; no other connection of the program has it.

use std::ffi::{CStr, c_char, c_int, c_void};
use std::ptr;

use rusqlite::{Connection, ffi};

// Only its build script is used, which says where `sqlite3.h` is.
use libsqlite3_sys as _;

unsafe extern "C" {
    fn sqlite3_cloudsync_init(
        db: *mut ffi::sqlite3,
        message: *mut *mut c_char,
        api: *const c_void,
    ) -> c_int;
}

/// Add sqlite-sync's functions to `conn`: `cloudsync_init` and the others its
/// [documentation](https://github.com/sqliteai/sqlite-sync/blob/1.2.4/API.md)
/// lists, but for the `cloudsync_network_*` ones. Call [`unload`] before the
/// connection is closed.
///
/// # Errors
/// Returns an error if the extension cannot start: the database is locked, or
/// what it keeps in it cannot be read.
pub fn load(conn: &Connection) -> rusqlite::Result<()> {
    let mut message: *mut c_char = ptr::null_mut();
    // SAFETY: the handle is `conn`'s, open as long as `conn` is borrowed. Built
    // as a part of the program, the extension does not read `api`.
    let result = unsafe { sqlite3_cloudsync_init(conn.handle(), &raw mut message, ptr::null()) };
    let text = if message.is_null() {
        None
    } else {
        // SAFETY: a message is a NUL-terminated string that SQLite allocated
        // and that this function is to free.
        unsafe {
            let text = CStr::from_ptr(message).to_string_lossy().into_owned();
            ffi::sqlite3_free(message.cast());
            Some(text)
        }
    };
    if result == ffi::SQLITE_OK {
        Ok(())
    } else {
        Err(rusqlite::Error::SqliteFailure(
            ffi::Error::new(result),
            text,
        ))
    }
}

/// Finish the statements the extension keeps prepared on `conn`, which SQLite
/// would not close with them.
///
/// # Errors
/// Returns an error if the extension was not loaded.
pub fn unload(conn: &Connection) -> rusqlite::Result<()> {
    conn.query_row("SELECT cloudsync_terminate()", [], |_| Ok(()))
}

/// `getentropy`, for a C library that has none: fill `length` bytes at `buffer`
/// with randomness of the system's. Returns 0, or -1 when there is none.
///
/// # Safety
/// `buffer` is valid for writes of `length` bytes.
#[cfg(all(unix, not(target_vendor = "apple")))]
#[unsafe(no_mangle)]
unsafe extern "C" fn devscriptor_getentropy(buffer: *mut c_void, length: usize) -> c_int {
    // SAFETY: as the function's own.
    let bytes = unsafe { std::slice::from_raw_parts_mut(buffer.cast::<u8>(), length) };
    bytes.fill(0);
    match getrandom::fill(bytes) {
        Ok(()) => 0,
        Err(_) => -1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// A database whose `notes` are kept in step with others'.
    fn copy() -> Connection {
        let conn = Connection::open_in_memory().unwrap();
        load(&conn).unwrap();
        conn.execute_batch(
            "CREATE TABLE notes (uid TEXT PRIMARY KEY NOT NULL, title TEXT, status TEXT);",
        )
        .unwrap();
        conn.query_row("SELECT cloudsync_init('notes')", [], |_| Ok(()))
            .unwrap();
        conn
    }

    /// Everything `conn` changed itself.
    fn changes(conn: &Connection) -> Vec<Vec<u8>> {
        conn.prepare(
            "SELECT payload FROM cloudsync_payload_chunks \
             WHERE since_db_version = 0 AND site_id = cloudsync_siteid() ORDER BY chunk_index",
        )
        .unwrap()
        .query_map([], |row| row.get(0))
        .unwrap()
        .collect::<rusqlite::Result<_>>()
        .unwrap()
    }

    fn apply(conn: &Connection, payloads: &[Vec<u8>]) {
        for payload in payloads {
            conn.query_row("SELECT cloudsync_payload_apply(?1)", [payload], |_| Ok(()))
                .unwrap();
        }
    }

    fn notes(conn: &Connection) -> Vec<(String, String, String)> {
        conn.prepare("SELECT uid, title, status FROM notes ORDER BY uid")
            .unwrap()
            .query_map([], |row| Ok((row.get(0)?, row.get(1)?, row.get(2)?)))
            .unwrap()
            .collect::<rusqlite::Result<_>>()
            .unwrap()
    }

    #[test]
    fn copies_changed_apart_end_the_same() {
        let (one, other) = (copy(), copy());
        one.execute_batch("INSERT INTO notes VALUES ('a', 'A', 'active'), ('b', 'B', 'active');")
            .unwrap();
        apply(&other, &changes(&one));
        assert_eq!(notes(&one), notes(&other));

        one.execute_batch("UPDATE notes SET title = 'B2' WHERE uid = 'b'")
            .unwrap();
        other
            .execute_batch(
                "UPDATE notes SET status = 'archived' WHERE uid = 'b';
                 DELETE FROM notes WHERE uid = 'a';",
            )
            .unwrap();
        let (from_one, from_other) = (changes(&one), changes(&other));
        apply(&one, &from_other);
        apply(&other, &from_one);
        let both = [("b".into(), "B2".into(), "archived".into())];
        assert_eq!(notes(&one), both);
        assert_eq!(notes(&other), both);
        for conn in [one, other] {
            unload(&conn).unwrap();
            conn.close().unwrap();
        }
    }

    #[test]
    fn a_payload_that_is_none_is_refused() {
        let conn = copy();
        let payloads: [&[u8]; 3] = [b"", b"not a payload", &[0; 64]];
        for payload in payloads {
            assert!(
                conn.query_row("SELECT cloudsync_payload_apply(?1)", [payload], |_| Ok(()))
                    .is_err()
            );
        }
        assert!(notes(&conn).is_empty());
        unload(&conn).unwrap();
    }
}
