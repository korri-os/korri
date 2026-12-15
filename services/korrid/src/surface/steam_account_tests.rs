use super::*;
use crate::steam_engine::host::{process_units::ProcessHostUnits, tests::script_host};

struct Access {
    plan: HostPlan,
    runner: JobRunner,
    engine: bool,
    chosen: Arc<AtomicBool>,
    presence: Arc<Mutex<String>>,
}

impl SteamEngineAccess for Access {
    fn facts(&self) -> SteamFacts {
        if self.presence.lock().unwrap().is_empty() {
            return SteamFacts::Absent;
        }
        SteamFacts::Ready {
            plan: self.plan.clone(),
            runner: self.runner.clone(),
        }
    }
    fn runs_on_engine(&self, _: &str, _: Option<&str>) -> bool {
        self.engine
    }
    fn use_client_runner(
        &self,
    ) -> std::pin::Pin<Box<dyn std::future::Future<Output = Result<(), String>> + Send + '_>> {
        self.chosen.store(true, Ordering::SeqCst);
        Box::pin(async { Ok(()) })
    }
    fn presence(&self) -> String {
        self.presence.lock().unwrap().clone()
    }
    fn take_conflict(&self, _: &str) -> bool {
        false
    }
    fn engine_artifacts(&self) -> Vec<String> {
        Vec::new()
    }
}

fn account(temp: &std::path::Path, body: &str, engine: bool) -> Arc<SteamAccount> {
    account_with(temp, body, engine).0
}

type Handles = (Arc<SteamAccount>, Arc<AtomicBool>, Arc<Mutex<String>>);

fn account_with(temp: &std::path::Path, body: &str, engine: bool) -> Handles {
    let chosen: Arc<AtomicBool> = Arc::default();
    let presence = Arc::new(Mutex::new(String::from("steam|true")));
    let launches = temp.join("launches");
    let access = Access {
        plan: HostPlan {
            host_program: script_host(temp, body),
            engine: temp.join("steamclient.so"),
            proton: None,
            account_root: temp.into(),
            device_name: None,
        },
        runner: JobRunner {
            units: Arc::new(ProcessHostUnits::new(&launches)),
            launches_root: launches,
            runtime_uid: unsafe { libc::geteuid() },
            live: Arc::default(),
            health: Arc::default(),
        },
        engine,
        chosen: Arc::clone(&chosen),
        presence: Arc::clone(&presence),
    };
    let korrid = super::super::korrid::Korrid::new(Arc::new(|_| {
        Box::pin(async { Err(super::super::korrid::Refusal::Unreachable("test".into())) })
    }))
    .with_steam_engine(Arc::new(access));
    (SteamAccount::new(korrid, Arc::new(|| {})), chosen, presence)
}

/// Steam refused the engine: the fallback chooses the client runner and
/// says so; nothing offers to switch back by itself.
#[tokio::test(flavor = "multi_thread")]
async fn the_fallback_chooses_the_client_runner() {
    let temp = tempfile::tempdir().unwrap();
    let (account, chosen, _) = account_with(temp.path(), QR_HOST, true);
    account.set(Some(Account::Problem {
        problem: account::Problem::Unavailable(Unavailable::EngineRefused { eresult: 7 }),
    }));
    assert!(account.act(account::USE_CLIENT));
    until(&account, |s| {
        matches!(s, Some(SurfaceAccountState::Problem { kicker, actions, .. })
                if kicker == "Steam games use the Steam client" && actions.is_empty())
    })
    .await;
    assert!(chosen.load(Ordering::SeqCst));
}

/// The account is read again when the Steam package or its engine runner
/// comes or goes, not only at start.
#[tokio::test(flavor = "multi_thread")]
async fn installing_or_disabling_the_engine_runner_reads_the_account_again() {
    let temp = tempfile::tempdir().unwrap();
    let (account, _, presence) = account_with(temp.path(), QR_HOST, true);
    *presence.lock().unwrap() = String::new();
    account.start();
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert_eq!(account.state(), None, "no engine runner, no Steam entry");
    *presence.lock().unwrap() = "steam|true".into();
    until(&account, |s| {
        matches!(s, Some(SurfaceAccountState::SignedOut { .. }))
    })
    .await;
    // One plugin-neutral entry (ADR 0089), offered in setup.
    let entry = account.snapshot().unwrap();
    assert_eq!(
        (entry.id.as_str(), entry.title.as_str(), entry.logo),
        (ID, "Steam", None)
    );
    assert_eq!(entry.offer.as_deref(), Some(OFFER));
    *presence.lock().unwrap() = String::new();
    until(&account, Option::is_none).await;
    assert_eq!(account.snapshot(), None);
}

