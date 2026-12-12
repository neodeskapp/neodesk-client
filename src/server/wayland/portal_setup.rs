use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc, Mutex, Weak,
};

use hbb_common::{anyhow::anyhow, bail, tokio::sync::watch, ResultType};

pub(super) struct Setup {
    pub(super) cancelled: AtomicBool,
    published: Mutex<bool>,
    result: watch::Sender<Option<Result<(), String>>>,
}

impl Setup {
    fn new() -> Self {
        Self {
            cancelled: AtomicBool::new(false),
            published: Mutex::new(false),
            result: watch::channel(None).0,
        }
    }

    pub(super) fn publish(&self, publish: impl FnOnce()) -> ResultType<()> {
        let mut published = self.published.lock().unwrap();
        if self.cancelled.load(Ordering::Acquire) {
            bail!("The screen selection request was cancelled");
        }
        publish();
        *published = true;
        Ok(())
    }

    fn cancel_if_pending(&self) {
        let published = self.published.lock().unwrap();
        if !*published {
            self.cancelled.store(true, Ordering::Release);
        }
    }
}

pub(super) struct Waiters(Arc<Setup>);

impl Waiters {
    pub(super) async fn wait(&self) -> ResultType<()> {
        let mut result = self.0.result.subscribe();
        loop {
            if let Some(result) = result.borrow_and_update().clone() {
                return result.map_err(|error| anyhow!(error));
            }
            result.changed().await?;
        }
    }
}

impl Drop for Waiters {
    fn drop(&mut self) {
        self.0.cancel_if_pending();
    }
}

#[derive(Default)]
pub(super) struct PendingSetup {
    waiters: Weak<Waiters>,
    clearing: bool,
}

impl PendingSetup {
    pub(super) fn start_or_join(
        &mut self,
        capture_ready: impl FnOnce() -> bool,
        initialize: impl FnOnce(&Setup) -> ResultType<()> + Send + 'static,
    ) -> ResultType<Option<Arc<Waiters>>> {
        if self.clearing {
            bail!("The current screen selection is being cleared");
        }
        if let Some(waiters) = self.waiters.upgrade() {
            return Ok(Some(waiters));
        }
        if capture_ready() {
            return Ok(None);
        }
        let setup = Arc::new(Setup::new());
        let waiters = Arc::new(Waiters(setup.clone()));
        std::thread::Builder::new()
            .name("wayland-capture-setup".into())
            .spawn(move || {
                let result = initialize(&setup).map_err(|error| format!("{error:#}"));
                setup.result.send_replace(Some(result));
            })?;
        self.waiters = Arc::downgrade(&waiters);
        Ok(Some(waiters))
    }

    pub(super) fn begin_clear(&mut self) {
        self.clearing = true;
        if let Some(waiters) = self.waiters.upgrade() {
            waiters.0.cancel_if_pending();
        }
    }

    pub(super) fn finish_clear(&mut self) {
        self.waiters = Weak::new();
        self.clearing = false;
    }

    pub(super) fn accepts_new_logins(&self) -> bool {
        !self.clearing
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::{sync::mpsc, time::Duration};

    const TEST_SECONDS: Duration = Duration::from_secs(2);

    #[test]
    fn dropping_the_last_waiter_discards_a_late_portal_result() {
        let mut state = PendingSetup::default();
        let (ready, entered) = mpsc::channel();
        let (reply, response) = mpsc::channel();
        let (published, result) = mpsc::channel();
        let first = state
            .start_or_join(
                || false,
                move |setup| {
                    ready.send(()).unwrap();
                    response.recv_timeout(TEST_SECONDS).unwrap();
                    published.send(setup.publish(|| ())).unwrap();
                    Ok(())
                },
            )
            .unwrap()
            .unwrap();
        entered.recv_timeout(TEST_SECONDS).unwrap();
        let second = state
            .start_or_join(|| false, |_| panic!("opened a second picker"))
            .unwrap()
            .unwrap();
        assert!(Arc::ptr_eq(&first, &second));
        drop(first);
        assert!(!second.0.cancelled.load(Ordering::Acquire));
        drop(second);
        reply.send(()).unwrap();
        assert!(result.recv_timeout(TEST_SECONDS).unwrap().is_err());
    }

    #[test]
    fn clearing_cancels_the_picker_and_gates_new_logins_until_finished() {
        let mut state = PendingSetup::default();
        let (reply, response) = mpsc::channel();
        let waiters = state
            .start_or_join(
                || false,
                move |setup| {
                    response.recv_timeout(TEST_SECONDS).unwrap();
                    setup.publish(|| panic!("publishing cleared selection"))
                },
            )
            .unwrap()
            .unwrap();
        state.begin_clear();
        assert!(waiters.0.cancelled.load(Ordering::Acquire));
        assert!(state
            .start_or_join(|| true, |_| panic!("new picker during clear"))
            .is_err());
        reply.send(()).unwrap();
        let runtime = hbb_common::tokio::runtime::Builder::new_current_thread()
            .enable_all()
            .build()
            .unwrap();
        assert!(runtime.block_on(waiters.wait()).is_err());
        state.finish_clear();
        assert!(state
            .start_or_join(|| true, |_| panic!("capture already ready"))
            .unwrap()
            .is_none());
    }
}
