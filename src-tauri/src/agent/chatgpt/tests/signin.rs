//! The sign-in from start to finish, and every way it does not finish.

use super::*;
use crate::agent::chatgpt::oauth::{page_url, random_text, PageRequest};
use crate::agent::chatgpt::words;

/// Start a sign-in; its page.
async fn start(t: &TestCtx, plan: &Arc<SignIn>) -> Page {
    let started = plan.start(&t.ctx, false).await.unwrap();
    assert_eq!(started.login.state, LoginState::Pending);
    Page::of(started.page.unwrap().expose())
}

/// A whole sign-in: the exchange answers with an ID token of these claims.
async fn sign_in_with(
    t: &TestCtx,
    issuer: &Issuer,
    change: impl FnOnce(&mut Value, &mut Value),
) -> LoginStatus {
    let page = start(t, &issuer.plan).await;
    let mut claims = issuer.claims(t);
    claims["nonce"] = json!(page.get("nonce"));
    let mut body = issuer.tokens(t, "one");
    change(&mut claims, &mut body);
    if !body["id_token"].is_null() {
        body["id_token"] = json!(issuer.signer.sign(&claims));
    }
    issuer.answer_token(200, body);
    page.approve().await;
    ended(&issuer.plan).await
}

async fn sign_in(t: &TestCtx, issuer: &Issuer) -> LoginStatus {
    sign_in_with(t, issuer, |_, _| {}).await
}

#[tokio::test]
async fn a_first_sign_in_asks_with_every_documented_parameter() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let started = issuer.plan.start(&t.ctx, false).await.unwrap();
    let url = started.page.unwrap();
    let authorize = format!("{}?", issuer.fake.url("/api/accounts/authorize"));
    assert!(url.expose().starts_with(&authorize));
    let page = Page::of(url.expose());
    let mut names: Vec<&str> = page.query.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "agent_name_hint",
            "client_id",
            "code_challenge",
            "code_challenge_method",
            "ext_agent_host_id",
            "nonce",
            "redirect_uri",
            "resource",
            "response_type",
            "scope",
            "state",
        ]
    );
    for (name, value) in [
        ("agent_name_hint", "openalgo"),
        ("client_id", "dynamic_agent_client"),
        ("code_challenge_method", "S256"),
        ("response_type", "code"),
        ("scope", ALL_SCOPES),
    ] {
        assert_eq!(page.get(name), value, "{name}");
    }
    assert_eq!(page.get("resource"), issuer.fake.url("/v1"));
    assert!(page.get("redirect_uri").starts_with("http://127.0.0.1:"));
    assert_eq!(page.get("code_challenge").len(), 43);
    assert!(page.get("state").len() >= 43 && page.get("nonce").len() >= 43);
    assert_ne!(page.get("state"), page.get("nonce"));
    let settings = crate::agent::settings::store::read_all(&t.ctx.sqlite.conn().unwrap()).unwrap();
    assert_eq!(page.get("ext_agent_host_id"), settings["chatgpt_host_id"]);
    let login = started.login;
    let minutes = login.expires_at.unwrap() - login.started_at.unwrap();
    assert_eq!(minutes, 900.0);
    // The snapshot a page polls says nothing of the address it opened.
    let shown = issuer.plan.snapshot().to_json().to_string();
    assert!(!shown.contains(page.get("state")) && !shown.contains("authorize"));
    assert!(issuer.fake.seen().is_empty(), "no request to start");
    issuer.plan.cancel().await;
}

#[test]
fn the_real_addresses_are_openais_documented_ones() {
    let real = Endpoints::default();
    assert_eq!(real.resource, "https://api.openai.com/v1");
    let (state, nonce, verifier) = (random_text(32), random_text(32), random_text(64));
    let url = page_url(
        &real,
        &PageRequest {
            client_id: None,
            host_id: "urn:uuid:1",
            login_hint: Some(EMAIL),
            ask_consent: false,
            redirect_uri: "http://127.0.0.1:1/auth/callback",
            state: &state,
            nonce: &nonce,
            verifier: &verifier,
        },
    );
    assert!(url
        .expose()
        .starts_with("https://auth.openai.com/api/accounts/authorize?"));
    assert_eq!(
        Page::of(url.expose()).get("login_hint"),
        "",
        "an account is hinted only to a client that signed it in"
    );
    assert_ne!(state, nonce);
}

