use super::*;
use crate::brokers::nubra::NubraBroker;
use crate::error::AppError;
use std::sync::Arc;
use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::TcpListener;

/// The web sends 25 requests at once and more at one a second. Here a history
/// leaves 5 requests of a minute for the open interest of quotes, and once it
/// is long 15 for the other charts, which then wait for nothing.
#[tokio::test(start_paused = true)]
async fn a_long_history_leaves_room_for_other_charts_and_for_quotes() {
    let requests = Arc::new(Timeseries::new());
    let start = Instant::now();
    let long = tokio::spawn({
        let requests = requests.clone();
        async move {
            for sent in 0..100 {
                requests.history_turn(sent).await.unwrap();
            }
        }
    });
    for second in [10, 25, 40] {
        tokio::time::sleep_until(start + Duration::from_secs(second)).await;
        let asked = Instant::now();
        for sent in 0..3 {
            requests.history_turn(sent).await.unwrap();
        }
        assert_eq!(asked.elapsed(), Duration::ZERO, "at {second} s");
    }
    assert_eq!(requests.minute.recent(), 54);
    // One more chart, and quotes still find a request at once.
    requests.history_turn(0).await.unwrap();
    assert!(requests.open_interest_turn().await);
    long.await.unwrap();
    assert!(start.elapsed() < Duration::from_secs(190));
}

/// The open interest of a future counts towards the same minute, and a quote
/// is answered without it rather than kept waiting.
#[tokio::test(start_paused = true)]
async fn a_minute_with_no_request_left_refuses_and_never_waits_for_open_interest() {
    let requests = Timeseries::new();
    for _ in 0..60 {
        requests.minute.acquire(Instant::now()).await.unwrap();
    }
    let start = Instant::now();
    assert!(!requests.open_interest_turn().await);
    assert_eq!(start.elapsed(), Duration::ZERO);
    // A chart waits for the minute to pass.
    requests.history_turn(0).await.unwrap();
    assert_eq!(start.elapsed(), Duration::from_secs(60));
}

/// However often the open interest of futures is asked for, half of the minute
/// is not its own: a chart gets 25 requests at once.
#[tokio::test(start_paused = true)]
async fn polled_quotes_leave_requests_for_charts() {
    let requests = Timeseries::new();
    let mut taken = 0;
    for _ in 0..200 {
        taken += u32::from(requests.open_interest_turn().await);
    }
    assert_eq!(taken, 30);
    let start = Instant::now();
    for sent in 0..25 {
        requests.history_turn(sent).await.unwrap();
    }
    assert_eq!(start.elapsed(), Duration::ZERO);
}

/// A Nubra that answers its requests with these statuses in turn, `None`
/// closing the connection on a request it has read.
async fn answering(statuses: &'static [Option<u16>]) -> Api {
    let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    tokio::spawn(async move {
        for status in statuses {
            let (mut socket, _) = listener.accept().await.unwrap();
            let mut read = Vec::new();
            // The body of every request here is `{}`.
            while !read.ends_with(b"\r\n\r\n{}") {
                let mut some = [0; 1024];
                let n = socket.read(&mut some).await.unwrap();
                assert_ne!(n, 0, "the whole request came");
                read.extend_from_slice(&some[..n]);
            }
            if let Some(status) = status {
                let reply = format!(
                    "HTTP/1.1 {status} X\r\nconnection: close\r\ncontent-length: 2\r\n\r\n{{}}"
                );
                socket.write_all(reply.as_bytes()).await.unwrap();
            }
        }
    });
    NubraBroker::with_base_url(Default::default(), base)
        .with_fast_timings()
        .api
}

fn auth() -> AuthToken {
    AuthToken::new("token")
}

/// Nubra counts a request it turned away and one whose answer was lost.
#[tokio::test]
async fn every_send_of_a_history_takes_a_turn() {
    for (statuses, sends) in [
        (&[Some(200)][..], 1),
        (&[Some(429), Some(429), Some(200)][..], 3),
        (&[None, Some(429), Some(200)][..], 3),
    ] {
        let requests = Timeseries::new();
        let mut sent = 4;
        let api = answering(statuses).await;
        let answer = requests
            .history(&api, &auth(), &serde_json::json!({}), &mut sent)
            .await
            .unwrap();
        assert!(matches!(answer, Answer::Body(_)), "{statuses:?}");
        assert_eq!(requests.minute.recent(), sends, "{statuses:?}");
        assert_eq!(sent as usize, 4 + sends, "{statuses:?}");
    }
}

/// A history Nubra keeps turning away gives up after three sends, as every
/// other call does.
#[tokio::test]
async fn a_history_turned_away_three_times_is_an_error() {
    let requests = Timeseries::new();
    let api = answering(&[Some(429); 3]).await;
    let answer = requests
        .history(&api, &auth(), &serde_json::json!({}), &mut 0)
        .await;
    let why = answer.err().unwrap().client_message();
    assert!(why.contains("limiting requests"), "{why}");
    assert_eq!(requests.minute.recent(), 3);
}

/// A quote does not wait and ask again when Nubra turned its read away, and no
/// other read goes out until the pause is over.
#[tokio::test]
async fn an_open_interest_turned_away_pauses_every_read() {
    let requests = Timeseries::new();
    let mut api = answering(&[Some(429)]).await;
    api.retry_base = Duration::from_secs(3600);
    let body = serde_json::json!({});
    let answer = requests.open_interest(&api, &auth(), &body).await;
    assert!(answer.is_err());
    let next = requests.open_interest(&api, &auth(), &body).await;
    assert!(matches!(next, Ok(None)), "no turn, and nothing was sent");
    let chart = requests.history(&api, &auth(), &body, &mut 0).await;
    assert!(matches!(chart, Err(AppError::Busy(_))), "none either");
    assert_eq!(requests.minute.recent(), 1);
}

#[tokio::test]
async fn an_open_interest_whose_answer_is_lost_takes_a_second_turn() {
    let requests = Timeseries::new();
    let api = answering(&[None, Some(200)]).await;
    let answer = requests
        .open_interest(&api, &auth(), &serde_json::json!({}))
        .await;
    assert!(matches!(answer, Ok(Some(Answer::Body(_)))));
    assert_eq!(requests.minute.recent(), 2);
    assert_eq!(requests.open_interest.recent(), 2);
}
