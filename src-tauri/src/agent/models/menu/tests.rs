//! The model menu (the web's `test_agent_model_catalog.py`), over the
//! bundled catalogue.

use super::*;
use crate::agent::contract::model::{ModelError, ProviderAuth, ProviderCredentials};
use crate::agent::plan::PlanSignIn;
use crate::security::Unlocked;
use crate::state::testing::TestCtx;

fn ctx() -> TestCtx {
    let t = crate::state::testing::build(crate::brokers::BrokerRegistry::new(), chrono::Utc::now());
    t.ctx.security.install(&Unlocked::random().unwrap());
    t
}

fn save_key(t: &TestCtx, name: &str) {
    let conn = t.ctx.sqlite.conn().unwrap();
    secrets::set(&conn, &t.ctx.security, name, "sk-test-key-123456").unwrap();
}

fn add_row(t: &TestCtx, kind: &str, name: &str, at: Option<&str>) -> i64 {
    let new = NewModel {
        provider_kind: kind.into(),
        model_name: name.into(),
        display_name: name.into(),
        base_url: at.map(str::to_string),
        ..Default::default()
    };
    let conn = t.ctx.sqlite.conn().unwrap();
    store::create(&conn, &new, t.ctx.now()).unwrap().id
}

fn own_key(t: &TestCtx, id: i64) {
    save_key(t, &secrets::model_secret_name(id));
}

fn switch_off(t: &TestCtx, id: i64) {
    let off = store::ModelChanges {
        enabled: Some(false),
        ..Default::default()
    };
    let conn = t.ctx.sqlite.conn().unwrap();
    store::update(&conn, id, &off, t.ctx.now()).unwrap();
}

fn ais(t: &TestCtx) -> Vec<Ai> {
    connected(&t.ctx, &t.ctx.sqlite.conn().unwrap(), None).unwrap()
}

fn ai(t: &TestCtx, key: &str) -> Ai {
    let all = ais(t);
    let found = all.iter().find(|a| a.key == key).cloned();
    found.unwrap_or_else(|| panic!("{} is not among {:?}", key, keys(&all)))
}

fn keys(ais: &[Ai]) -> Vec<&str> {
    ais.iter().map(|a| a.key.as_str()).collect()
}

fn rows_of(ai: &Ai) -> Vec<(&str, i64)> {
    ai.models
        .iter()
        .filter_map(|m| Some((m.name.as_str(), m.row?)))
        .collect()
}

fn row_of(ai: &Ai, name: &str) -> Option<Option<i64>> {
    ai.models.iter().find(|m| m.name == name).map(|m| m.row)
}

async fn pick_of(t: &TestCtx, ai: &str, model: &str) -> Result<i64, String> {
    let body = json!({"ai": ai, "model": model});
    match pick(&t.ctx, body.as_object().unwrap()).await {
        Ok(answer) => Ok(answer["data"]["id"].as_i64().unwrap()),
        Err(refused) => Err(refused.message().to_string()),
    }
}

fn count(t: &TestCtx) -> usize {
    let conn = t.ctx.sqlite.conn().unwrap();
    store::list(&conn, false).unwrap().len()
}

#[tokio::test]
async fn a_saved_key_brings_every_model_of_its_provider_that_can_use_tools() {
    let t = ctx();
    assert!(ais(&t).is_empty(), "no key and no model, no AI");
    save_key(&t, "provider:openai");
    let openai = ai(&t, "api:openai");
    assert_eq!(keys(&ais(&t)), ["api:openai"]);
    assert!(openai.adds && openai.models.len() > 50);
    assert_eq!(row_of(&openai, "gpt-4o"), Some(None));
    assert_eq!(row_of(&openai, "o3-deep-research"), None, "it has no tools");
    let names: HashSet<&str> = openai.models.iter().map(|m| m.name.as_str()).collect();
    assert_eq!(names.len(), openai.models.len(), "each once");
}

#[tokio::test]
async fn a_model_with_a_key_of_its_own_brings_no_other() {
    let t = ctx();
    let id = add_row(&t, "anthropic", "claude-sonnet-5", None);
    own_key(&t, id);
    let anthropic = ai(&t, "api:anthropic");
    assert_eq!(rows_of(&anthropic), [("claude-sonnet-5", id)]);
    assert!(!anthropic.adds && anthropic.models.len() == 1);
}

