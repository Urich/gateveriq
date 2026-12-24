use crate::service::Shared;
use axum::{
    extract::{MatchedPath, Request, State},
    http::{header, StatusCode},
    middleware::{self, Next},
    response::{IntoResponse, Response},
    Router,
};
use prometheus::{
    register_histogram_vec_with_registry, register_int_counter_vec_with_registry,
    register_int_counter_with_registry, Encoder, HistogramVec, IntCounter, IntCounterVec, Registry,
    TextEncoder,
};
use std::time::Instant;

pub(crate) struct Metrics {
    registry: Registry,
    requests: IntCounterVec,
    duration: HistogramVec,
    pub challenges: IntCounter,
    pub consumed: IntCounterVec,
    pub login_outcomes: IntCounterVec,
}

impl Metrics {
    pub fn new() -> prometheus::Result<Self> {
        let registry = Registry::new_custom(Some("gateveriq".into()), None)?;
        let metrics = Self {
            requests: register_int_counter_vec_with_registry!(
                "http_requests_total",
                "HTTP responses by API, route and status code.",
                &["api", "route", "status"],
                registry
            )?,
            duration: register_histogram_vec_with_registry!(
                "http_request_duration_seconds",
                "Time to produce an HTTP response in seconds.",
                &["api", "route"],
                registry
            )?,
            challenges: register_int_counter_with_registry!(
                "challenges_created_total",
                "New challenges committed to the database.",
                registry
            )?,
            consumed: register_int_counter_vec_with_registry!(
                "verifications_consumed_total",
                "First successful consumption of a verification token.",
                &["verification_method"],
                registry
            )?,
            login_outcomes: register_int_counter_vec_with_registry!(
                "login_outcomes_total",
                "New website login outcomes reported by integrations.",
                &["result"],
                registry
            )?,
            registry,
        };
        for method in ["pow", "pow_visual"] {
            metrics.consumed.with_label_values(&[method]);
        }
        for result in ["success", "failure"] {
            metrics.login_outcomes.with_label_values(&[result]);
        }
        Ok(metrics)
    }
}

pub(crate) fn instrument(router: Router, app: Shared, api: &'static str) -> Router {
    router.layer(middleware::from_fn_with_state((app, api), observe))
}

async fn observe(
    State((app, api)): State<(Shared, &'static str)>,
    request: Request,
    next: Next,
) -> Response {
    let route = request.extensions().get::<MatchedPath>().cloned();
    let route = route.as_ref().map_or("unmatched", MatchedPath::as_str);
    let start = Instant::now();
    let response = next.run(request).await;
    app.metrics
        .duration
        .with_label_values(&[api, route])
        .observe(start.elapsed().as_secs_f64());
    app.metrics
        .requests
        .with_label_values(&[api, route, response.status().as_str()])
        .inc();
    response
}

pub(crate) async fn scrape(State(app): State<Shared>) -> Response {
    let encoder = TextEncoder::new();
    match encoder.encode_to_string(&app.metrics.registry.gather()) {
        Ok(body) => ([(header::CONTENT_TYPE, encoder.format_type())], body).into_response(),
        Err(_) => StatusCode::INTERNAL_SERVER_ERROR.into_response(),
    }
}
