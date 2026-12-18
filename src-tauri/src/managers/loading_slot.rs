//! The single slot for loading a transcription model. Whoever holds its guard is
//! the only one loading a model or changing which model is selected; the guard
//! frees the slot and wakes waiters when dropped (early returns and panics too).

use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::Duration;

pub struct LoadingSlot {
    busy: Mutex<bool>,
    idle: Condvar,
}

/// Holding this means holding the loading slot.
pub struct LoadingGuard {
    slot: Arc<LoadingSlot>,
}

impl Drop for LoadingGuard {
    fn drop(&mut self) {
        let mut busy = self.slot.lock();
        *busy = false;
        self.slot.idle.notify_all();
    }
}

impl LoadingSlot {
    pub fn new() -> Arc<Self> {
        Arc::new(Self {
            busy: Mutex::new(false),
            idle: Condvar::new(),
        })
    }

    fn lock(&self) -> MutexGuard<'_, bool> {
        self.busy.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn guard(self: &Arc<Self>, mut busy: MutexGuard<'_, bool>) -> LoadingGuard {
        *busy = true;
        LoadingGuard { slot: self.clone() }
    }

    /// Take the slot if it is free, without waiting.
    pub fn try_take(self: &Arc<Self>) -> Option<LoadingGuard> {
        let busy = self.lock();
        if *busy {
            return None;
        }
        Some(self.guard(busy))
    }

    /// Take the slot only if it is free and `needed()` is true. `needed` runs under
    /// the slot's lock, so nobody can take the slot between the check and the
    /// taking, and a false answer leaves the slot free: other callers never see it
    /// busy for a load that does not happen. `needed` must not take the slot itself.
    pub fn try_take_if(self: &Arc<Self>, needed: impl FnOnce() -> bool) -> Option<LoadingGuard> {
        let busy = self.lock();
        if *busy || !needed() {
            return None;
        }
        Some(self.guard(busy))
    }

    /// Wait up to `timeout` for the slot, then take it, under one lock: nobody can
    /// take it between the end of the wait and the taking.
    pub fn take_within(self: &Arc<Self>, timeout: Duration) -> Option<LoadingGuard> {
        let busy = self.lock();
        let (busy, result) = self
            .idle
            .wait_timeout_while(busy, timeout, |busy| *busy)
            .unwrap_or_else(|e| e.into_inner());
        if result.timed_out() && *busy {
            return None;
        }
        Some(self.guard(busy))
    }

    /// Wait until nobody holds the slot.
    pub fn wait_idle(&self) {
        let busy = self.lock();
        let _idle = self
            .idle
            .wait_while(busy, |busy| *busy)
            .unwrap_or_else(|e| e.into_inner());
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::thread;
    use std::time::Instant;

    #[test]
    fn the_slot_is_taken_once_and_freed_by_its_guard() {
        let slot = LoadingSlot::new();
        let guard = slot.try_take().expect("free slot");
        assert!(slot.try_take().is_none());
        assert!(slot.take_within(Duration::from_millis(20)).is_none());
        drop(guard);
        assert!(slot.try_take().is_some());
    }

    #[test]
    fn take_within_waits_for_the_holder_then_takes_the_slot() {
        let slot = LoadingSlot::new();
        let guard = slot.try_take().unwrap();
        let holder = thread::spawn(move || {
            thread::sleep(Duration::from_millis(100));
            drop(guard);
        });
        let start = Instant::now();
        let taken = slot.take_within(Duration::from_secs(5));
        assert!(taken.is_some());
        assert!(start.elapsed() >= Duration::from_millis(90));
        assert!(slot.try_take().is_none(), "the waiter now holds it");
        holder.join().unwrap();
    }

    #[test]
    fn try_take_if_marks_the_slot_busy_only_when_the_load_is_needed() {
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::sync::mpsc;

        // Not needed: the check runs under the slot's lock, so another caller waits
        // for its answer instead of finding the slot marked busy, and the slot is
        // free afterwards.
        let slot = LoadingSlot::new();
        let (checking_tx, checking_rx) = mpsc::channel();
        let (release_tx, release_rx) = mpsc::channel::<()>();
        let checker = {
            let slot = slot.clone();
            thread::spawn(move || {
                slot.try_take_if(|| {
                    checking_tx.send(()).unwrap();
                    release_rx.recv().unwrap();
                    false
                })
                .is_none()
            })
        };
        checking_rx.recv().unwrap();
        let locked_during_check = matches!(
            slot.busy.try_lock(),
            Err(std::sync::TryLockError::WouldBlock)
        );
        release_tx.send(()).unwrap();
        assert!(checker.join().unwrap(), "nothing taken when not needed");
        assert!(
            locked_during_check,
            "the check runs under the slot's lock, not after marking it busy"
        );
        assert!(
            slot.try_take().is_some(),
            "free after a check that needs nothing"
        );

        // Needed: taken.
        let slot = LoadingSlot::new();
        let guard = slot.try_take_if(|| true).expect("taken when needed");
        assert!(slot.try_take().is_none());

        // Busy: the check does not run.
        let ran = AtomicBool::new(false);
        assert!(slot
            .try_take_if(|| {
                ran.store(true, Ordering::SeqCst);
                true
            })
            .is_none());
        assert!(!ran.load(Ordering::SeqCst));
        drop(guard);
    }
}
