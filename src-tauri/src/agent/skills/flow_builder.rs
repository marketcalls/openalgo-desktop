//! The flow-builder skill's own checks (test only). The web runs them as
//! Python scripts beside the skill; the desktop has no Python, so they run
//! here, against the desktop's validator:
//!
//! - `validate.py`: [`check`], the importer's own migration and validator,
//!   then the warnings for a `data` key nothing reads and a `{{reference}}`
//!   nothing produces. [`check_the_workflow_file`] is the command the skill
//!   tells a reader to run (`FLOW_WORKFLOW=... cargo test ... -- --ignored`).
//! - `coverage.py`: every node type listed, fielded and explained.
//! - `generate_reference.py`: the desktop does not regenerate
//!   `reference/nodes.md`; it carries the web's page and pins it to the web's
//!   text, to the desktop's validator and to the keys a desktop options leg
//!   reads (lead decision 17).
//!
//! The web's generated table still misses the two keys `margin` reads in a
//! loop its scan cannot see, so the check knows them
//! ([`READ_BUT_NOT_IN_THE_TABLE`]). The built-ins are the executor's
//! (parity A-33; the web's check takes them from its executor since #2653).

use crate::agent::skills::loader::normalise;
use crate::brokers::common::mapping::{Action, Exchange, PriceType, Product};
use crate::flow::contract::model::{
    BRANCHING_TYPES, GATE_TYPES, ORDER_CRITICAL_FIELDS, ORDER_TYPES, TRIGGER_TYPES,
};
use crate::flow::contract::pyfmt;
use crate::flow::contract::resolve::OrderFields;
use crate::flow::contract::vars::VarStore;
use crate::flow::node_contracts::{is_option_offset, VALID_EXPIRY_TYPES, VALID_LEG_STRIKE_MODES};
use crate::flow::nodes::legs::{custom_legs, CustomLeg, LegDefaults};
use crate::flow::nodes::order_testing::Run;
use crate::flow::validator::{
    self, ValidateOptions, ValidationError, REQUIRED_NODE_FIELDS, VALID_NODE_TYPES,
};
use regex::Regex;
use serde_json::{json, Value};
use sha2::{Digest, Sha256};
use std::collections::BTreeSet;

const NODES_MD: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../.claude/skills/flow-builder/reference/nodes.md"
));
const LONG_FORM: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../docs/prompt/flow-import-format.md"
));
const SKILL_MD: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../.claude/skills/flow-builder/SKILL.md"
));

/// SHA-256 of the web's `.claude/skills/flow-builder/reference/nodes.md`
/// at web commit d87f0df151 (openalgo#2653: conditionally required fields,
/// leg keys, gate `inputCount`, branch handles; unchanged at 4aea8bc6b4 and
/// 10623d9b8a), line endings as LF.
/// A web change to the page is carried over by copying it again and
/// updating this, never by editing the page here.
const WEB_NODES_MD_SHA256: &str =
    "13b2325ab373f02c567c0f643f875af349a1344fd333b3835f7331641a0c4fe1";

/// Read by the runtime for every node, not by any one node (`validate.py`
/// `UNIVERSAL_KEYS`).
const UNIVERSAL_KEYS: &[&str] = &[
    "label",
    "outputVariable",
    "strategyTag",
    "notes",
    "description",
];

/// Keys the web executor reads that its generated table leaves out: its
/// scan sees the readers #2653 taught it (aliases, `values.value`,
/// `common_value`, every key of `_supplied`), not a key looked up with `in`
/// over a tuple (web `flow_executor_service.py` at 4aea8bc6b4).
const READ_BUT_NOT_IN_THE_TABLE: &[(&str, &[&str])] = &[
    // `_parse_margin_positions`, 2612-2620.
    ("margin", &["positions", "positionsJson"]),
];

/// One row of the node table.
#[derive(Debug)]
struct Row {
    node_type: String,
    kind: String,
    required: Vec<String>,
    also_read: Vec<String>,
}

fn backticked(cell: &str) -> Vec<String> {
    let re = Regex::new(r"`([^`]+)`").unwrap();
    re.captures_iter(cell).map(|c| c[1].to_string()).collect()
}

/// The body of `page`'s `## <heading>` section, up to the next heading.
/// The page is normalised first: a Windows checkout (autocrlf, no
/// `.gitattributes`) holds it with CRLF line endings.
fn section_of(page: &str, heading: &str) -> String {
    let page = normalise(page);
    page.split(&format!("\n## {}\n", heading))
        .nth(1)
        .and_then(|s| s.split("\n## ").next())
        .unwrap_or_else(|| panic!("reference/nodes.md has no `## {}` section", heading))
        .to_string()
}

/// One section of `reference/nodes.md`.
fn section(heading: &str) -> String {
    section_of(NODES_MD, heading)
}

