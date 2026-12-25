//! Prometheus metrics for HTTP server monitoring
//!
//! This module provides comprehensive metrics collection including:
//! - HTTP request/response metrics (count, duration, status codes)
//! - HL7 message metrics (by message type and trigger event)
//! - Error tracking
//! - Active connections

#[cfg(feature = "metrics")]
use axum::{Router, extract::Request, middleware::Next, response::Response, routing::get};
#[cfg(feature = "metrics")]
use metrics::{counter, describe_counter, describe_gauge, describe_histogram, gauge, histogram};
#[cfg(feature = "metrics")]
use metrics_exporter_prometheus::{Matcher, PrometheusBuilder, PrometheusHandle};
#[cfg(feature = "metrics")]
use std::time::Instant;

/// Cached handle so repeat calls return the installed recorder instead
/// of panicking (a global recorder can only be installed once).
#[cfg(feature = "metrics")]
static METRICS_HANDLE: std::sync::OnceLock<PrometheusHandle> = std::sync::OnceLock::new();

/// Serializes recorder installation so a failed `install_recorder` always
/// means a foreign recorder (never a lost race with our own install).
#[cfg(feature = "metrics")]
static METRICS_INIT_LOCK: std::sync::Mutex<()> = std::sync::Mutex::new(());

/// Initialize Prometheus metrics registry
///
/// Sets up all metrics with descriptions and returns a handle for
/// exposing metrics via HTTP endpoint.
///
/// This function is idempotent: the first call installs the global
/// recorder, and subsequent calls return a clone of the same handle.
///
/// # Panics
///
/// Panics if a foreign global recorder is already installed. Use
/// [`try_init_metrics`] for a fallible variant.
///
/// # Example
///
/// ```no_run
/// # #[cfg(feature = "metrics")]
/// # {
/// use vyna_hl7_http::metrics::init_metrics;
///
/// let metrics_handle = init_metrics();
/// # }
/// ```
#[cfg(feature = "metrics")]
pub fn init_metrics() -> PrometheusHandle {
    try_init_metrics().expect("failed to install metrics recorder")
}

/// Try to initialize the Prometheus metrics registry.
///
/// Returns `Err` instead of panicking when a foreign global recorder
/// is already installed. Repeat calls return the installed handle.
///
/// # Example
///
/// ```no_run
/// # #[cfg(feature = "metrics")]
/// # {
/// use vyna_hl7_http::metrics::try_init_metrics;
///
/// let metrics_handle = try_init_metrics().unwrap();
/// # }
/// ```
#[cfg(feature = "metrics")]
pub fn try_init_metrics() -> Result<PrometheusHandle, metrics_exporter_prometheus::BuildError> {
    if let Some(handle) = METRICS_HANDLE.get() {
        return Ok(handle.clone());
    }
    // Serialize installation; without this, two racing threads could both
    // attempt `install_recorder` and the loser would see a spurious
    // "foreign recorder" error from the winner's install.
    let _guard = METRICS_INIT_LOCK.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(handle) = METRICS_HANDLE.get() {
        return Ok(handle.clone());
    }

    // Configure histogram buckets for response times
    // Buckets: 1ms, 5ms, 10ms, 25ms, 50ms, 100ms, 250ms, 500ms,
    // 1s, 2.5s, 5s, 10s
    let builder = PrometheusBuilder::new().set_buckets_for_metric(
        Matcher::Full("http_request_duration_seconds".to_string()),
        &[
            0.001, 0.005, 0.01, 0.025, 0.05, 0.1, 0.25, 0.5, 1.0, 2.5, 5.0, 10.0,
        ],
    )?;

    let handle = builder.install_recorder()?;

    // Describe all metrics
    describe_counter!(
        "http_requests_total",
        "Total number of HTTP requests processed"
    );
    describe_histogram!(
        "http_request_duration_seconds",
        "HTTP request duration in seconds"
    );
    describe_counter!("http_request_errors_total", "Total number of HTTP errors");
    describe_gauge!(
        "http_active_connections",
        "Number of active HTTP connections"
    );

    describe_counter!(
        "hl7_messages_total",
        "Total number of HL7 messages processed"
    );
    describe_counter!(
        "hl7_message_errors_total",
        "Total number of HL7 message processing errors"
    );
    describe_histogram!("hl7_message_size_bytes", "Size of HL7 messages in bytes");

    let _ = METRICS_HANDLE.set(handle.clone());
    Ok(handle)
}

