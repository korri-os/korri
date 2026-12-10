//! A fake korrid RPC socket for the settings process tests: it answers each
//! expected request in order and refuses any other.
use axum::{extract::State, http::StatusCode, routing::post, Json, Router};
use korrid::*;
use std::{
    collections::VecDeque,
    io::{self, Write},
    process::{Command, Output, Stdio},
    sync::{Arc, Mutex},
};

#[derive(Clone)]
pub struct Exchange {
    pub request: RpcRequest,
    pub response: serde_json::Value,
    pub denied: bool,
}
#[derive(Clone)]
pub struct Service {
    exchanges: Arc<Mutex<VecDeque<Exchange>>>,
    pub calls: Arc<Mutex<Vec<RpcRequest>>>,
}
pub struct RpcServer {
    pub root: tempfile::TempDir,
    pub service: Service,
    shutdown: Option<tokio::sync::oneshot::Sender<()>>,
    thread: Option<std::thread::JoinHandle<()>>,
}
impl RpcServer {
    pub fn start(exchanges: Vec<Exchange>) -> Self {
        let root = tempfile::tempdir().unwrap();
        let listener =
            std::os::unix::net::UnixListener::bind(root.path().join("cli.sock")).unwrap();
        listener.set_nonblocking(true).unwrap();
        let service = Service {
            exchanges: Arc::new(Mutex::new(exchanges.into())),
            calls: Arc::new(Mutex::new(vec![])),
        };
        let serving = service.clone();
        let (shutdown, stopped) = tokio::sync::oneshot::channel();
        let thread = std::thread::spawn(move || {
            tokio::runtime::Builder::new_multi_thread()
                .enable_all()
                .build()
                .unwrap()
                .block_on(async move {
                    let app = Router::new()
                        .route(
                            "/rpc",
                            post(
                                |State(service): State<Service>,
                                 Json(request): Json<RpcRequest>| async move {
                                    service.calls.lock().unwrap().push(request.clone());
                                    let next = service
                                        .exchanges
                                        .lock()
                                        .unwrap()
                                        .pop_front()
                                        .expect("unexpected extra effect");
                                    assert_eq!(
                                        serde_json::to_value(request).unwrap(),
                                        serde_json::to_value(next.request).unwrap()
                                    );
                                    (
                                        if next.denied {
                                            StatusCode::FORBIDDEN
                                        } else {
                                            StatusCode::OK
                                        },
                                        Json(next.response),
                                    )
                                },
                            ),
                        )
                        .with_state(serving);
                    axum::serve(tokio::net::UnixListener::from_std(listener).unwrap(), app)
                        .with_graceful_shutdown(async {
                            let _ = stopped.await;
                        })
                        .await
                        .unwrap();
                });
        });
        Self {
            root,
            service,
            shutdown: Some(shutdown),
            thread: Some(thread),
        }
    }
    pub fn run(&self, args: &[&str], input: &str) -> Output {
        let mut child = Command::new(env!("CARGO_BIN_EXE_korri"))
            .args(args)
            .arg("--socket")
            .arg(self.root.path().join("cli.sock"))
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::piped())
            .spawn()
            .unwrap();
        let written = child.stdin.take().unwrap().write_all(input.as_bytes());
        let output = child.wait_with_output().unwrap();
        if let Err(error) = written {
            // A usage refusal may exit before consuming piped input. No other
            // write error or child outcome may be hidden by this race handling.
            assert_eq!(error.kind(), io::ErrorKind::BrokenPipe, "{error}");
            assert_eq!(
                output.status.code(),
                Some(2),
                "stdin closed without a usage refusal"
            );
        }
        output
    }
    pub fn done(&self) {
        assert!(self.service.exchanges.lock().unwrap().is_empty());
    }
}
impl Drop for RpcServer {
    fn drop(&mut self) {
        let _ = self.shutdown.take().unwrap().send(());
        self.thread.take().unwrap().join().unwrap();
    }
}
pub fn exchange(request: RpcRequest, response: impl serde::Serialize) -> Exchange {
    Exchange {
        request,
        response: serde_json::to_value(response).unwrap(),
        denied: false,
    }
}
