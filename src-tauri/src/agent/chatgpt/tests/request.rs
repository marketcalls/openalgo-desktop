//! A plan turn's request against a stand-in for OpenAI's API that records
//! it, compared with what a web plan turn sends (recorded from the web by
//! `scripts/agent/capture_plan_request.py`).

use super::*;
use crate::agent::chatgpt::request;
use crate::agent::contract::model::Pricing;
use crate::agent::run::client::{ModelClient, StreamOpenError};
use crate::agent::testing::fake_model;
use futures_util::StreamExt;
use genai::chat::{
    Binary, ChatMessage, ChatRequest, ContentPart, MessageContent, Tool, ToolCall, ToolResponse,
};

const RESPONSES: &str = "/v1/responses";

/// Everything a plan request may carry.
const FIELDS: &[&str] = &[
    "model",
    "input",
    "instructions",
    "stream",
    "store",
    "tools",
    "tool_choice",
    "reasoning",
];

fn fixture() -> Value {
    let path = concat!(
        env!("CARGO_MANIFEST_DIR"),
        "/tests/fixtures/agent/plan_request.json"
    );
    serde_json::from_str(&std::fs::read_to_string(path).unwrap()).unwrap()
}

const SSE: &str = concat!(
    "data: {\"type\":\"response.created\",\"response\":{\"id\":\"r\",\"status\":\"in_progress\"}}\n\n",
    "data: {\"type\":\"response.output_text.delta\",\"item_id\":\"m\",\"output_index\":0,\"content_index\":0,\"delta\":\"ok\"}\n\n",
    "data: {\"type\":\"response.completed\",\"response\":{\"id\":\"r\",\"status\":\"completed\",\"model\":\"gpt-5.4\",",
    "\"usage\":{\"input_tokens\":10,\"output_tokens\":1,\"total_tokens\":11}}}\n\n"
);

type Model = crate::agent::contract::model::ResolvedModel;

/// A plan model on the stand-in, signed in.
async fn plan_model(t: &TestCtx, name: &str) -> (Issuer, Model) {
    let issuer = Issuer::start(t).await;
    let answer = Answer::text(200, "text/event-stream", SSE);
    issuer.fake.script(RESPONSES, vec![answer]);
    issuer.signed_in(t, 3600);
    let mut m = fake_model(
        &issuer.fake.url("/v1/"),
        genai::adapter::AdapterKind::OpenAIResp,
    );
    m.provider_kind = "litellm".into();
    m.catalog_id = format!("chatgpt/{}", name);
    m.model_name = name.into();
    m.pricing = Pricing::Subscription;
    m.credentials = t.ctx.agent.plan().credentials(&t.ctx);
    (issuer, m)
}

fn quote_tool(f: &Value) -> Tool {
    let t = &f["inputs"]["tool"]["function"];
    Tool::new(t["name"].as_str().unwrap())
        .with_description(t["description"].as_str().unwrap())
        .with_schema(t["parameters"].clone())
}

async fn send(client: &ModelClient, m: &Model, r: ChatRequest, effort: Option<&str>) {
    let resp = client.stream(m, r, effort).await.unwrap();
    let mut s = resp.stream;
    while let Some(e) = s.next().await {
        e.unwrap();
    }
}

/// The plan's token and OpenAlgo's own name, and nothing that says the
/// request is another program's.
fn check_headers(seen: &crate::agent::outbound::fake::Seen, access: &str) {
    let bearer = format!("Bearer {}", access);
    assert_eq!(seen.header("authorization"), Some(bearer.as_str()));
    assert_eq!(seen.header("content-type"), Some("application/json"));
    assert_eq!(seen.header("user-agent"), Some("OpenAlgo"));
    for absent in ["originator", "chatgpt-account-id", "session_id"] {
        assert_eq!(seen.header(absent), None, "{absent}");
    }
}

fn keys(body: &Value) -> Vec<&str> {
    let fields = body.as_object().unwrap();
    fields.keys().map(String::as_str).collect()
}

/// The body with a call's arguments made comparable: as JSON, since genai
/// keeps them parsed.
fn normalised(mut body: Value) -> Value {
    for item in body["input"].as_array_mut().into_iter().flatten() {
        if item["type"] == "function_call" {
            let args: Value = serde_json::from_str(item["arguments"].as_str().unwrap()).unwrap();
            item["arguments"] = args;
        }
    }
    body
}

#[tokio::test]
async fn a_first_plan_turn_is_sent_as_the_web_sends_it() {
    let t = ctx();
    let f = fixture();
    let (issuer, m) = plan_model(&t, "gpt-5.4").await;
    let client = ModelClient::new().unwrap();
    let r = ChatRequest::new(vec![ChatMessage::user(
        f["inputs"]["user"].as_str().unwrap(),
    )])
    .with_system(f["inputs"]["system"].as_str().unwrap())
    .with_tools(vec![quote_tool(&f)]);
    send(&client, &m, r, Some("medium")).await;
    let seen = &issuer.fake.seen_at(RESPONSES)[0];
    assert_eq!(seen.method, "POST");
    check_headers(seen, "access-saved");
    let body = seen.json();
    assert_eq!(body, f["first"]["body"]);
    assert!(keys(&body).iter().all(|k| FIELDS.contains(k)), "{body}");
}