#[tokio::test]
async fn a_whole_sign_in_keeps_the_verified_account_and_its_tokens() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let page = start(&t, &issuer.plan).await;
    let mut claims = issuer.claims(&t);
    claims["nonce"] = json!(page.get("nonce"));
    let mut body = issuer.tokens(&t, "one");
    body["id_token"] = json!(issuer.signer.sign(&claims));
    issuer.answer_token(200, body);
    page.approve().await;
    let done = ended(&issuer.plan).await;
    assert_eq!((done.state, done.message), (LoginState::Authorised, ""));

    let posts = issuer.token_posts();
    assert_eq!(posts.len(), 1);
    let sent = &posts[0];
    let mut names: Vec<&str> = sent.keys().map(String::as_str).collect();
    names.sort_unstable();
    assert_eq!(
        names,
        [
            "client_id",
            "code",
            "code_verifier",
            "grant_type",
            "redirect_uri",
            "resource"
        ]
    );
    assert_eq!(sent["grant_type"], "authorization_code");
    assert_eq!(
        sent["client_id"], CLIENT,
        "the issued id, not the first one"
    );
    assert_eq!(sent["code"], "code-1");
    assert_eq!(sent["redirect_uri"], page.get("redirect_uri"));
    assert_eq!(sent["resource"], issuer.fake.url("/v1"));
    use sha2::Digest;
    let challenge = b64(sha2::Sha256::digest(sent["code_verifier"].as_bytes()));
    assert_eq!(challenge, page.get("code_challenge"));

    let record = saved(&t).unwrap();
    assert_eq!(
        (record.client_id.as_str(), record.subject.as_str()),
        (CLIENT, SUBJECT)
    );
    assert_eq!(record.email.as_deref(), Some(EMAIL));
    assert_eq!(record.host_id, page.get("ext_agent_host_id"));
    assert!(!record.transferred);
    let tokens = record.tokens.unwrap();
    assert_eq!(tokens.access.expose(), "access-one");
    assert_eq!(tokens.refresh.expose(), "refresh-one");
    assert_eq!(tokens.expires_at as i64, now(&t) + 3600);
    assert_eq!(t.ctx.agent.plan().ensure_ready(&t.ctx), Ok(()));
}

#[tokio::test]
async fn the_next_sign_in_uses_the_issued_client_and_offers_the_same_account() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let record = issuer.signed_in(&t, 3600);
    let page = start(&t, &issuer.plan).await;
    assert_eq!(page.get("client_id"), CLIENT);
    assert_eq!(page.get("login_hint"), EMAIL);
    for absent in ["agent_name_hint", "id_token_hint", "prompt"] {
        assert_eq!(page.get(absent), "", "{absent}");
    }
    // OpenAI need not repeat the client id it already issued.
    let mut claims = issuer.claims(&t);
    claims["nonce"] = json!(page.get("nonce"));
    let mut body = issuer.tokens(&t, "two");
    body["id_token"] = json!(issuer.signer.sign(&claims));
    issuer.answer_token(200, body);
    let back = [("code", "code-2"), ("state", page.get("state"))];
    page.come_back(&back).await;
    assert_eq!(ended(&issuer.plan).await.state, LoginState::Authorised);
    let now_saved = saved(&t).unwrap();
    assert_eq!(now_saved.owner(), record.owner());
    assert_eq!(now_saved.tokens.unwrap().access.expose(), "access-two");
}

#[tokio::test]
async fn a_wrong_state_ends_nothing() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let page = start(&t, &issuer.plan).await;
    let forged = [
        ("code", "stolen"),
        ("state", "guess"),
        ("client_id", CLIENT),
    ];
    assert_eq!(page.come_back(&forged).await.0, 400);
    assert_eq!(issuer.plan.snapshot().state, LoginState::Pending);
    assert!(issuer.fake.seen().is_empty(), "nothing was exchanged");
    assert!(issuer.plan.cancel().await);
}

#[tokio::test]
async fn a_no_on_openais_page_stops_without_an_exchange() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let page = start(&t, &issuer.plan).await;
    let no = [("error", "access_denied"), ("state", page.get("state"))];
    let (_, shown) = page.come_back(&no).await;
    assert!(shown.contains(words::PAGE_DENIED));
    let done = ended(&issuer.plan).await;
    assert_eq!(done.state, LoginState::Failed);
    assert_eq!(done.message, words::NOT_APPROVED.message);
    assert!(issuer.fake.seen().is_empty());
}

#[tokio::test]
async fn a_sign_in_without_plan_usage_says_so_and_asks_for_it_next_time() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let done = sign_in_with(&t, &issuer, |_, body| body["scope"] = json!(NO_PLAN)).await;
    assert_eq!(done.state, LoginState::Failed);
    assert_eq!(done.message, words::CONSENT.message);
    assert!(saved(&t).is_some(), "the account is kept");
    assert_eq!(
        t.ctx.agent.plan().ensure_ready(&t.ctx),
        Err(words::CONSENT.message.to_string())
    );
    assert_eq!(start(&t, &issuer.plan).await.get("prompt"), "consent");
    issuer.plan.cancel().await;
}

