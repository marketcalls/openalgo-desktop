//! The live runs' channel is public in the route table and asks for a run's own
//! secret. Whoever does not have it is refused before anything of a body is read.

use super::*;
use crate::webui_support::counted_body;

#[tokio::test]
async fn a_strangers_body_is_not_read_on_the_live_runs_channel() {
    let t = setup().await;
    let id = t.deploy("SBIN").await;
    t.start(&id).await;
    let token = t.token(&id);
    for tail in ["intents", "log", "ended"] {
        for (run, token) in [
            (id.as_str(), ""),
            (id.as_str(), "nonsense"),
            ("openscript_unknown", token.as_str()),
        ] {
            let (body, asked) = counted_body(1);
            let request = Request::builder()
                .method(Method::POST)
                .uri(format!("/openscript/runner/host/{run}/{tail}"))
                .header("x-runner-token", token)
                .header("content-type", "application/json")
                .extension(InProcessRunnerCall)
                .body(body)
                .unwrap();
            assert_eq!(t.h.json(request).await.0, StatusCode::FORBIDDEN, "{tail}");
            assert_eq!(asked.load(Ordering::SeqCst), 0, "{tail} with {token:?}");
        }
    }
    assert!(t.h.ctx.trading.runner.is_running(&id));
    assert!(t.fake.placed_on(RunMode::Sandbox).is_empty());
}
