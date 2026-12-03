//! Single-owner local service loop and request dispatcher.

use crate::{
    ControlSocket, MAX_MESSAGE, OperationQueue, OperationSubmitter, ProgressSender, ProtocolError,
    Request, failure, success, write_record,
};
use serde_json::{Map, Value, json};
use std::io::{self, BufReader};
use std::os::unix::net::{UnixListener, UnixStream};
use std::panic::{AssertUnwindSafe, catch_unwind};
use std::path::Path;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::{self, JoinHandle};
use std::time::{Duration, Instant};

const MAX_CLIENTS: usize = 16;
const SERVER_READ_TIMEOUT: Duration = Duration::from_secs(5);
const EVENT_POLL_INTERVAL: Duration = Duration::from_millis(200);

/// Serial owner for panel operations. Progress goes to the accepted request's
/// bounded stream, so client disconnects do not cancel backend work.
pub trait OperationExecutor: Send + 'static {
    /// Run one accepted panel operation.
    ///
    /// # Errors
    /// Returns the operation's user-facing failure message.
    fn execute(&mut self, request: Request, progress: ProgressSender) -> Result<Value, String>;
    /// Run the owner's idle maintenance tick.
    ///
    /// # Errors
    /// Returns a recoverable tick failure; the service continues running.
    fn tick(&mut self) -> Result<(), String> {
        Ok(())
    }
    fn close(&mut self, power_off: bool);
}

/// Run the local API until a shutdown request is accepted.
///
/// Metrics and performance are independent snapshots, so their callbacks run
/// on connection threads while the single operation executor owns device I/O.
///
/// # Errors
/// Returns an I/O error if private socket setup or the acceptor thread fails.
pub fn run<E, M, P>(
    path: impl AsRef<Path>,
    version: impl Into<String>,
    executor: E,
    metrics: M,
    performance: P,
) -> io::Result<()>
where
    E: OperationExecutor,
    M: Fn(&Map<String, Value>) -> Result<Value, String> + Send + Sync + 'static,
    P: Fn() -> Value + Send + Sync + 'static,
{
    run_with_stop(
        path,
        version,
        executor,
        metrics,
        performance,
        &Arc::new(AtomicBool::new(false)),
    )
}