/// The key that several providers may share is offered other models only
/// while it can be one provider's alone.
#[tokio::test]
async fn a_key_of_two_providers_adds_for_neither() {
    let t = ctx();
    save_key(&t, "provider:litellm");
    assert!(ais(&t).is_empty(), "nothing says whose key it is");
    let groq = add_row(&t, "litellm", "groq/openai/gpt-oss-20b", None);
    let gemini = add_row(&t, "litellm", "gemini/gemini-flash-latest", None);
    own_key(&t, gemini);
    let listed = ai(&t, "litellm:groq");
    assert_eq!(listed.title, "Groq");
    assert!(listed.adds);
    assert_eq!(rows_of(&listed), [("groq/openai/gpt-oss-20b", groq)]);
    assert_eq!(row_of(&listed, "groq/openai/gpt-oss-120b"), Some(None));
    assert!(!ai(&t, "litellm:gemini").adds, "that key is one model's");

    add_row(&t, "litellm", "xai/grok-4.20", None);
    for key in ["litellm:groq", "litellm:gemini", "litellm:xai"] {
        let listed = ai(&t, key);
        assert!(!listed.adds && listed.models.len() == 1, "{}", key);
    }
    assert_eq!(
        pick_of(&t, "litellm:groq", "groq/openai/gpt-oss-120b").await,
        Err("Groq does not list that model. Pick one from the menu.".into())
    );
    assert_eq!(count(&t), 3);
}

/// A key a model sends to an address of its own is that server's, not the
/// vendor's. The web asks this of OpenAI and Anthropic only.
#[tokio::test]
async fn a_key_used_at_an_address_of_its_own_brings_no_vendor_models() {
    for (kind, name, key) in [
        ("openai", "gpt-4o", "api:openai"),
        ("anthropic", "claude-sonnet-5", "api:anthropic"),
        ("litellm", "groq/openai/gpt-oss-20b", "litellm:groq"),
    ] {
        let t = ctx();
        save_key(&t, &provider_secret_name(kind));
        let id = add_row(&t, kind, name, Some("https://gateway.example/v1"));
        let listed = ai(&t, key);
        assert_eq!(rows_of(&listed), [(name, id)]);
        assert!(!listed.adds && listed.models.len() == 1, "{}", kind);
        assert_eq!(pick_of(&t, key, name).await, Ok(id));
        assert_eq!(count(&t), 1);
    }
    let t = ctx();
    save_key(&t, "provider:openai");
    let id = add_row(&t, "openai", "gpt-4o", Some("https://gateway.example/v1"));
    own_key(&t, id);
    let openai = ai(&t, "api:openai");
    assert!(openai.adds, "the shared key is still the vendor's");
    assert_eq!(row_of(&openai, "gpt-4.1-mini"), Some(None));
}

/// A provider this app cannot reach keeps the trader's model and offers no
/// other.
#[tokio::test]
async fn a_provider_out_of_reach_offers_no_models() {
    let t = ctx();
    save_key(&t, "provider:litellm");
    add_row(&t, "litellm", "bedrock/anthropic.claude-3", None);
    let listed = ai(&t, "litellm:bedrock");
    assert!(!listed.adds && listed.models.len() == 1);
}

#[tokio::test]
async fn a_switched_off_model_stays_out_and_every_other_of_the_traders_stays_in() {
    let t = ctx();
    save_key(&t, "provider:openai");
    let kept = add_row(&t, "openai", "gpt-4o", None);
    let off = add_row(&t, "openai", "gpt-4.1-mini", None);
    switch_off(&t, off);
    let tuned = add_row(&t, "openai", "ft:gpt-4o:desk", None);
    let local = add_row(&t, "ollama", "qwen3:8b", Some("http://localhost:11434"));
    let on_lan = Some("http://192.168.1.9:1234/v1");
    let lan = add_row(&t, "openai_compatible", "qwen3-32b", on_lan);
    let here = Some("http://127.0.0.1:1234/v1");
    let here = add_row(&t, "openai_compatible", "qwen3-32b", here);
    let plan = add_row(&t, "litellm", "chatgpt/gpt-5.4", None);

    let all = ais(&t);
    assert_eq!(
        keys(&all),
        [
            "plan",
            "api:openai",
            "api:openai_compatible",
            "local:ollama",
            "local:openai_compatible",
        ]
    );
    let of = |key: &str| rows_of(all.iter().find(|a| a.key == key).unwrap());
    let openai: BTreeSet<_> = of("api:openai").into_iter().collect();
    assert_eq!(
        openai,
        BTreeSet::from([("gpt-4o", kept), ("ft:gpt-4o:desk", tuned)])
    );
    assert_eq!(row_of(&all[1], "gpt-4.1-mini"), None);
    assert_eq!(of("local:ollama"), [("qwen3:8b", local)]);
    assert_eq!(of("api:openai_compatible"), [("qwen3-32b", lan)]);
    assert_eq!(of("local:openai_compatible"), [("qwen3-32b", here)]);
    assert_eq!(of("plan"), [("chatgpt/gpt-5.4", plan)]);
    assert!(!all[0].adds, "no plan is signed in");
    assert!(pick_of(&t, "api:openai", "gpt-4.1-mini").await.is_err());
}

struct SignedIn;

