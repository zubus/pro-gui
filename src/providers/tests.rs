use std::cell::Cell;
use std::sync::mpsc;

use reqwest::StatusCode;

use super::http::status_error;
use super::*;

const NOT_FOUND_BODY: &str =
    r#"{"error":{"message":"Requested entity was not found.","code":"not_found"}}"#;

fn create_failing_with(
    turn_id: i64,
    status: StatusCode,
    body: &str,
    parent_missing: bool,
) -> (Vec<WorkerEvent>, bool) {
    let (tx, rx) = mpsc::channel();
    let checked = Cell::new(false);
    let created = create_with_retry(
        &tx,
        turn_id,
        "Gemini",
        "Submitting...",
        || Err::<(), _>(status_error(status, body)),
        || {
            checked.set(true);
            parent_missing
        },
    );
    assert!(created.is_none());
    (rx.try_iter().collect(), checked.get())
}

fn failure_text(events: &[WorkerEvent]) -> Option<String> {
    events.iter().find_map(|event| match event {
        WorkerEvent::Snapshot(snapshot) if snapshot.status == "failed" => {
            snapshot.error_text.clone()
        }
        _ => None,
    })
}

#[test]
fn a_chained_request_whose_previous_reply_is_gone_asks_for_a_resend() {
    let (events, checked) =
        create_failing_with(91_001, StatusCode::NOT_FOUND, NOT_FOUND_BODY, true);
    assert!(checked);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, WorkerEvent::ParentMissing { turn_id: 91_001 }))
    );
    assert_eq!(failure_text(&events), None);
}

#[test]
fn a_rejection_with_the_previous_reply_still_there_fails_with_the_api_message() {
    let (events, checked) =
        create_failing_with(91_002, StatusCode::NOT_FOUND, NOT_FOUND_BODY, false);
    assert!(checked);
    assert!(
        !events
            .iter()
            .any(|event| matches!(event, WorkerEvent::ParentMissing { .. }))
    );
    assert_eq!(
        failure_text(&events).as_deref(),
        Some("Requested entity was not found.")
    );
}

#[test]
fn only_a_rejected_request_looks_for_the_previous_reply() {
    let body = r#"{"error":{"message":"API key not valid."}}"#;
    for status in [StatusCode::UNAUTHORIZED, StatusCode::FORBIDDEN] {
        let (events, checked) = create_failing_with(91_003, status, body, true);
        assert!(!checked, "{status} should not look for the previous reply");
        assert_eq!(failure_text(&events).as_deref(), Some("API key not valid."));
    }

    let (events, checked) = create_failing_with(
        91_004,
        StatusCode::BAD_REQUEST,
        r#"{"error":{"message":"Previous response with id 'resp_1' not found.","code":"previous_response_not_found"}}"#,
        true,
    );
    assert!(checked);
    assert!(
        events
            .iter()
            .any(|event| matches!(event, WorkerEvent::ParentMissing { turn_id: 91_004 }))
    );
}

#[test]
fn a_spending_cap_is_final_while_a_rate_limit_is_retried() {
    let capped = status_error(
        StatusCode::TOO_MANY_REQUESTS,
        r#"{"error":{"code":429,"message":"Your project has exceeded its monthly spending cap. Please go to AI Studio at https://ai.studio/spend to manage your project spend cap.","status":"RESOURCE_EXHAUSTED"}}"#,
    );
    assert!(!capped.retryable);
    assert!(capped.message.starts_with("Your project has exceeded"));

    let limited = status_error(
        StatusCode::TOO_MANY_REQUESTS,
        r#"{"error":{"code":429,"message":"Resource has been exhausted (e.g. check quota).","status":"RESOURCE_EXHAUSTED"}}"#,
    );
    assert!(limited.retryable);
    assert!(!limited.is_rejected_request());

    let missing = status_error(StatusCode::NOT_FOUND, NOT_FOUND_BODY);
    assert!(missing.is_not_found() && missing.is_rejected_request());
    assert!(!missing.retryable);
}

#[test]
fn a_run_the_current_key_cannot_see_says_what_to_do() {
    let message = run_not_found("Gemini");
    assert!(message.starts_with("Gemini cannot find this run with the current API key."));
    assert!(message.contains("Send again"));
}

struct SilentBody;

impl std::io::Read for SilentBody {
    fn read(&mut self, _: &mut [u8]) -> std::io::Result<usize> {
        thread::sleep(Duration::from_secs(30));
        Ok(0)
    }
}

#[test]
fn a_cancellable_body_passes_every_line_through_and_ends_with_the_stream() {
    use std::io::BufRead;
    let mut body = http::CancellableBody::new(
        std::io::Cursor::new(b"data: one\n\ndata: two\n".to_vec()),
        91_101,
    );
    let lines: Vec<String> = (&mut body)
        .lines()
        .map(|line| line.expect("line"))
        .collect();
    assert_eq!(lines, ["data: one", "", "data: two"]);
}

#[test]
fn cancelling_a_silent_stream_does_not_wait_for_the_next_chunk() {
    use std::io::BufRead;
    let turn_id = 91_102;
    let mut body = http::CancellableBody::new(SilentBody, turn_id);
    set_cancelled(turn_id, true);
    let started = Instant::now();
    let result = body.fill_buf().map(<[u8]>::len);
    set_cancelled(turn_id, false);
    assert!(result.is_err(), "a cancelled read returned {result:?}");
    assert!(
        started.elapsed() < Duration::from_secs(2),
        "the cancel waited {:?} for a silent server",
        started.elapsed()
    );
}
