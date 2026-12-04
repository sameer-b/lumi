//! Wire contract shared by the Lumi control daemon and its local clients.
//!
//! This intentionally implements the current Python service's newline JSON
//! protocol before taking ownership of sockets or panel operations.

pub mod launcher;
pub mod performance;
pub mod server;
pub mod session;

use fs2::FileExt;
use serde_json::{Map, Value, json};
use std::collections::VecDeque;
use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::os::fd::AsRawFd;
use std::os::unix::fs::{DirBuilderExt, OpenOptionsExt};
use std::os::unix::fs::{FileTypeExt, MetadataExt, PermissionsExt};
use std::os::unix::net::{UnixListener, UnixStream};
use std::path::{Path, PathBuf};
use std::sync::mpsc::{self, Receiver, SyncSender, TrySendError};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

pub const API_VERSION: u64 = 1;
pub const MAX_MESSAGE: usize = 65_536;
pub const MAX_ERROR_CHARS: usize = 2_048;
pub const MAX_UPLOAD_BYTES: u64 = 512 * 1024 * 1024;
pub const QUEUE_CAPACITY: usize = 32;
pub const OPERATIONS: &[&str] = &[
    "status",
    "connect",
    "brightness",
    "screen_on",
    "screen_off",
    "power_off",
    "library",
    "capacity",
    "play",
    "stop",
    "show_image",
    "upload",
    "delete",
    "configure_overlay",
    "apply_overlay",
    "apply_face",
    "performance",
];

/// The single local owner of Lumi's Unix control socket.
///
/// Acquiring the private service lock precedes stale-socket removal and bind,
/// so a second daemon cannot disturb the live owner.
pub struct ControlSocket {
    pub listener: UnixListener,
    path: PathBuf,
    _lock: File,
}

impl ControlSocket {
    /// Bind an owner socket after validating its private runtime directory.
    ///
    /// # Errors
    /// Returns an I/O error if the directory is insecure, another service owns
    /// the lock, or socket setup fails.
    pub fn bind(path: impl AsRef<Path>) -> io::Result<Self> {
        let path = path.as_ref().to_path_buf();
        let parent = path.parent().ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "control socket path has no parent",
            )
        })?;
        private_directory(parent)?;
        let lock_path = parent.join("service.lock");
        let lock = OpenOptions::new()
            .create(true)
            .append(true)
            .open(lock_path)?;
        lock.try_lock_exclusive().map_err(|_| {
            io::Error::new(
                io::ErrorKind::AddrInUse,
                "a Lumi service already owns this control socket",
            )
        })?;
        match fs::symlink_metadata(&path) {
            Ok(existing) if existing.file_type().is_socket() => fs::remove_file(&path)?,
            Ok(_) => {
                return Err(io::Error::new(
                    io::ErrorKind::InvalidInput,
                    "refusing to replace a non-socket control path",
                ));
            }
            Err(error) if error.kind() == io::ErrorKind::NotFound => {}
            Err(error) => return Err(error),
        }
        let listener = UnixListener::bind(&path)?;
        fs::set_permissions(&path, fs::Permissions::from_mode(0o600))?;
        Ok(Self {
            listener,
            path,
            _lock: lock,
        })
    }
}

fn private_directory(path: &Path) -> io::Result<()> {
    fs::DirBuilder::new()
        .recursive(true)
        .mode(0o700)
        .create(path)?;
    let metadata = fs::metadata(path)?;
    if metadata.uid() != current_uid()? || metadata.mode() & 0o077 != 0 {
        return Err(io::Error::new(
            io::ErrorKind::PermissionDenied,
            format!(
                "service directory must be owned by this user and private: {}",
                path.display()
            ),
        ));
    }
    Ok(())
}

fn current_uid() -> io::Result<u32> {
    let status = fs::read_to_string("/proc/self/status")?;
    let uid = status
        .lines()
        .find_map(|line| line.strip_prefix("Uid:"))
        .and_then(|value| value.split_whitespace().next())
        .and_then(|value| value.parse().ok());
    uid.ok_or_else(|| io::Error::new(io::ErrorKind::InvalidData, "could not read process uid"))
}

impl Drop for ControlSocket {
    fn drop(&mut self) {
        let _ = fs::remove_file(&self.path);
    }
}

/// Resolve the current Python service's default XDG runtime control path.
#[must_use]
pub fn default_control_path() -> PathBuf {
    if let Some(runtime) = std::env::var_os("XDG_RUNTIME_DIR") {
        PathBuf::from(runtime).join("lumi/control.sock")
    } else {
        std::env::var_os("HOME").map_or_else(
            || PathBuf::from(".cache/lumi/control.sock"),
            |home| PathBuf::from(home).join(".cache/lumi/control.sock"),
        )
    }
}

