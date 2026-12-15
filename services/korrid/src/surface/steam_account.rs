//! Steam's entry in `SurfaceModel.accountSignIns` (ADR 0083, ADR 0089): the
//! current person's Steam sign-in, the QR flow, sign-out, and the wait of a
//! launch that needs a sign-in. Every action runs through `RunAction`.
//!
//! The facts come from korrid through `SteamEngineAccess`; the effects are
//! job-mode hosts. A launch on the engine runner with no sign-in waits here
//! (`forGame` set), continues after the sign-in, and stops on Cancel.
use std::{
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc, Mutex,
    },
    time::{Duration, Instant},
};

use korri_surface_treaty::{SurfaceAccountSignIn, SurfaceAccountState};

use super::{acquisition_gate::Step, Notify};
use crate::steam_engine::{
    account::{self, Account},
    availability::Unavailable,
    host::HostPlan,
    jobs::{JobHost, JobRunner},
    protocol::{Command, Event},
};

/// Steam's entry id. Opaque to a surface; the plugin's published id.
pub const ID: &str = "@korri:steam";
const TITLE: &str = "Steam";
/// ADR 0083: Korri offers the Steam sign-in during setup.
const OFFER: &str = "Steam: play the games in your Steam library";

/// What korrid knows about the engine runner for the current person.
pub enum SteamFacts {
    /// No engine runner is installed and enabled: no Steam account entry.
    Absent,
    Unavailable(Unavailable),
    Ready {
        plan: HostPlan,
        runner: JobRunner,
    },
}

/// korrid's side, read in process (no surface request and no RPC).
pub trait SteamEngineAccess: Send + Sync {
    /// Blocking: reads the plugin registry, the artifacts and the person.
    fn facts(&self) -> SteamFacts;
    /// Blocking: whether this game's launch route is the engine runner.
    fn runs_on_engine(&self, game_id: &str, runner_id: Option<&str>) -> bool;
    /// Make the client runner the selected runner of the system `steam`, with
    /// Korri's runner selection at system scope, and queue whatever it needs.
    fn use_client_runner(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>>;
    /// Blocking: the engine runner's artifacts (its engine package, Proton,
    /// FEX), to queue before a first sign-in.
    fn engine_artifacts(&self) -> Vec<String>;
    /// True once after the launch sync of this game (korrid's id) found a
    /// Steam Cloud conflict and korrid wrote the split.
    fn take_conflict(&self, game_id: &str) -> bool;
    /// Cheap: what decides whether an engine runner is here (the enabled
    /// Steam package and whether it carries the engine host). A change means
    /// the account is read again.
    fn presence(&self) -> String;
    /// Cheap: a launch sync of this device that waits for the person,
    /// because another device's save has not finished uploading.
    fn cloud_question(&self) -> Option<crate::steam_engine::sessions::CloudQuestion> {
        None
    }
    /// Blocking: send the person's answer to that launch's host.
    fn answer_cloud(
        &self,
        _launch_id: &str,
        _appid: u32,
        _answer: crate::steam_engine::protocol::Answer,
    ) -> Result<(), String> {
        Err("no Steam engine session on this device".into())
    }
}

/// A QR session lasts at most this long; Steam rotates the code inside it.
const SIGN_IN_LIMIT: Duration = Duration::from_secs(15 * 60);
/// The status job and sign-out wait at most this long for the host.
const STATUS_LIMIT: Duration = Duration::from_secs(60);
const POLL: Duration = Duration::from_millis(200);
/// A sign-in waits this long for a job host that is ending (its shutdown
/// grace, 40 s while the engine saves a login, and a little more).
const JOB_END_WAIT: Duration = Duration::from_secs(45);
/// How often the Steam package's presence is read (one small file).
const PRESENCE_POLL: Duration = Duration::from_secs(2);
/// The engine package (48 MB) and Proton download before a first sign-in.
const PACKAGE_LIMIT: Duration = Duration::from_secs(30 * 60);
/// A status job that ended before it answered says nothing about the
/// sign-in (at boot the engine host can fail). korrid asks again after
/// this, doubling each time up to `CHECK_RETRY_MAX`.
const CHECK_RETRY_FIRST: Duration = Duration::from_secs(5);
const CHECK_RETRY_MAX: Duration = Duration::from_secs(5 * 60);
/// Unanswered checks shown as "Checking" before the entry says that Korri
/// could not check.
const QUIET_CHECKS: u32 = 3;

/// When korrid asks a job host again after a status job got no answer.
#[derive(Clone, Copy, Debug)]
struct CheckRetry {
    first: Duration,
    max: Duration,
}

impl Default for CheckRetry {
    fn default() -> Self {
        Self {
            first: CHECK_RETRY_FIRST,
            max: CHECK_RETRY_MAX,
        }
    }
}

impl CheckRetry {
    /// The wait after `failures` unanswered checks (1 or more).
    fn after(self, failures: u32) -> Duration {
        self.first
            .saturating_mul(1 << failures.saturating_sub(1).min(16))
            .min(self.max)
    }
}

struct Pending {
    proceed: Step,
    abandon: Step,
}

#[derive(Default)]
struct Inner {
    /// `None` until the facts are read, and while no engine runner exists.
    account: Option<Account>,
    /// Set while a job host runs; storing true stops it.
    job: Option<Arc<AtomicBool>>,
    pending: Option<Pending>,
    /// Each refresh's number; an older refresh's retries stop.
    check: u64,
}

pub struct SteamAccount {
    korrid: super::korrid::Korrid,
    access: Option<Arc<dyn SteamEngineAccess>>,
    inner: Mutex<Inner>,
    notify: Notify,
    retry: CheckRetry,
}

impl SteamAccount {
    pub fn new(korrid: super::korrid::Korrid, notify: Notify) -> Arc<Self> {
        Arc::new(Self {
            access: korrid.steam_engine.clone(),
            korrid,
            inner: Mutex::new(Inner::default()),
            notify,
            retry: CheckRetry::default(),
        })
    }

