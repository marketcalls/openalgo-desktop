//! How many topics one HSM subscribe frame carries (web
//! `fyers_hsm_websocket.py` `_chunk_topics`, openalgo#2735).
//!
//! Measured on OpenAlgo Desktop (December 2026): one frame of up to 250
//! topics streamed, 300 or more streamed nothing although Fyers
//! acknowledged the subscribe, and a 500 + 100 request streamed only the
//! 100. A server limit near 4096 bytes per subscribe message is suspected,
//! not proven, so a frame stays within both caps below, as on the web.
//!
//! The web waits 50 ms between the frames of one live subscribe and sends
//! a reconnect replay back to back. The desktop sends both back to back:
//! the frames are written by the socket's own task, which also reads the
//! ticks, and the web keeps the gap off its reader thread for that reason.

/// Most topics in one subscribe frame (web `MAX_TOPICS_PER_FRAME`).
pub const MAX_TOPICS_PER_FRAME: usize = 100;
/// Most bytes in one subscribe frame (web `MAX_FRAME_BYTES`): below the
/// largest frame that streamed in every measurement, half the suspected
/// limit.
pub const MAX_FRAME_BYTES: usize = 2048;
/// Bytes of a subscribe frame besides its topics (web
/// `SUBSCRIBE_FRAME_OVERHEAD`): u16 length, request type, field count,
/// field 1 id, u16 length and u16 topic count, field 2 id, u16 length and
/// the channel.
const SUBSCRIBE_FRAME_OVERHEAD: usize = 13;

/// What one topic adds to a frame: its length byte and its bytes, as
/// `subscribe_frame` writes them (at most 255).
fn topic_cost(topic: &str) -> usize {
    1 + topic.len().min(255)
}

/// `topics` split into subscribe frames within both caps, in order: a
/// frame closes when one more topic would pass `MAX_TOPICS_PER_FRAME` or
/// make it larger than `MAX_FRAME_BYTES`. Every topic lands in exactly
/// one frame.
pub fn chunk_topics(topics: &[String]) -> Vec<&[String]> {
    let mut chunks = Vec::new();
    let (mut start, mut size) = (0, SUBSCRIBE_FRAME_OVERHEAD);
    for (i, topic) in topics.iter().enumerate() {
        let cost = topic_cost(topic);
        let count = i - start;
        if count > 0 && (count >= MAX_TOPICS_PER_FRAME || size + cost > MAX_FRAME_BYTES) {
            chunks.push(&topics[start..i]);
            start = i;
            size = SUBSCRIBE_FRAME_OVERHEAD;
        }
        size += cost;
    }
    if start < topics.len() {
        chunks.push(&topics[start..]);
    }
    chunks
}