/// Run until API shutdown or an external stop flag, such as SIGTERM, is set.
///
/// # Errors
/// Returns an I/O error if private socket setup or the acceptor thread fails.
pub fn run_with_stop<E, M, P>(
    path: impl AsRef<Path>,
    version: impl Into<String>,
    mut executor: E,
    metrics: M,
    performance: P,
    stopping: &Arc<AtomicBool>,
) -> io::Result<()>
where
    E: OperationExecutor,
    M: Fn(&Map<String, Value>) -> Result<Value, String> + Send + Sync + 'static,
    P: Fn() -> Value + Send + Sync + 'static,
{
    let socket = ControlSocket::bind(path)?;
    socket.listener.set_nonblocking(true)?;
    let listener = socket.listener.try_clone()?;
    let queue = OperationQueue::new();
    let submitter = queue.submitter();
    let shutdown_power_off = Arc::new(Mutex::new(None));
    let accept_lock = Arc::new(Mutex::new(()));
    let active_clients = Arc::new(AtomicUsize::new(0));
    let service_version = Arc::new(version.into());
    let metrics = Arc::new(metrics);
    let performance = Arc::new(performance);

    let accept_thread = spawn_acceptor(
        listener,
        submitter,
        Arc::clone(stopping),
        Arc::clone(&shutdown_power_off),
        Arc::clone(&accept_lock),
        Arc::clone(&active_clients),
        Arc::clone(&service_version),
        metrics,
        performance,
    )?;

    while !stopping.load(Ordering::Acquire) {
        match queue.receive_timeout(Duration::from_secs(1)) {
            Ok(queued) => {
                let _input_file = queued.input_file;
                let queue_ms = queued.enqueued_at.elapsed().as_secs_f64() * 1000.0;
                let operation_started = Instant::now();
                let operation = queued.request.operation.clone();
                match catch_unwind(AssertUnwindSafe(|| {
                    executor.execute(queued.request, queued.progress.clone())
                }))
                .unwrap_or_else(|_| Err("Panel operation failed unexpectedly.".into()))
                {
                    Ok(mut result) => {
                        if operation == "apply_face" {
                            if let Some(object) = result.as_object_mut() {
                                object.insert("apply_timing".into(), json!({
                                    "queue_ms": queue_ms,
                                    "operation_ms": operation_started.elapsed().as_secs_f64() * 1000.0,
                                }));
                            }
                        }
                        queued.progress.complete(&result);
                    }
                    Err(message) => queued.progress.fail(&message),
                }
                if operation != "apply_face" && !stopping.load(Ordering::Acquire) {
                    let _ = executor.tick();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Timeout) => {
                if !stopping.load(Ordering::Acquire) {
                    let _ = executor.tick();
                }
            }
            Err(std::sync::mpsc::RecvTimeoutError::Disconnected) => break,
        }
    }

    stopping.store(true, Ordering::Release);
    let _ = accept_thread.join();
    while let Ok(queued) = queue.receive_timeout(Duration::ZERO) {
        queued.progress.fail("Panel service is stopping.");
    }
    let power_off = shutdown_power_off
        .lock()
        .unwrap_or_else(std::sync::PoisonError::into_inner)
        .unwrap_or(true);
    executor.close(power_off);
    drop(socket);
    Ok(())
}

#[allow(clippy::needless_pass_by_value, clippy::too_many_arguments)]
fn spawn_acceptor<M, P>(
    listener: UnixListener,
    submitter: OperationSubmitter,
    stopping: Arc<AtomicBool>,
    shutdown_power_off: Arc<Mutex<Option<bool>>>,
    accept_lock: Arc<Mutex<()>>,
    active_clients: Arc<AtomicUsize>,
    version: Arc<String>,
    metrics: Arc<M>,
    performance: Arc<P>,
) -> io::Result<JoinHandle<()>>
where
    M: Fn(&Map<String, Value>) -> Result<Value, String> + Send + Sync + 'static,
    P: Fn() -> Value + Send + Sync + 'static,
{
    thread::Builder::new()
        .name("lumi-control".into())
        .spawn(move || {
            while !stopping.load(Ordering::Acquire) {
                match listener.accept() {
                    Ok((stream, _)) => {
                        if active_clients.fetch_add(1, Ordering::AcqRel) >= MAX_CLIENTS {
                            active_clients.fetch_sub(1, Ordering::AcqRel);
                            drop(stream);
                            continue;
                        }
                        let worker_stopping = Arc::clone(&stopping);
                        let worker_shutdown = Arc::clone(&shutdown_power_off);
                        let worker_accept_lock = Arc::clone(&accept_lock);
                        let worker_clients = Arc::clone(&active_clients);
                        let worker_version = Arc::clone(&version);
                        let worker_metrics = Arc::clone(&metrics);
                        let worker_performance = Arc::clone(&performance);
                        let worker_submitter = submitter.clone();
                        let spawned =
                            thread::Builder::new()
                                .name("lumi-client".into())
                                .spawn(move || {
                                    let _guard = ClientGuard(worker_clients);
                                    handle_connection(
                                        stream,
                                        &worker_submitter,
                                        worker_stopping.as_ref(),
                                        worker_shutdown.as_ref(),
                                        worker_accept_lock.as_ref(),
                                        worker_version.as_str(),
                                        worker_metrics.as_ref(),
                                        worker_performance.as_ref(),
                                    );
                                });
                        if spawned.is_err() {
                            active_clients.fetch_sub(1, Ordering::AcqRel);
                        }
                    }
                    Err(error) if error.kind() == io::ErrorKind::WouldBlock => {
                        thread::sleep(Duration::from_millis(25));
                    }
                    Err(_) => {
                        stopping.store(true, Ordering::Release);
                        break;
                    }
                }
            }
        })
}

struct ClientGuard(Arc<AtomicUsize>);
impl Drop for ClientGuard {
    fn drop(&mut self) {
        self.0.fetch_sub(1, Ordering::AcqRel);
    }
}

#[allow(clippy::too_many_arguments)]
fn handle_connection<M, P>(
    mut stream: UnixStream,
    submitter: &OperationSubmitter,
    stopping: &AtomicBool,
    shutdown_power_off: &Mutex<Option<bool>>,
    accept_lock: &Mutex<()>,
    version: &str,
    metrics: &M,
    performance: &P,
) where
    M: Fn(&Map<String, Value>) -> Result<Value, String>,
    P: Fn() -> Value,
{
    let _ = stream.set_read_timeout(Some(SERVER_READ_TIMEOUT));
    let _ = stream.set_write_timeout(Some(SERVER_READ_TIMEOUT));
    let parsed = (|| -> Result<Request, ProtocolError> {
        let clone = stream
            .try_clone()
            .map_err(|error| ProtocolError(error.to_string()))?;
        let mut reader = BufReader::new(clone);
        let line =
            crate::read_record(&mut reader).map_err(|error| ProtocolError(error.to_string()))?;
        if line.len() > MAX_MESSAGE {
            return Err(ProtocolError("Request is incomplete or too large.".into()));
        }
        Request::parse_line(&line)
    })();
    let request = match parsed {
        Ok(request) => request,
        Err(error) => {
            let _ = write_record(&mut stream, &failure(&error.0));
            return;
        }
    };

    let result = match request.operation.as_str() {
        "ping" => Ok(
            json!({"lumi_version":version, "pid":std::process::id(), "capabilities":["shutdown_keep_display"]}),
        ),
        "metrics" => metrics(&request.params),
        "performance" => Ok(performance()),
        "shutdown" => {
            let _accept = accept_lock
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            let power_off = request
                .params
                .get("power_off")
                .and_then(Value::as_bool)
                .unwrap_or(true);
            let mut configured = shutdown_power_off
                .lock()
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            if configured.is_none() {
                *configured = Some(power_off);
            }
            stopping.store(true, Ordering::Release);
            let mut response = json!({"stopping":true});
            if !request.params.is_empty() {
                response["power_off"] = json!(configured.unwrap_or(true));
            }
            Ok(response)
        }
        _ => {
            let enqueued = {
                let _accept = accept_lock
                    .lock()
                    .unwrap_or_else(std::sync::PoisonError::into_inner);
                if stopping.load(Ordering::Acquire) {
                    Err(crate::EnqueueError::Stopped)
                } else {
                    submitter.enqueue(request)
                }
            };
            match enqueued {
                Ok(receiver) => loop {
                    if let Some(message) = receiver.receive_timeout(EVENT_POLL_INTERVAL) {
                        let terminal = message.get("ok").is_some();
                        if write_record(&mut stream, &message).is_err() || terminal {
                            return;
                        }
                    } else if stopping.load(Ordering::Acquire) {
                        return;
                    }
                },
                Err(crate::EnqueueError::Full) => {
                    Err("Panel operation queue is full; try again shortly.".into())
                }
                Err(crate::EnqueueError::Stopped) => Err("Panel service is stopping.".into()),
                Err(crate::EnqueueError::InvalidInput(message)) => Err(message),
            }
        }
    };
    match result {
        Ok(value) => {
            let _ = write_record(&mut stream, &success(&value));
        }
        Err(error) => {
            let _ = write_record(&mut stream, &failure(&error));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{client_request, progress};
    use std::fs;
    use std::sync::atomic::AtomicBool;
    use std::time::{SystemTime, UNIX_EPOCH};

    struct FakeExecutor {
        closed: Arc<AtomicBool>,
        power_off: Arc<AtomicBool>,
    }
    impl OperationExecutor for FakeExecutor {
        fn execute(&mut self, request: Request, events: ProgressSender) -> Result<Value, String> {
            events.publish(progress("started", &json!([request.operation])));
            Ok(json!({"state":"ready"}))
        }
        fn close(&mut self, power_off: bool) {
            self.power_off.store(power_off, Ordering::SeqCst);
            self.closed.store(true, Ordering::SeqCst);
        }
    }

    #[test]
    fn server_dispatches_progress_and_shutdown_without_dropping_display_policy() {
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("lumi-server-{}-{unique}", std::process::id()));
        let path = root.join("control.sock");
        let closed = Arc::new(AtomicBool::new(false));
        let power_off = Arc::new(AtomicBool::new(true));
        let executor = FakeExecutor {
            closed: Arc::clone(&closed),
            power_off: Arc::clone(&power_off),
        };
        let thread_path = path.clone();
        let server = thread::spawn(move || {
            run(
                thread_path,
                "test",
                executor,
                |_| Ok(json!({"available":true})),
                || json!({"ok":true}),
            )
        });

        let deadline = Instant::now() + Duration::from_secs(2);
        while !path.exists() && Instant::now() < deadline {
            thread::sleep(Duration::from_millis(5));
        }
        let mut events = Vec::new();
        let result = client_request(
            &path,
            &json!({"operation":"status", "params":{}}),
            Duration::from_secs(2),
            |event, args| events.push((event.to_owned(), args.to_vec())),
        )
        .unwrap();
        assert_eq!(result["state"], "ready");
        assert_eq!(events, vec![("started".into(), vec![json!("status")])]);
        assert_eq!(
            client_request(
                &path,
                &json!({"operation":"ping", "params":{}}),
                Duration::from_secs(2),
                |_, _| {}
            )
            .unwrap()["lumi_version"],
            "test"
        );
        assert_eq!(
            client_request(
                &path,
                &json!({"operation":"metrics", "params":{}}),
                Duration::from_secs(2),
                |_, _| {}
            )
            .unwrap(),
            json!({"available":true})
        );
        assert_eq!(
            client_request(
                &path,
                &json!({"operation":"performance", "params":{}}),
                Duration::from_secs(2),
                |_, _| {}
            )
            .unwrap(),
            json!({"ok":true})
        );
        let shutdown = client_request(
            &path,
            &json!({"operation":"shutdown", "params":{"power_off":false}}),
            Duration::from_secs(2),
            |_, _| {},
        )
        .unwrap();
        assert_eq!(shutdown, json!({"stopping":true,"power_off":false}));
        server.join().unwrap().unwrap();
        assert!(closed.load(Ordering::SeqCst));
        assert!(!power_off.load(Ordering::SeqCst));
        fs::remove_dir_all(root).unwrap();
    }
}