async fn until(account: &SteamAccount, check: impl Fn(&Option<SurfaceAccountState>) -> bool) {
    let deadline = Instant::now() + Duration::from_secs(10);
    while !check(&account.state()) {
        assert!(Instant::now() < deadline, "{:?}", account.state());
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
}

/// A host with no saved login (it says `signed_out` at start); `signin-qr`
/// shows two codes, then signs in.
const QR_HOST: &str = r#"echo '{"event":"signed_out"}'
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    signin-qr) echo '{"event":"qr_code","challenge_url":"https://s.team/q/1/1"}'
               echo '{"event":"qr_refreshed","challenge_url":"https://s.team/q/1/2"}'
               sleep 1
               echo '{"event":"logon_state","state":4,"logged_on":true,"connected":true,"offline":false}'
               echo '{"event":"signed_in","account_name":"korri_player"}' ;;
    shutdown) exit 0 ;;
  esac
done"#;

#[tokio::test(flavor = "multi_thread")]
async fn a_launch_without_a_sign_in_waits_for_the_qr_and_then_goes_on() {
    let temp = tempfile::tempdir().unwrap();
    let account = account(temp.path(), QR_HOST, true);
    account.refresh();
    until(&account, |s| {
        matches!(s, Some(SurfaceAccountState::SignedOut { .. }))
    })
    .await;
    let proceeded = Arc::new(AtomicBool::new(false));
    let abandoned = Arc::new(AtomicBool::new(false));
    let (p, a) = (Arc::clone(&proceeded), Arc::clone(&abandoned));
    account.gate(
        "celeste".into(),
        "Celeste".into(),
        None,
        Arc::new(move || p.store(true, Ordering::SeqCst)),
        Arc::new(move || a.store(true, Ordering::SeqCst)),
    );
    until(&account, |s| {
            matches!(s, Some(SurfaceAccountState::Code { for_game: Some(game), .. }) if game == "Celeste")
        })
        .await;
    assert!(
        !proceeded.load(Ordering::SeqCst),
        "the launch waits for the sign-in"
    );
    until(&account, |s| {
            matches!(s, Some(SurfaceAccountState::SignedIn { account_name, .. }) if account_name == "korri_player")
        })
        .await;
    // The launch goes on once the job host has shut down, so the engine
    // has written the saved login before the game's own host reads it.
    let deadline = Instant::now() + Duration::from_secs(10);
    while !proceeded.load(Ordering::SeqCst) {
        assert!(Instant::now() < deadline, "the launch did not go on");
        tokio::time::sleep(Duration::from_millis(20)).await;
    }
    assert!(!abandoned.load(Ordering::SeqCst));
    assert_eq!(
        std::fs::read_dir(temp.path().join("launches"))
            .unwrap()
            .count(),
        0,
        "the job host is gone"
    );
}