/// The callback names the scopes only when the token answer does not.
#[tokio::test]
async fn the_token_answers_scopes_decide() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let done = sign_in_with(&t, &issuer, |_, body| body["scope"] = Value::Null).await;
    assert_eq!(done.state, LoginState::Authorised, "the callback's scopes");
}

#[tokio::test]
async fn another_account_never_replaces_the_saved_one() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let before = text(&issuer.signed_in(&t, 3600));
    let done = sign_in_with(&t, &issuer, |claims, _| claims["sub"] = json!("user-2")).await;
    assert_eq!(done.message, words::DIFFERENT_ACCOUNT.message);
    assert_eq!(text(&saved(&t).unwrap()), before);
    // Once the saved account is removed, another may sign in.
    issuer.plan.sign_out(&t.ctx, true).await.unwrap();
    let done = sign_in_with(&t, &issuer, |claims, _| claims["sub"] = json!("user-2")).await;
    assert_eq!(done.state, LoginState::Authorised);
    assert_eq!(saved(&t).unwrap().subject, "user-2");
}

#[tokio::test]
async fn a_first_sign_in_needs_the_client_id_openai_issues() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    for returned in [
        None,
        Some("dynamic_agent_client"),
        Some("bad id with spaces"),
    ] {
        let page = start(&t, &issuer.plan).await;
        assert_eq!(page.get("client_id"), "dynamic_agent_client");
        let mut back = vec![("code", "code-1"), ("state", page.get("state"))];
        back.extend(returned.map(|id| ("client_id", id)));
        page.come_back(&back).await;
        let done = ended(&issuer.plan).await;
        assert_eq!(
            done.message,
            words::REGISTRATION_INCOMPLETE.message,
            "{returned:?}"
        );
    }
    // A saved registration is not exchanged for another.
    let before = text(&issuer.signed_in(&t, 3600));
    let page = start(&t, &issuer.plan).await;
    let other = [
        ("code", "code-1"),
        ("state", page.get("state")),
        ("client_id", "app_someone_else"),
    ];
    page.come_back(&other).await;
    let done = ended(&issuer.plan).await;
    assert_eq!(done.message, words::REGISTRATION_MISMATCH.message);
    assert!(issuer.token_posts().is_empty());
    assert_eq!(text(&saved(&t).unwrap()), before);
}

#[tokio::test]
async fn an_account_openai_did_not_sign_for_is_not_kept() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    for (name, value) in [
        ("nonce", "not-the-nonce"),
        ("aud", "app_someone_else"),
        ("iss", "https://auth.example.com"),
    ] {
        let done = sign_in_with(&t, &issuer, |claims, _| claims[name] = json!(value)).await;
        assert_eq!(done.message, words::UNVERIFIED.message, "{name}");
    }
    let done = sign_in_with(&t, &issuer, |_, body| body["id_token"] = Value::Null).await;
    assert_eq!(done.message, words::INCOMPLETE.message);
    assert!(saved(&t).is_none());
}

/// Registering again after each failure would leave a row of unused
/// "OpenAlgo" entries in the trader's ChatGPT Settings.
#[tokio::test]
async fn a_failed_exchange_keeps_the_issued_client_for_the_next_try() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let page = start(&t, &issuer.plan).await;
    issuer.answer_token(400, json!({"error": "invalid_request"}));
    page.approve().await;
    let done = ended(&issuer.plan).await;
    assert_eq!(done.message, words::EXCHANGE_FAILED.message);
    assert!(saved(&t).is_none());
    let page = start(&t, &issuer.plan).await;
    assert_eq!(page.get("client_id"), CLIENT);
    assert_eq!(page.get("agent_name_hint"), "");
    issuer.plan.cancel().await;
    assert_eq!(sign_in(&t, &issuer).await.state, LoginState::Authorised);
    // Removing the account forgets it.
    issuer.plan.sign_out(&t.ctx, true).await.unwrap();
    let page = start(&t, &issuer.plan).await;
    assert_eq!(page.get("client_id"), "dynamic_agent_client");
    issuer.plan.cancel().await;
}

async fn closed(page: &Page) -> bool {
    let uri = url::Url::parse(page.get("redirect_uri")).unwrap();
    let address = ("127.0.0.1", uri.port().unwrap());
    tokio::net::TcpStream::connect(address).await.is_err()
}