/// The `## Every node` table of `nodes.md`.
fn rows() -> Vec<Row> {
    section("Every node")
        .lines()
        .filter(|l| l.starts_with("| `"))
        .map(|l| {
            let cells: Vec<&str> = l.trim().trim_matches('|').split('|').collect();
            assert_eq!(cells.len(), 4, "{}", l);
            Row {
                node_type: backticked(cells[0]).remove(0),
                kind: cells[1].trim().to_string(),
                required: backticked(cells[2]),
                also_read: backticked(cells[3]),
            }
        })
        .collect()
}

/// The enumerated values table: field to the backticked values.
fn enumerations() -> Vec<(String, Vec<String>)> {
    section("Enumerated values")
        .lines()
        .filter(|l| l.starts_with("| ") && !l.starts_with("| Field") && !l.starts_with("|---"))
        .map(|l| {
            let cells: Vec<&str> = l.trim().trim_matches('|').split('|').collect();
            (cells[0].trim().to_string(), backticked(cells[1]))
        })
        .collect()
}

/// Every `data` key a node type responds to: the table's two columns and
/// what the table misses; `None` for a type the table does not list.
fn known_keys(node_type: &str) -> Option<BTreeSet<String>> {
    let row = rows().into_iter().find(|r| r.node_type == node_type)?;
    let mut keys: BTreeSet<String> = row.required.into_iter().chain(row.also_read).collect();
    for (t, extra) in READ_BUT_NOT_IN_THE_TABLE {
        if *t == node_type {
            keys.extend(extra.iter().map(|k| k.to_string()));
        }
    }
    Some(keys)
}

fn id_of(node: &Value) -> String {
    pyfmt::str(node.get("id").unwrap_or(&Value::Null))
}

/// `validate.py`'s `unknown_keys`: a `data` key nothing reads.
fn unknown_keys(nodes: &[Value]) -> Vec<String> {
    let mut out = Vec::new();
    for node in nodes {
        let Some(t) = node.get("type").and_then(Value::as_str) else {
            continue;
        };
        if !VALID_NODE_TYPES.contains(&t) || TRIGGER_TYPES.contains(&t) {
            continue;
        }
        let Some(mut known) = known_keys(t) else {
            continue;
        };
        known.retain(|k| !UNIVERSAL_KEYS.contains(&k.as_str()));
        if known.is_empty() {
            continue; // nothing listed for this node; do not guess
        }
        let data = node.get("data").and_then(Value::as_object);
        for key in data.into_iter().flat_map(|d| d.keys()) {
            if !known.contains(key) && !UNIVERSAL_KEYS.contains(&key.as_str()) {
                out.push(format!(
                    "{} ({}): data key '{}' is read by nothing. Flow ignores it, so the node keeps its default. It reads: {}",
                    id_of(node),
                    t,
                    key,
                    known.iter().cloned().collect::<Vec<_>>().join(", ")
                ));
            }
        }
    }
    out
}

/// `validate.py`'s `dangling_references`: a `{{path}}` whose root nothing
/// in the workflow produces, built-ins being the executor's own.
fn dangling_references(nodes: &[Value]) -> Vec<String> {
    let mut produced: BTreeSet<String> = BTreeSet::from(["webhook".to_string()]);
    for node in nodes {
        let data = node.get("data");
        let text = |k: &str| data.and_then(|d| d.get(k)).filter(|v| pyfmt::truthy(v));
        if let Some(var) = text("outputVariable").and_then(Value::as_str) {
            let var = validator::py::strip(var);
            if !var.is_empty() {
                produced.insert(var.to_string());
            }
        }
        let name = text("variableName").or_else(|| text("name"));
        if node.get("type").and_then(Value::as_str) == Some("variable") {
            if let Some(name) = name.and_then(Value::as_str).map(validator::py::strip) {
                if !name.is_empty() {
                    produced.insert(name.to_string());
                }
            }
        }
    }
    let builtins = VarStore::default();
    let token = Regex::new(r"\{\{([^}]+)\}\}").unwrap();
    let mut out = Vec::new();
    for node in nodes {
        let data = node.get("data").and_then(Value::as_object);
        for (key, value) in data.into_iter().flatten() {
            let Some(value) = value.as_str() else {
                continue;
            };
            for c in token.captures_iter(value) {
                let path = validator::py::strip(&c[1]);
                let root = path.split('.').next().unwrap_or("");
                let root = root.split('[').next().unwrap_or("");
                if !root.is_empty() && !produced.contains(root) && builtins.builtin(root).is_none()
                {
                    out.push(format!(
                        "{} ({}): {} references '{{{{{}}}}}' but nothing produces '{}'. Available: {}",
                        id_of(node),
                        pyfmt::str(node.get("type").unwrap_or(&Value::Null)),
                        key,
                        path,
                        root,
                        produced.iter().cloned().collect::<Vec<_>>().join(", ")
                    ));
                }
            }
        }
    }
    out
}

/// What `validate.py` finds in one workflow.
struct Report {
    /// One note per legacy payload the importer upgrades.
    migrated: Vec<String>,
    errors: Vec<ValidationError>,
    warnings: Vec<String>,
    nodes: usize,
}

