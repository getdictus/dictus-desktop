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
}
