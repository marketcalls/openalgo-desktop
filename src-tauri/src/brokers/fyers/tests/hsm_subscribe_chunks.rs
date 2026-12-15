//! Web `test/test_fyers_hsm_subscribe_chunks.py` (openalgo#2735): HSM
//! subscribes go out in frames of at most 100 topics and 2048 bytes. On
//! the desktop a frame of 300 or more topics was acknowledged and streamed
//! nothing. The frames are built by the real builder and decoded byte for
//! byte.
//!
//! No counterpart: the web's 50 ms gap between the frames of one call and
//! its stop when the connection drops mid-call (the desktop writes the
//! frames back to back on the socket task, `streaming::frames`), and the
//! chunked symbol-token lookup (the desktop takes the fytoken from the
//! master).

use super::*;

const INDEX_NAMES: [&str; 6] = [
    "Nifty 50",
    "Nifty Bank",
    "Nifty Financial Services 25/50",
    "Nifty Midcap Select",
    "NIFTY50",
    "Nifty Microcap 250",
];

/// The web test's `_mixed_topics`: indices with long names, depth and
/// symbol topics.
fn mixed_topics(count: usize) -> Vec<String> {
    (0..count)
        .map(|i| match i % 7 {
            0 => format!("if|nse_cm|{} {}", INDEX_NAMES[i % INDEX_NAMES.len()], i),
            1 => format!("dp|nse_fo|{}", 40000 + i),
            _ => format!("sf|nse_cm|{}", 2885 + i),
        })
        .collect()
}

/// A subscribe frame's topics and channel (the web test's `_decode`),
/// checking every length it carries.
fn decode(frame: &[u8]) -> (Vec<String>, u8) {
    assert_eq!((frame[2], frame[3], frame[4]), (4, 2, 1));
    let blob_len = usize::from(u16::from_be_bytes([frame[5], frame[6]]));
    // The header counts the topics field and six bytes, as the web's does.
    assert_eq!(
        usize::from(u16::from_be_bytes([frame[0], frame[1]])),
        6 + blob_len,
        "frame length"
    );
    let blob = &frame[7..7 + blob_len];
    let count = u16::from_be_bytes([blob[0], blob[1]]);
    let mut offset = 2;
    let mut topics = Vec::new();
    for _ in 0..count {
        let size = usize::from(blob[offset]);
        topics.push(String::from_utf8(blob[offset + 1..offset + 1 + size].to_vec()).unwrap());
        offset += 1 + size;
    }
    assert_eq!(offset, blob_len);
    let rest = &frame[7 + blob_len..];
    assert_eq!(rest.len(), 4);
    assert_eq!((rest[0], rest[1], rest[2]), (2, 0, 1));
    (topics, rest[3])
}

fn binary(m: &Message) -> &[u8] {
    match m {
        Message::Binary(b) => b,
        other => panic!("not a binary frame: {other:?}"),
    }
}

/// Every topic of `frames` in order, each frame checked against both caps.
fn decode_all(frames: &[Message]) -> Vec<String> {
    let mut topics = Vec::new();
    for frame in frames {
        let bytes = binary(frame);
        assert!(bytes.len() <= MAX_FRAME_BYTES, "{} bytes", bytes.len());
        let (decoded, channel) = decode(bytes);
        assert!(
            decoded.len() <= MAX_TOPICS_PER_FRAME,
            "{} topics",
            decoded.len()
        );
        assert_eq!(channel, HSM_CHANNEL);
        topics.extend(decoded);
    }
    topics
}

#[test]
fn every_frame_stays_within_both_caps_and_keeps_every_topic_once() {
    for count in [1, 100, 101, 699, 5000] {
        let topics = mixed_topics(count);
        let frames: Vec<Message> = chunk_topics(&topics)
            .into_iter()
            .map(|c| Message::Binary(subscribe_frame(c, HSM_CHANNEL)))
            .collect();
        assert!(!frames.is_empty());
        assert_eq!(decode_all(&frames), topics, "{count}");
        assert!(
            frames.len() >= count.div_ceil(MAX_TOPICS_PER_FRAME),
            "{count}"
        );
    }
}

#[test]
fn frame_counts_at_the_topic_cap() {
    let short: Vec<String> = (0..101)
        .map(|i| format!("sf|nse_cm|{}", 1000 + i))
        .collect();
    let sizes = |t: &[String]| chunk_topics(t).iter().map(|c| c.len()).collect::<Vec<_>>();
    assert_eq!(sizes(&short[..1]), [1]);
    assert_eq!(sizes(&short[..100]), [100]);
    assert_eq!(sizes(&short), [100, 1]);
    assert!(chunk_topics(&[]).is_empty());
}

#[test]
fn long_index_names_close_a_frame_on_bytes_before_the_topic_cap() {
    // 39-byte topics cost 40 bytes each: (2048 - 13) / 40 = 50 a frame.
    let long_names: Vec<String> = (0..120)
        .map(|i| format!("if|nse_cm|Nifty Financial Services {i:04}"))
        .collect();
    assert!(long_names.iter().all(|t| t.len() == 39));
    let chunks = chunk_topics(&long_names);
    assert_eq!(
        chunks.iter().map(|c| c.len()).collect::<Vec<_>>(),
        [50, 50, 20]
    );
    let sizes: Vec<usize> = chunks
        .iter()
        .map(|c| subscribe_frame(c, HSM_CHANNEL).len())
        .collect();
    assert_eq!(sizes, [2013, 2013, 813]);
}

/// `count` NSE equities with fytokens of their own.
fn equities(count: usize) -> Vec<FeedSubscription> {
    (0..count)
        .map(|i| FeedSubscription {
            symbol: format!("EQ{i}"),
            exchange: "NSE".into(),
            token: format!("1010000000{:04}", 1000 + i),
            brsymbol: format!("NSE:EQ{i}-EQ"),
            brexchange: "NSE".into(),
            mode: FeedMode::Quote,
            depth: 5,
        })
        .collect()
}

/// The live case: 300 instruments in one subscribe streamed nothing. The
/// feed now sends them as three frames of 100, and the reconnect replay
/// (the whole set again) in the same frames.
#[test]
fn a_large_subscribe_and_its_replay_go_out_in_capped_frames() {
    let subs = equities(300);
    let want: Vec<String> = (0..300)
        .map(|i| format!("sf|nse_cm|{}", 1000 + i))
        .collect();
    let mut f = feed();
    let frames = f.subscribe_frames(&subs);
    assert_eq!(frames.len(), 3);
    assert_eq!(decode_all(&frames), want);

    f.on_connected();
    let (replay, answer) = f.resync_frames(&subs);
    assert!(answer.is_none());
    assert_eq!(replay.len(), 3);
    assert_eq!(decode_all(&replay), want);
}

/// A Depth upgrade of many instruments adds their `dp|` topics in capped
/// frames too.
#[test]
fn a_large_mode_upgrade_goes_out_in_capped_frames() {
    let subs = equities(150);
    let mut f = feed();
    f.subscribe_frames(&subs);
    let changes: Vec<(FeedSubscription, FeedSubscription)> = subs
        .iter()
        .map(|s| (s.clone(), s.with_mode(FeedMode::Depth)))
        .collect();
    let (frames, _) = f.mode_upgrade_frames(&changes);
    let topics = decode_all(&frames);
    let want: Vec<String> = (0..150)
        .map(|i| format!("dp|nse_cm|{}", 1000 + i))
        .collect();
    assert_eq!(topics, want);
}
