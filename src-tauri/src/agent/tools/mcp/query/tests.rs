//! The web's `test_agent_mcp_query.py`, and that a query can reach no file,
//! take no longer and hold no more than its limits.

use super::*;
use serde_json::json;

const BUDGET: usize = 9000;

fn records(columns: &[&str], rows: Value) -> Records {
    Records {
        path: Vec::new(),
        columns: columns.iter().map(|c| c.to_string()).collect(),
        rows: serde_json::from_value(rows).unwrap(),
    }
}

fn prices() -> Records {
    records(
        &[
            "symbol",
            "lastTradedPrice",
            "fiftyTwoWeekHigh",
            "volume",
            "isFno",
        ],
        json!([
            ["SBIN", 812.5, 812.5, 1200, true],
            ["INFY", 1500.0, 1720.0, 900, true],
            ["WELINV", 2145.0, 2145.0, 354, false],
            ["TCS", 3400.0, 4100.0, 700, true],
        ]),
    )
}

fn numbers(many: usize) -> Records {
    let rows: Vec<Vec<usize>> = (0..many).map(|n| vec![n]).collect();
    records(&["n"], json!(rows))
}

fn ask(records: &Records, sql: &str) -> Result<Found, Refused> {
    within(records, sql, Limits::default())
}

fn within(records: &Records, sql: &str, limits: Limits) -> Result<Found, Refused> {
    run(records, sql, BUDGET, limits, CancellationToken::new())
}

fn rows(sql: &str) -> Value {
    json!(
        ask(&prices(), sql)
            .unwrap_or_else(|e| panic!("{}: {:?}", sql, e))
            .rows
    )
}

#[test]
fn a_filter_reads_every_row() {
    let found = ask(
        &prices(),
        "SELECT symbol FROM result WHERE lastTradedPrice >= fiftyTwoWeekHigh ORDER BY symbol",
    );
    let found = found.unwrap();
    assert_eq!(found.columns, ["symbol"]);
    assert_eq!(json!(found.rows), json!([["SBIN"], ["WELINV"]]));
    assert!(!found.more);
    assert_eq!(rows("SELECT count(*) FROM result;"), json!([[4]]));
    assert_eq!(
        rows("SELECT symbol FROM result WHERE isFno = false"),
        json!([["WELINV"]])
    );
}

/// What the web's own examples and a model usually write.
#[test]
fn grouping_ranking_and_a_named_part_run() {
    for (sql, wanted) in [
        ("SELECT isFno, count(*), round(avg(lastTradedPrice), 1) FROM result GROUP BY isFno ORDER BY 1",
         json!([[0, 1, 2145.0], [1, 3, 1904.2]])),
        ("WITH near AS (SELECT symbol FROM result WHERE volume > 800) SELECT count(*) FROM near",
         json!([[2]])),
        ("SELECT symbol, row_number() OVER (ORDER BY volume DESC) AS place FROM result LIMIT 2",
         json!([["SBIN", 1], ["INFY", 2]])),
        ("SELECT upper(substr(symbol, 1, 2)) || '-' || CASE WHEN volume > 1000 THEN 'many' ELSE 'few' END FROM result LIMIT 1",
         json!([["SB-many"]])),
        ("SELECT symbol FROM result WHERE symbol LIKE 'i%' UNION SELECT 'X' ORDER BY 1",
         json!([["INFY"], ["X"]])),
        ("SELECT max(volume), min(volume), total(volume) FROM (SELECT volume FROM result)",
         json!([[1200, 354, 3154.0]])),
    ] {
        assert_eq!(rows(sql), wanted, "{}", sql);
    }
}

#[test]
fn types_follow_the_values() {
    let typed = columns(&prices());
    let typed: Vec<_> = typed.iter().map(|(n, t)| (n.as_str(), *t)).collect();
    assert_eq!(
        typed,
        [
            ("symbol", "TEXT"),
            ("lastTradedPrice", "REAL"),
            ("fiftyTwoWeekHigh", "REAL"),
            ("volume", "INTEGER"),
            ("isFno", "BOOLEAN"),
        ]
    );
    // A code that reads as a number keeps its zeros, and sorts as a text.
    let codes = records(&["code"], json!([["0099"], ["100"]]));
    let found = ask(&codes, "SELECT code FROM result WHERE code = '0099'").unwrap();
    assert_eq!(json!(found.rows), json!([["0099"]]));
}

