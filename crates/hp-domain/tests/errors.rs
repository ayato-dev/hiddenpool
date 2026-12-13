use hp_domain::error::{CommandError, ErrorCode};

#[test]
fn error_code_serializes_screaming_snake() {
    assert_eq!(
        serde_json::to_string(&ErrorCode::ConfirmationRequired).unwrap(),
        "\"CONFIRMATION_REQUIRED\""
    );
}

#[test]
fn command_error_uses_code_as_i18n_key() {
    let e = CommandError::new(
        ErrorCode::ValidationError,
        [("field", "limits.parallel_launches")],
    );
    assert_eq!(e.message.key, "errors.VALIDATION_ERROR");
    assert_eq!(e.message.args["field"], "limits.parallel_launches");
    assert!(!e.retryable);
}

#[test]
fn busy_is_retryable() {
    assert!(CommandError::new(ErrorCode::Busy, []).retryable);
}

#[test]
fn timeout_and_queue_full_are_retryable_but_storage_error_is_not() {
    assert!(CommandError::new(ErrorCode::Timeout, []).retryable);
    assert!(CommandError::new(ErrorCode::QueueFull, []).retryable);
    assert!(!CommandError::new(ErrorCode::StorageError, []).retryable);
}

#[test]
fn command_error_round_trips_through_json() {
    let e = CommandError::new(ErrorCode::Internal, []);
    let back: CommandError = serde_json::from_str(&serde_json::to_string(&e).unwrap()).unwrap();
    assert_eq!(back, e);
}
