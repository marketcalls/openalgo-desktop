//! Test helpers chart sync's tests share: a fresh `openalgo.db` with every
//! migration, and the SQL a connection runs.

use crate::db::sqlite::SqliteDb;
use rusqlite::Connection;

/// A fresh `openalgo.db` in a temporary folder, every migration run.
pub(crate) fn db() -> (tempfile::TempDir, SqliteDb) {
    let dir = tempfile::tempdir().unwrap();
    let db = SqliteDb::new(&dir.path().join("openalgo.db")).unwrap();
    (dir, db)
}

/// The SQL each statement run on `conn` started with, while `f` runs.
pub(crate) fn statements(conn: &Connection, f: impl FnOnce()) -> Vec<String> {
    use rusqlite::ffi;
    use std::os::raw::{c_int, c_uint, c_void};
    use std::sync::Mutex;
    unsafe extern "C" fn record(
        _: c_uint,
        ctx: *mut c_void,
        stmt: *mut c_void,
        _: *mut c_void,
    ) -> c_int {
        let sql = unsafe { ffi::sqlite3_sql(stmt as *mut ffi::sqlite3_stmt) };
        if !sql.is_null() {
            let text = unsafe { std::ffi::CStr::from_ptr(sql) }
                .to_string_lossy()
                .into_owned();
            let seen = unsafe { &*(ctx as *const Mutex<Vec<String>>) };
            seen.lock().unwrap().push(text);
        }
        0
    }
    let seen = Box::new(Mutex::new(Vec::<String>::new()));
    let ctx = &*seen as *const Mutex<Vec<String>> as *mut c_void;
    unsafe {
        ffi::sqlite3_trace_v2(
            conn.handle(),
            ffi::SQLITE_TRACE_STMT as c_uint,
            Some(record),
            ctx,
        );
    }
    f();
    unsafe {
        ffi::sqlite3_trace_v2(conn.handle(), 0, None, std::ptr::null_mut());
    }
    seen.into_inner().unwrap()
}