#[test]
fn names_that_differ_only_in_case_stay_distinct() {
    let typed = columns(&records(&["High", "high", ""], json!([[1, 2, "x"]])));
    let names: Vec<&str> = typed.iter().map(|(name, _)| name.as_str()).collect();
    assert_eq!(names, ["High", "high_2", "column_3"]);
    let two = records(&["High", "high"], json!([[1, 2]]));
    assert_eq!(
        json!(ask(&two, "SELECT high_2 FROM result").unwrap().rows),
        json!([[2]])
    );
    let listed = records(&["P/E (x)", "52 W high, \u{20b9}"], json!([[7, 8]]));
    let sql = "SELECT \"P/E (x)\", \"52 W high, \u{20b9}\" FROM result";
    assert_eq!(json!(ask(&listed, sql).unwrap().rows), json!([[7, 8]]));
}

/// A connector names its columns, and a name that could end itself is not
/// used: the column has one made here, and every value is still there.
#[test]
fn a_name_that_could_be_more_than_a_name_is_replaced() {
    let long = "x".repeat(MAX_NAME + 1);
    for hostile in [
        "a\"); DROP TABLE result; --",
        "a\" TEXT DEFAULT 'x', \"b",
        "a;b",
        "a'b",
        "a\nb",
        "a\0b",
        "a`b",
        "[a]",
        long.as_str(),
    ] {
        let odd = records(&["symbol", hostile], json!([["SBIN", 7]]));
        let named = columns(&odd);
        assert_eq!(named[1], ("column_2".to_string(), "INTEGER"), "{hostile:?}");
        let found = ask(&odd, "SELECT * FROM result").unwrap();
        assert_eq!(found.columns, ["symbol", "column_2"]);
        assert_eq!(json!(found.rows), json!([["SBIN", 7]]));
    }
    // A name of ours that the answer has as well.
    let both = records(&["column_2", "a\"b"], json!([[1, 2]]));
    let found = ask(&both, "SELECT column_2_2 FROM result").unwrap();
    assert_eq!(json!(found.rows), json!([[2]]));
}

#[test]
fn nested_and_mixed_values_are_json_text() {
    let mixed = records(
        &["symbol", "meta"],
        json!([["SBIN", {"sector": "Banks"}], ["INFY", 5], ["TCS", null]]),
    );
    let found = ask(&mixed, "SELECT meta FROM result ORDER BY symbol").unwrap();
    assert_eq!(
        json!(found.rows),
        json!([["5"], ["{\"sector\":\"Banks\"}"], [null]])
    );
    let sql = "SELECT json_extract(meta, '$.sector') FROM result WHERE symbol = 'SBIN'";
    assert_eq!(json!(ask(&mixed, sql).unwrap().rows), json!([["Banks"]]));
}

#[test]
fn an_empty_list_is_an_empty_table() {
    let none = records(&["symbol"], json!([]));
    assert_eq!(
        json!(ask(&none, "SELECT count(*) FROM result").unwrap().rows),
        json!([[0]])
    );
}

#[test]
fn the_rows_stay_inside_the_budget() {
    let many: Vec<Value> = (0..5000)
        .map(|n| json!([format!("SYM{:04}", n), n as f64]))
        .collect();
    let many = records(&["symbol", "ltp"], json!(many));
    let limits = Limits::default();
    let found = run(
        &many,
        "SELECT * FROM result",
        2000,
        limits,
        CancellationToken::new(),
    );
    let found = found.unwrap();
    assert!(found.more && !found.rows.is_empty() && found.rows.len() < MAX_ROWS);
    assert!(chars(&found.rows) < 2100);
    let found = ask(&many, "SELECT 1 FROM result").unwrap();
    assert!(found.more && found.rows.len() == MAX_ROWS);
}

#[test]
fn anything_but_one_select_is_refused() {
    let dir = tempfile::tempdir().unwrap();
    let inside = dir
        .path()
        .join("x.db")
        .to_string_lossy()
        .replace('\'', "''");
    let (attach, vacuum) = (
        format!("ATTACH '{}' AS other", inside),
        format!("VACUUM INTO '{}'", inside),
    );
    for sql in [
        "DELETE FROM result",
        "UPDATE result SET volume = 0",
        "INSERT INTO result (volume) VALUES (1) RETURNING volume",
        "CREATE TABLE x AS SELECT 1",
        "CREATE TEMP TABLE x (a)",
        "DROP TABLE result",
        "SELECT 1; SELECT 2",
        "SELECT 1; DELETE FROM result",
        "PRAGMA query_only = OFF",
        "PRAGMA temp_store_directory",
        "EXPLAIN SELECT 1",
        "BEGIN",
        "REINDEX",
        attach.as_str(),
        vacuum.as_str(),
    ] {
        let told = ask(&prices(), sql);
        assert!(told.is_err(), "{}: {:?}", sql, told);
    }
    assert_eq!(std::fs::read_dir(dir.path()).unwrap().count(), 0);
}