    #[cfg(test)]
    fn with_retry(mut self: Arc<Self>, first: Duration, max: Duration) -> Arc<Self> {
        Arc::get_mut(&mut self).expect("not shared yet").retry = CheckRetry { first, max };
        self
    }

    fn lock(&self) -> std::sync::MutexGuard<'_, Inner> {
        self.inner.lock().expect("steam account poisoned")
    }

    /// A launch waits here for the person to sign in.
    pub fn waiting(&self) -> bool {
        self.lock().pending.is_some()
    }

    /// Steam's sign-in entry. Absent while no engine runner is here.
    pub fn snapshot(&self) -> Option<SurfaceAccountSignIn> {
        self.state().map(|state| SurfaceAccountSignIn {
            id: ID.into(),
            title: TITLE.into(),
            logo: None,
            offer: Some(OFFER.into()),
            state,
        })
    }

    fn state(&self) -> Option<SurfaceAccountState> {
        self.lock().account.as_ref().and_then(Account::surface)
    }

    fn set(&self, account: Option<Account>) {
        self.lock().account = account;
        (self.notify)();
    }

    /// Read the facts and, when the runner can run, ask a job host who is
    /// signed in. Called at start, when plugins change and on Check again.
    /// A check that gets no answer is asked again with backoff; it never
    /// turns into a sign-in prompt (see `check`).
    pub fn refresh(self: &Arc<Self>) -> bool {
        let Some(access) = self.access.clone() else {
            return true;
        };
        let check = {
            let mut inner = self.lock();
            if inner.job.is_some() {
                return false;
            }
            inner.check += 1;
            inner.check
        };
        let this = Arc::clone(self);
        tokio::spawn(async move { this.check(access, check).await });
        true
    }

