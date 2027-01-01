//! Exports in the web's formats (`historify_db.export_*`): one CSV or
//! tab-separated TXT of stored candles, a ZIP of one CSV per symbol and
//! interval (computed intervals aggregated on the fly), or a Parquet file
//! written by DuckDB's own `COPY ... TO` (zstd by default).
//!
//! Dates and times in exported text are IST. Files are written under the
//! store's work directory and handed to the download route once; a file is
//! removed after it is sent, when it is replaced, and on startup.

use super::db::{self, Bar};
use super::interval;
use super::time::ist_date_time;
use crate::error::Result;
use crate::zip::ZipWriter;
use duckdb::types::Value as Dv;
use duckdb::{params, params_from_iter, Connection};
use parking_lot::Mutex;
use std::collections::VecDeque;
use std::io::{BufWriter, Write};
use std::path::{Path, PathBuf};

/// Exports kept waiting for their download, across sessions.
const MAX_PENDING: usize = 8;

/// Python `repr(float)` for CSV cells.
pub fn py_float(x: f64) -> String {
    if !x.is_finite() {
        return String::new();
    }
    if x.fract() == 0.0 && x.abs() < 1e16 {
        format!("{:.1}", x)
    } else {
        format!("{}", x)
    }
}

/// Web `_sanitize_filename`.
pub fn sanitize_filename(name: &str) -> String {
    name.chars()
        .map(|c| match c {
            '/' | '\\' => '_',
            c if c.is_ascii_alphanumeric() || matches!(c, '_' | '-' | '.') => c,
            _ => '_',
        })
        .filter(|c| *c != '\0')
        .collect()
}

/// SQL string literal.
pub fn sql_str(s: &str) -> String {
    format!("'{}'", s.replace('\'', "''"))
}

// --------------------------------------------------------------- export

/// An export request after validation.
#[derive(Debug, Clone, Default)]
pub struct ExportSpec {
    /// Empty means every symbol (CSV/TXT: no filter; ZIP/Parquet: catalog).
    pub symbols: Vec<(String, String)>,
    pub intervals: Vec<String>,
    pub start: Option<i64>,
    pub end: Option<i64>,
    /// Parquet codec: zstd, snappy, gzip or none.
    pub compression: String,
}

/// `Ok((message, records))` or `Err(trader message)`.
pub type ExportResult = std::result::Result<(String, i64), String>;

fn mb(path: &Path) -> f64 {
    std::fs::metadata(path)
        .map(|m| m.len() as f64 / (1024.0 * 1024.0))
        .unwrap_or(0.0)
}

fn symbol_filter(symbols: &[(String, String)], params: &mut Vec<Dv>) -> Option<String> {
    if symbols.is_empty() {
        return None;
    }
    let parts: Vec<&str> = symbols
        .iter()
        .map(|(s, e)| {
            params.push(Dv::Text(s.to_uppercase()));
            params.push(Dv::Text(e.to_uppercase()));
            "(symbol = ? AND exchange = ?)"
        })
        .collect();
    Some(format!("({})", parts.join(" OR ")))
}