#[test]
fn a_query_reads_the_table_and_nothing_else() {
    for sql in [
        "SELECT * FROM sqlite_schema",
        "SELECT name FROM pragma_database_list",
        "SELECT * FROM pragma_table_info('result')",
        "SELECT value FROM json_each('[1,2]')",
        "SELECT * FROM dbstat",
        "SELECT load_extension('x')",
        "SELECT readfile('/etc/hosts')",
        "SELECT randomblob(8)",
        "SELECT zeroblob(1000000000)",
        "SELECT sqlite_compileoption_get(1)",
        "SELECT fts3_tokenizer('simple')",
        "WITH RECURSIVE n(i) AS (SELECT 1 UNION ALL SELECT i + 1 FROM n) SELECT i FROM n",
    ] {
        let told = ask(&prices(), sql);
        assert!(told.is_err(), "{}: {:?}", sql, told);
    }
    let told = ask(&prices(), "SELECT randomblob(8)").unwrap_err();
    let named = "not authorized to use function: randomblob";
    assert!(told.reason.contains(named), "{:?}", told);
    let told = ask(&prices(), "SELECT * FROM dbstat").unwrap_err();
    let outside = "more than read the table result";
    assert!(told.reason.contains(outside), "{:?}", told);
}

#[test]
fn a_runaway_query_is_stopped_in_time() {
    let limits = Limits {
        time: Duration::from_millis(300),
        ..Limits::default()
    };
    let started = Instant::now();
    let sql = "SELECT count(*) FROM result a, result b, result c";
    let told = within(&numbers(3000), sql, limits).unwrap_err();
    assert_eq!(told.reason, "it ran past 0.3 seconds.");
    assert!(started.elapsed() < Duration::from_secs(5));
}

#[test]
fn a_query_ends_when_the_answer_is_stopped() {
    let stop = CancellationToken::new();
    stop.cancel();
    let sql = "SELECT count(*) FROM result a, result b, result c";
    let told = run(&numbers(3000), sql, BUDGET, Limits::default(), stop).unwrap_err();
    assert_eq!(told.reason, "the answer was stopped.");
}

/// A sort of millions of rows is held in memory, never on the disk, and only
/// up to the limit.
#[test]
fn a_query_holds_only_so_much() {
    let limits = Limits {
        time: Duration::from_secs(60),
        memory: 16 * 1024 * 1024,
    };
    let sql = "SELECT a.n, b.n FROM result a, result b ORDER BY b.n * 7919 % 101, a.n";
    let told = within(&numbers(3000), sql, limits).unwrap_err();
    assert_eq!(told.reason, "it needed more memory than a query may use.");
}

#[test]
fn no_text_grows_past_its_limit() {
    for sql in [
        "SELECT replace(printf('%09999d', 0), '0', printf('%0999d', 0))",
        "SELECT group_concat(printf('%0999d', a.volume)) FROM result a, result b, result c, result d",
    ] {
        let told = ask(&prices(), sql).unwrap_err();
        assert!(told.reason.contains("over 100000 bytes"), "{}: {:?}", sql, told);
    }
}

/// One row may not be longer than the whole answer either.
#[test]
fn a_row_longer_than_the_answer_is_refused() {
    let long = records(&["note"], json!([["x".repeat(BUDGET)]]));
    let told = ask(&long, "SELECT note FROM result").unwrap_err();
    assert!(told.reason.contains("longer than an answer"), "{:?}", told);
    let part = ask(&long, "SELECT substr(note, 1, 3) FROM result").unwrap();
    assert_eq!(json!(part.rows), json!([["xxx"]]));
}

#[test]
fn an_unknown_column_names_the_real_ones() {
    let told = ask(&prices(), "SELECT price FROM result").unwrap_err();
    assert!(told.reason.contains("price"), "{:?}", told);
    assert!(told.fix.contains("symbol TEXT") && told.fix.contains("fiftyTwoWeekHigh REAL"));
}

#[test]
fn an_empty_and_an_overlong_query_are_refused() {
    assert!(ask(&prices(), "  ;").unwrap_err().reason.contains("empty"));
    let long = format!("SELECT {}1", "1 + ".repeat(MAX_SQL_CHARS));
    assert!(ask(&prices(), &long)
        .unwrap_err()
        .reason
        .contains("longer than"));
}