/// Both layers: exactly what the importer runs (legacy payloads upgraded,
/// then validated, as `flow::service::transfer` does), then the mistakes
/// that import cleanly and misbehave, on the upgraded nodes.
fn check(payload: &Value) -> Report {
    let mut payload = payload.clone();
    let mut migrated = Vec::new();
    if let Some(Value::Array(nodes)) = payload.get_mut("nodes") {
        let (upgraded, notes) = validator::migrate_legacy_node_data(std::mem::take(nodes));
        *nodes = upgraded;
        migrated = notes;
    }
    let nodes: Vec<Value> = payload
        .get("nodes")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let errors = validator::validate_workflow(&payload, ValidateOptions::COMPLETE);
    let mut warnings = unknown_keys(&nodes);
    warnings.extend(dangling_references(&nodes));
    Report {
        migrated,
        errors,
        warnings,
        nodes: nodes.len(),
    }
}

impl Report {
    /// What `validate.py` prints, line for line.
    fn lines(&self) -> Vec<String> {
        let mut out: Vec<String> = self
            .migrated
            .iter()
            .map(|n| format!("  MIGRATED {}", n))
            .collect();
        out.extend(
            self.errors
                .iter()
                .map(|e| format!("  ERROR    {}: {}", e.path, e.message)),
        );
        out.extend(self.warnings.iter().map(|w| format!("  WARNING  {}", w)));
        out.push(String::new());
        out.push(self.verdict());
        out
    }

    fn verdict(&self) -> String {
        if !self.errors.is_empty() {
            format!(
                "FAILED: {} error(s), {} warning(s). Will not import.",
                self.errors.len(),
                self.warnings.len()
            )
        } else if !self.warnings.is_empty() {
            format!(
                "PASSED with {} warning(s). It will import, but a warned field is being ignored at run time.",
                self.warnings.len()
            )
        } else {
            format!("PASSED: {} node(s), no errors, no warnings.", self.nodes)
        }
    }
}

/// The skill's "validate before you hand anything over", as a command:
/// `FLOW_WORKFLOW=/absolute/path.json cargo test --locked --lib
/// flow_builder::check_the_workflow_file -- --ignored --nocapture`. It
/// fails, as `validate.py` exits 1, when the workflow would not import.
#[test]
#[ignore = "a tool, not a test: FLOW_WORKFLOW=/path/workflow.json ... -- --ignored --nocapture"]
fn check_the_workflow_file() {
    let path = std::env::var("FLOW_WORKFLOW")
        .expect("set FLOW_WORKFLOW to the absolute path of a workflow JSON file");
    let text = std::fs::read_to_string(&path).unwrap_or_else(|e| panic!("FAILED: {}: {}", path, e));
    let payload: Value = serde_json::from_str(&text)
        .unwrap_or_else(|e| panic!("FAILED: {} is not valid JSON: {}", path, e));
    let report = check(&payload);
    for line in report.lines() {
        println!("{}", line);
    }
    assert!(report.errors.is_empty(), "{}", report.verdict());
}

/// Every ```json block of a document that is a whole workflow, with its
/// line.
fn workflows_in(doc: &str) -> Vec<(usize, Value)> {
    let fence = Regex::new(r"(?s)```json[^\n]*\n(.*?)```").unwrap();
    fence
        .captures_iter(doc)
        .filter_map(|c| {
            let v: Value = serde_json::from_str(&c[1]).ok()?;
            let whole = v.get("nodes").is_some_and(Value::is_array)
                && v.get("edges").is_some_and(Value::is_array);
            let at = c.get(0).map_or(0, |m| m.start());
            whole.then(|| (doc[..at].matches('\n').count() + 1, v))
        })
        .collect()
}

// ------------------------------------------------------- the node table

/// Decision 17: the page is the web's, byte for byte.
#[test]
fn the_node_reference_is_the_webs_page() {
    let digest = Sha256::digest(normalise(NODES_MD).as_bytes());
    assert_eq!(
        hex::encode(digest),
        WEB_NODES_MD_SHA256,
        "reference/nodes.md is the web's generated page: copy it from the web again, never edit it here"
    );
}

/// A Windows checkout (CRLF line endings) reads the same sections as LF.
#[test]
fn the_node_reference_reads_the_same_with_crlf_line_endings() {
    let lf = normalise(NODES_MD);
    let crlf = lf.replace('\n', "\r\n");
    for heading in [
        "Every node",
        "Enumerated values",
        "Leg keys",
        "Conditionally required",
        "Kinds",
    ] {
        assert_eq!(
            section_of(&crlf, heading),
            section_of(&lf, heading),
            "{}",
            heading
        );
    }
}

