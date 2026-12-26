//! Built-in web centre of Ochag (assets embedded in the binary).
//!
//! The interface is a self-contained translucent graphite volcanic theme:
//! local OFL fonts, no CDN, no build step. It talks to the authenticated REST
//! API using the machine token kept in the browser.

use axum::extract::Path;
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

fn asset(content_type: &'static str, bytes: &'static [u8], cache: &'static str) -> Response {
    (
        StatusCode::OK,
        [
            (header::CONTENT_TYPE, content_type),
            (header::CACHE_CONTROL, cache),
        ],
        bytes,
    )
        .into_response()
}

pub async fn index() -> Response {
    asset(
        "text/html; charset=utf-8",
        include_bytes!("../web/index.html"),
        "no-cache",
    )
}

pub async fn style() -> Response {
    asset(
        "text/css; charset=utf-8",
        include_bytes!("../web/style.css"),
        "no-cache",
    )
}

pub async fn script() -> Response {
    asset(
        "text/javascript; charset=utf-8",
        include_bytes!("../web/app.js"),
        "no-cache",
    )
}

pub async fn icon() -> Response {
    asset(
        "image/svg+xml; charset=utf-8",
        include_bytes!("../web/icon.svg"),
        "public, max-age=3600",
    )
}

pub async fn font(Path(name): Path<String>) -> Response {
    let (content_type, bytes): (&'static str, &'static [u8]) = match name.as_str() {
        "golos-cyrillic.woff2" => (
            "font/woff2",
            include_bytes!("../web/fonts/golos-cyrillic.woff2"),
        ),
        "golos-latin.woff2" => (
            "font/woff2",
            include_bytes!("../web/fonts/golos-latin.woff2"),
        ),
        "unbounded-cyrillic.woff2" => (
            "font/woff2",
            include_bytes!("../web/fonts/unbounded-cyrillic.woff2"),
        ),
        "unbounded-latin.woff2" => (
            "font/woff2",
            include_bytes!("../web/fonts/unbounded-latin.woff2"),
        ),
        _ => {
            return (
                StatusCode::NOT_FOUND,
                [(header::CONTENT_TYPE, "text/plain; charset=utf-8")],
                "нет такого файла",
            )
                .into_response();
        }
    };
    asset(content_type, bytes, "public, max-age=86400")
}