/// Web `export_bulk_csv` (`delim = ','`) and `export_to_txt` (`'\t'`):
/// stored candles with the interval filtered directly.
pub fn export_flat(
    c: &Connection,
    path: &Path,
    spec: &ExportSpec,
    delim: char,
) -> Result<ExportResult> {
    let mut params = Vec::new();
    let mut conds = Vec::new();
    if let Some(f) = symbol_filter(&spec.symbols, &mut params) {
        conds.push(f);
    }
    if let Some(i) = spec.intervals.first() {
        conds.push("interval = ?".into());
        params.push(Dv::Text(i.clone()));
    }
    if let Some(s) = spec.start.filter(|v| *v != 0) {
        conds.push("timestamp >= ?".into());
        params.push(Dv::BigInt(s));
    }
    if let Some(e) = spec.end.filter(|v| *v != 0) {
        conds.push("timestamp <= ?".into());
        params.push(Dv::BigInt(e));
    }
    let where_ = if conds.is_empty() {
        "1=1".to_string()
    } else {
        conds.join(" AND ")
    };
    let sql = format!(
        "SELECT symbol, exchange, interval, timestamp, open, high, low, close, volume, oi \
         FROM market_data WHERE {} ORDER BY symbol, exchange, interval, timestamp",
        where_
    );
    let mut st = c.prepare(&sql)?;
    let mut rows = st.query(params_from_iter(params))?;
    let mut out = BufWriter::new(std::fs::File::create(path)?);
    let d = delim.to_string();
    writeln!(
        out,
        "{}",
        [
            "symbol", "exchange", "interval", "date", "time", "open", "high", "low", "close",
            "volume", "oi"
        ]
        .join(&d)
    )?;
    let mut n = 0i64;
    while let Some(r) = rows.next()? {
        let ts: i64 = r.get(3)?;
        let (date, time) = ist_date_time(ts);
        let sym: String = r.get(0)?;
        let exch: String = r.get(1)?;
        let iv: String = r.get(2)?;
        writeln!(
            out,
            "{}",
            [
                sym,
                exch,
                iv,
                date,
                time,
                py_float(r.get(4)?),
                py_float(r.get(5)?),
                py_float(r.get(6)?),
                py_float(r.get(7)?),
                r.get::<_, i64>(8)?.to_string(),
                r.get::<_, Option<i64>>(9)?.unwrap_or(0).to_string(),
            ]
            .join(&d)
        )?;
        n += 1;
    }
    out.flush()?;
    drop(out);
    if n == 0 {
        let _ = std::fs::remove_file(path);
        return Ok(Err("No data matching the criteria".into()));
    }
    Ok(Ok((format!("Exported {} records", n), n)))
}

/// Candles for one symbol and interval the way the ZIP and Parquet
/// exports read them; `None` when the source interval has nothing stored.
fn export_bars(
    c: &Connection,
    sym: &str,
    exch: &str,
    interval_code: &str,
    start: Option<i64>,
    end: Option<i64>,
) -> Result<Option<Vec<Bar>>> {
    if interval::is_daily_aggregated(interval_code) {
        if db::count_source(c, sym, exch, "D", start, end)? == 0 {
            tracing::warn!("No D data for {}:{}, skipping {}", sym, exch, interval_code);
            return Ok(None);
        }
        return Ok(Some(db::aggregated_daily(
            c,
            sym,
            exch,
            interval_code,
            start,
            end,
        )?));
    }
    if interval::is_intraday_computed(interval_code) {
        if db::count_source(c, sym, exch, "1m", start, end)? == 0 {
            tracing::warn!(
                "No 1m data for {}:{}, skipping {}",
                sym,
                exch,
                interval_code
            );
            return Ok(None);
        }
        let Some(p) = interval::parse(interval_code) else {
            return Ok(None);
        };
        return Ok(Some(db::aggregated_intraday(
            c, sym, exch, p.minutes, start, end, true,
        )?));
    }
    Ok(Some(db::stored(c, sym, exch, interval_code, start, end)?))
}

fn export_symbols(c: &Connection, spec: &ExportSpec) -> Result<Vec<(String, String)>> {
    if spec.symbols.is_empty() {
        db::catalog_symbols(c)
    } else {
        Ok(spec
            .symbols
            .iter()
            .map(|(s, e)| (s.to_uppercase(), e.to_uppercase()))
            .collect())
    }
}

