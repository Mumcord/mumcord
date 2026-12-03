//! Runs the Windows and macOS speech APIs on a thread of their own. Their objects are bound to
//! the thread that made them, and their calls block; the async side only waits for answers,
//! each with a timeout. A thread that stops answering is left behind and a new one is started
//! on the next request.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::time::{Duration, Instant};

use tokio::sync::{oneshot, watch};

use crate::{Availability, CALL_TIMEOUT, Outcome, SPEAK_TIMEOUT, Unavailable, Utterance, timed};

#[cfg(target_os = "macos")]
type Os = crate::macos::AvSpeech;
#[cfg(target_os = "windows")]
type Os = crate::windows::WinRtSpeech;

/// How often the speech thread looks whether speaking ended or was stopped.
const POLL: Duration = Duration::from_millis(20);
/// Time the system gets to report "speaking" after an utterance was handed over.
const START_GRACE: Duration = Duration::from_secs(2);

/// One system speech API, used on its own thread only.
pub(crate) trait Platform: Sized {
    fn open() -> Result<Self, Unavailable>;
    fn voices(&mut self) -> Availability;
    /// Starts speaking `utterance` and returns at once.
    fn start(&mut self, utterance: &Utterance) -> Result<(), Unavailable>;
    /// Whether the utterance is still playing.
    fn speaking(&mut self) -> bool;
    fn stop(&mut self);
}

enum Job {
    Check(oneshot::Sender<Availability>),
    Speak(Utterance, Arc<AtomicBool>, oneshot::Sender<Outcome>),
}

#[derive(Default)]
pub(crate) struct Native {
    thread: Option<mpsc::Sender<Job>>,
}

impl Native {
    fn send(&mut self, job: Job) -> Result<(), Unavailable> {
        let thread = self.thread.get_or_insert_with(spawn);
        thread.send(job).map_err(|_| {
            self.thread = None;
            Unavailable::NotResponding
        })
    }

    pub(crate) async fn check(&mut self) -> Availability {
        let (tx, rx) = oneshot::channel();
        self.send(Job::Check(tx))?;
        let result = timed(async { rx.await.unwrap_or(Err(Unavailable::NotResponding)) }).await;
        if result == Err(Unavailable::NotResponding) {
            self.thread = None;
        }
        result
    }

    pub(crate) async fn speak(
        &mut self,
        utterance: &Utterance,
        stop: &mut watch::Receiver<u64>,
    ) -> Outcome {
        let (tx, mut rx) = oneshot::channel();
        let stopped = Arc::new(AtomicBool::new(false));
        if let Err(reason) = self.send(Job::Speak(utterance.clone(), stopped.clone(), tx)) {
            return Outcome::Failed(reason);
        }
        let ended = async {
            tokio::select! {
                outcome = &mut rx => return outcome.ok(),
                _ = stop.changed() => stopped.store(true, Ordering::Relaxed),
            }
            tokio::time::timeout(CALL_TIMEOUT, rx)
                .await
                .ok()
                .and_then(Result::ok)
        };
        match tokio::time::timeout(SPEAK_TIMEOUT, ended).await {
            Ok(Some(outcome)) => outcome,
            _ => {
                self.thread = None;
                Outcome::Failed(Unavailable::NotResponding)
            }
        }
    }
}

fn spawn() -> mpsc::Sender<Job> {
    let (tx, rx) = mpsc::channel();
    let started = std::thread::Builder::new()
        .name("mumcord-speech".into())
        .spawn(move || serve(&rx));
    if let Err(error) = started {
        tracing::error!(%error, "starting the speech thread failed");
    }
    tx
}

fn serve(jobs: &mpsc::Receiver<Job>) {
    let mut os: Option<Os> = None;
    while let Ok(job) = jobs.recv() {
        let platform = match os.as_mut() {
            Some(platform) => Ok(platform),
            None => Os::open().map(|platform| os.insert(platform)),
        };
        match job {
            Job::Check(reply) => {
                let _ = reply.send(platform.and_then(Platform::voices));
            }
            Job::Speak(utterance, stopped, reply) => {
                let outcome = match platform {
                    Ok(platform) => speak(platform, &utterance, &stopped),
                    Err(reason) => Outcome::Failed(reason),
                };
                let _ = reply.send(outcome);
            }
        }
    }
}

fn speak(os: &mut Os, utterance: &Utterance, stopped: &AtomicBool) -> Outcome {
    if let Err(reason) = os.start(utterance) {
        return Outcome::Failed(reason);
    }
    let started = Instant::now();
    let mut heard = false;
    loop {
        std::thread::sleep(POLL);
        if stopped.load(Ordering::Relaxed) {
            os.stop();
            return Outcome::Stopped;
        }
        if os.speaking() {
            heard = true;
        } else if heard || started.elapsed() > START_GRACE {
            return Outcome::Finished;
        }
    }
}