#[tokio::test]
async fn a_turn_after_a_tool_call_is_sent_as_the_web_sends_it() {
    let t = ctx();
    let f = fixture();
    let (issuer, m) = plan_model(&t, "gpt-5.4").await;
    let client = ModelClient::new().unwrap();
    let inputs = &f["inputs"];
    let call = ToolCall {
        call_id: inputs["call_id"].as_str().unwrap().into(),
        fn_name: "get_quote".into(),
        fn_arguments: serde_json::from_str(inputs["call_arguments"].as_str().unwrap()).unwrap(),
        thought_signatures: None,
    };
    let messages = vec![
        ChatMessage::user(inputs["user"].as_str().unwrap()),
        ChatMessage::assistant(MessageContent::from_tool_calls(vec![call])),
        ChatMessage::tool(MessageContent::from_tool_responses(vec![
            ToolResponse::new(
                inputs["call_id"].as_str().unwrap(),
                inputs["tool_result"].as_str().unwrap(),
            ),
        ])),
    ];
    let r = ChatRequest::new(messages)
        .with_system(inputs["system"].as_str().unwrap())
        .with_tools(vec![quote_tool(&f)]);
    send(&client, &m, r, Some("medium")).await;
    let seen = &issuer.fake.seen_at(RESPONSES)[0];
    check_headers(seen, "access-saved");
    assert_eq!(
        normalised(seen.json()),
        normalised(f["after_tool"]["body"].clone())
    );
}

#[tokio::test]
async fn nothing_a_plan_does_not_take_is_sent_even_from_a_model_test() {
    let t = ctx();
    let (issuer, m) = plan_model(&t, "gpt-5.1-codex-max").await;
    let client = ModelClient::new().unwrap();
    let resp = client
        .stream_with(&m, ChatRequest::from_user("ok"), None, |o| {
            o.with_max_tokens(1).with_temperature(0.2)
        })
        .await
        .unwrap();
    let mut s = resp.stream;
    while s.next().await.is_some() {}
    let body = issuer.fake.seen_at(RESPONSES)[0].json();
    let mut sent = keys(&body);
    sent.sort_unstable();
    assert_eq!(
        sent,
        ["input", "model", "store", "stream"],
        "no effort, no reasoning; no system prompt, no instructions"
    );
    assert_eq!(
        body["model"],
        json!("gpt-5.1-codex-max"),
        "the name is never cut at an effort word"
    );
    assert_eq!(
        (&body["store"], &body["stream"]),
        (&json!(false), &json!(true))
    );
}

/// A long turn makes many requests; each asks for the token again.
#[tokio::test]
async fn a_turn_that_outlives_its_token_goes_on_with_a_renewed_one() {
    let t = ctx();
    let (issuer, m) = plan_model(&t, "gpt-5.4").await;
    issuer.answer_token(200, issuer.tokens(&t, "new"));
    let client = ModelClient::new().unwrap();
    send(&client, &m, ChatRequest::from_user("one"), None).await;
    t.clock.advance(chrono::Duration::minutes(59));
    send(&client, &m, ChatRequest::from_user("two"), None).await;
    let seen = issuer.fake.seen_at(RESPONSES);
    check_headers(&seen[0], "access-saved");
    check_headers(&seen[1], "access-new");
    // Signed out: the next request is refused before anything is sent.
    issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    let refused = client
        .stream(&m, ChatRequest::from_user("three"), None)
        .await;
    let Err(StreamOpenError::Credentials(e)) = refused else {
        panic!("a request without a sign-in was sent");
    };
    assert_eq!(e.message(), crate::agent::chatgpt::words::SIGN_IN.message);
    assert_eq!(issuer.fake.seen_at(RESPONSES).len(), 2);
}

/// A plan takes no system-role item: one after the conversation began goes
/// as a developer message (the web's `enforce`).
#[tokio::test]
async fn a_later_system_message_goes_as_the_developers() {
    let t = ctx();
    let (issuer, m) = plan_model(&t, "gpt-5.4").await;
    let messages = vec![
        ChatMessage::system("first"),
        ChatMessage::user("hello"),
        ChatMessage::system("later"),
    ];
    let client = ModelClient::new().unwrap();
    send(&client, &m, ChatRequest::new(messages), None).await;
    let body = issuer.fake.seen_at(RESPONSES)[0].json();
    assert_eq!(body["instructions"], json!("first"));
    let input = body["input"].as_array().unwrap();
    let roles: Vec<&str> = input.iter().map(|i| i["role"].as_str().unwrap()).collect();
    assert_eq!(roles, ["user", "developer"]);
}

