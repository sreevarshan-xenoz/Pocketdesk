//! Sessions' input on its way to the injector. Most of it is injected at
//! once, but a long text is typed at the pace a program can read it (up to
//! some seconds on Sway and Hyprland). What arrives meanwhile, a key let go
//! or the text's next line, waits here in its order: the channel sessions
//! send on drops its oldest when it is full.

use pocketdesk_core::streaming::SessionInput;
use tokio::sync::{broadcast, mpsc};

/// What the sessions' channel holds before this takes it.
pub const ARRIVING: usize = 256;

/// The most that waits: some seconds of a pointer moving all the time.
const WAITING: usize = 8192;

/// Take everything out of `from` as it comes, for one injector to take in
/// the same order and at its own pace. Ends with either side.
pub fn waiting(mut from: broadcast::Receiver<SessionInput>) -> mpsc::Receiver<SessionInput> {
    let (to, queue) = mpsc::channel(WAITING);
    tokio::spawn(async move {
        loop {
            match from.recv().await {
                Ok(input) => {
                    if to.send(input).await.is_err() {
                        return;
                    }
                }
                Err(broadcast::error::RecvError::Lagged(n)) => {
                    tracing::warn!("Input injection lagged by {n} messages, dropped oldest");
                }
                Err(broadcast::error::RecvError::Closed) => return,
            }
        }
    });
    queue
}

#[cfg(test)]
mod tests {
    use super::*;
    use pocketdesk_core::streaming::input_packet::InputPacket;

    #[tokio::test]
    async fn nothing_is_lost_while_a_long_text_is_typed() {
        let (tx, rx) = broadcast::channel(ARRIVING);
        let mut queue = waiting(rx);
        // Nobody takes any of it yet: the injector is typing.
        for key in 0..2_000u16 {
            let pressed = key % 2 == 0;
            tx.send((7, InputPacket::KeyEvent { key, pressed }))
                .unwrap();
            if key % 50 == 0 {
                tokio::task::yield_now().await;
            }
        }
        drop(tx);
        let mut next = 0;
        while let Some((session, packet)) = queue.recv().await {
            let InputPacket::KeyEvent { key, pressed } = packet else {
                panic!("{packet:?}")
            };
            assert_eq!((session, key, pressed), (7, next, next % 2 == 0));
            next += 1;
        }
        assert_eq!(next, 2_000);
    }
}