/// Serialize the v1 metrics endpoint with the Python service's input and size limits.
///
/// # Errors
/// Returns a protocol error if parameters are invalid, channel metadata is
/// unusable, or even an empty-history response exceeds the 60 KB wire budget.
pub fn wire_metrics(
    hub: Option<&mut lumi_sensors::hub::SensorHub>,
    params: &Value,
    now: f64,
) -> Result<Value, ProtocolError> {
    let keys = metric_keys(params)?;
    let Some(hub) = hub else {
        return Ok(json!({"available": false, "samples": {}}));
    };
    encode_metric_samples(&if params["discover"] == true {
        hub.discover(now)
    } else {
        hub.snapshot(&keys, true, now)
    })
}

/// Serialize live metrics through a shared sampler handle without owning its worker.
///
/// # Errors
/// Returns the same validation and response-size errors as [`wire_metrics`].
pub fn wire_metrics_from_handle(
    hub: Option<&lumi_sensors::runtime::HubHandle>,
    params: &Value,
) -> Result<Value, ProtocolError> {
    let keys = metric_keys(params)?;
    let Some(hub) = hub else {
        return Ok(json!({"available": false, "samples": {}}));
    };
    encode_metric_samples(&if params["discover"] == true {
        hub.discover()
    } else {
        hub.snapshot(&keys, true)
    })
}

fn metric_keys(params: &Value) -> Result<Vec<String>, ProtocolError> {
    let Some(object) = params.as_object() else {
        return Err(ProtocolError(
            "Metrics requests need at most 64 printable channel IDs.".into(),
        ));
    };
    let keys: Vec<String> = match object.get("keys") {
        None => Vec::new(),
        Some(Value::Array(values)) if values.len() <= 64 => {
            let mut keys = Vec::with_capacity(values.len());
            for value in values {
                let Some(key) = value.as_str() else {
                    return Err(ProtocolError(
                        "Metrics requests need at most 64 printable channel IDs.".into(),
                    ));
                };
                if key.is_empty()
                    || key.chars().count() > 256
                    || !key.chars().all(|ch| !ch.is_control())
                {
                    return Err(ProtocolError(
                        "Metrics requests need at most 64 printable channel IDs.".into(),
                    ));
                }
                keys.push(key.to_owned());
            }
            keys
        }
        _ => {
            return Err(ProtocolError(
                "Metrics requests need at most 64 printable channel IDs.".into(),
            ));
        }
    };
    if object
        .keys()
        .any(|key| !matches!(key.as_str(), "keys" | "discover"))
        || object
            .get("discover")
            .is_some_and(|value| !value.is_boolean())
        || (object.get("discover") == Some(&Value::Bool(true)) && !keys.is_empty())
    {
        return Err(ProtocolError(
            "Metrics requests need at most 64 printable channel IDs.".into(),
        ));
    }
    Ok(keys)
}

fn encode_metric_samples(
    samples: &std::collections::BTreeMap<String, lumi_sensors::Sample>,
) -> Result<Value, ProtocolError> {
    let mut history_limit = lumi_sensors::HISTORY;
    loop {
        let mut encoded_samples = Map::new();
        for (key, sample) in samples {
            let history: Vec<f64> = sample
                .history
                .iter()
                .rev()
                .take(history_limit)
                .copied()
                .collect::<Vec<_>>()
                .into_iter()
                .rev()
                .collect();
            encoded_samples.insert(
                key.clone(),
                json!({
                    "value": sample.value,
                    "unit": sample.unit,
                    "rate": sample.rate,
                    "text": sample.text,
                    "age_s": sample.age_seconds,
                    "stale": sample.stale,
                    "history": history,
                }),
            );
        }
        let result = json!({"available": true, "samples": encoded_samples});
        let size = serde_json::to_vec(&result)
            .map_err(|error| ProtocolError(error.to_string()))?
            .len();
        if size < 60_000 {
            return Ok(result);
        }
        if history_limit == 0 {
            return Err(ProtocolError(
                "Metrics response is too large; request fewer channels.".into(),
            ));
        }
        history_limit /= 2;
    }
}

