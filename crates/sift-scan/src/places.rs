//! Who is being checked right now.
//!
//! Every site is its own task and all of them are spawned at once; what bounds
//! the scan is the number of places an engine has (`concurrency`). The engines
//! hold that limit themselves, but silently: a caller cannot tell a request
//! that is out from one still waiting its turn. So the orchestrator holds the
//! same limit in front of the engine and says who was let in
//! (`site_started`) and who had to queue again (`site_waiting`).
//!
//! The two limits are equal, so the engine's own never makes anyone wait, and
//! both are first come, first served, so the order sites are checked in is
//! what it was without this.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

use futures::future::BoxFuture;
use tokio::sync::{Semaphore, SemaphorePermit, mpsc};

use crate::events::WaitReason;
use crate::fetch::{FetchResult, Fetcher};

/// A started engine and its places.
#[derive(Clone)]
pub struct Engine {
    pub fetcher: Arc<dyn Fetcher>,
    places: Arc<Semaphore>,
}

impl Engine {
    pub fn new(fetcher: Arc<dyn Fetcher>, places: usize) -> Self {
        Self {
            fetcher,
            places: Arc::new(Semaphore::new(places.max(1))),
        }
    }
}

/// One step of one site's check, on its way to the event stream.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum SiteStep {
    Started { site: String, limit: Duration },
    Waiting { site: String, reason: WaitReason },
}

pub type StepSender = mpsc::UnboundedSender<SiteStep>;

/// One site's own view of what it is doing, shared by every engine it uses.
pub struct SiteWatch {
    site: String,
    steps: StepSender,
    started: AtomicBool,
    /// Whether the last request ran out of time (`WaitReason`).
    timed_out: AtomicBool,
}

impl SiteWatch {
    pub fn new(site: String, steps: StepSender) -> Self {
        Self {
            site,
            steps,
            started: AtomicBool::new(false),
            timed_out: AtomicBool::new(false),
        }
    }

    /// This site's requests through `engine`, each one announced.
    pub fn on<'a>(&'a self, engine: &'a Engine) -> Placed<'a> {
        Placed {
            engine,
            watch: Some(self),
        }
    }
}

/// An engine behind its places. Without a watch (the canary's question about
/// another username) a request takes a place like any other, unannounced.
pub struct Placed<'a> {
    engine: &'a Engine,
    watch: Option<&'a SiteWatch>,
}

impl<'a> Placed<'a> {
    pub fn unannounced(engine: &'a Engine) -> Self {
        Self {
            engine,
            watch: None,
        }
    }

    async fn place(&self, limit: Duration) -> Option<SemaphorePermit<'_>> {
        let places = &self.engine.places;
        let Some(watch) = self.watch else {
            return places.acquire().await.ok();
        };
        // Free at once: nobody is queueing, so the site never waited.
        let permit = match places.try_acquire() {
            Ok(permit) => Some(permit),
            Err(_) => {
                if watch.started.load(Ordering::Relaxed) {
                    let reason = if watch.timed_out.load(Ordering::Relaxed) {
                        WaitReason::Timeout
                    } else {
                        WaitReason::SecondLook
                    };
                    let _ = watch.steps.send(SiteStep::Waiting {
                        site: watch.site.clone(),
                        reason,
                    });
                }
                places.acquire().await.ok()
            }
        };
        watch.started.store(true, Ordering::Relaxed);
        let _ = watch.steps.send(SiteStep::Started {
            site: watch.site.clone(),
            limit,
        });
        permit
    }

    fn note(&self, result: &FetchResult) {
        if let Some(watch) = self.watch {
            let timed_out = matches!(result, Err(fail) if fail.is_timeout());
            watch.timed_out.store(timed_out, Ordering::Relaxed);
        }
    }
}

impl Fetcher for Placed<'_> {
    fn fixed_transport(&self) -> Option<&'static str> {
        self.engine.fetcher.fixed_transport()
    }

    fn fetch_page<'a>(
        &'a self,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
    ) -> BoxFuture<'a, FetchResult> {
        Box::pin(async move {
            let _place = self.place(timeout).await;
            let result = self.engine.fetcher.fetch_page(url, headers, timeout).await;
            self.note(&result);
            result
        })
    }

    fn fetch_api<'a>(
        &'a self,
        method: &'a str,
        url: &'a str,
        headers: &'a [(String, String)],
        timeout: Duration,
        payload: Option<&'a str>,
    ) -> BoxFuture<'a, FetchResult> {
        Box::pin(async move {
            let _place = self.place(timeout).await;
            let result = self
                .engine
                .fetcher
                .fetch_api(method, url, headers, timeout, payload)
                .await;
            self.note(&result);
            result
        })
    }

    fn close(&self) -> BoxFuture<'_, Result<(), String>> {
        self.engine.fetcher.close()
    }

    fn is_gone(&self) -> BoxFuture<'_, bool> {
        self.engine.fetcher.is_gone()
    }
}