/// Web `export_to_zip`: `SYMBOL_EXCHANGE_INTERVAL.csv` per pair.
pub fn export_zip(c: &Connection, path: &Path, spec: &ExportSpec) -> Result<ExportResult> {
    let symbols = export_symbols(c, spec)?;
    if symbols.is_empty() {
        return Ok(Err("No symbols found to export".into()));
    }
    let intervals = if spec.intervals.is_empty() {
        vec!["D".to_string()]
    } else {
        spec.intervals.clone()
    };
    let mut zip = ZipWriter::new(BufWriter::new(std::fs::File::create(path)?));
    let (mut total, mut skipped) = (0i64, 0usize);
    let written = (|| -> Result<()> {
        for (sym, exch) in &symbols {
            for iv in &intervals {
                let Some(bars) = export_bars(c, sym, exch, iv, spec.start, spec.end)? else {
                    skipped += 1;
                    continue;
                };
                if bars.is_empty() {
                    continue;
                }
                let mut csv = String::from("date,time,open,high,low,close,volume,oi\n");
                for b in &bars {
                    let (d, t) = ist_date_time(b.timestamp);
                    csv.push_str(&format!(
                        "{},{},{},{},{},{},{},{}\n",
                        d,
                        t,
                        py_float(b.open),
                        py_float(b.high),
                        py_float(b.low),
                        py_float(b.close),
                        b.volume,
                        b.oi
                    ));
                }
                let name = format!(
                    "{}_{}_{}.csv",
                    sanitize_filename(sym),
                    sanitize_filename(exch),
                    sanitize_filename(iv)
                );
                zip.add(&name, csv.as_bytes())?;
                total += bars.len() as i64;
            }
        }
        Ok(())
    })();
    let finished = zip.finish();
    if let Err(e) = written {
        let _ = std::fs::remove_file(path);
        return Err(e);
    }
    drop(finished?);
    if total == 0 {
        let _ = std::fs::remove_file(path);
        return Ok(Err(if skipped > 0 {
            format!(
                "No data exported. Missing 1m data for computed intervals: {} symbol(s)",
                skipped
            )
        } else {
            "No data matching the criteria".into()
        }));
    }
    let mut msg = format!("Exported {} records ({:.2} MB)", total, mb(path));
    if skipped > 0 {
        msg.push_str(&format!(
            ". Note: {} computed interval(s) skipped due to missing 1m data.",
            skipped
        ));
    }
    Ok(Ok((msg, total)))
}

/// Web `export_to_parquet`: every row in one file, aggregated like the ZIP,
/// with columns symbol, exchange, interval, timestamp, open, high, low,
/// close, volume, oi, datetime. Written with DuckDB `COPY ... TO`.
pub fn export_parquet(c: &Connection, path: &Path, spec: &ExportSpec) -> Result<ExportResult> {
    let symbols = export_symbols(c, spec)?;
    if symbols.is_empty() {
        return Ok(Err("No symbols found to export".into()));
    }
    let export_interval = spec
        .intervals
        .first()
        .cloned()
        .unwrap_or_else(|| "D".to_string());
    c.execute_batch(
        "CREATE OR REPLACE TEMP TABLE hfy_export (symbol VARCHAR, exchange VARCHAR, \
         interval VARCHAR, timestamp BIGINT, open DOUBLE, high DOUBLE, low DOUBLE, \
         close DOUBLE, volume BIGINT, oi BIGINT)",
    )?;
    let r = (|| -> Result<ExportResult> {
        let (mut total, mut skipped) = (0i64, 0usize);
        for (sym, exch) in &symbols {
            let Some(bars) = export_bars(c, sym, exch, &export_interval, spec.start, spec.end)?
            else {
                skipped += 1;
                continue;
            };
            let mut app = c.appender_to_catalog_and_db("hfy_export", "temp", "main")?;
            for b in &bars {
                app.append_row(params![
                    sym,
                    exch,
                    export_interval,
                    b.timestamp,
                    b.open,
                    b.high,
                    b.low,
                    b.close,
                    b.volume,
                    b.oi
                ])?;
            }
            app.flush()?;
            total += bars.len() as i64;
        }
        if total == 0 {
            return Ok(Err(if skipped > 0 {
                format!(
                    "No data exported. Missing source data for computed interval: {} symbol(s)",
                    skipped
                )
            } else {
                "No data matching the criteria".into()
            }));
        }
        let codec = match spec.compression.as_str() {
            "snappy" => "snappy",
            "gzip" => "gzip",
            "none" => "uncompressed",
            _ => "zstd",
        };
        c.execute_batch(&format!(
            "COPY (SELECT symbol, exchange, interval, timestamp, open, high, low, close, volume, \
             oi, make_timestamp(timestamp * 1000000) AS datetime FROM temp.main.hfy_export \
             ORDER BY symbol, exchange, interval, timestamp) TO {} (FORMAT PARQUET, COMPRESSION {})",
            sql_str(&path.to_string_lossy()),
            sql_str(codec)
        ))?;
        let mut msg = format!("Exported {} records ({:.2} MB)", total, mb(path));
        if skipped > 0 {
            msg.push_str(&format!(
                ". Note: {} symbol(s) skipped due to missing source data.",
                skipped
            ));
        }
        Ok(Ok((msg, total)))
    })();
    let _ = c.execute_batch("DROP TABLE IF EXISTS temp.main.hfy_export");
    match r {
        Ok(Ok(v)) => Ok(Ok(v)),
        other => {
            let _ = std::fs::remove_file(path);
            other
        }
    }
}