/// The form LiteLLM's bridge gives a PDF; it was left out of the message
/// before, and the model answered without having seen it.
#[tokio::test]
async fn a_pdf_goes_to_the_plan_with_its_name() {
    let t = ctx();
    let (issuer, m) = plan_model(&t, "gpt-5.4").await;
    let pdf = Binary::from_base64("application/pdf", "JVBERi0=", Some("q3.pdf".into()));
    let message = ChatMessage::user(MessageContent::from_parts(vec![
        ContentPart::Text("Summarise it".into()),
        ContentPart::Binary(pdf),
    ]));
    let client = ModelClient::new().unwrap();
    send(&client, &m, ChatRequest::new(vec![message]), None).await;
    let body = issuer.fake.seen_at(RESPONSES)[0].json();
    assert_eq!(
        body["input"][0]["content"][1],
        json!({
            "type": "input_file",
            "file_data": "data:application/pdf;base64,JVBERi0=",
            "filename": "q3.pdf",
        })
    );
}

#[test]
fn a_model_that_is_not_the_plans_is_left_alone() {
    let m = fake_model(
        "http://127.0.0.1:1/v1/",
        genai::adapter::AdapterKind::OpenAIResp,
    );
    let options = genai::chat::ChatOptions::default().with_max_tokens(1);
    let (_, o) = request::shape(&m, ChatRequest::from_user("x"), options);
    assert_eq!(o.max_tokens, Some(1));
    assert!(o.extra_body.is_none());
}

#[test]
fn a_plan_models_requests_go_to_openais_public_api() {
    let catalog = crate::agent::catalog::load::bundled();
    let target = crate::agent::providers::target::target_for(
        &catalog,
        "litellm",
        "chatgpt/gpt-5.4",
        Some("https://elsewhere.example/v1"),
    )
    .unwrap();
    assert_eq!(target.endpoint, "https://api.openai.com/v1/");
    assert_eq!(target.model, "gpt-5.4");
}

/// Web `test_each_documented_plan_error_has_its_sentence`.
#[test]
fn each_of_openais_plan_errors_has_its_sentence() {
    use crate::agent::chatgpt::words::plan_error;
    for (code, words) in [
        ("subscription_sharing_usage_limit_exceeded", "usage limit"),
        ("subscription_sharing_usage_unavailable", "could not check"),
        (
            "subscription_sharing_user_not_eligible",
            "plan cannot be used",
        ),
        (
            "subscription_sharing_unsupported_capability",
            "cannot run this request",
        ),
        (
            "subscription_sharing_route_not_supported",
            "cannot run this request",
        ),
        ("subscription_sharing_invalid_user", "no longer valid"),
        ("subscription_sharing_user_unavailable", "right now"),
        ("chatpass_v2_scope_not_authorized", "allow plan usage"),
        (
            "chatpass_v2_invalid_authorization_context",
            "no longer valid",
        ),
    ] {
        let body = json!({"error": {"message": "No.", "code": code}}).to_string();
        let sentence = plan_error(&body).unwrap();
        assert!(sentence.contains(words), "{code}: {sentence}");
        assert!(!sentence.contains(code));
    }
    assert_eq!(plan_error("insufficient_quota"), None);
}

/// The prefix of the resolved row decides, never the name (D-026).
#[test]
fn a_plan_turn_is_billed_by_its_rows_prefix_alone() {
    use crate::agent::contract::model::Prices;
    use crate::agent::run::usage::{Totals, UsageMeter};
    let address = "http://127.0.0.1:1/";
    let mut plan = fake_model(address, genai::adapter::AdapterKind::OpenAIResp);
    plan.catalog_id = "chatgpt/gpt-5.3-instant".into();
    plan.model_name = "gpt-5.3-instant".into();
    plan.pricing = Pricing::Subscription;
    let mut api = plan.clone();
    api.catalog_id = "openai/gpt-5.4".into();
    api.pricing = Pricing::Metered(Some(Prices {
        input: Some(1e-6),
        output: Some(2e-6),
        cache_read: None,
    }));
    let totals = Totals {
        input: 1000,
        output: 10,
        total: 1010,
        cached: 0,
        reasoning: 0,
    };
    let frame = |m: &Model| {
        let frame = UsageMeter::new(m).record(totals, m).unwrap();
        serde_json::to_value(frame).unwrap()
    };
    let (ours, theirs) = (frame(&plan), frame(&api));
    assert_eq!(ours["billing"], json!("subscription"));
    assert_eq!(ours["cost_usd"], Value::Null);
    assert_eq!(ours["model"], json!("chatgpt/gpt-5.3-instant"));
    assert_eq!(theirs["billing"], json!("metered"));
    assert!(theirs["cost_usd"].as_f64().unwrap() > 0.0);
}