/// The web's page agrees with the desktop's validator and vocabularies, so
/// what it teaches is what the desktop accepts (the web's "cannot drift").
#[test]
fn the_node_reference_agrees_with_the_desktop_validator() {
    let rows = rows();
    let listed: BTreeSet<&str> = rows.iter().map(|r| r.node_type.as_str()).collect();
    let valid: BTreeSet<&str> = VALID_NODE_TYPES.iter().copied().collect();
    assert_eq!(listed, valid);
    assert!(NODES_MD.contains(&format!("**{} node types.**", valid.len())));
    for row in &rows {
        let required = REQUIRED_NODE_FIELDS
            .iter()
            .find(|(t, _)| *t == row.node_type)
            .map_or(&[][..], |(_, f)| *f);
        assert_eq!(
            row.required, required,
            "required fields of {}",
            row.node_type
        );
    }
    let of_kind = |kind: &str| -> BTreeSet<&str> {
        rows.iter()
            .filter(|r| r.kind == kind)
            .map(|r| r.node_type.as_str())
            .collect()
    };
    assert_eq!(
        of_kind("trigger"),
        TRIGGER_TYPES.iter().copied().collect::<BTreeSet<_>>()
    );
    assert_eq!(
        of_kind("condition"),
        BRANCHING_TYPES.iter().copied().collect::<BTreeSet<_>>()
    );
    assert_eq!(
        of_kind("gate"),
        GATE_TYPES.iter().copied().collect::<BTreeSet<_>>()
    );
    assert_eq!(
        of_kind("order"),
        ORDER_TYPES.iter().copied().collect::<BTreeSet<_>>()
    );
    let sorted = |v: Vec<&str>| {
        let mut v: Vec<String> = v.into_iter().map(str::to_string).collect();
        v.sort();
        v
    };
    for (field, values) in enumerations() {
        let expected = match field.as_str() {
            "`action`" => sorted(Action::ALL.iter().map(|a| a.as_str()).collect()),
            "`exchange`" => sorted(Exchange::ALL.iter().map(|e| e.as_str()).collect()),
            "`product`" => sorted(Product::ALL.iter().map(|p| p.as_str()).collect()),
            "`priceType`" => sorted(PriceType::ALL.iter().map(|p| p.as_str()).collect()),
            "`optionType`" => sorted(vec!["CE", "PE"]),
            "`expiryType`" => {
                let mut v = sorted(VALID_EXPIRY_TYPES.to_vec());
                v.push("DDMMMYY".into());
                v
            }
            "leg `strikeMode`" => sorted(VALID_LEG_STRIKE_MODES.to_vec()),
            "`offset`" => {
                assert!(["ATM", "ITM1", "ITM50", "OTM1", "OTM50"]
                    .iter()
                    .all(|o| is_option_offset(o)));
                assert!(!is_option_offset("ITM51") && !is_option_offset("OTM0"));
                vec![
                    "ATM".into(),
                    "ITM1".into(),
                    "ITM50".into(),
                    "OTM1".into(),
                    "OTM50".into(),
                ]
            }
            other => panic!("an enumeration the test does not know: {}", other),
        };
        assert_eq!(values, expected, "{}", field);
    }
}

/// `coverage.py`: every node type the validator accepts is LISTED in the
/// table, FIELDED (its required fields named there) and EXPLAINED (named in
/// the import-format long form).
#[test]
fn every_node_type_is_listed_fielded_and_explained() {
    let (mut listed, mut fielded, mut explained) = (Vec::new(), Vec::new(), Vec::new());
    for t in VALID_NODE_TYPES {
        if !NODES_MD.contains(&format!("`{}`", t)) {
            listed.push(t);
            continue;
        }
        let required = REQUIRED_NODE_FIELDS
            .iter()
            .find(|(n, _)| *n == t)
            .map_or(&[][..], |(_, f)| *f);
        if !required
            .iter()
            .all(|f| NODES_MD.contains(&format!("`{}`", f)))
        {
            fielded.push(t);
        }
        if !LONG_FORM.contains(t) {
            explained.push(t);
        }
    }
    assert_eq!(
        (listed, fielded, explained),
        (vec![], vec![], vec![]),
        "GAPS: listed, fielded, explained"
    );
    assert_eq!(VALID_NODE_TYPES.len(), 63);
}

