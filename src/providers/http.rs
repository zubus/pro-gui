use std::io::{self, BufRead, Read};
use std::sync::mpsc::{self, Receiver, RecvTimeoutError};
use std::sync::{Mutex, OnceLock};
use std::thread;
use std::time::{Duration, Instant};

use reqwest::StatusCode;
use reqwest::blocking::{Client, Response};
use serde::de::DeserializeOwned;
use serde_json::Value;

const GLOBAL_MIN_REQUEST_GAP: Duration = Duration::from_millis(350);
const CANCEL_CHECK_INTERVAL: Duration = Duration::from_millis(250);
const BODY_CHUNK_BYTES: usize = 16 * 1024;
const BUFFERED_CHUNKS: usize = 16;

static LAST_REQUEST_AT: Mutex<Option<Instant>> = Mutex::new(None);

#[derive(Debug)]
pub struct RequestError {
    pub message: String,
    pub retryable: bool,
    pub safe_to_retry_create: bool,
    pub status: Option<StatusCode>,
}

impl RequestError {
    pub fn is_not_found(&self) -> bool {
        self.status == Some(StatusCode::NOT_FOUND)
    }

    pub fn is_rejected_request(&self) -> bool {
        matches!(
            self.status,
            Some(StatusCode::BAD_REQUEST | StatusCode::NOT_FOUND)
        )
    }
}

static API_CLIENT: OnceLock<Client> = OnceLock::new();
static STREAM_CLIENT: OnceLock<Client> = OnceLock::new();
static FOREGROUND_STREAM_CLIENT: OnceLock<Client> = OnceLock::new();

fn shared_client(cell: &OnceLock<Client>, read_timeout: Duration) -> Client {
    cell.get_or_init(|| {
        Client::builder()
            .timeout(read_timeout)
            .connect_timeout(Duration::from_secs(15))
            .build()
            .expect("failed to build reqwest client")
    })
    .clone()
}

pub fn build_client() -> Client {
    shared_client(&API_CLIENT, Duration::from_secs(60))
}

pub fn stream_client() -> Client {
    shared_client(&STREAM_CLIENT, Duration::from_secs(5 * 60))
}

pub fn foreground_stream_client() -> Client {
    shared_client(&FOREGROUND_STREAM_CLIENT, Duration::from_secs(20 * 60))
}

pub fn parse_json<T: DeserializeOwned>(response: Response) -> Result<T, RequestError> {
    let status = response.status();
    let body = response.text().map_err(|err| RequestError {
        message: format!("Failed to read API response: {err}"),
        retryable: true,
        safe_to_retry_create: false,
        status: None,
    })?;

    if !status.is_success() {
        return Err(status_error(status, &body));
    }

    serde_json::from_str(&body).map_err(|err| RequestError {
        message: format!("Failed to parse API response JSON: {err}"),
        retryable: false,
        safe_to_retry_create: false,
        status: None,
    })
}

pub fn status_error(status: StatusCode, body: &str) -> RequestError {
    let message = parse_api_error(body)
        .unwrap_or_else(|| format!("The API returned HTTP {}.", status.as_u16()));
    let transient = status == StatusCode::TOO_MANY_REQUESTS || status.is_server_error();
    RequestError {
        message,
        retryable: transient && !is_out_of_quota(body),
        safe_to_retry_create: true,
        status: Some(status),
    }
}

fn is_out_of_quota(body: &str) -> bool {
    let Ok(value) = serde_json::from_str::<Value>(body) else {
        return false;
    };
    value.get("error").is_some_and(|error| {
        ["code", "type"]
            .iter()
            .any(|field| error.get(field).and_then(Value::as_str) == Some("insufficient_quota"))
            || error
                .get("message")
                .and_then(Value::as_str)
                .is_some_and(is_spend_cap_message)
    })
}

fn is_spend_cap_message(message: &str) -> bool {
    let message = message.to_ascii_lowercase();
    message.contains("spending cap") || message.contains("spend cap")
}

fn parse_api_error(body: &str) -> Option<String> {
    serde_json::from_str::<Value>(body).ok().and_then(|value| {
        value
            .get("error")
            .and_then(|error| error.get("message"))
            .and_then(Value::as_str)
            .map(ToOwned::to_owned)
    })
}

pub fn classify_transport_error(err: reqwest::Error) -> RequestError {
    let retryable = err.is_connect() || err.is_timeout() || err.is_request();
    RequestError {
        message: format!("Request failed: {err}"),
        retryable,
        safe_to_retry_create: err.is_connect(),
        status: None,
    }
}

pub fn throttle() {
    let mut last = LAST_REQUEST_AT
        .lock()
        .expect("global throttle lock poisoned");
    if let Some(earliest) = last.map(|at| at + GLOBAL_MIN_REQUEST_GAP) {
        let now = Instant::now();
        if earliest > now {
            thread::sleep(earliest - now);
        }
    }
    *last = Some(Instant::now());
}

#[derive(Debug)]
pub struct CancellableBody {
    chunks: Receiver<io::Result<Vec<u8>>>,
    chunk: Vec<u8>,
    consumed: usize,
    turn_id: i64,
}

impl CancellableBody {
    pub fn new(mut body: impl Read + Send + 'static, turn_id: i64) -> Self {
        let (sender, chunks) = mpsc::sync_channel(BUFFERED_CHUNKS);
        thread::spawn(move || {
            let mut buffer = vec![0; BODY_CHUNK_BYTES];
            loop {
                let chunk = match body.read(&mut buffer) {
                    Ok(0) => return,
                    Ok(read) => Ok(buffer[..read].to_vec()),
                    Err(err) if err.kind() == io::ErrorKind::Interrupted => continue,
                    Err(err) => Err(err),
                };
                let failed = chunk.is_err();
                if sender.send(chunk).is_err() || failed {
                    return;
                }
            }
        });
        Self {
            chunks,
            chunk: Vec::new(),
            consumed: 0,
            turn_id,
        }
    }
}

impl Read for CancellableBody {
    fn read(&mut self, out: &mut [u8]) -> io::Result<usize> {
        let available = self.fill_buf()?;
        let count = available.len().min(out.len());
        out[..count].copy_from_slice(&available[..count]);
        self.consume(count);
        Ok(count)
    }
}

impl BufRead for CancellableBody {
    fn fill_buf(&mut self) -> io::Result<&[u8]> {
        while self.consumed == self.chunk.len() {
            match self.chunks.recv_timeout(CANCEL_CHECK_INTERVAL) {
                Ok(chunk) => {
                    self.chunk = chunk?;
                    self.consumed = 0;
                }
                Err(RecvTimeoutError::Timeout) => {
                    if super::is_cancelled(self.turn_id) {
                        return Err(io::Error::other("the run was cancelled"));
                    }
                }
                Err(RecvTimeoutError::Disconnected) => return Ok(&[]),
            }
        }
        Ok(&self.chunk[self.consumed..])
    }

    fn consume(&mut self, amount: usize) {
        self.consumed = (self.consumed + amount).min(self.chunk.len());
    }
}
