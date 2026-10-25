//! The route inventory (A1, `docs/routes.json`) as Rust data. The table itself is generated into
//! [`crate::routes_table`]; these are its types.

/// Which reference worker owns a route. After the port they're all one `n3xu5d`, dispatched by
/// `Host` and path, but the origin stays useful for parity work.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Worker {
    Auth,
    EmailGate,
    ManagementPortal,
    N3xu5Home,
    N3xu5Pages,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Method {
    Get,
    Post,
    Put,
    Delete,
    /// The reference matches the path regardless of method (it branches inside the handler).
    Any,
    /// The Email Routing entry point (`email-gate`'s `email()` handler), not HTTP.
    Email,
}

impl Method {
    pub fn as_str(self) -> &'static str {
        match self {
            Method::Get => "GET",
            Method::Post => "POST",
            Method::Put => "PUT",
            Method::Delete => "DELETE",
            Method::Any => "ANY",
            Method::Email => "EMAIL",
        }
    }
}

/// Who may call a route, as the reference enforces it.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Auth {
    /// No session needed. Entry points like login pages may still *read* a session.
    Anon,
    User,
    Crew,
    /// Seed-only role; there is no elevation path to it.
    Admin,
    /// `Authorization: Bearer` with an OIDC access token.
    OidcBearer,
    /// A relying party's client id + secret.
    RpSecret,
    /// HTTP Basic (management portal).
    Basic,
    /// Password accepted, PGP challenge outstanding.
    PgpStage,
}

/// Accepted request body. `FormOrJson`: the reference's `body()` reads either, so values can
/// arrive as strings (form) or JSON values. See [`crate::wire::lenient`].
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum BodyKind {
    None,
    Form,
    Json,
    FormOrJson,
    Multipart,
    Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ResponseKind {
    Page,
    Redirect,
    Json,
    Bytes,
    Zip,
    /// A browser ES module (`static/js`, `static/vendor`).
    Module,
    None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum RateLimit {
    /// `RL_AUTH`: 5 per minute per client.
    Auth,
    /// `RL_MSG`: 3 per minute per client.
    Msg,
}

/// Whether the route is part of the Rust port.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum Port {
    Yes,
    /// In-site chat; replaced by Matrix (D-8).
    NoChat,
    /// SAVUG draft tables; SAVUG returns later as a module tenant (D-9).
    NoSavug,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Route {
    pub worker: Worker,
    pub method: Method,
    /// Literal, or a pattern with `:name` segments (e.g. `/board/t/:tid`).
    pub path: &'static str,
    /// Reference handler function, for tracing parity questions back to the JS.
    pub handler: &'static str,
    pub auth: Auth,
    pub body: BodyKind,
    pub response: ResponseKind,
    pub rate_limit: Option<RateLimit>,
    pub port: Port,
    /// `<worker>/src/index.js:<line>` in the pinned reference.
    pub source: &'static str,
}
