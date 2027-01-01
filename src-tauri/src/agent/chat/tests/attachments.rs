//! Files attached to a turn, through the route the page uses (the web's
//! `test/test_agent_pdf_attachments.py` and `test_agent_documents.py`): who
//! is asked to read a PDF, what the provider is sent, and that a PDF travels
//! on its own turn only.

use super::live::{idle, order};
use super::*;
use base64::{engine::general_purpose::STANDARD, Engine};

const CHAT: &str = "/agent/api/chat/stream";
const PDF: &[u8] = b"%PDF-1.7\n1 0 obj\n<< /Type /Catalog >>\nendobj\n%%EOF\n";

/// A trader whose model reads PDFs and no images.
async fn reader(script: Vec<Reply>) -> Harness {
    let h = harness(script).await;
    let mut model = fake_model(&h.fake.endpoint(), genai::adapter::AdapterKind::OpenAI);
    model.capabilities.pdf = true;
    h.ctx().agent.set_resolver(Arc::new(FakeResolver(model)));
    h
}

fn with_file(message: &str, name: &str, bytes: &[u8]) -> Value {
    json!({
        "message": message,
        "trading_enabled": true,
        "attachments": [{"name": name, "data": STANDARD.encode(bytes)}],
    })
}

/// The names of the PDFs in request `n`, and the whole request.
fn pdfs_in(h: &Harness, n: usize) -> (Vec<String>, String) {
    let sent = h.fake.sent();
    let messages = sent[n]["messages"].as_array().unwrap();
    let parts = messages.iter().filter_map(|m| m["content"].as_array());
    let files = parts.flatten().filter(|p| p["type"] == "file");
    let names = files.map(|p| p["file"]["filename"].as_str().unwrap().to_string());
    (names.collect(), sent[n].to_string())
}

#[tokio::test]
async fn a_pdf_needs_a_model_that_reads_it_and_no_vision() {
    let h = harness(vec![]).await;
    let ask = with_file("What were Q3 margins?", "q3.pdf", PDF);
    let (s, v) = h.json("POST", CHAT, Some(ask.clone())).await;
    assert_eq!(s, StatusCode::BAD_REQUEST, "{}", v);
    assert_eq!(v["kind"], "input");
    assert_eq!(
        v["message"],
        "Fake GPT cannot read PDF files. Remove the PDF, or choose a model that reads them."
    );
    assert!(h.fake.sent().is_empty(), "nothing went to the provider");

    let h = reader(vec![Reply::Text(vec!["12%."])]).await;
    let (s, _, raw) = h.chat(CHAT, ask).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    let sent = &h.fake.sent()[0]["messages"];
    let question = sent.as_array().unwrap().last().unwrap();
    let data = format!("data:application/pdf;base64,{}", STANDARD.encode(PDF));
    assert_eq!(
        question["content"][1],
        json!({"type": "file", "file": {"filename": "q3.pdf", "file_data": data}})
    );
}

/// The web's `test_the_provider_is_sent_only_the_pdf_attached_now`.
#[tokio::test]
async fn a_pdf_is_sent_on_its_own_turn_only() {
    let h = reader(vec![
        Reply::Text(vec!["A net loss."]),
        Reply::Text(vec!["A profit."]),
    ])
    .await;
    let (_, f, _) = h.chat(CHAT, with_file("Read it", "report.pdf", PDF)).await;
    let conv = f[0]["conversation_id"].clone();
    idle(&h).await;
    let mut next = with_file("And this one?", "q3.pdf", PDF);
    next["conversation_id"] = conv;
    let (s, _, raw) = h.chat(CHAT, next).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    assert_eq!(pdfs_in(&h, 0).0, ["report.pdf"]);
    let (names, sent) = pdfs_in(&h, 1);
    assert_eq!(names, ["q3.pdf"]);
    assert!(
        sent.contains("[report.pdf was attached to this earlier message and is not attached now."),
        "{}",
        sent
    );
}

/// A turn that waited for an approval goes on with its own PDF.
#[tokio::test]
async fn an_approved_turn_still_has_its_pdf() {
    let h = reader(vec![
        order(),
        Reply::Text(vec!["Placed."]),
        Reply::Text(vec!["Yes."]),
    ])
    .await;
    h.ctx().agent.set_toolkits(TEST_TOOLKITS);
    let (_, f, raw) = h
        .chat(CHAT, with_file("Buy as it says", "plan.pdf", PDF))
        .await;
    let confirm = f.last().unwrap();
    assert_eq!(confirm["type"], "confirm", "{}", raw);
    let conv = f[0]["conversation_id"].clone();
    let approve =
        json!({"run_id": confirm["run_id"], "conversation_id": conv, "decisions": {"c9": true}});
    let (s, _, raw) = h.chat("/agent/api/chat/confirm", approve).await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    idle(&h).await;
    assert_eq!(pdfs_in(&h, 1).0, ["plan.pdf"]);
    let later = json!({"message": "Is it done?", "conversation_id": conv});
    h.chat(CHAT, later).await;
    assert!(pdfs_in(&h, 2).0.is_empty());
}

/// The file's text is the trader's file, not the trader's words: it is
/// wrapped as an attachment, and only its name and size are kept.
#[tokio::test]
async fn a_word_file_reaches_any_model_as_an_attachment() {
    use crate::agent::documents::tests::{docx, para};
    let h = harness(vec![Reply::Text(vec!["1,240.50"])]).await;
    let file = docx(&para("Net 1,240.50"));
    let (s, f, raw) = h
        .chat(CHAT, with_file("The net?", "note.docx", &file))
        .await;
    assert_eq!(s, StatusCode::OK, "{}", raw);
    let sent = h.fake.sent()[0]["messages"].to_string();
    assert!(
        sent.contains("<attachment name=\\\"note.docx\\\""),
        "{}",
        sent
    );
    assert!(sent.contains("Net 1,240.50"), "{}", sent);
    idle(&h).await;
    let path = format!("/agent/api/conversations/{}", f[0]["conversation_id"]);
    let (_, kept) = h.json("GET", &path, None).await;
    let kept = kept["messages"][0].to_string();
    assert!(
        kept.contains("note.docx") && !kept.contains("1,240.50"),
        "{}",
        kept
    );
}

#[tokio::test]
async fn a_file_that_cannot_be_read_refuses_the_turn() {
    let h = harness(vec![]).await;
    let (s, v) = h
        .json(
            "POST",
            CHAT,
            Some(with_file("See", "a.docx", b"PK\x03\x04broken")),
        )
        .await;
    assert_eq!((s, &v["kind"]), (StatusCode::BAD_REQUEST, &json!("input")));
    let told = v["message"].as_str().unwrap();
    assert!(told.starts_with("a.docx "), "{}", told);
    assert!(h.fake.sent().is_empty());
}