#[tokio::test(flavor = "multi_thread")]
async fn cancel_stops_the_sign_in_and_the_launch_that_waited() {
    let temp = tempfile::tempdir().unwrap();
    let account = account(
        temp.path(),
        r#"exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    signin-qr) echo '{"event":"qr_code","challenge_url":"https://s.team/q/1/1"}' ;;
    shutdown) exit 0 ;;
  esac
done"#,
        true,
    );
    account.set(Some(Account::SignedOut));
    let abandoned = Arc::new(AtomicBool::new(false));
    let a = Arc::clone(&abandoned);
    account.gate(
        "g".into(),
        "Game".into(),
        None,
        Arc::new(|| panic!("a cancelled sign-in never launches")),
        Arc::new(move || a.store(true, Ordering::SeqCst)),
    );
    until(&account, |s| {
        matches!(s, Some(SurfaceAccountState::Code { .. }))
    })
    .await;
    assert!(account.act(account::CANCEL));
    until(&account, |s| {
        matches!(s, Some(SurfaceAccountState::SignedOut { .. }))
    })
    .await;
    assert!(abandoned.load(Ordering::SeqCst));
    assert!(!account.act("other"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_game_on_the_client_runner_never_waits() {
    let temp = tempfile::tempdir().unwrap();
    let account = account(temp.path(), QR_HOST, false);
    account.set(Some(Account::SignedOut));
    let proceeded = Arc::new(AtomicBool::new(false));
    let p = Arc::clone(&proceeded);
    account.gate(
        "g".into(),
        "Game".into(),
        None,
        Arc::new(move || p.store(true, Ordering::SeqCst)),
        Arc::new(|| {}),
    );
    tokio::time::sleep(Duration::from_millis(300)).await;
    assert!(proceeded.load(Ordering::SeqCst));
    assert!(matches!(
        account.state(),
        Some(SurfaceAccountState::SignedOut { .. })
    ));
}

/// A host that ends before it answers its first `fail` runs (the engine host
/// failing at boot), then signs in from the saved login.
fn flaky_host(temp: &std::path::Path, fail: u32) -> String {
    let count = temp.join("runs");
    format!(
        r#"n=$(cat '{count}' 2>/dev/null || echo 0)
echo $((n + 1)) > '{count}'
[ "$n" -lt {fail} ] && exit 0
echo '{{"event":"signed_in","account_name":"korri_player"}}'
exec 3<>"$fifo"
while read -r line <&3; do
  case "$line" in
    shutdown) exit 0 ;;
  esac
done"#,
        count = count.display()
    )
}

fn runs(temp: &std::path::Path) -> u32 {
    std::fs::read_to_string(temp.join("runs"))
        .map(|text| text.trim().parse().unwrap())
        .unwrap_or(0)
}

/// The 2026-12-15 asama boot: the job host ended before it answered. That
/// says nothing about the saved login, so no sign-in prompt shows; korrid
/// asks again and the next answer decides.
#[tokio::test(flavor = "multi_thread")]
async fn a_status_job_that_never_answered_is_asked_again_not_signed_out() {
    let temp = tempfile::tempdir().unwrap();
    let account = account(temp.path(), &flaky_host(temp.path(), 2), true)
        .with_retry(Duration::from_millis(50), Duration::from_millis(200));
    let seen = Arc::new(Mutex::new(Vec::new()));
    account.refresh();
    let deadline = Instant::now() + Duration::from_secs(20);
    loop {
        let state = account.state();
        if let Some(state) = &state {
            seen.lock().unwrap().push(state.clone());
        }
        if matches!(state, Some(SurfaceAccountState::SignedIn { .. })) {
            break;
        }
        assert!(Instant::now() < deadline, "{state:?}");
        tokio::time::sleep(Duration::from_millis(5)).await;
    }
    assert_eq!(
        runs(temp.path()),
        3,
        "two unanswered checks, then one answer"
    );
    assert!(
        !seen
            .lock()
            .unwrap()
            .iter()
            .any(|state| matches!(state, SurfaceAccountState::SignedOut { .. })),
        "an unanswered check never offers a sign-in"
    );
}

/// After several unanswered checks the entry says Korri could not check,
/// offers Check again (never Sign in), and keeps asking by itself.
#[tokio::test(flavor = "multi_thread")]
async fn repeated_unanswered_checks_show_unknown_and_keep_asking() {
    let temp = tempfile::tempdir().unwrap();
    let account = account(temp.path(), &flaky_host(temp.path(), 4), true)
        .with_retry(Duration::from_millis(50), Duration::from_millis(100));
    account.refresh();
    until(&account, |state| {
        matches!(state, Some(SurfaceAccountState::Problem { actions, .. })
            if actions.iter().map(|a| a.id.as_str()).eq([account::CHECK]))
    })
    .await;
    until(&account, |state| {
        matches!(state, Some(SurfaceAccountState::SignedIn { .. }))
    })
    .await;
    assert_eq!(runs(temp.path()), 5);
}

/// Check again starts a new status job at once.
#[tokio::test(flavor = "multi_thread")]
async fn check_again_asks_a_job_host_now() {
    let temp = tempfile::tempdir().unwrap();
    let account = account(temp.path(), &flaky_host(temp.path(), 0), true)
        .with_retry(Duration::from_secs(600), Duration::from_secs(600));
    account.set(Some(Account::Unknown));
    assert!(account.act(account::CHECK));
    until(&account, |state| {
        matches!(state, Some(SurfaceAccountState::SignedIn { .. }))
    })
    .await;
    assert_eq!(runs(temp.path()), 1);
}