/// Web `get_export_preview`.
pub fn preview(c: &Connection, spec: &ExportSpec) -> Result<serde_json::Value> {
    let mut params = Vec::new();
    let mut conds = Vec::new();
    if let Some(f) = symbol_filter(&spec.symbols, &mut params) {
        conds.push(f);
    }
    if let Some(i) = spec.intervals.first() {
        conds.push("interval = ?".into());
        params.push(Dv::Text(i.clone()));
    }
    if let Some(s) = spec.start.filter(|v| *v != 0) {
        conds.push("timestamp >= ?".into());
        params.push(Dv::BigInt(s));
    }
    if let Some(e) = spec.end.filter(|v| *v != 0) {
        conds.push("timestamp <= ?".into());
        params.push(Dv::BigInt(e));
    }
    let where_ = if conds.is_empty() {
        "1=1".to_string()
    } else {
        conds.join(" AND ")
    };
    let (n, syms, exchs, ivs, first, last): (i64, i64, i64, i64, Option<i64>, Option<i64>) = c
        .query_row(
            &format!(
                "SELECT COUNT(*), COUNT(DISTINCT symbol), COUNT(DISTINCT exchange), \
                 COUNT(DISTINCT interval), MIN(timestamp), MAX(timestamp) FROM market_data WHERE {}",
                where_
            ),
            params_from_iter(params),
            |r| Ok((r.get(0)?, r.get(1)?, r.get(2)?, r.get(3)?, r.get(4)?, r.get(5)?)),
        )?;
    let round2 = |x: f64| (x * 100.0).round() / 100.0;
    if n == 0 {
        return Ok(serde_json::json!({
            "total_records": 0, "symbol_count": 0, "exchange_count": 0, "interval_count": 0,
            "first_date": null, "last_date": null,
            "estimated_size_csv_mb": 0, "estimated_size_parquet_mb": 0,
        }));
    }
    let date = |t: Option<i64>| t.filter(|v| *v != 0).map(super::time::ist_date);
    Ok(serde_json::json!({
        "total_records": n,
        "symbol_count": syms,
        "exchange_count": exchs,
        "interval_count": ivs,
        "first_date": date(first),
        "last_date": date(last),
        "estimated_size_csv_mb": round2(n as f64 * 100.0 / (1024.0 * 1024.0)),
        "estimated_size_parquet_mb": round2(n as f64 * 20.0 / (1024.0 * 1024.0)),
    }))
}

// -------------------------------------------------------------- samples

/// The import sample rows (web `download_sample`).
const SAMPLE: [(&str, f64, f64, f64, f64, i64); 5] = [
    ("2024-01-01", 100.0, 103.0, 99.5, 102.5, 10000),
    ("2024-01-02", 102.5, 104.0, 101.0, 101.0, 12000),
    ("2024-01-03", 101.0, 103.5, 100.5, 103.0, 11000),
    ("2024-01-04", 103.0, 105.0, 102.5, 104.5, 15000),
    ("2024-01-05", 104.5, 106.0, 103.5, 105.5, 13000),
];

