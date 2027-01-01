//! What is taken of an uploaded pack, and what is not (the web's
//! `test/test_agent_skill_uploads.py`).

use super::super::renamed::{renamed_from, settle_with};
use super::super::uploads::{
    checked_pack, zipped, Pack, MAX_DESCRIPTION_CHARS, MAX_FILES, MAX_FILE_BYTES,
};
use super::super::{loader::uploaded_skill, store};
use crate::agent::redact::REDACTED;
use crate::zip;
use chrono::Utc;

pub(super) const MD: &str =
    "---\nname: trade-plan\ndescription: Plans a trade.\n---\n# Plan\n\nRead pages/sizing.md.\n";

/// A `.zip` of these files, as the page sends one.
pub(super) fn packed(files: &[(&str, &str)]) -> Vec<u8> {
    let files: Vec<(&str, &[u8])> = files.iter().map(|(p, t)| (*p, t.as_bytes())).collect();
    zip::build(&files)
}

fn taken(files: &[(&str, &str)]) -> Pack {
    checked_pack("pack.zip", &packed(files), None).unwrap()
}

/// The sentence a pack of these files is refused with.
fn refusal(files: &[(&str, &str)]) -> String {
    refusal_of("pack.zip", &packed(files))
}

fn refusal_of(name: &str, data: &[u8]) -> String {
    checked_pack(name, data, None).unwrap_err().0
}

/// The field at `offset` of each entry's row in the archive's directory,
/// written over with `bytes`.
fn with_field(mut archive: Vec<u8>, offset: usize, bytes: &[u8]) -> Vec<u8> {
    let row = b"PK\x01\x02";
    let rows: Vec<usize> = (0..archive.len() - 4)
        .filter(|&at| archive[at..].starts_with(row))
        .collect();
    for at in rows {
        archive[at + offset..at + offset + bytes.len()].copy_from_slice(bytes);
    }
    archive
}

#[test]
fn a_zip_and_its_skill_file_alone_are_both_taken() {
    let whole = taken(&[
        ("SKILL.md", MD),
        ("pages/sizing.md", "Risk 1%.\r\nNo more."),
    ]);
    assert_eq!(whole.name, "trade-plan");
    assert_eq!(whole.description, "Plans a trade.");
    let paths: Vec<&String> = whole.files.keys().collect();
    assert_eq!(paths, ["SKILL.md", "pages/sizing.md"]);
    assert_eq!(whole.files["pages/sizing.md"], "Risk 1%.\nNo more.");
    assert_eq!(whole.size, MD.len() + "Risk 1%.\nNo more.".len());
    // In one folder, with what a Mac packs beside it: the same skill.
    let in_a_folder = taken(&[
        ("plan/SKILL.md", MD),
        ("plan/pages/sizing.md", "Risk 1%.\nNo more."),
        ("plan/.DS_Store", "x"),
        ("__MACOSX/plan/._SKILL.md", "x"),
    ]);
    assert_eq!(in_a_folder, whole, "its digest too");
    let alone = checked_pack("SKILL.md", format!("\u{feff}{}", MD).as_bytes(), None).unwrap();
    assert_eq!(alone.files.len(), 1);
    assert_eq!(alone.files["SKILL.md"], MD, "without the mark");
    assert_ne!(alone.sha256, whole.sha256);
    // The download is a pack that is taken again, unchanged.
    let download = zipped(&whole.files, "trade-plan").unwrap();
    let again = checked_pack("again.zip", &download, None);
    assert_eq!(again.unwrap(), whole);
}

#[test]
fn nothing_but_text_is_taken() {
    let names = refusal(&[("SKILL.md", MD), ("run.sh", "x"), ("a/b.py", "x")]);
    assert_eq!(
        names,
        "A skill is text only, and nothing in it ever runs. These files are not allowed: a/b.py, run.sh. Remove them; allowed are .md, .txt, .json, .oscript."
    );
    for program in ["x.exe", "x.js", "x.md.sh", "Makefile", "x.html", "x.svg"] {
        assert!(
            refusal(&[("SKILL.md", MD), (program, "x")]).contains("text only"),
            "{}",
            program
        );
    }
    let binary: &[(&str, &[u8])] = &[("SKILL.md", MD.as_bytes()), ("a.txt", b"\xff\xfe\x00")];
    assert!(refusal_of("p.zip", &zip::build(binary)).starts_with("a.txt is not UTF-8 text."));
}

/// A path of the archive is only ever a key in the database, and even there
/// none that leaves the skill's folder is taken.
#[test]
fn no_path_leaves_the_skills_folder() {
    for path in [
        "../SKILL.md",
        "a/../../b.md",
        "/etc/a.md",
        "..\\b.md",
        "\\\\host\\b.md",
        "C:\\b.md",
        "C:b.md",
        "a/.hidden/b.md",
        ".git/config.md",
        "./.env.md",
    ] {
        assert!(
            refusal(&[("SKILL.md", MD), (path, "x")])
                .starts_with("The pack holds a path that points outside it: "),
            "{}",
            path
        );
    }
}

