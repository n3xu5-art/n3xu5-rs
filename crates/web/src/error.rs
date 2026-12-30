//! Error responses in the reference's shape: `{"error": "<message>"}` with a status. An
//! unexpected failure is `500 {"error":"internal error"}`, as the reference's top-level catch
//! answers. The detail goes to the log, never to the client.

use axum::Json;
use axum::http::StatusCode;
use axum::response::{IntoResponse, Response};
use n3xu5_api::wire::ApiError;

#[derive(Debug)]
pub enum AppError {
    /// An expected failure the client sees verbatim.
    Status(StatusCode, String),
    /// Anything else: logged, answered as `internal error`.
    Internal(String),
}

impl AppError {
    pub fn new(status: StatusCode, message: impl Into<String>) -> AppError {
        AppError::Status(status, message.into())
    }

    pub fn not_found() -> AppError {
        AppError::new(StatusCode::NOT_FOUND, "not found")
    }
}

impl IntoResponse for AppError {
    fn into_response(self) -> Response {
        let (status, error) = match self {
            AppError::Status(s, m) => (s, m),
            AppError::Internal(detail) => {
                tracing::error!(%detail, "internal error");
                (
                    StatusCode::INTERNAL_SERVER_ERROR,
                    "internal error".to_string(),
                )
            }
        };
        let mut r = (status, Json(ApiError { error })).into_response();
        if status == StatusCode::SERVICE_UNAVAILABLE {
            let a_minute = axum::http::HeaderValue::from_static("60");
            (r.headers_mut()).insert(axum::http::header::RETRY_AFTER, a_minute);
        }
        r
    }
}

impl From<sqlx::Error> for AppError {
    fn from(e: sqlx::Error) -> AppError {
        AppError::Internal(format!("db: {e}"))
    }
}

impl From<n3xu5_store::StoreError> for AppError {
    fn from(e: n3xu5_store::StoreError) -> AppError {
        if e.is_full() {
            return crate::disk::full();
        }
        AppError::Internal(format!("store: {e}"))
    }
}