pub fn sample_csv() -> String {
    let mut s = String::from("date,time,open,high,low,close,volume,oi\n");
    for (d, o, h, l, c, v) in SAMPLE {
        s.push_str(&format!(
            "{},09:15:00,{},{},{},{},{},0\n",
            d,
            py_float(o),
            py_float(h),
            py_float(l),
            py_float(c),
            v
        ));
    }
    s
}

/// The same rows as a zstd Parquet file, written by an in-memory DuckDB.
pub fn sample_parquet(work_dir: &Path) -> Result<Vec<u8>> {
    std::fs::create_dir_all(work_dir)?;
    let path = work_dir.join(format!("sample_{}.parquet", uuid::Uuid::new_v4().simple()));
    let rows: Vec<String> = SAMPLE
        .iter()
        .map(|(d, o, h, l, c, v)| {
            format!(
                "('{}', '09:15:00', {}::DOUBLE, {}::DOUBLE, {}::DOUBLE, {}::DOUBLE, {}::BIGINT, 0::BIGINT)",
                d, o, h, l, c, v
            )
        })
        .collect();
    let r = (|| -> Result<Vec<u8>> {
        let conn = Connection::open_in_memory()?;
        conn.execute_batch(&format!(
            "COPY (SELECT * FROM (VALUES {}) t(date, time, open, high, low, close, volume, oi)) \
             TO {} (FORMAT PARQUET, COMPRESSION 'zstd')",
            rows.join(", "),
            sql_str(&path.to_string_lossy())
        ))?;
        drop(conn);
        Ok(std::fs::read(&path)?)
    })();
    let _ = std::fs::remove_file(&path);
    r
}

// ------------------------------------------------------- pending files

/// A finished export waiting for its download.
#[derive(Debug, Clone)]
pub struct PendingExport {
    pub path: PathBuf,
    pub mime: &'static str,
    pub filename: String,
}

/// One pending export per browser session, at most [`MAX_PENDING`].
#[derive(Default)]
pub struct ExportSlots {
    slots: Mutex<VecDeque<(String, PendingExport)>>,
}

impl ExportSlots {
    pub fn put(&self, session: &str, e: PendingExport) {
        let mut evicted = Vec::new();
        {
            let mut s = self.slots.lock();
            if let Some(i) = s.iter().position(|(k, _)| k == session) {
                if let Some((_, old)) = s.remove(i) {
                    evicted.push(old);
                }
            }
            s.push_back((session.to_string(), e));
            while s.len() > MAX_PENDING {
                if let Some((_, old)) = s.pop_front() {
                    evicted.push(old);
                }
            }
        }
        for old in evicted {
            let _ = std::fs::remove_file(&old.path);
        }
    }

    pub fn take(&self, session: &str) -> Option<PendingExport> {
        let mut s = self.slots.lock();
        let i = s.iter().position(|(k, _)| k == session)?;
        s.remove(i).map(|(_, e)| e)
    }

    pub fn len(&self) -> usize {
        self.slots.lock().len()
    }

    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Remove every pending file.
    pub fn clear(&self) {
        let all: Vec<_> = self.slots.lock().drain(..).collect();
        for (_, e) in all {
            let _ = std::fs::remove_file(&e.path);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn python_formatting() {
        assert_eq!(py_float(100.0), "100.0");
        assert_eq!(py_float(102.5), "102.5");
        assert_eq!(py_float(0.05), "0.05");
        assert_eq!(sanitize_filename("M&M/NSE"), "M_M_NSE");
        assert!(sample_csv().starts_with("date,time,open,high,low,close,volume,oi\n2024-01-01,09:15:00,100.0,103.0,99.5,102.5,10000,0\n"));
    }
}
