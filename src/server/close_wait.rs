//! How long a closing connection waits for the peer to close its side after
//! the last message (a close reason, a login error that ends the session).
//!
//! Dropping the transport right after that message can lose it: KCP runs
//! over a loopback stream whose queue goes with it, and on TCP and
//! WebSocket a peer that is still sending (an upload, video
//! acknowledgements) gets a reset that can discard what is still unread.
//! Then the controller doesn't see why the session ended and may try again
//! at once. The wait ends as soon as the peer closes, at the latest after
//! the time below.
//!
//! Std only, so the tests run alone:
//! `rustc --edition 2021 --test src/server/close_wait.rs`.

use std::time::Duration;

/// `is_kcp`: the session came over KCP. `manual`: the person or the
/// connection manager ended it. `authorized`: the session was let in.
pub(crate) fn peer_close_timeout(
    sent_final_message: bool,
    is_kcp: bool,
    manual: bool,
    authorized: bool,
) -> Option<Duration> {
    if !sent_final_message {
        return None;
    }
    if is_kcp {
        return Some(Duration::from_secs(1));
    }
    if manual {
        // A pending session that was declined holds its admission place
        // while it waits, so it gets less time
        return Some(Duration::from_secs(if authorized { 10 } else { 1 }));
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_waits_without_a_last_message() {
        for kcp in [false, true] {
            for manual in [false, true] {
                for authorized in [false, true] {
                    assert_eq!(peer_close_timeout(false, kcp, manual, authorized), None);
                }
            }
        }
    }

    #[test]
    fn kcp_always_waits_briefly() {
        for manual in [false, true] {
            for authorized in [false, true] {
                assert_eq!(
                    peer_close_timeout(true, true, manual, authorized),
                    Some(Duration::from_secs(1))
                );
            }
        }
    }

    #[test]
    fn tcp_waits_after_a_manual_disconnect() {
        assert_eq!(peer_close_timeout(true, false, true, true), Some(Duration::from_secs(10)));
        // A declined pending session
        assert_eq!(peer_close_timeout(true, false, true, false), Some(Duration::from_secs(1)));
        // A timeout or a login error on TCP closes at once, as before
        assert_eq!(peer_close_timeout(true, false, false, true), None);
        assert_eq!(peer_close_timeout(true, false, false, false), None);
    }
}