/// What the page's Kinds and Conditionally required sections say is what
/// the desktop's walk and validator do (openalgo#2653 added both): the
/// fields an unresolved reference blocks, the one-of and per-condition
/// requirements, and the trigger that branches.
#[test]
fn the_kinds_and_conditional_fields_are_the_desktops() {
    let kinds = section("Kinds");
    let critical = kinds
        .split("order-defining field (")
        .nth(1)
        .and_then(|s| s.split(')').next())
        .unwrap();
    assert_eq!(
        backticked(critical).into_iter().collect::<BTreeSet<_>>(),
        ORDER_CRITICAL_FIELDS
            .iter()
            .map(|f| f.to_string())
            .collect::<BTreeSet<_>>()
    );
    let branching_trigger = kinds
        .split("Of these,")
        .nth(1)
        .and_then(|s| s.split("also branches").next())
        .unwrap();
    let both: Vec<&str> = TRIGGER_TYPES
        .iter()
        .copied()
        .filter(|t| validator::BRANCHING_NODE_TYPES.contains(t))
        .collect();
    assert_eq!(backticked(branching_trigger), both);

    let conditional = section("Conditionally required");
    let mut either = Vec::new();
    let mut alert_rules = 0;
    let rules = conditional
        .lines()
        .skip_while(|l| l.is_empty())
        .take_while(|l| l.starts_with("- "));
    for line in rules {
        let (node, rule) = line.split_once(": ").unwrap();
        match backticked(node).remove(0).as_str() {
            "fundCheck" => either.push(backticked(rule)),
            "priceAlert" => {
                let (fields, conditions) = rule.split_once(" when `condition` is ").unwrap();
                for condition in backticked(conditions) {
                    assert_eq!(
                        missing_alert_fields(&condition),
                        backticked(fields),
                        "{}",
                        condition
                    );
                    alert_rules += 1;
                }
            }
            other => panic!("a conditional rule the test does not know: {}", other),
        }
    }
    let desktop_either: Vec<Vec<String>> = validator::EITHER_REQUIRED_FIELDS
        .iter()
        .flat_map(|(_, groups)| groups.iter())
        .map(|g| g.iter().map(|f| f.to_string()).collect())
        .collect();
    assert_eq!(either, desktop_either);
    assert_eq!(alert_rules, 11);
    for needs_nothing in ["moving_up", "moving_down"] {
        assert_eq!(missing_alert_fields(needs_nothing), Vec::<String>::new());
    }
}

/// One custom leg of an `optionsMultiOrder` as the desktop reads it
/// (`flow::nodes::legs::custom_legs`), the node's defaults MIS, MARKET and
/// no prices.
fn desktop_leg(leg: Value) -> CustomLeg {
    let run = Run::new();
    let data = json!({ "legs": [leg] });
    let defaults = LegDefaults {
        product: "MIS".into(),
        price_type: "MARKET".into(),
        price: 0.0,
        trigger_price: 0.0,
    };
    let node = data.as_object().unwrap();
    custom_legs(&run.ctx, &OrderFields::new(&run.ctx.vars, node), &defaults)
        .unwrap_or_else(|e| panic!("{}: {}", data, e))
        .remove(0)
}

/// What the page's Leg keys section lists is what a desktop leg reads
/// (openalgo#2653 added the section): each key, set on a leg, changes the
/// leg the order sends, and an alias reads as its key. A key the desktop
/// stopped reading would leave the page teaching one it ignores.
#[test]
fn every_leg_key_the_page_lists_is_read_by_a_desktop_leg() {
    let listed = section("Leg keys")
        .split("is read for")
        .nth(1)
        .and_then(|s| s.split_once(". ").map(|(keys, _)| backticked(keys)))
        .unwrap();
    let base = json!({"strikeMode": "OFFSET", "offset": "ATM", "strike": 25000,
                      "optionType": "CE", "action": "BUY", "quantity": 1, "price": 100});
    // Each key, a value other than the plain leg's, and what the leg needs
    // before that key is read at all.
    let cases = [
        ("action", json!("SELL"), json!({})),
        ("expiry", json!("28OCT25"), json!({})),
        ("expiryType", json!("next_week"), json!({})),
        ("offset", json!("OTM1"), json!({})),
        ("optionType", json!("PE"), json!({})),
        ("price", json!(101), json!({})),
        ("priceType", json!("LIMIT"), json!({})),
        ("pricetype", json!("LIMIT"), json!({})),
        ("product", json!("NRML"), json!({})),
        ("quantity", json!(2), json!({})),
        ("splitSize", json!(5), json!({})),
        ("splitsize", json!(5), json!({})),
        ("strike", json!(25100), json!({"strikeMode": "STRIKE"})),
        ("strikeMode", json!("STRIKE"), json!({})),
        ("triggerPrice", json!(3), json!({})),
        ("trigger_price", json!(3), json!({})),
    ];
    assert_eq!(
        listed.iter().map(String::as_str).collect::<BTreeSet<_>>(),
        cases.iter().map(|(k, _, _)| *k).collect::<BTreeSet<_>>()
    );
    for (key, value, needs) in &cases {
        let mut plain = base.clone();
        for (k, v) in needs.as_object().unwrap() {
            plain[k] = v.clone();
        }
        let mut set = plain.clone();
        set[*key] = value.clone();
        assert_ne!(desktop_leg(plain), desktop_leg(set), "{}", key);
    }
    for (alias, key) in [
        ("pricetype", "priceType"),
        ("splitsize", "splitSize"),
        ("trigger_price", "triggerPrice"),
    ] {
        let value = &cases.iter().find(|(k, _, _)| *k == alias).unwrap().1;
        let (mut by_alias, mut by_key) = (base.clone(), base.clone());
        by_alias[alias] = value.clone();
        by_key[key] = value.clone();
        assert_eq!(desktop_leg(by_alias), desktop_leg(by_key), "{}", alias);
    }
}