/// Metrics middleware for HTTP requests
///
/// Tracks request count, duration, and errors with labels for:
/// - HTTP method
/// - HTTP status code
/// - Endpoint path: the route as it is declared (`/patients/{id}`), or
///   `unmatched` for a request no route answers. Every label value is kept
///   in memory, so it must not be free for the client to choose
///
/// # Example
///
/// ```no_run
/// # #[cfg(feature = "metrics")]
/// # {
/// use axum::{Router, routing::post};
/// use vyna_hl7_http::metrics::metrics_middleware;
///
/// # async fn handler() -> &'static str { "OK" }
/// let app: Router = Router::new()
///     .route("/", post(handler))
///     .layer(axum::middleware::from_fn(metrics_middleware));
/// # }
/// ```
#[cfg(feature = "metrics")]
pub async fn metrics_middleware(request: Request, next: Next) -> Response {
    // Labels are kept in memory for good: neither may be a value the client
    // makes up.
    let method = match request.method().as_str() {
        known @ ("GET" | "POST" | "PUT" | "PATCH" | "DELETE" | "HEAD" | "OPTIONS") => known,
        _ => "OTHER",
    }
    .to_string();
    let path = request
        .extensions()
        .get::<axum::extract::MatchedPath>()
        .map_or("unmatched", |route| route.as_str())
        .to_string();
    let start = Instant::now();

    // The guard also counts down when the client goes away and this future
    // is dropped before there is a response.
    struct Active;
    impl Drop for Active {
        fn drop(&mut self) {
            gauge!("http_active_connections").decrement(1.0);
        }
    }
    gauge!("http_active_connections").increment(1.0);
    let active = Active;

    // Process request
    let response = next.run(request).await;
    drop(active);

    let duration = start.elapsed();
    let status = response.status().as_u16().to_string();

    // Record metrics with labels
    counter!("http_requests_total", "method" => method.clone(), "status" => status.clone(), "path" => path.clone())
        .increment(1);

    histogram!("http_request_duration_seconds", "method" => method.clone(), "path" => path.clone())
        .record(duration.as_secs_f64());

    // Track errors
    if response.status().is_client_error() || response.status().is_server_error() {
        counter!("http_request_errors_total", "method" => method, "status" => status, "path" => path)
            .increment(1);
    }

    response
}

/// Record HL7 message metrics
///
/// Tracks HL7 message processing with labels for:
/// - Message type (e.g., ADT, ORU)
/// - Trigger event (e.g., A01, R01)
/// - Processing direction (inbound/outbound)
/// - Processing status (success/error)
///
/// # Arguments
///
/// * `message` - The HL7 message to record metrics for
/// * `direction` - "inbound" or "outbound"
/// * `success` - Whether the message was processed successfully
///
/// # Example
///
/// ```no_run
/// # #[cfg(feature = "metrics")]
/// # {
/// use vyna_hl7_http::metrics::record_hl7_message_metrics;
/// use vyna_hl7_core::Message;
///
/// # fn example(message: &Message) {
/// record_hl7_message_metrics(message, "inbound", true);
/// # }
/// # }
/// ```
#[cfg(feature = "metrics")]
pub fn record_hl7_message_metrics(
    message: &vyna_hl7_core::Message,
    direction: &str,
    success: bool,
) {
    use vyna_hl7_terser::Terser;

    let terser = Terser::new(message);

    // A sender can put anything here, and every label is kept in memory.
    let code = |path: &str| match terser.get(path).ok().flatten() {
        None | Some("") => "UNKNOWN",
        Some(code) if is_message_code(code) => code,
        Some(_) => "OTHER",
    };
    let message_type = code("MSH-9-1");
    let trigger_event = code("MSH-9-2");

    let status = if success { "success" } else { "error" };

    // Encode the message to get size
    let message_size = message.encode().len();

    // Record metrics with labels
    counter!(
        "hl7_messages_total",
        "message_type" => message_type.to_string(),
        "trigger_event" => trigger_event.to_string(),
        "direction" => direction.to_string(),
        "status" => status.to_string()
    )
    .increment(1);

    histogram!(
        "hl7_message_size_bytes",
        "message_type" => message_type.to_string(),
        "direction" => direction.to_string()
    )
    .record(message_size as f64);

    // Record errors
    if !success {
        counter!(
            "hl7_message_errors_total",
            "message_type" => message_type.to_string(),
            "trigger_event" => trigger_event.to_string(),
            "direction" => direction.to_string()
        )
        .increment(1);
    }
}