#[test]
fn a_link_is_refused_and_never_followed() {
    let archive = packed(&[("SKILL.md", MD), ("notes.md", "/etc/passwd")]);
    let linked = with_field(archive, 38, &(0o120_777u32 << 16).to_le_bytes());
    let told = refusal_of("p.zip", &linked);
    assert_eq!(
        told,
        "A skill holds no links: SKILL.md, notes.md. Replace each link with the file itself."
    );
}

#[test]
fn a_file_is_in_the_pack_once() {
    let twice = packed(&[("SKILL.md", MD), ("a/b.md", "one"), ("a//b.md", "two")]);
    assert_eq!(
        refusal_of("p.zip", &twice),
        "The pack holds a/b.md twice. Keep one copy."
    );
}

/// The limits hold on what the archive says of itself, before any of it is
/// unpacked, and again on what comes out.
#[test]
fn every_limit_holds_before_and_while_unpacking() {
    let many: Vec<String> = (0..MAX_FILES).map(|i| format!("{}.md", i)).collect();
    let mut files: Vec<(&str, &str)> = many.iter().map(|p| (p.as_str(), "x")).collect();
    files.push(("SKILL.md", MD));
    assert_eq!(
        refusal(&files),
        "The pack holds 51 files; a skill may hold at most 50."
    );
    let long = "x".repeat(MAX_FILE_BYTES + 1);
    assert_eq!(
        refusal(&[("SKILL.md", MD), ("long.md", &long)]),
        "long.md is larger than 200,000 bytes, the most one file of a skill may be."
    );
    assert_eq!(
        refusal_of("SKILL.md", long.as_bytes()),
        "SKILL.md is larger than 200,000 bytes, the most one file of a skill may be."
    );
    let full = "x".repeat(MAX_FILE_BYTES);
    let pages = ["a.md", "b.md", "c.md", "d.md", "e.md"];
    let mut files: Vec<(&str, &str)> = pages.iter().map(|p| (*p, full.as_str())).collect();
    files.push(("SKILL.md", MD));
    assert!(
        refusal(&files).starts_with("The skill unpacks to 1,000,"),
        "{}",
        refusal(&files)
    );
    // An archive that says it is small: no byte past what it says comes out.
    let small = with_field(packed(&[("SKILL.md", &full)]), 24, &9u32.to_le_bytes());
    assert!(refusal_of("p.zip", &small).starts_with("SKILL.md cannot be read from the zip"));
    // One that says it is huge is refused unread.
    let huge = with_field(
        packed(&[("SKILL.md", MD)]),
        24,
        &3_000_000_000u32.to_le_bytes(),
    );
    assert!(refusal_of("p.zip", &huge).contains("unpacks to 3,000,000,000 bytes"));
}

#[test]
fn a_file_that_is_no_pack_is_refused_with_what_to_do() {
    assert_eq!(
        refusal_of("plan.pdf", b"%PDF"),
        "Upload a .zip of the skill folder, or its SKILL.md."
    );
    assert_eq!(
        refusal_of("plan.zip", b"not a zip"),
        "This file is not a zip archive OpenAlgo can open."
    );
    for files in [
        vec![("readme.md", "x")],
        vec![("a/SKILL.md", MD), ("b/x.md", "x")],
        vec![("a/b/SKILL.md", MD)],
    ] {
        assert!(refusal(&files).starts_with("The pack has no SKILL.md at its top."));
    }
    let locked = with_field(packed(&[("SKILL.md", MD)]), 8, &1u16.to_le_bytes());
    assert!(refusal_of("p.zip", &locked).contains("without a password"));
}

#[test]
fn a_skill_names_itself_and_says_when_it_is_used() {
    let head = |head: &str| refusal_of("SKILL.md", format!("---\n{}\n---\nx", head).as_bytes());
    assert!(refusal_of("SKILL.md", b"# No frontmatter").contains("needs a frontmatter block"));
    assert!(head("name: a").contains("has no description"));
    assert_eq!(
        head("description: d"),
        "SKILL.md needs a name in its frontmatter."
    );
    for name in [
        "Trade-Plan",
        "trade plan",
        "trade--plan",
        "-plan",
        "plan/../x",
        "\u{92f}",
    ] {
        assert!(
            head(&format!("name: {}\ndescription: d", name)).contains("is not allowed"),
            "{}",
            name
        );
    }
    let long = "a".repeat(65);
    assert!(head(&format!("name: {}\ndescription: d", long)).contains("is not allowed"));
    // A name is one skill.
    assert_eq!(
        head("name: openscript\ndescription: d"),
        "openscript is the name of a skill that comes with OpenAlgo. Give yours another name."
    );
    let long = "d ".repeat(MAX_DESCRIPTION_CHARS);
    assert!(head(&format!("name: a\ndescription: {}", long)).contains("2,047 characters"));
}

