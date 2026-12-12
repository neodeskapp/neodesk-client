//! The hand-over of a virtual display that privacy mode's preparation
//! plugged in on a worker thread (Windows, Amyuni).
//!
//! The connection polls the result and may give it up at any moment (turn
//! off, disconnect, a revoked permission). Whoever ends up holding a
//! prepared display unplugs it: the worker when nobody takes the result any
//! more, the receiver when it is dropped with a result it never read. So a
//! prepared display never stays plugged in unseen.

use hbb_common::{
    tokio::sync::oneshot::{self, error::TryRecvError},
    ResultType,
};

/// What the preparation ends with: the index of the display it plugged in,
/// none when no display was needed, or why it failed.
pub type Prepared = ResultType<Option<u32>>;

/// Unplugs a prepared display.
pub type Release = fn(u32);

/// The connection's end of a preparation.
pub struct Preparation {
    rx: oneshot::Receiver<Prepared>,
    release: Release,
}

/// The worker's end of a preparation.
pub struct Preparing {
    tx: oneshot::Sender<Prepared>,
    release: Release,
}

pub fn channel(release: Release) -> (Preparing, Preparation) {
    let (tx, rx) = oneshot::channel();
    (Preparing { tx, release }, Preparation { rx, release })
}

impl Preparing {
    /// Whether the connection gave up on this preparation.
    pub fn is_cancelled(&self) -> bool {
        self.tx.is_closed()
    }

    /// Hands the result over, or unplugs the display when nobody takes it.
    /// Returns the result nobody took, for the log.
    pub fn deliver(self, result: Prepared) -> Option<Prepared> {
        match self.tx.send(result) {
            Ok(()) => None,
            Err(Ok(Some(index))) => {
                (self.release)(index);
                Some(Ok(Some(index)))
            }
            Err(other) => Some(other),
        }
    }
}

impl Preparation {
    /// The result once the worker is done.
    pub fn try_recv(&mut self) -> Result<Prepared, TryRecvError> {
        self.rx.try_recv()
    }
}

impl Drop for Preparation {
    fn drop(&mut self) {
        // After close() the worker's send fails and the worker unplugs; a
        // result sent before is still here to take
        self.rx.close();
        if let Ok(Ok(Some(index))) = self.rx.try_recv() {
            (self.release)(index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Mutex;

    // One recording per test: the tests run in parallel
    fn released() -> &'static Mutex<Vec<(u32, &'static str)>> {
        static RELEASED: Mutex<Vec<(u32, &'static str)>> = Mutex::new(Vec::new());
        &RELEASED
    }

    fn count(test: &'static str) -> usize {
        released().lock().unwrap().iter().filter(|(_, t)| *t == test).count()
    }

    macro_rules! release_for {
        ($test:literal) => {{
            fn release(index: u32) {
                released().lock().unwrap().push((index, $test));
            }
            release as Release
        }};
    }

    #[test]
    fn a_dropped_receiver_unplugs_a_display_it_never_read() {
        let (worker, connection) = channel(release_for!("unread"));
        assert!(worker.deliver(Ok(Some(0))).is_none());
        drop(connection);
        assert_eq!(count("unread"), 1);
    }

    #[test]
    fn the_worker_unplugs_when_nobody_takes_the_display() {
        let (worker, connection) = channel(release_for!("cancelled"));
        drop(connection);
        assert!(worker.is_cancelled());
        assert!(matches!(worker.deliver(Ok(Some(0))), Some(Ok(Some(0)))));
        assert_eq!(count("cancelled"), 1);
    }

    #[test]
    fn a_display_that_was_taken_stays() {
        let (worker, mut connection) = channel(release_for!("taken"));
        assert!(!worker.is_cancelled());
        worker.deliver(Ok(Some(0)));
        assert!(matches!(connection.try_recv(), Ok(Ok(Some(0)))));
        drop(connection);
        assert_eq!(count("taken"), 0);
    }

    #[test]
    fn nothing_to_unplug_without_a_prepared_display() {
        for result in [Ok(None), Err(hbb_common::anyhow::anyhow!("failed"))] {
            let (worker, connection) = channel(release_for!("none"));
            worker.deliver(result);
            drop(connection);
        }
        let (worker, connection) = channel(release_for!("none"));
        drop(connection);
        worker.deliver(Ok(None));
        assert_eq!(count("none"), 0);
    }
}