impl PlanSignIn for SignedIn {
    fn is_authorised(&self, _app: &AppState) -> bool {
        true
    }
    fn ensure_ready(&self, _app: &AppState) -> Result<(), String> {
        Ok(())
    }
    fn credentials(&self, _app: &Arc<AppState>) -> Arc<dyn ProviderCredentials> {
        Arc::new(SignedIn)
    }
}

#[async_trait::async_trait]
impl ProviderCredentials for SignedIn {
    async fn fetch(&self) -> Result<ProviderAuth, ModelError> {
        Err(ModelError::MissingCredential("not asked here".into()))
    }
}

#[tokio::test]
async fn a_signed_in_plan_lists_its_models_and_a_pick_runs_on_the_plan() {
    let t = ctx();
    assert_eq!(plan_ai(&t.ctx).await, None);
    assert_eq!(
        pick_of(&t, "plan", "chatgpt/gpt-5.4").await,
        Err(NOT_CONNECTED.into())
    );
    t.ctx.agent.set_plan(Arc::new(SignedIn));
    let listed = answer(&t.ctx).await.unwrap();
    let plan = &listed["data"][0];
    assert_eq!(
        (plan["key"].clone(), plan["title"].clone()),
        (json!("plan"), json!("ChatGPT plan"))
    );
    assert_eq!(plan["section"], "cloud");
    assert!(plan["models"]
        .as_array()
        .unwrap()
        .iter()
        .any(|m| m["name"] == "chatgpt/gpt-5.4" && m["label"] == "gpt-5.4"));
    let id = pick_of(&t, "plan", "chatgpt/gpt-5.4").await.unwrap();
    let row = store::get(&t.ctx.sqlite.conn().unwrap(), id).unwrap();
    let row = row.unwrap();
    assert_eq!(
        (row.provider_kind.as_str(), row.model_name.as_str()),
        ("litellm", "chatgpt/gpt-5.4")
    );
}

#[tokio::test]
async fn a_pick_adds_the_listed_model_once_and_never_as_the_default() {
    let t = ctx();
    save_key(&t, "provider:openai");
    let had = add_row(&t, "openai", "gpt-4.1-mini", None);
    assert_eq!(pick_of(&t, "api:openai", "gpt-4.1-mini").await, Ok(had));
    assert_eq!(count(&t), 1);

    let first = pick_of(&t, "api:openai", "gpt-4o");
    let second = pick_of(&t, "api:openai", "gpt-4o");
    let (first, second) = tokio::join!(first, second);
    assert_eq!(first, second, "two picks at once get one model");
    let added = store::get(&t.ctx.sqlite.conn().unwrap(), first.unwrap());
    let added = added.unwrap().unwrap();
    assert_eq!(
        (added.provider_kind.as_str(), added.display_name.as_str()),
        ("openai", "gpt-4o")
    );
    assert!(added.enabled && added.supports_vision && !added.is_default);
    assert_eq!(added.default_reasoning_effort, "off");
    assert_eq!(count(&t), 2);
}

/// Nothing a request names is stored: only what the AI's own list names.
#[tokio::test]
async fn a_name_no_list_holds_adds_nothing() {
    let t = ctx();
    save_key(&t, "provider:openai");
    for (ai, model, want) in [
        ("api:openai", "o3-deep-research", "OpenAI does not list"),
        ("api:openai", "made-up-model", "OpenAI does not list"),
        ("api:anthropic", "claude-sonnet-5", "not connected"),
        ("plan", "chatgpt/gpt-5.4", "not connected"),
    ] {
        let refused = pick_of(&t, ai, model).await.unwrap_err();
        assert!(refused.contains(want), "{}: {}", model, refused);
    }
    assert_eq!(count(&t), 0);
}

/// Web `TestListingOrder`, its own list.
#[test]
fn the_newest_general_models_come_before_dated_and_special_ones() {
    let mut listed = [
        "gpt-4o-2024-11-20",
        "gpt-audio-mini",
        "gpt-5",
        "ft:davinci-002",
        "gpt-5-2",
        "gpt-4.1",
        "gpt-sol-latest",
        "gpt-5-1",
        "gpt-4o-search-preview",
    ];
    listed.sort_by_key(|name| order::key(name));
    assert_eq!(
        listed,
        [
            "gpt-sol-latest",
            "gpt-5-2",
            "gpt-5-1",
            "gpt-5",
            "gpt-4.1",
            "ft:davinci-002",
            "gpt-4o-2024-11-20",
            "gpt-4o-search-preview",
            "gpt-audio-mini",
        ]
    );
    for dated in ["claude-3-5-sonnet-20241022", "gpt-4-0613", "x-09-2025"] {
        assert_eq!(order::key(dated).0, 2, "{}", dated);
    }
    for general in ["gpt-4o-mini", "o3", "claude-sonnet-4-5", "gemini-2.5-pro"] {
        assert_eq!(order::key(general).0, 1, "{}", general);
    }
}
