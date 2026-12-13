//! What every HTML page of the relay shares: the stylesheet, the logo, the favicon and the strict
//! response headers (no scripts, no external requests; the CSP says so and the browser enforces it).

use axum::http::{HeaderName, HeaderValue, header};
use axum::response::{IntoResponse, Response};

/// the harness's own tokens ("Graphite" dark, "Pled Light") and the page components.
pub(crate) const CSS: &str = include_str!("site.css");

/// The `<link rel="icon">` tag: the Pled mark as a data URI.
pub(crate) const ICON: &str = "<link rel=\"icon\" href=\"data:image/svg+xml,%3Csvg xmlns='http://www.w3.org/2000/svg' viewBox='0 0 256 256' shape-rendering='crispEdges'%3E%3Crect width='256' height='256' rx='57' fill='%2330362C'/%3E%3Cpath d='M64 56H160V72H184V136H168V152H104V200H64V56ZM104 88V120H144V88H104Z' fill='%23D6DCAA' fill-rule='evenodd'/%3E%3Cpath d='M64 56H104V88H64ZM144 72H184V104H160V88H144ZM104 120H136V152H104ZM64 152H104V184H64Z' fill='%23A7B67F'/%3E%3Cpath d='M64 104H104V120H64ZM136 56H152V88H136ZM152 120H168V136H152ZM80 136H96V152H80ZM80 184H96V200H80Z' fill='%23F0DEB9'/%3E%3Cpath d='M64 200H72V208H64ZM80 200H88V216H80ZM96 200H104V208H96Z' fill='%23D6DCAA'/%3E%3C/svg%3E\">";

/// The wordmark, inline: the Pled pixel "P" mark, then "led" and the edition.
pub(crate) const BRAND: &str = "<svg viewBox=\"0 0 256 256\" shape-rendering=\"crispEdges\" role=\"img\" aria-label=\"P\"><rect width=\"256\" height=\"256\" rx=\"57\" fill=\"#30362C\" shape-rendering=\"geometricPrecision\"/><path d=\"M64 56H160V72H184V136H168V152H104V200H64V56ZM104 88V120H144V88H104Z\" fill=\"#D6DCAA\" fill-rule=\"evenodd\"/><path d=\"M64 56H104V88H64ZM144 72H184V104H160V88H144ZM104 120H136V152H104ZM64 152H104V184H64Z\" fill=\"#A7B67F\"/><path d=\"M64 104H104V120H64ZM136 56H152V88H136ZM152 120H168V136H152ZM80 136H96V152H80ZM80 184H96V200H80Z\" fill=\"#F0DEB9\"/><path d=\"M64 200H72V208H64ZM80 200H88V216H80ZM96 200H104V208H96Z\" fill=\"#D6DCAA\"/></svg><span class=\"wm\">led</span><span class=\"ed\">Harness</span>";

/// Fills the `<!--icon-->`, `<!--css-->` and `<!--brand-->` slots of a page template.
pub(crate) fn fill(template: &str) -> String {
    template
        .replace("<!--icon-->", ICON)
        .replace("<!--css-->", CSS)
        .replace("<!--brand-->", BRAND)
}

/// A page response with the security headers. `csp` differs per page only in `form-action`.
pub(crate) fn html(
    status: axum::http::StatusCode,
    csp: &'static str,
    cache: &'static str,
    body: String,
) -> Response {
    let headers: [(HeaderName, HeaderValue); 5] = [
        (
            header::CONTENT_TYPE,
            HeaderValue::from_static("text/html; charset=utf-8"),
        ),
        (
            header::CONTENT_SECURITY_POLICY,
            HeaderValue::from_static(csp),
        ),
        (
            header::X_CONTENT_TYPE_OPTIONS,
            HeaderValue::from_static("nosniff"),
        ),
        (
            header::REFERRER_POLICY,
            HeaderValue::from_static("no-referrer"),
        ),
        (header::CACHE_CONTROL, HeaderValue::from_static(cache)),
    ];
    (status, headers, body).into_response()
}