#[tokio::test]
async fn an_unanswered_sign_in_expires_and_closes_its_port() {
    let t = ctx();
    let issuer = Issuer::with_lifetime(&t, Duration::from_millis(50)).await;
    let page = start(&t, &issuer.plan).await;
    let done = ended(&issuer.plan).await;
    assert_eq!(
        (done.state, done.message),
        (LoginState::Expired, words::EXPIRED)
    );
    assert!(closed(&page).await);
}

#[tokio::test]
async fn cancel_closes_the_port_and_is_idempotent() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    assert!(!issuer.plan.cancel().await, "nothing to stop");
    let page = start(&t, &issuer.plan).await;
    assert!(issuer.plan.cancel().await);
    let done = issuer.plan.snapshot();
    assert_eq!(
        (done.state, done.message),
        (LoginState::Cancelled, words::CANCELLED)
    );
    assert!(closed(&page).await);
    assert!(!issuer.plan.cancel().await);
}

#[tokio::test]
async fn a_second_start_joins_the_first_and_force_replaces_it() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let first = issuer.plan.start(&t.ctx, false).await.unwrap();
    let again = issuer.plan.start(&t.ctx, false).await.unwrap();
    assert!(!first.reused && again.reused);
    assert_eq!(first.login.flow_id, again.login.flow_id);
    assert!(first.page == again.page, "the same page");
    let forced = issuer.plan.start(&t.ctx, true).await.unwrap();
    assert!(!forced.reused);
    assert_ne!(forced.login.flow_id, first.login.flow_id);
    assert!(closed(&Page::of(first.page.unwrap().expose())).await);
    assert!(!closed(&Page::of(forced.page.unwrap().expose())).await);
    issuer.plan.cancel().await;
}

#[tokio::test]
async fn starts_at_the_same_moment_open_one_listener() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let starts = (0..8).map(|_| issuer.plan.start(&t.ctx, false));
    let started: Vec<_> = futures_util::future::join_all(starts)
        .await
        .into_iter()
        .map(Result::unwrap)
        .collect();
    assert_eq!(started.iter().filter(|s| !s.reused).count(), 1);
    issuer.plan.cancel().await;
}

/// A page that went away while its start was opening the listener.
#[tokio::test]
async fn an_abandoned_start_leaves_nothing_pending() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    {
        let start = issuer.plan.start(&t.ctx, false);
        let mut start = std::pin::pin!(start);
        assert!(futures_util::poll!(start.as_mut()).is_pending());
        assert_eq!(issuer.plan.snapshot().state, LoginState::Pending);
    }
    assert_eq!(issuer.plan.snapshot().state, LoginState::Idle);
    start(&t, &issuer.plan).await;
    issuer.plan.cancel().await;
}

#[tokio::test]
async fn signing_out_of_the_app_ends_a_pending_sign_in() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let page = start(&t, &issuer.plan).await;
    t.ctx.security.lock();
    t.ctx.agent.stop_all();
    assert_eq!(issuer.plan.snapshot().state, LoginState::Cancelled);
    let flight_gone = async { while !closed(&page).await {} };
    tokio::time::timeout(Duration::from_secs(10), flight_gone)
        .await
        .expect("the port closes");
}

/// The trader starts the sign-in, and disconnects while OpenAI still
/// answers the exchange: the answer is not kept.
#[tokio::test]
async fn disconnecting_stops_a_sign_in_whose_exchange_is_running() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    let page = start(&t, &issuer.plan).await;
    let mut claims = issuer.claims(&t);
    claims["nonce"] = json!(page.get("nonce"));
    let mut body = issuer.tokens(&t, "late");
    body["id_token"] = json!(issuer.signer.sign(&claims));
    let slow = Answer::json(200, body).after(Duration::from_millis(300));
    issuer.fake.script(TOKEN, vec![slow]);
    page.approve().await;
    until("the exchange", || !issuer.fake.seen_at(TOKEN).is_empty()).await;
    issuer.plan.sign_out(&t.ctx, false).await.unwrap();
    tokio::time::sleep(Duration::from_millis(400)).await;
    assert!(saved(&t).is_none());
    assert_eq!(issuer.plan.snapshot().state, LoginState::Idle);
}

#[tokio::test]
async fn a_sign_in_that_cannot_be_saved_says_so() {
    let t = ctx();
    let issuer = Issuer::start(&t).await;
    refuse_saves(&t);
    let done = sign_in(&t, &issuer).await;
    assert_eq!(done.message, words::SAVE_FAILED.message);
    assert!(saved(&t).is_none());
}