    /// One refresh: status jobs until one answers, the facts change, or a
    /// newer refresh or a sign-in takes over.
    async fn check(self: Arc<Self>, access: Arc<dyn SteamEngineAccess>, check: u64) {
        let mut failures = 0;
        loop {
            let (this, access) = (Arc::clone(&self), Arc::clone(&access));
            let answered = tokio::task::spawn_blocking(move || this.check_once(access.as_ref()))
                .await
                .unwrap_or(true);
            if answered {
                return;
            }
            failures += 1;
            let wait = self.retry.after(failures);
            eprintln!(
                "korrid steam account: no answer from the status check ({failures}); asking again in {} s",
                wait.as_secs_f32()
            );
            if failures >= QUIET_CHECKS {
                let mut inner = self.lock();
                if inner.check == check && matches!(inner.account, Some(Account::Checking)) {
                    inner.account = Some(Account::Unknown);
                    drop(inner);
                    (self.notify)();
                }
            }
            tokio::time::sleep(wait).await;
            let inner = self.lock();
            if inner.check != check || !inner.account.as_ref().is_some_and(Account::unanswered) {
                return;
            }
        }
    }

    /// Read the facts and run one status job. False only when the job ended
    /// before it said who is signed in.
    fn check_once(self: &Arc<Self>, access: &dyn SteamEngineAccess) -> bool {
        match access.facts() {
            SteamFacts::Absent => self.set(None),
            SteamFacts::Unavailable(reason) => self.set(Some(Account::Problem {
                problem: account::Problem::Unavailable(reason),
            })),
            SteamFacts::Ready { plan, runner } => {
                if self.lock().account.is_none() {
                    self.set(Some(Account::Checking));
                }
                self.run(plan, runner, None, STATUS_LIMIT, |account| {
                    !account.unanswered()
                });
                let inner = self.lock();
                // Another job (a sign-in) owns the account now.
                return inner.job.is_some()
                    || !inner.account.as_ref().is_some_and(Account::unanswered);
            }
        }
        true
    }

    /// A launch of this game hit a Steam Cloud conflict just now.
    pub fn take_conflict(&self, game_id: &str) -> bool {
        self.access
            .as_ref()
            .is_some_and(|access| access.take_conflict(game_id))
    }

