use tokio::sync::mpsc;

use std::time::Duration;

const MAIN_THREAD_QUEUE: usize = 16;
pub(crate) const MAIN_THREAD_TIMEOUT: Duration = Duration::from_secs(2);

trait MainThreadJob: Send {
    fn is_cancelled(&self) -> bool;
    fn run(self: Box<Self>);
}

#[cfg_attr(
    not(any(target_os = "windows", target_os = "macos")),
    expect(
        dead_code,
        reason = "jobs run on the main thread only on windows and macos"
    )
)]
struct PendingJob<T, F> {
    reply_tx: tokio::sync::oneshot::Sender<T>,
    job: F,
}

impl<T, F> MainThreadJob for PendingJob<T, F>
where
    T: Send,
    F: FnOnce() -> T + Send,
{
    fn is_cancelled(&self) -> bool {
        self.reply_tx.is_closed()
    }

    fn run(self: Box<Self>) {
        let this = *self;
        #[expect(
            clippy::let_underscore_must_use,
            reason = "the requester may stop waiting for the reply"
        )]
        let _ = this.reply_tx.send((this.job)());
    }
}

pub struct MainThreadHost {
    jobs: mpsc::Receiver<Box<dyn MainThreadJob>>,
}

#[derive(Clone)]
pub struct MainThreadLink {
    #[cfg_attr(
        not(any(target_os = "windows", target_os = "macos")),
        expect(
            dead_code,
            reason = "jobs run on the main thread only on windows and macos"
        )
    )]
    jobs: mpsc::Sender<Box<dyn MainThreadJob>>,
    #[cfg_attr(
        not(any(target_os = "windows", target_os = "macos")),
        expect(
            dead_code,
            reason = "jobs run on the main thread only on windows and macos"
        )
    )]
    timeout: Duration,
    #[cfg(feature = "test-support")]
    offline: bool,
}

pub fn main_thread_channel() -> (MainThreadHost, MainThreadLink) {
    main_thread_channel_with_timeout(MAIN_THREAD_TIMEOUT)
}

pub(crate) fn main_thread_channel_with_timeout(
    timeout: Duration,
) -> (MainThreadHost, MainThreadLink) {
    let (tx, rx) = mpsc::channel(MAIN_THREAD_QUEUE);
    (
        MainThreadHost { jobs: rx },
        MainThreadLink {
            jobs: tx,
            timeout,
            #[cfg(feature = "test-support")]
            offline: false,
        },
    )
}

#[cfg(feature = "test-support")]
impl MainThreadLink {
    pub(crate) fn offline() -> Self {
        let (_, mut link) = main_thread_channel();
        link.offline = true;
        link
    }

    pub(crate) fn is_offline(&self) -> bool {
        self.offline
    }
}

impl MainThreadHost {
    pub async fn run(mut self) {
        while let Some(job) = self.jobs.recv().await {
            if !job.is_cancelled() {
                job.run();
            }
        }
    }
}

#[cfg(any(target_os = "windows", target_os = "macos"))]
impl MainThreadLink {
    pub(crate) async fn run<T: Send + 'static>(
        &self,
        job: impl FnOnce() -> T + Send + 'static,
    ) -> Result<T, crate::error::HotkeyError> {
        use crate::error::HotkeyError;

        let (reply_tx, reply_rx) = tokio::sync::oneshot::channel();
        let boxed: Box<dyn MainThreadJob> = Box::new(PendingJob { reply_tx, job });
        let round_trip = async {
            self.jobs
                .send(boxed)
                .await
                .map_err(|_| HotkeyError::MainThreadUnavailable)?;
            reply_rx
                .await
                .map_err(|_| HotkeyError::MainThreadUnavailable)
        };
        tokio::time::timeout(self.timeout, round_trip)
            .await
            .map_err(|_| HotkeyError::MainThreadUnavailable)?
    }
}

#[cfg(all(test, any(target_os = "windows", target_os = "macos")))]
mod tests {
    use super::*;
    use crate::error::HotkeyError;

    const SHORT_DEADLINE: Duration = Duration::from_millis(20);

    mod link {
        use super::*;

        #[test]
        fn runs_job_on_host_thread() {
            let (host, link) = main_thread_channel();
            let (host_thread_tx, host_thread_rx) = std::sync::mpsc::channel();
            let host_thread = std::thread::spawn(move || {
                host_thread_tx.send(std::thread::current().id()).unwrap();
                tokio::runtime::Builder::new_current_thread()
                    .build()
                    .unwrap()
                    .block_on(host.run());
            });
            let host_thread_id = host_thread_rx.recv().unwrap();

            let ran_on = tokio::runtime::Builder::new_current_thread()
                .enable_time()
                .build()
                .unwrap()
                .block_on(link.run(|| std::thread::current().id()))
                .unwrap();

            assert_eq!(ran_on, host_thread_id);
            drop(link);
            host_thread.join().unwrap();
        }

        #[tokio::test]
        async fn fails_job_when_host_dropped() {
            let (host, link) = main_thread_channel();
            drop(host);

            let outcome = link.run(|| ()).await;

            assert!(matches!(outcome, Err(HotkeyError::MainThreadUnavailable)));
        }

        #[tokio::test]
        async fn fails_job_at_deadline_when_host_idle() {
            let (_host, link) = main_thread_channel_with_timeout(SHORT_DEADLINE);

            let outcome = link.run(|| ()).await;

            assert!(matches!(outcome, Err(HotkeyError::MainThreadUnavailable)));
        }

        #[tokio::test]
        async fn skips_timed_out_job_when_host_catches_up() {
            let (host, link) = main_thread_channel_with_timeout(SHORT_DEADLINE);
            let ran = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));

            let outcome = link
                .run({
                    let ran = std::sync::Arc::clone(&ran);
                    move || ran.store(true, std::sync::atomic::Ordering::SeqCst)
                })
                .await;
            assert!(matches!(outcome, Err(HotkeyError::MainThreadUnavailable)));

            drop(link);
            host.run().await;

            assert!(
                !ran.load(std::sync::atomic::Ordering::SeqCst),
                "a register the caller already reported as failed still reached the OS"
            );
        }
    }
}