/// Send one API request and consume progress events until the final result.
///
/// The callback receives the event name and positional argument array used by
/// the Python `ServiceClient`. This returns only after the terminal response.
///
/// # Errors
/// Returns a protocol error for socket failures, invalid responses, API
/// mismatches, or an operation error returned by the service.
pub fn client_request<F>(
    path: impl AsRef<Path>,
    request: &Value,
    timeout: Duration,
    on_event: F,
) -> Result<Value, ProtocolError>
where
    F: FnMut(&str, &[Value]),
{
    let stream = lumi_platform::connect_local(path.as_ref(), timeout)
        .map_err(|error| ProtocolError(error.to_string()))?;
    client_request_stream(stream, request, timeout, on_event)
}

fn client_request_stream<F>(
    mut stream: UnixStream,
    request: &Value,
    timeout: Duration,
    mut on_event: F,
) -> Result<Value, ProtocolError>
where
    F: FnMut(&str, &[Value]),
{
    stream
        .set_read_timeout(Some(timeout))
        .map_err(|error| ProtocolError(error.to_string()))?;
    stream
        .set_write_timeout(Some(timeout))
        .map_err(|error| ProtocolError(error.to_string()))?;
    stream
        .write_all(&encode(request)?)
        .map_err(|error| ProtocolError(error.to_string()))?;
    let mut reader = BufReader::new(stream);
    loop {
        let line = read_record(&mut reader).map_err(|error| {
            if error.kind() == io::ErrorKind::TimedOut || error.kind() == io::ErrorKind::WouldBlock {
                ProtocolError("Service request timed out; it may still be running. Check status before retrying.".into())
            } else {
                ProtocolError("Service disconnected or sent an invalid response. Check status before retrying.".into())
            }
        })?;
        let response: Value = serde_json::from_slice(&line)
            .map_err(|_| ProtocolError("Service returned an invalid response.".into()))?;
        let object = response
            .as_object()
            .ok_or_else(|| ProtocolError("Service returned an invalid response.".into()))?;
        if object.get("version").and_then(Value::as_u64) != Some(API_VERSION) {
            return Err(ProtocolError(
                "Service API mismatch; update and restart the service.".into(),
            ));
        }
        if let Some(event) = object.get("event") {
            let event = event
                .as_str()
                .ok_or_else(|| ProtocolError("Service returned an invalid response.".into()))?;
            let args = object
                .get("args")
                .and_then(Value::as_array)
                .map_or(&[][..], Vec::as_slice);
            on_event(event, args);
            continue;
        }
        if object.get("ok").and_then(Value::as_bool) != Some(true) {
            let message = object
                .get("error")
                .and_then(Value::as_str)
                .unwrap_or("Service operation failed.");
            return Err(ProtocolError(message.to_owned()));
        }
        return Ok(object.get("result").cloned().unwrap_or(Value::Null));
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Request {
    pub operation: String,
    pub params: Map<String, Value>,
}

/// An accepted request remains owned by the service if its client disconnects.
pub struct QueuedRequest {
    pub request: Request,
    pub enqueued_at: Instant,
    pub progress: ProgressSender,
    // Retain the descriptor through execution, independently of the client.
    pub(crate) input_file: Option<File>,
}

struct ProgressState {
    events: VecDeque<Value>,
    closed: bool,
}

/// Producer handle for bounded progress associated with one accepted operation.
#[derive(Clone)]
pub struct ProgressSender {
    shared: Arc<(Mutex<ProgressState>, Condvar)>,
}

/// Consumer handle held by the request connection while waiting for completion.
pub struct ProgressReceiver {
    shared: Arc<(Mutex<ProgressState>, Condvar)>,
}

impl ProgressSender {
    fn channel() -> (Self, ProgressReceiver) {
        let shared = Arc::new((
            Mutex::new(ProgressState {
                events: VecDeque::new(),
                closed: false,
            }),
            Condvar::new(),
        ));
        (
            Self {
                shared: Arc::clone(&shared),
            },
            ProgressReceiver { shared },
        )
    }

    /// Publish progress, dropping the oldest buffered item when the client is slow.
    pub fn publish(&self, message: Value) {
        self.send(message, false);
    }

    /// Publish the final successful result and close the stream.
    pub fn complete(&self, result: &Value) {
        self.send(success(result), true);
    }

    /// Publish a bounded error response and close the stream.
    pub fn fail(&self, message: &str) {
        self.send(failure(message), true);
    }

    fn send(&self, message: Value, close: bool) {
        let (lock, wake) = &*self.shared;
        let mut state = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        if state.closed {
            return;
        }
        if state.events.len() == 128 {
            state.events.pop_front();
        }
        state.events.push_back(message);
        state.closed = close;
        wake.notify_all();
    }
}

impl ProgressReceiver {
    /// Receive the next progress or final message, waiting up to the given duration.
    pub fn receive_timeout(&self, timeout: Duration) -> Option<Value> {
        let (lock, wake) = &*self.shared;
        let deadline = Instant::now() + timeout;
        let mut state = lock
            .lock()
            .unwrap_or_else(std::sync::PoisonError::into_inner);
        loop {
            if let Some(message) = state.events.pop_front() {
                return Some(message);
            }
            if state.closed {
                return None;
            }
            let remaining = deadline.saturating_duration_since(Instant::now());
            if remaining.is_zero() {
                return None;
            }
            let (next, result) = wake
                .wait_timeout(state, remaining)
                .unwrap_or_else(std::sync::PoisonError::into_inner);
            state = next;
            if result.timed_out() && state.events.is_empty() {
                return None;
            }
        }
    }
}

/// Bounded FIFO matching the production service's capacity of 32 operations.
pub struct OperationQueue {
    sender: SyncSender<QueuedRequest>,
    receiver: Receiver<QueuedRequest>,
}

#[derive(Clone)]
pub struct OperationSubmitter {
    sender: SyncSender<QueuedRequest>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum EnqueueError {
    Full,
    Stopped,
    InvalidInput(String),
}

impl OperationQueue {
    #[must_use]
    pub fn new() -> Self {
        let (sender, receiver) = mpsc::sync_channel(QUEUE_CAPACITY);
        Self { sender, receiver }
    }

    /// Transfer ownership of a validated request into the service queue.
    ///
    /// # Errors
    /// Returns `Full` immediately when all 32 slots are occupied, or `Stopped`
    /// if the service worker has gone away.
    pub fn enqueue(&self, request: Request) -> Result<ProgressReceiver, EnqueueError> {
        self.submitter().enqueue(request)
    }

    #[must_use]
    pub fn submitter(&self) -> OperationSubmitter {
        OperationSubmitter {
            sender: self.sender.clone(),
        }
    }

    /// Wait for the next accepted operation. Only the service owner should call this.
    ///
    /// # Errors
    /// Returns `RecvError` if all senders have been dropped.
    pub fn receive(&self) -> Result<QueuedRequest, mpsc::RecvError> {
        self.receiver.recv()
    }

    /// Wait up to `timeout` for an operation while retaining FIFO order.
    ///
    /// # Errors
    /// Returns `Timeout` if the interval elapsed, or `Disconnected` if all
    /// senders have been dropped.
    pub fn receive_timeout(
        &self,
        timeout: std::time::Duration,
    ) -> Result<QueuedRequest, mpsc::RecvTimeoutError> {
        self.receiver.recv_timeout(timeout)
    }
}

impl OperationSubmitter {
    /// Transfer ownership of a validated request into the service queue.
    ///
    /// # Errors
    /// Returns `Full` immediately when all 32 slots are occupied, or `Stopped`
    /// if the service worker has gone away.
    pub fn enqueue(&self, mut request: Request) -> Result<ProgressReceiver, EnqueueError> {
        let input_file = pin_upload(&mut request).map_err(EnqueueError::InvalidInput)?;
        let (progress, receiver) = ProgressSender::channel();
        let queued = QueuedRequest {
            request,
            enqueued_at: Instant::now(),
            progress,
            input_file,
        };
        self.sender
            .try_send(queued)
            .map(|()| receiver)
            .map_err(|error| match error {
                TrySendError::Full(_) => EnqueueError::Full,
                TrySendError::Disconnected(_) => EnqueueError::Stopped,
            })
    }
}

fn pin_upload(request: &mut Request) -> Result<Option<File>, String> {
    if request.operation != "upload" || !request.params.contains_key("path") {
        return Ok(None);
    }
    let source = request.params["path"]
        .as_str()
        .ok_or_else(|| "Upload path must be a file name.".to_owned())?
        .to_owned();
    let prepare = || -> io::Result<File> {
        let file = OpenOptions::new()
            .read(true)
            .custom_flags(libc::O_NONBLOCK | libc::O_CLOEXEC)
            .open(&source)?;
        let metadata = file.metadata()?;
        if !metadata.is_file() || metadata.len() == 0 || metadata.len() > MAX_UPLOAD_BYTES {
            return Err(io::Error::new(
                io::ErrorKind::InvalidInput,
                "Upload input must be a nonempty regular file of at most 512 MiB.",
            ));
        }
        Ok(file)
    };
    let file = prepare().map_err(|error| format!("Could not prepare upload input: {error}"))?;
    request
        .params
        .insert("source_path".into(), Value::String(source));
    request.params.insert(
        "path".into(),
        Value::String(format!("/proc/self/fd/{}", file.as_raw_fd())),
    );
    Ok(Some(file))
}

impl Default for OperationQueue {
    fn default() -> Self {
        Self::new()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Envelope(pub Value);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ProtocolError(pub String);

impl std::fmt::Display for ProtocolError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}
impl std::error::Error for ProtocolError {}

impl Request {
    /// Parse and validate one newline-terminated API request.
    ///
    /// # Errors
    /// Returns a protocol error for invalid framing, version, operation, or parameters.
    pub fn parse_line(line: &[u8]) -> Result<Self, ProtocolError> {
        if line.len() > MAX_MESSAGE {
            return Err(ProtocolError("Request is incomplete or too large.".into()));
        }
        if !line.ends_with(b"\n") {
            return Err(ProtocolError("Request is incomplete or too large.".into()));
        }
        let value: Value =
            serde_json::from_slice(line).map_err(|_| ProtocolError("Invalid request.".into()))?;
        let obj = value
            .as_object()
            .ok_or_else(|| ProtocolError("Invalid request.".into()))?;
        if obj.get("version").and_then(Value::as_u64) != Some(API_VERSION) {
            return Err(ProtocolError(
                "Unsupported control API version; update the client and service together.".into(),
            ));
        }
        let operation = obj
            .get("operation")
            .and_then(Value::as_str)
            .ok_or_else(|| ProtocolError("Invalid request.".into()))?;
        let params = match obj.get("params") {
            None => Map::new(),
            Some(Value::Object(value)) => value.clone(),
            _ => return Err(ProtocolError("Invalid request.".into())),
        };
        match operation {
            "shutdown" => validate_shutdown(&params)?,
            "performance" if !params.is_empty() => {
                return Err(ProtocolError(
                    "Performance snapshots do not accept parameters.".into(),
                ));
            }
            "ping" | "metrics" | "performance" => {}
            op if OPERATIONS.contains(&op) => {}
            _ => return Err(ProtocolError("Unknown operation.".into())),
        }
        Ok(Self {
            operation: operation.to_owned(),
            params,
        })
    }
}

fn validate_shutdown(params: &Map<String, Value>) -> Result<(), ProtocolError> {
    if params.keys().any(|key| key != "power_off")
        || params.get("power_off").is_some_and(|v| !v.is_boolean())
    {
        return Err(ProtocolError(
            "Shutdown accepts only a boolean power_off option.".into(),
        ));
    }
    Ok(())
}

/// Encode an object as a bounded versioned JSON line.
///
/// # Errors
/// Returns an error if the value is not an object, cannot be serialized, or exceeds the wire limit.
pub fn encode(value: &Value) -> Result<Vec<u8>, ProtocolError> {
    let mut object = value
        .as_object()
        .cloned()
        .ok_or_else(|| ProtocolError("Control message must be an object.".into()))?;
    object.insert("version".into(), json!(API_VERSION));
    let mut bytes = serde_json::to_vec(&Value::Object(object))
        .map_err(|_| ProtocolError("Control message is invalid.".into()))?;
    bytes.push(b'\n');
    if bytes.len() > MAX_MESSAGE {
        return Err(ProtocolError("Control message is too large.".into()));
    }
    Ok(bytes)
}

#[must_use]
pub fn success(result: &Value) -> Value {
    json!({"version": API_VERSION, "ok": true, "result": result})
}
#[must_use]
pub fn failure(message: &str) -> Value {
    let bounded: String = message.chars().take(MAX_ERROR_CHARS).collect();
    json!({"version": API_VERSION, "ok": false, "error": bounded})
}
#[must_use]
pub fn progress(event: &str, args: &Value) -> Value {
    json!({"version": API_VERSION, "event": event, "args": args})
}

/// Read exactly one bounded newline-delimited JSON record. The caller owns the
/// socket timeout, matching the Python daemon's five-second request timeout.
///
/// # Errors
/// Returns an I/O error for EOF, invalid framing, an oversized record, or an underlying read error.
pub fn read_record<R: BufRead>(reader: &mut R) -> io::Result<Vec<u8>> {
    let mut line = Vec::with_capacity(256);
    loop {
        let available = reader.fill_buf()?;
        if available.is_empty() {
            return if line.is_empty() {
                Err(io::Error::new(
                    io::ErrorKind::UnexpectedEof,
                    "empty control request",
                ))
            } else {
                Err(io::Error::new(
                    io::ErrorKind::InvalidData,
                    "control record incomplete or too large",
                ))
            };
        }
        let count = available
            .iter()
            .position(|byte| *byte == b'\n')
            .map_or(available.len(), |i| i + 1);
        if line.len() + count > MAX_MESSAGE {
            return Err(io::Error::new(
                io::ErrorKind::InvalidData,
                "control record incomplete or too large",
            ));
        }
        let done = available[count - 1] == b'\n';
        line.extend_from_slice(&available[..count]);
        reader.consume(count);
        if done {
            return Ok(line);
        }
    }
}

/// Write one bounded newline-delimited response.
///
/// # Errors
/// Returns a protocol error if encoding fails or the underlying writer rejects the bytes.
pub fn write_record<W: Write>(writer: &mut W, value: &Value) -> Result<(), ProtocolError> {
    writer
        .write_all(&encode(value)?)
        .map_err(|e| ProtocolError(e.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn request(operation: &str) -> Request {
        Request::parse_line(format!("{{\"version\":1,\"operation\":\"{operation}\"}}\n").as_bytes())
            .unwrap()
    }

    #[test]
    fn parses_current_request_shapes_and_defaults() {
        let req = Request::parse_line(br#"{"version":1,"operation":"status"}"#).unwrap_err();
        assert!(req.0.contains("incomplete")); // Protocol requires newline framing.
        let req = Request::parse_line(
            b"{\"version\":1,\"operation\":\"apply_face\",\"params\":{\"face_id\":\"x\"}}\n",
        )
        .unwrap();
        assert_eq!(req.operation, "apply_face");
        assert_eq!(req.params["face_id"], "x");
        assert!(
            Request::parse_line(b"{\"version\":1,\"operation\":\"performance\",\"params\":{}}\n")
                .is_ok()
        );
    }

    #[test]
    fn validates_shutdown_and_performance_parameters() {
        assert!(
            Request::parse_line(
                b"{\"version\":1,\"operation\":\"shutdown\",\"params\":{\"power_off\":false}}\n"
            )
            .is_ok()
        );
        assert!(
            Request::parse_line(
                b"{\"version\":1,\"operation\":\"shutdown\",\"params\":{\"power_off\":0}}\n"
            )
            .is_err()
        );
        assert!(
            Request::parse_line(
                b"{\"version\":1,\"operation\":\"shutdown\",\"params\":{\"other\":true}}\n"
            )
            .is_err()
        );
        assert!(
            Request::parse_line(
                b"{\"version\":1,\"operation\":\"performance\",\"params\":{\"x\":1}}\n"
            )
            .is_err()
        );
    }

    #[test]
    fn response_framing_and_error_bounds_match_contract() {
        assert_eq!(
            encode(&json!({"ok":true,"result":null})).unwrap(),
            b"{\"ok\":true,\"result\":null,\"version\":1}\n"
        );
        assert_eq!(
            failure(&"x".repeat(MAX_ERROR_CHARS + 1))["error"]
                .as_str()
                .unwrap()
                .len(),
            MAX_ERROR_CHARS
        );
        assert!(encode(&json!({"payload":"x".repeat(MAX_MESSAGE)})).is_err());
    }

    #[test]
    fn accepts_special_endpoints_but_rejects_unknown_operations() {
        for op in ["ping", "metrics", "status", "apply_face", "upload"] {
            let line = format!("{{\"version\":1,\"operation\":\"{op}\"}}\n");
            assert!(Request::parse_line(line.as_bytes()).is_ok(), "{op}");
        }
        assert!(Request::parse_line(b"{\"version\":2,\"operation\":\"status\"}\n").is_err());
        assert!(Request::parse_line(b"{\"version\":1,\"operation\":\"arbitrary\"}\n").is_err());
    }

    #[test]
    fn queue_is_bounded_fifo_and_owns_accepted_work_after_client_exit() {
        let queue = OperationQueue::new();
        for _ in 0..QUEUE_CAPACITY {
            queue.enqueue(request("status")).unwrap();
        }
        assert!(matches!(
            queue.enqueue(request("apply_face")),
            Err(EnqueueError::Full)
        ));
        for _ in 0..QUEUE_CAPACITY {
            assert_eq!(queue.receive().unwrap().request.operation, "status");
        }
        // There is no client handle in the queue: dropping a client cannot
        // cancel work after enqueue has transferred ownership to the daemon.
        let disconnected_client = queue.enqueue(request("apply_face")).unwrap();
        drop(disconnected_client);
        let accepted = queue.receive().unwrap();
        assert_eq!(accepted.request.operation, "apply_face");
        accepted.progress.complete(&json!({"state":"ready"}));
    }

    #[test]
    fn progress_stream_is_bounded_and_delivers_terminal_response() {
        let (sender, receiver) = ProgressSender::channel();
        for value in 0..128 {
            sender.publish(json!({"event":"tick", "args":[value]}));
        }
        sender.complete(&json!({"done":true}));
        let first = receiver.receive_timeout(Duration::from_millis(1)).unwrap();
        assert_eq!(first["args"][0], 1);
        for _ in 0..126 {
            receiver.receive_timeout(Duration::from_millis(1)).unwrap();
        }
        let final_message = receiver.receive_timeout(Duration::from_millis(1)).unwrap();
        assert_eq!(final_message["ok"], true);
        assert_eq!(final_message["result"]["done"], true);
        assert!(receiver.receive_timeout(Duration::from_millis(1)).is_none());
    }

    #[test]
    fn control_socket_is_private_single_owner_and_cleans_up_on_drop() {
        use std::os::unix::fs::PermissionsExt;
        use std::time::{SystemTime, UNIX_EPOCH};
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("lumi-service-{}-{unique}", std::process::id()));
        let path = root.join("control.sock");
        let owner = ControlSocket::bind(&path).unwrap();
        assert_eq!(
            fs::metadata(&path).unwrap().permissions().mode() & 0o777,
            0o600
        );
        assert_eq!(
            fs::metadata(&root).unwrap().permissions().mode() & 0o777,
            0o700
        );
        let Err(second) = ControlSocket::bind(&path) else {
            panic!("second owner unexpectedly acquired the lock")
        };
        assert_eq!(second.kind(), io::ErrorKind::AddrInUse);
        assert!(path.exists());
        drop(owner);
        assert!(!path.exists());
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn insecure_existing_runtime_directories_are_rejected_without_changing_permissions() {
        let root = tempfile::tempdir().unwrap();
        fs::set_permissions(root.path(), fs::Permissions::from_mode(0o755)).unwrap();
        let result = ControlSocket::bind(root.path().join("control.sock"));
        assert!(matches!(result,Err(error) if error.kind()==io::ErrorKind::PermissionDenied));
        assert_eq!(fs::metadata(root.path()).unwrap().mode() & 0o777, 0o755);
        assert!(!root.path().join("control.sock").exists());
    }

    #[test]
    fn queued_upload_keeps_original_file_after_path_replacement_and_client_exit() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-upload-{unique}"));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.mp4");
        fs::write(&source, b"original media").unwrap();
        let queue = OperationQueue::new();
        let receiver = queue
            .enqueue(Request {
                operation: "upload".into(),
                params: json!({"path": source, "source_path": "untrusted"})
                    .as_object()
                    .unwrap()
                    .clone(),
            })
            .unwrap();
        drop(receiver);
        fs::rename(&source, root.join("old.mp4")).unwrap();
        fs::write(&source, b"replacement").unwrap();
        let queued = queue.receive().unwrap();
        assert_eq!(
            queued.request.params["source_path"],
            source.to_string_lossy().as_ref()
        );
        let pinned = queued.request.params["path"].as_str().unwrap().to_owned();
        assert_eq!(fs::read(&pinned).unwrap(), b"original media");
        let original = fs::metadata(&pinned).unwrap();
        drop(queued);
        // Parallel tests may immediately reuse the numeric descriptor. Check
        // the inode identity rather than assuming the fd path stays absent.
        if let Ok(current) = fs::metadata(&pinned) {
            assert_ne!(
                (current.dev(), current.ino()),
                (original.dev(), original.ino())
            );
        }
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn shared_runtime_metrics_keep_wire_contract_and_stop_with_owner() {
        let mut runtime = lumi_sensors::runtime::HubRuntime::start(vec![Box::new(
            lumi_sensors::hub::ClockProvider,
        )])
        .unwrap();
        let handle = runtime.handle();
        let metrics =
            wire_metrics_from_handle(Some(&handle), &json!({"keys":["clock.time"]})).unwrap();
        assert_eq!(metrics["available"], true);
        assert!(metrics["samples"]["clock.time"]["text"].is_string());
        assert_eq!(metrics["samples"]["clock.time"]["age_s"], 0.0);
        assert_eq!(metrics["samples"]["clock.time"]["stale"], false);
        assert!(wire_metrics_from_handle(Some(&handle), &json!({"extra":true})).is_err());
        runtime.close();
        let stopped =
            wire_metrics_from_handle(Some(&handle), &json!({"keys":["clock.time"]})).unwrap();
        assert_eq!(stopped["samples"], json!({}));
        assert_eq!(
            wire_metrics_from_handle(None, &json!({})).unwrap(),
            json!({"available":false,"samples":{}})
        );
    }

    #[test]
    fn upload_rejects_empty_oversized_and_nonregular_inputs_before_queueing() {
        let unique = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root = std::env::temp_dir().join(format!("lumi-upload-invalid-{unique}"));
        fs::create_dir_all(&root).unwrap();
        let source = root.join("input.mp4");
        let file = File::create(&source).unwrap();
        let queue = OperationQueue::new();
        let request = |path: &Path| Request {
            operation: "upload".into(),
            params: json!({"path": path}).as_object().unwrap().clone(),
        };
        assert!(matches!(
            queue.enqueue(request(&source)),
            Err(EnqueueError::InvalidInput(_))
        ));
        file.set_len(MAX_UPLOAD_BYTES + 1).unwrap();
        assert!(matches!(
            queue.enqueue(request(&source)),
            Err(EnqueueError::InvalidInput(_))
        ));
        assert!(matches!(
            queue.enqueue(request(&root)),
            Err(EnqueueError::InvalidInput(_))
        ));
        assert!(matches!(
            queue.receive_timeout(Duration::ZERO),
            Err(mpsc::RecvTimeoutError::Timeout)
        ));
        drop(file);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn client_streams_progress_then_returns_the_final_result() {
        use std::time::{SystemTime, UNIX_EPOCH};
        let unique = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap()
            .as_nanos();
        let root =
            std::env::temp_dir().join(format!("lumi-client-{}-{unique}", std::process::id()));
        let path = root.join("control.sock");
        let owner = ControlSocket::bind(&path).unwrap();
        let listener = owner.listener.try_clone().unwrap();
        let server = std::thread::spawn(move || {
            let (stream, _) = listener.accept().unwrap();
            let mut reader = BufReader::new(stream.try_clone().unwrap());
            let request = read_record(&mut reader).unwrap();
            let parsed: Value = serde_json::from_slice(&request).unwrap();
            assert_eq!(parsed["version"], API_VERSION);
            assert_eq!(parsed["operation"], "apply_face");
            let mut stream = stream;
            write_record(
                &mut stream,
                &progress("apply_progress", &json!(["rendering"])),
            )
            .unwrap();
            write_record(&mut stream, &success(&json!({"state":"ready"}))).unwrap();
        });
        let mut events = Vec::new();
        let result = client_request(
            &path,
            &json!({"operation":"apply_face", "params":{}}),
            Duration::from_secs(2),
            |event, args| {
                events.push((event.to_owned(), args.to_vec()));
            },
        )
        .unwrap();
        assert_eq!(
            events,
            vec![("apply_progress".to_owned(), vec![json!("rendering")])]
        );
        assert_eq!(result, json!({"state":"ready"}));
        server.join().unwrap();
        drop(owner);
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn metrics_endpoint_matches_wire_shape_and_validates_channel_requests() {
        let unavailable = wire_metrics(None, &json!({"keys":["clock.time"]}), 1.0).unwrap();
        assert_eq!(unavailable, json!({"available":false,"samples":{}}));

        let mut hub = lumi_sensors::hub::default_hub();
        let response = wire_metrics(
            Some(&mut hub),
            &json!({"keys":["clock.time", "clock.second"]}),
            1.0,
        )
        .unwrap();
        assert_eq!(response["available"], true);
        assert!(response["samples"]["clock.time"]["text"].is_string());
        assert_eq!(response["samples"]["clock.time"]["unit"], "");
        assert_eq!(
            response["samples"]["clock.time"]["history"]
                .as_array()
                .unwrap()
                .len(),
            1
        );
        assert!(
            wire_metrics(
                Some(&mut hub),
                &json!({"keys":["clock.time"], "extra":true}),
                1.0
            )
            .is_err()
        );
        assert!(wire_metrics(Some(&mut hub), &json!({"keys":["clock.time\n"]}), 1.0).is_err());
        assert!(wire_metrics(Some(&mut hub), &json!({"keys":vec!["x"; 65]}), 1.0).is_err());
        assert!(wire_metrics(Some(&mut hub), &json!({"discover":"yes"}), 1.0).is_err());
        assert!(
            wire_metrics(
                Some(&mut hub),
                &json!({"keys":["cpu.freq"],"discover":true}),
                1.0
            )
            .is_err()
        );
        assert_eq!(
            wire_metrics(None, &json!({"discover":true}), 1.0).unwrap()["available"],
            false
        );
    }
}