    /// Read the account now, and again whenever the Steam package or its
    /// engine runner is installed, enabled or disabled (ADR 0083).
    pub fn start(self: &Arc<Self>) {
        let Some(access) = self.access.clone() else {
            return;
        };
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let mut seen: Option<String> = None;
            loop {
                let reader = Arc::clone(&access);
                if let Ok(now) = tokio::task::spawn_blocking(move || reader.presence()).await {
                    // A read waits while a sign-in job runs; it is tried again.
                    if seen.as_ref() != Some(&now) && this.refresh() {
                        seen = Some(now);
                    }
                }
                tokio::time::sleep(PRESENCE_POLL).await;
            }
        });
    }

    /// Run one job host until `done` holds for the account, the limit, or a
    /// stop. Publishes each state on the way.
    fn run(
        self: &Arc<Self>,
        plan: HostPlan,
        runner: JobRunner,
        command: Option<Command>,
        limit: Duration,
        done: impl Fn(&Account) -> bool,
    ) {
        let stop = Arc::new(AtomicBool::new(false));
        {
            let mut inner = self.lock();
            if inner.job.is_some() {
                return;
            }
            inner.job = Some(Arc::clone(&stop));
        }
        let outcome = (|| -> Result<(), ()> {
            let mut host: JobHost = runner.start_after_session(&plan, &stop).map_err(|error| {
                eprintln!("korrid steam account: job host did not start: {error}");
            })?;
            if let Some(command) = command {
                host.send(command).map_err(|error| {
                    eprintln!("korrid steam account: job host took no command: {error}");
                })?;
            }
            let deadline = Instant::now() + limit;
            let unit = host.unit();
            let end = |host: JobHost| {
                let end = host.stop();
                eprintln!("korrid steam account: job host {unit} ended: {end}");
            };
            loop {
                for event in host.poll() {
                    let next = {
                        let inner = self.lock();
                        inner
                            .account
                            .clone()
                            .unwrap_or(Account::Checking)
                            .apply(&event)
                    };
                    match &event {
                        // The account name stays out of the journal.
                        Event::SignedIn { .. } => {
                            eprintln!("korrid steam account: signed in ({unit})")
                        }
                        Event::SignedOut { reason } => eprintln!(
                            "korrid steam account: signed out ({unit}): {}",
                            reason.as_deref().unwrap_or("no reason given")
                        ),
                        _ => {}
                    }
                    let finished = done(&next);
                    self.set(Some(next));
                    if finished {
                        end(host);
                        return Ok(());
                    }
                    if matches!(event, Event::Phase { ref phase } if phase == "stopped") {
                        end(host);
                        return Err(());
                    }
                }
                if stop.load(Ordering::SeqCst) {
                    end(host);
                    return Ok(());
                }
                if Instant::now() >= deadline || !host.running() {
                    eprintln!(
                        "korrid steam account: job host {} before it answered",
                        if host.running() {
                            "ran out of time"
                        } else {
                            "ended"
                        }
                    );
                    end(host);
                    return Err(());
                }
                std::thread::sleep(POLL);
            }
        })();
        let cancelled = stop.load(Ordering::SeqCst);
        let (next, pending) = {
            let mut inner = self.lock();
            inner.job = None;
            let current = inner.account.clone().unwrap_or(Account::Checking);
            let next = match (&outcome, cancelled) {
                (_, true) => Account::SignedOut,
                (Err(()), false) if !done(&current) => match current {
                    // A status job that never answered says nothing about
                    // the sign-in: still unknown, and `check` asks again.
                    Account::Checking | Account::Unknown => current,
                    other => Account::Problem {
                        problem: account::Problem::SignIn {
                            for_game: other.for_game().map(str::to_owned),
                        },
                    },
                },
                _ => current,
            };
            let pending = match &next {
                Account::SignedIn { .. } | Account::SignedOut | Account::Problem { .. } => {
                    inner.pending.take()
                }
                _ => None,
            };
            (next, pending)
        };
        let signed_in = next.signed_in();
        self.set(Some(next));
        if let Some(pending) = pending {
            if signed_in {
                (pending.proceed)()
            } else {
                (pending.abandon)()
            }
        }
    }

    /// A job that has already answered may still be ending (its host shuts
    /// down and the engine writes its stores). True once none runs.
    async fn job_ended(&self) -> bool {
        let deadline = Instant::now() + JOB_END_WAIT;
        while self.lock().job.is_some() {
            if Instant::now() >= deadline {
                return false;
            }
            tokio::time::sleep(POLL).await;
        }
        true
    }

    fn sign_in(self: &Arc<Self>, for_game: Option<String>) {
        let Some(access) = self.access.clone() else {
            return;
        };
        let this = Arc::clone(self);
        let korrid = self.korrid.clone();
        tokio::spawn(async move {
            if !this.job_ended().await {
                eprintln!("korrid steam account: sign-in not started: a job host still runs");
                return;
            }
            this.set(Some(Account::Starting {
                for_game: for_game.clone(),
            }));
            // The pinned engine package comes first, through korrid's queue.
            let mut facts = {
                let access = Arc::clone(&access);
                tokio::task::spawn_blocking(move || access.facts()).await
            };
            if matches!(
                facts,
                Ok(SteamFacts::Unavailable(Unavailable::PackageNotDownloaded))
            ) {
                let wanted = {
                    let access = Arc::clone(&access);
                    tokio::task::spawn_blocking(move || access.engine_artifacts())
                        .await
                        .unwrap_or_default()
                };
                let _ = korrid.acquisition_start(wanted).await;
                let deadline = Instant::now() + PACKAGE_LIMIT;
                while matches!(
                    facts,
                    Ok(SteamFacts::Unavailable(Unavailable::PackageNotDownloaded))
                ) && Instant::now() < deadline
                    && this.lock().account.as_ref().is_some_and(|a| {
                        a.for_game() == for_game.as_deref() && matches!(a, Account::Starting { .. })
                    })
                {
                    tokio::time::sleep(Duration::from_secs(1)).await;
                    let access = Arc::clone(&access);
                    facts = tokio::task::spawn_blocking(move || access.facts()).await;
                }
            }
            let Ok(facts) = facts else { return };
            tokio::task::spawn_blocking(move || this.after_facts(facts));
        });
    }

    fn after_facts(self: &Arc<Self>, facts: SteamFacts) {
        let this = self;
        match facts {
            SteamFacts::Ready { plan, runner } => this.run(
                plan,
                runner,
                Some(Command::SignInQr),
                SIGN_IN_LIMIT,
                |account| matches!(account, Account::SignedIn { .. } | Account::Problem { .. }),
            ),
            SteamFacts::Unavailable(reason) => {
                eprintln!("korrid steam account: sign-in not started: {reason:?}");
                this.set(Some(Account::Problem {
                    problem: account::Problem::Unavailable(reason),
                }));
                if let Some(pending) = this.lock().pending.take() {
                    (pending.abandon)();
                }
            }
            SteamFacts::Absent => {
                eprintln!("korrid steam account: sign-in not started: no Steam engine runner");
                this.set(None)
            }
        }
    }

    fn sign_out(self: &Arc<Self>) {
        let Some(access) = self.access.clone() else {
            return;
        };
        let this = Arc::clone(self);
        tokio::task::spawn_blocking(move || {
            if let SteamFacts::Ready { plan, runner } = access.facts() {
                this.run(
                    plan,
                    runner,
                    Some(Command::SignOut),
                    STATUS_LIMIT,
                    |account| matches!(account, Account::SignedOut),
                );
            }
        });
    }

    /// A launch waits here when its route is the engine runner and nobody
    /// is signed in. Any other launch goes straight on.
    pub fn gate(
        self: &Arc<Self>,
        game_id: String,
        title: String,
        runner_id: Option<String>,
        proceed: Step,
        abandon: Step,
    ) {
        let Some(access) = self.access.clone() else {
            return proceed();
        };
        let this = Arc::clone(self);
        tokio::spawn(async move {
            let engine = {
                let access = Arc::clone(&access);
                tokio::task::spawn_blocking(move || {
                    access.runs_on_engine(&game_id, runner_id.as_deref())
                })
                .await
                .unwrap_or(false)
            };
            // The account a job reports is final only once its host ended;
            // the ending job would also take this launch's pending steps.
            if engine && !this.job_ended().await {
                eprintln!("korrid steam account: launch not gated: a job host still runs");
                return abandon();
            }
            let wait = engine
                && matches!(
                    this.lock().account,
                    Some(
                        Account::SignedOut
                            | Account::Checking
                            | Account::Unknown
                            | Account::Problem {
                                problem: account::Problem::SignIn { .. }
                            }
                    )
                );
            if !wait {
                // Signed in, or unavailable: korrid's launch says which.
                return proceed();
            }
            this.lock().pending = Some(Pending { proceed, abandon });
            this.sign_in(Some(title));
        });
    }

    /// A published `steam-account:` action. True when it is one.
    pub fn act(self: &Arc<Self>, id: &str) -> bool {
        match id {
            account::SIGN_IN | account::RETRY => {
                let for_game = self
                    .lock()
                    .account
                    .as_ref()
                    .and_then(Account::for_game)
                    .map(str::to_owned);
                self.sign_in(for_game);
            }
            account::CANCEL => {
                let (job, pending) = {
                    let mut inner = self.lock();
                    (inner.job.clone(), inner.pending.take())
                };
                match job {
                    Some(stop) => stop.store(true, Ordering::SeqCst),
                    None => self.set(Some(Account::SignedOut)),
                }
                if let Some(pending) = pending {
                    (pending.abandon)();
                }
            }
            account::SIGN_OUT => self.sign_out(),
            account::CHECK => {
                if self.lock().account == Some(Account::Unknown) {
                    self.set(Some(Account::Checking));
                }
                if !self.refresh() {
                    eprintln!("korrid steam account: check not started: a job host still runs");
                }
            }
            account::USE_CLIENT => {
                let Some(access) = self.access.clone() else {
                    return true;
                };
                let this = Arc::clone(self);
                tokio::spawn(async move {
                    match access.use_client_runner().await {
                        Ok(()) => this.set(Some(Account::Problem {
                            problem: account::Problem::ClientChosen,
                        })),
                        Err(error) => {
                            eprintln!("korrid steam account: client runner not chosen: {error}")
                        }
                    }
                });
            }
            _ => return false,
        }
        true
    }
}

#[cfg(test)]
#[path = "steam_account_tests.rs"]
mod tests;