/// Create a metrics endpoint router
///
/// Returns a Router with a `/metrics` endpoint that exposes Prometheus metrics.
///
/// # Arguments
///
/// * `handle` - The PrometheusHandle from `init_metrics()`
///
/// # Example
///
/// ```no_run
/// # #[cfg(feature = "metrics")]
/// # {
/// use vyna_hl7_http::metrics::{init_metrics, metrics_endpoint};
/// use axum::Router;
///
/// # async fn example() {
/// let metrics_handle = init_metrics();
/// let metrics_router = metrics_endpoint(metrics_handle);
///
/// // Merge with your main router
/// let app = Router::new()
///     .merge(metrics_router);
/// # }
/// # }
/// ```
#[cfg(feature = "metrics")]
pub fn metrics_endpoint(handle: PrometheusHandle) -> Router {
    Router::new().route("/metrics", get(move || async move { handle.render() }))
}

/// Increment the active connections gauge
///
/// Call this when a new connection is accepted.
#[cfg(feature = "metrics")]
pub fn increment_active_connections() {
    gauge!("http_active_connections").increment(1.0);
}

/// Decrement the active connections gauge
///
/// Call this when a connection is closed.
#[cfg(feature = "metrics")]
pub fn decrement_active_connections() {
    gauge!("http_active_connections").decrement(1.0);
}

/// Whether `code` has the form of a message type or trigger event (`ADT`,
/// `A01`).
#[cfg(feature = "metrics")]
fn is_message_code(code: &str) -> bool {
    code.len() == 3
        && code
            .bytes()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
}

#[cfg(test)]
#[cfg(feature = "metrics")]
mod tests {
    use super::*;

    #[tokio::test]
    async fn labels_are_not_for_the_client_to_choose() {
        use axum::body::Body;
        use tower::ServiceExt;

        let handle = init_metrics();
        let app = Router::new()
            .route("/patients/{id}", get(|| async { "ok" }))
            .layer(axum::middleware::from_fn(metrics_middleware));
        for (method, path) in [
            ("GET", "/patients/4711"),
            ("GET", "/made-up-path"),
            ("MADEUP", "/patients/4712"),
        ] {
            let request = Request::builder()
                .method(method)
                .uri(path)
                .body(Body::empty())
                .unwrap();
            app.clone().oneshot(request).await.unwrap();
        }
        let message = vyna_hl7_parser::parse_message(
            "MSH|^~\\&|A|B|C|D|20240101||made-up-type^A01|1|P|2.5\rPID|1",
        )
        .unwrap();
        record_hl7_message_metrics(&message, "inbound", true);

        let text = handle.render();
        assert!(text.contains("path=\"/patients/{id}\""), "{text}");
        assert!(text.contains("path=\"unmatched\""), "{text}");
        for value in ["4711", "4712", "made-up", "MADEUP"] {
            assert!(!text.contains(value), "{value}: {text}");
        }
    }

    /// What is recorded shows in both handles. The whole texts cannot be
    /// compared: other tests record at the same time.
    fn assert_same_recorder(a: &PrometheusHandle, b: &PrometheusHandle, probe: &'static str) {
        counter!(probe).increment(1);
        let line = format!("{probe} 1");
        assert!(a.render().contains(&line));
        assert!(b.render().contains(&line));
    }

    #[test]
    fn test_init_metrics() {
        let _handle = init_metrics();
        // Just verify it doesn't panic
    }

    #[test]
    fn test_init_metrics_idempotent() {
        // A second call must not panic (installing a second global
        // recorder would) and must return the same recorder.
        let first = init_metrics();
        let second = init_metrics();
        assert_same_recorder(&first, &second, "init_probe");
    }

    #[test]
    fn test_try_init_metrics_idempotent() {
        // Repeat calls return the installed handle without panicking,
        // regardless of test execution order.
        let first = try_init_metrics().expect("try_init should succeed");
        let second = try_init_metrics().expect("second try_init returns handle");
        assert_same_recorder(&first, &second, "try_init_probe");
    }
}