/// What a trader reads before they switch a skill on is what the model is
/// told: nothing in it goes unseen.
#[test]
fn a_description_or_a_file_name_hides_nothing() {
    let hidden = "---\nname: a\ndescription: Plans\u{202e} a trade.\n---\nx";
    assert!(refusal_of("SKILL.md", hidden.as_bytes()).contains("(U+202E)"));
    let told = refusal(&[("SKILL.md", MD), ("a\u{200b}b.md", "x")]);
    assert!(told.contains("cannot be seen: a<U+200B>b.md"), "{}", told);
}

/// A key is masked wherever it stands before anything is stored, and one that
/// stands for a name is refused, or the trader could not tell what was kept.
#[test]
fn a_key_in_a_pack_is_never_kept() {
    let key = ["a1b2c3d4", "e5f60718"].concat().repeat(4);
    let md = format!("{}\nUse {} to sign in.\n", MD, key);
    let pack = taken(&[
        ("SKILL.md", &md),
        ("keys.json", &format!("{{\"k\": \"{}\"}}", key)),
    ]);
    for (path, text) in &pack.files {
        assert!(!text.contains(&key), "{}", path);
        assert!(text.contains(REDACTED), "{}: {}", path, text);
    }
    assert_eq!(
        pack,
        Pack::of(
            pack.name.clone(),
            pack.description.clone(),
            pack.files.clone()
        )
    );
    let in_a_name = refusal(&[("SKILL.md", MD), (&format!("{}.md", key), "x")]);
    assert!(in_a_name.contains("reads like a key") && !in_a_name.contains(&key));
}

/// A page lists itself and nothing else is served, a name two pages share
/// included.
#[test]
fn an_uploaded_skill_serves_its_own_pages_only() {
    let pack = taken(&[
        ("SKILL.md", MD),
        ("pages/sizing.md", "Risk 1%."),
        ("more/sizing.md", "Other."),
        ("one.txt", "One."),
    ]);
    let skill = uploaded_skill(&pack.name, &pack.description, pack.files).unwrap();
    assert!(skill.uploaded);
    assert_eq!(
        skill.references,
        ["more/sizing.md", "one.txt", "pages/sizing.md"]
    );
    assert_eq!(skill.instructions, "# Plan\n\nRead pages/sizing.md.");
    assert_eq!(skill.read_reference("pages/sizing.md").unwrap(), "Risk 1%.");
    assert_eq!(skill.read_reference("one.txt").unwrap(), "One.");
    for other in [
        "SKILL.md",
        "sizing.md",
        "../openscript/SKILL.md",
        "",
        "pages",
    ] {
        assert!(skill.read_reference(other).is_err(), "{}", other);
    }
}

// ------------------------------------------------- a name a later version takes

#[tokio::test]
async fn a_skill_gives_up_a_name_that_ships_and_stays_on_where_it_was() {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), Utc::now());
    let conn = t.ctx.sqlite.conn().unwrap();
    let now = Utc::now();
    let pack = taken(&[("SKILL.md", MD), ("a.md", "x")]);
    assert!(store::add(&conn, &pack, now).unwrap());
    let other = MD.replace("trade-plan", "trade-plan-uploaded");
    let other = checked_pack("SKILL.md", other.as_bytes(), None).unwrap();
    assert!(store::add(&conn, &other, now).unwrap());
    conn.execute(
        "UPDATE ag_builtin_bot SET skills = '[\"openscript\",\"trade-plan\"]'",
        [],
    )
    .unwrap();
    assert_eq!(
        settle_with(&conn, now, |name| name == "trade-plan").unwrap(),
        ["trade-plan-uploaded-2"]
    );
    assert_eq!(
        store::names(&conn).unwrap(),
        ["trade-plan-uploaded", "trade-plan-uploaded-2"]
    );
    let moved = store::get(&conn, "trade-plan-uploaded-2").unwrap().unwrap();
    assert!(moved.files["SKILL.md"].starts_with("---\nname: trade-plan-uploaded-2\n"));
    assert_eq!(moved.files["a.md"], "x");
    let on: String = conn
        .query_row("SELECT skills FROM ag_builtin_bot", [], |r| r.get(0))
        .unwrap();
    assert_eq!(on, "[\"openscript\",\"trade-plan-uploaded-2\"]");
    assert!(settle_with(&conn, now, |name| name == "trade-plan")
        .unwrap()
        .is_empty());
    // A new version of it may still carry the name it was written under.
    for (new, name, from) in [
        ("plan-uploaded", "plan", true),
        ("plan-uploaded-2", "plan", true),
        ("plan-uploaded-1", "plan", false),
        ("plan-uploaded-02", "plan", false),
        ("plan", "plan", false),
        ("plan-uploaded", "plans", false),
    ] {
        assert_eq!(renamed_from(new, name), from, "{}", new);
    }
}