/// The level fields the desktop's validator says a priceAlert with this
/// condition and no levels is missing.
fn missing_alert_fields(condition: &str) -> Vec<String> {
    let alert = workflow(
        json!([{"id": "a", "type": "priceAlert", "position": {"x": 0, "y": 0},
                "data": {"symbol": "SBIN", "exchange": "NSE", "condition": condition}}]),
        json!([]),
    );
    validator::validate_workflow(&alert, ValidateOptions::COMPLETE)
        .into_iter()
        .filter(|e| e.code == "missing_required_field")
        .filter_map(|e| e.path.strip_prefix("/nodes/0/data/").map(str::to_string))
        .collect()
}

// ------------------------------------------------------- the two layers

fn workflow(nodes: Value, edges: Value) -> Value {
    json!({"name": "Check", "nodes": nodes, "edges": edges})
}

/// Parity A-33: the executor's built-ins are not dangling references. The
/// web's list stopped at `iso_timestamp`, so these five were each warned
/// there until #2653 (web `test/test_flow_builder_skill.py::test_every_builtin_the_executor_resolves_counts_as_produced`).
#[test]
fn the_executors_built_ins_are_not_dangling() {
    for name in [
        "timestamp",
        "date",
        "time",
        "year",
        "month",
        "day",
        "hour",
        "minute",
        "second",
        "weekday",
        "iso_timestamp",
        "weekday_num",
        "quarter",
        "week_of_year",
        "day_of_year",
        "session_date",
    ] {
        let nodes = json!([{"id": "n1", "type": "log", "data": {"message": format!("on {{{{{}}}}}", name)}}]);
        assert_eq!(
            dangling_references(nodes.as_array().unwrap()),
            Vec::<String>::new(),
            "{}",
            name
        );
    }
    let nodes = json!([{"id": "n1", "type": "log", "data": {"message": "{{ sessiondate }}"}}]);
    assert_eq!(
        dangling_references(nodes.as_array().unwrap()),
        ["n1 (log): message references '{{sessiondate}}' but nothing produces 'sessiondate'. Available: webhook"]
    );
}

/// `validate.py`'s two warnings, worded as the web words them.
#[test]
fn an_unread_key_and_a_dangling_reference_are_warned() {
    let payload = workflow(
        json!([
            {"id": "t", "type": "webhookTrigger", "position": {"x": 0, "y": 0}, "data": {"label": "TV"}},
            {"id": "o", "type": "optionsOrder", "position": {"x": 0, "y": 1},
             "data": {"underlying": "NIFTY", "action": "BUY", "quantity": 1, "strikeOffset": "OTM2",
                      "outputVariable": " entry ", "notes": "x"}},
            {"id": "v", "type": "variable", "position": {"x": 0, "y": 2},
             "data": {"variableName": "", "name": "counter", "value": "{{entry.orderid}} {{counter}} {{quote.ltp}} {{webhook.legs[0].qty}}"}},
        ]),
        json!([]),
    );
    let report = check(&payload);
    assert_eq!(
        report.warnings,
        [
            "o (optionsOrder): data key 'strikeOffset' is read by nothing. Flow ignores it, so the node keeps its default. It reads: action, exchange, expiryDate, expiryType, offset, optionType, price, priceType, product, quantity, splitSize, triggerPrice, underlying",
            "v (variable): value references '{{quote.ltp}}' but nothing produces 'quote'. Available: counter, entry, webhook",
        ]
    );
}

fn node(id: &str, node_type: &str, data: Value) -> Value {
    json!({"id": id, "type": node_type, "position": {"x": 0, "y": 0}, "data": data})
}

/// Web `test/test_flow_builder_skill.py::test_a_custom_options_strategy_with_an_explicit_expiry_draws_no_warning`
/// and `::test_a_single_option_order_with_an_explicit_expiry_draws_no_warning`:
/// both options nodes read `expiryDate` (`flow::nodes::options::node_expiry`),
/// so the check must not tell a reader to strip it.
#[test]
fn an_explicit_expiry_on_an_options_order_draws_no_warning() {
    let leg = json!({"strikeMode": "OFFSET", "offset": "ATM", "optionType": "CE",
                     "action": "SELL", "quantity": 1});
    let multi = node(
        "m",
        "optionsMultiOrder",
        json!({"strategy": "custom", "underlying": "NIFTY", "quantity": 1,
               "expiryDate": "28OCT25", "legs": [leg]}),
    );
    let single = node(
        "o",
        "optionsOrder",
        json!({"underlying": "NIFTY", "action": "BUY", "quantity": 1, "expiryDate": "28OCT25"}),
    );
    assert_eq!(unknown_keys(&[multi, single]), Vec::<String>::new());
}

