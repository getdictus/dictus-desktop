//! What a clean exit waits for: the system audio unmuted, and the dictations
//! already pasted saved to History.

use crate::managers::audio::{AudioRecordingManager, SystemMute};
use log::warn;
use std::sync::{Arc, Condvar, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use tauri::{AppHandle, Manager};

/// How long a clean exit waits, for everything together: a mute command can
/// hang (#158).
const EXIT_MAX_WAIT: Duration = Duration::from_secs(2);

pub static PENDING_SAVES: PendingSaves = PendingSaves::new();

struct Admission {
    count: usize,
    /// The app is exiting: no new commit.
    closed: bool,
}

/// Admits the dictations that may commit, and counts those not in History yet.
pub struct PendingSaves {
    state: Mutex<Admission>,
    done: Condvar,
}

/// One save, counted until it is dropped.
pub struct PendingSave<'a>(&'a PendingSaves);

impl PendingSaves {
    pub(crate) const fn new() -> Self {
        Self {
            state: Mutex::new(Admission {
                count: 0,
                closed: false,
            }),
            done: Condvar::new(),
        }
    }

    fn lock(&self) -> MutexGuard<'_, Admission> {
        self.state.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// Call before the commit, on the thread that commits: an exit right after
    /// it then finds the save, wherever it runs. `None` once the exit has begun:
    /// the dictation must not commit.
    pub fn begin(&self) -> Option<PendingSave<'_>> {
        let mut state = self.lock();
        if state.closed {
            return None;
        }
        state.count += 1;
        Some(PendingSave(self))
    }

    fn close(&self) {
        self.lock().closed = false;
    }

    pub(crate) fn reopen(&self) {
        self.lock().closed = false;
    }

    fn wait(&self, max: Duration) -> bool {
        let (state, _) = self
            .done
            .wait_timeout_while(self.lock(), max, |state| state.count > 0)
            .unwrap_or_else(|e| e.into_inner());
        state.count == 0
    }
}

impl Drop for PendingSave<'_> {
    fn drop(&mut self) {
        self.0.lock().count -= 1;
        self.0.done.notify_all();
    }
}

/// Call last before the process ends; a second call changes nothing. Runs on the main thread: nothing it waits
/// for may need that thread.
pub fn prepare(app: &AppHandle) {
    let Some(rm) = app.try_state::<Arc<AudioRecordingManager>>() else {
        return;
    };
    if !drain(rm.system_mute(), &PENDING_SAVES, EXIT_MAX_WAIT) {
        warn!("Exiting after {EXIT_MAX_WAIT:?} with the system audio or History not settled");
    }
}

/// Undoes [`prepare`] when the app keeps running after all.
pub fn resume(app: &AppHandle) {
    PENDING_SAVES.reopen();
    if let Some(rm) = app.try_state::<Arc<AudioRecordingManager>>() {
        rm.system_mute().reopen();
    }
}

/// `false` if something is still running after `max`.
pub(crate) fn drain(mute: &SystemMute, saves: &PendingSaves, max: Duration) -> bool {
    let deadline = Instant::now() + max;
    saves.close();
    mute.close();
    let saved = saves.wait(max);
    let unmuted = mute.wait_unmuted(deadline.saturating_duration_since(Instant::now()));
    saved && unmuted
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::managers::history::tests::{save_dictation, setup_conn};
    use std::sync::mpsc;

    const LONG: Duration = Duration::from_secs(5);

    /// #143 review: quit right after a cancel.
    #[test]
    fn exit_waits_for_the_unmute_but_not_for_ever() {
        let (began_tx, began) = mpsc::channel();
        let (go_on, held) = mpsc::channel::<()>();
        let mute = SystemMute::new(move |m| {
            let _ = began_tx.send(m);
            if !m {
                let _ = held.recv();
            }
        });
        let saves = PendingSaves::new();
        mute.set(true);
        assert!(began.recv().unwrap());
        mute.set(false);
        assert!(
            !drain(&mute, &saves, Duration::from_millis(20)),
            "the unmute has not run"
        );
        drop(go_on);
        assert!(drain(&mute, &saves, LONG));
        assert_eq!(began.try_iter().collect::<Vec<_>>(), [false]);
    }

    /// #143 review: quit while recording, muted, without a cancel.
    #[test]
    fn exit_while_muted_unmutes_and_allows_no_new_mute() {
        let (ran_tx, ran) = mpsc::channel();
        let mute = SystemMute::new(move |m| ran_tx.send(m).unwrap());
        let saves = PendingSaves::new();
        mute.set(true);
        assert!(ran.recv().unwrap());
        assert!(drain(&mute, &saves, LONG));
        mute.set(true);
        assert!(drain(&mute, &saves, LONG));
        assert_eq!(ran.try_iter().collect::<Vec<_>>(), [false]);

        // The update did not install: the dictation that asked meanwhile mutes.
        mute.reopen();
        assert_eq!(ran.recv_timeout(LONG), Ok(true));
    }

    /// #143 review: quit right after a paste, its WAV published but its row not
    /// inserted yet.
    #[test]
    fn exit_waits_for_a_committed_save() {
        let saves = PendingSaves::new();
        let mute = SystemMute::new(|_| {});
        let dir = tempfile::TempDir::new().unwrap();
        let wav = dir.path().join("dictus-7.wav");
        let conn = Mutex::new(setup_conn());
        let (wav, conn) = (&wav, &conn);
        let (published_tx, published) = mpsc::channel();
        let (go_on, held) = mpsc::channel::<()>();
        std::thread::scope(|s| {
            let saving = saves.begin().unwrap();
            s.spawn(move || {
                let _saving = saving;
                std::fs::write(wav, b"RIFFfake").unwrap();
                published_tx.send(()).unwrap();
                let _ = held.recv();
                save_dictation(&conn.lock().unwrap(), "dictus-7.wav".into(), || Ok(())).unwrap();
            });
            published.recv().unwrap();
            let waited = !drain(&mute, &saves, Duration::ZERO);
            drop(go_on);
            assert!(waited, "exited before the row was inserted");
            assert!(drain(&mute, &saves, LONG));
            let rows: i64 = conn
                .lock()
                .unwrap()
                .query_row("SELECT COUNT(*) FROM transcription_history", [], |r| {
                    r.get(0)
                })
                .unwrap();
            assert_eq!(rows, 1);
            assert!(wav.exists());
        });
    }
}
