//! Obel Mono, the default face of every n3xu5 page: self-hosted, so no page sends a visitor's
//! address to a font CDN. It's built into the binary because pages on every host use it (the
//! co-op, `sso.`, projects, members' sites), and those hosts share no asset directory.
//! Licence: SIL OFL 1.1, `static/fonts/OFL.txt`, also served beside the fonts.

use axum::extract::Request;
use axum::http::{Method, header};
use axum::response::{IntoResponse, Response};

/// The token, the two faces and the rule that stops `<code>`/`<pre>` falling back to the
/// browser's own monospace. Every page's stylesheet includes it, last.
pub const FONT_CSS: &str = include_str!("../templates/font.css").trim_ascii_end();

/// The version is in the names, so these can be cached for good.
const IMMUTABLE: &str = "public, max-age=31536000, immutable";

/// Served path → (content type, body).
const FILES: [(&str, &str, &[u8]); 4] = [
    (
        "/fonts/ObelMono-1.001-VF.woff2",
        "font/woff2",
        include_bytes!("../../../static/fonts/ObelMono-1.001-VF.woff2"),
    ),
    (
        "/fonts/ObelMono-1.001-Italic-VF.woff2",
        "font/woff2",
        include_bytes!("../../../static/fonts/ObelMono-1.001-Italic-VF.woff2"),
    ),
    (
        "/fonts/OFL.txt",
        "text/plain; charset=utf-8",
        include_bytes!("../../../static/fonts/OFL.txt"),
    ),
    (
        "/fonts/AUTHORS.txt",
        "text/plain; charset=utf-8",
        include_bytes!("../../../static/fonts/AUTHORS.txt"),
    ),
];

/// A font file, on any host. Exact paths only, so a member's own `/fonts/` keeps working.
pub fn serve(req: &Request) -> Option<Response> {
    if !matches!(*req.method(), Method::GET | Method::HEAD) {
        return None;
    }
    let path = req.uri().path();
    let (_, content_type, body) = FILES.iter().find(|(p, ..)| *p == path)?;
    Some(
        (
            [
                (header::CONTENT_TYPE, *content_type),
                (header::CACHE_CONTROL, IMMUTABLE),
            ],
            *body,
        )
            .into_response(),
    )
}