/// Web `test/test_flow_builder_skill.py::test_basket_pricing_and_modify_aliases_draw_no_warning`:
/// the page lists them now, so the desktop's own list no longer has to.
#[test]
fn basket_pricing_and_modify_aliases_draw_no_warning() {
    let basket = node(
        "b",
        "basketOrder",
        json!({"orders": "SBIN,NSE,BUY,1", "product": "MIS", "priceType": "LIMIT",
               "price": 10, "triggerPrice": 0}),
    );
    let modify = node(
        "x",
        "modifyOrder",
        json!({"orderId": "1", "quantity": 2, "price": 11, "triggerPrice": 0,
               "pricetype": "LIMIT"}),
    );
    assert_eq!(unknown_keys(&[basket, modify]), Vec::<String>::new());
    let listed_now = ["basketOrder", "modifyOrder", "optionsMultiOrder"];
    assert!(READ_BUT_NOT_IN_THE_TABLE
        .iter()
        .all(|(t, _)| !listed_now.contains(t)));
}

/// Web `test/test_flow_builder_skill.py::test_a_leg_key_written_on_the_node_is_still_reported`:
/// a leg's own keys are read from each leg, not from the node.
#[test]
fn a_leg_key_written_on_the_node_is_still_reported() {
    let multi = node(
        "m",
        "optionsMultiOrder",
        json!({"strategy": "straddle", "underlying": "NIFTY", "quantity": 1,
               "strikeMode": "OFFSET"}),
    );
    let warnings = unknown_keys(&[multi]);
    assert_eq!(warnings.len(), 1, "{:?}", warnings);
    assert!(warnings[0].contains("'strikeMode' is read by nothing"));
}

/// Web `test/test_flow_builder_skill.py::test_a_gate_reads_its_input_count_and_nothing_else`.
#[test]
fn a_gate_reads_its_input_count_and_nothing_else() {
    let and = node("g", "andGate", json!({"inputCount": 3}));
    assert_eq!(unknown_keys(&[and]), Vec::<String>::new());
    let not = node("g", "notGate", json!({"inputCount": 1, "threshold": 2}));
    assert_eq!(
        unknown_keys(&[not]),
        ["g (notGate): data key 'threshold' is read by nothing. Flow ignores it, so the node keeps its default. It reads: inputCount"]
    );
}

/// Web `test/test_flow_builder_skill.py::test_a_legacy_export_the_importer_migrates_passes`:
/// the check upgrades legacy payloads as the importer does
/// (`flow::service::transfer::import`) and says so, so it never refuses a
/// workflow the importer takes.
#[test]
fn a_legacy_export_the_importer_migrates_passes() {
    let report = check(&json!({
        "name": "Legacy position exit",
        "nodes": [
            node("t", "webhookTrigger", json!({"label": "alert"})),
            node("p", "positionCheck",
                 json!({"symbol": "SBIN", "exchange": "NSE", "operator": "gt", "threshold": 5})),
        ],
        "edges": [{"id": "e1", "source": "t", "target": "p"}],
    }));
    assert!(report.errors.is_empty(), "{:?}", report.lines());
    assert_eq!(
        report.lines()[0],
        "  MIGRATED positionCheck 'p': operator 'gt' -> condition 'quantity_above' (threshold kept)"
    );
}

/// The verdicts `validate.py` prints, and a refused workflow fails.
#[test]
fn the_report_reads_as_the_webs() {
    let clean = check(&workflow(
        json!([{"id": "s", "type": "start", "position": {"x": 0, "y": 0}, "data": {}}]),
        json!([]),
    ));
    assert_eq!(
        clean.lines(),
        ["", "PASSED: 1 node(s), no errors, no warnings."]
    );
    let warned = check(&workflow(
        json!([
            {"id": "s", "type": "start", "position": {"x": 0, "y": 0}, "data": {}},
            {"id": "l", "type": "log", "position": {"x": 0, "y": 1}, "data": {"message": "{{nope}}"}},
        ]),
        json!([{"id": "e", "source": "s", "target": "l"}]),
    ));
    assert!(warned.errors.is_empty(), "{:?}", warned.lines());
    assert_eq!(warned.verdict(), "PASSED with 1 warning(s). It will import, but a warned field is being ignored at run time.");
    // No name (the one error at the import's level) and a reference nothing
    // produces (the one warning): both counted in the verdict.
    let refused = check(&json!({
        "nodes": [
            {"id": "s", "type": "start", "position": {"x": 0, "y": 0}, "data": {}},
            {"id": "l", "type": "log", "position": {"x": 0, "y": 1}, "data": {"message": "{{nope}}"}},
        ],
        "edges": [{"id": "e", "source": "s", "target": "l"}],
    }));
    assert_eq!(
        refused.lines(),
        [
            "  ERROR    /name: Workflow needs a non-empty name",
            "  WARNING  l (log): message references '{{nope}}' but nothing produces 'nope'. Available: webhook",
            "",
            "FAILED: 1 error(s), 1 warning(s). Will not import.",
        ]
    );
    let empty = check(&json!({"nodes": [], "edges": []}));
    assert_eq!(
        empty.verdict(),
        format!(
            "FAILED: {} error(s), 0 warning(s). Will not import.",
            empty.errors.len()
        )
    );
}

/// `validate.py`'s universal keys (`label`, `outputVariable`, `strategyTag`,
/// `notes`, `description`) are never warned, on any node; a key beside them
/// that nothing reads is, with the node's own keys listed.
#[test]
fn the_universal_keys_are_never_warned() {
    let nodes = json!([
        {"id": "l", "type": "log", "position": {"x": 0, "y": 0}, "data": {
            "message": "hi", "level": "info", "label": "Say hi", "outputVariable": "said",
            "strategyTag": "Flow", "notes": "a note", "description": "what it does",
            "descriptions": "a typo"
        }},
    ]);
    assert_eq!(
        unknown_keys(nodes.as_array().unwrap()),
        ["l (log): data key 'descriptions' is read by nothing. Flow ignores it, so the node keeps its default. It reads: level, message"]
    );
    for key in UNIVERSAL_KEYS {
        let one = json!([{"id": "q", "type": "getQuote", "data": {"symbol": "SBIN", "exchange": "NSE", *key: "x"}}]);
        assert_eq!(
            unknown_keys(one.as_array().unwrap()),
            Vec::<String>::new(),
            "{}",
            key
        );
    }
    assert_eq!(
        UNIVERSAL_KEYS,
        [
            "label",
            "outputVariable",
            "strategyTag",
            "notes",
            "description"
        ]
    );
}

/// Every whole workflow the long form and the skill show imports and is
/// clean on both layers. The web's check warned the long form's own
/// custom iron fly that its `legs` are read by nothing.
#[test]
fn the_documented_workflows_pass_both_layers() {
    let mut seen = 0;
    for (doc, text) in [("flow-import-format.md", LONG_FORM), ("SKILL.md", SKILL_MD)] {
        for (line, wf) in workflows_in(text) {
            let report = check(&wf);
            assert!(
                report.errors.is_empty() && report.warnings.is_empty(),
                "{}:{}: {:?}",
                doc,
                line,
                report.lines()
            );
            seen += 1;
        }
    }
    assert_eq!(seen, 18);
}

// ------------------------------------------------- what the page says here

/// Parity A-28, A-29: the skill says what the desktop does. A wait no
/// longer holds the triggering request (the web's page said it did; the
/// executor answers `accepted` past 10 s and goes on in the background), the
/// caps are the executor's, and no web-only command is left to run.
#[test]
fn the_skill_states_what_the_desktop_does() {
    // A Windows checkout may hold the page with CRLF line endings.
    let skill_md = normalise(SKILL_MD);
    use crate::flow::contract::time::WAIT_UNTIL_MAX_SECONDS;
    use crate::flow::executor::waits::INLINE_WAIT_SECONDS;
    assert!(!skill_md.contains("sleeps inside the triggering request"));
    assert!(skill_md.contains(&format!(
        "**`waitUntil` is capped at {} minutes.** A run whose Delay and Wait Until steps\nadd up to more than {} seconds is answered at once (`accepted`) and finishes in\nthe background",
        WAIT_UNTIL_MAX_SECONDS / 60,
        INLINE_WAIT_SECONDS
    )));
    for web_only in [
        "uv run python",
        "FLOW_HISTORY_CACHE_TTL",
        "Set it to 2-3",
        "| `validate.py` |",
        "clears every subscription on the instance",
        "Sandbox engine",
    ] {
        assert!(!skill_md.contains(web_only), "{}", web_only);
    }
    assert!(skill_md.contains("## Desktop: where this differs from the web skill"));
    // Lead decision 9: `unsubscribe` with `all` releases this workflow's own
    // streams only.
    assert!(skill_md.contains("With `all` it\nreleases every stream this workflow's own subscribe nodes opened, and nothing\nelse"));
    for word in ["paper", "virtual", "Sandbox engine"] {
        assert!(
            !skill_md.to_lowercase().contains(&word.to_lowercase()),
            "{}",
            word
        );
    }
    assert!(skill_md.contains("flow_builder::check_the_workflow_file"));
    // openalgo#2653: the check runs the importer's migration first, and the
    // trap names every node whose edges the validator and the walk branch on.
    assert!(skill_md.contains(
        "It runs what the importer runs (`migrate_legacy_node_data`, then\n`validate_workflow`)"
    ));
    let branching = skill_md
        .split("**Branching nodes need `sourceHandle`.**")
        .nth(1)
        .and_then(|s| s.split("\n\n").next())
        .unwrap();
    assert_eq!(
        backticked(branching)
            .into_iter()
            .filter(|n| VALID_NODE_TYPES.contains(&n.as_str()))
            .collect::<BTreeSet<_>>(),
        validator::BRANCHING_NODE_TYPES
            .iter()
            .map(|t| t.to_string())
            .collect::<BTreeSet<_>>()
    );
    // The frontmatter is the web's, word for word.
    assert!(skill_md.starts_with("---\nname: flow-builder\ndescription: Build, edit or debug an OpenAlgo Flow workflow - the no-code node graph at /flow. Use when asked to create a workflow, wire a webhook or TradingView alert to an order, add a node, port a strategy into Flow, or work out why a workflow imported but did nothing. Produces a workflow JSON that is validated against the real importer before it is handed over.\n---\n"));
}
