//! External search providers.
//!
//! XIRO's own index stays the first answer: it is local, it is private, and it
//! is the only part of search that works with no network at all. But it holds
//! about five thousand pages, and a good number of popular sites refuse to be
//! crawled — so a query can be legitimate and still have nothing behind it.
//!
//! This module is the seam for the second source: a **SearXNG** instance, which
//! is a metasearch front end the reader (or whoever deploys XIRO) points XIRO
//! at. Nothing here talks to Google or Bing directly, nothing parses their HTML,
//! and nothing pretends an external result is a crawled page: every result
//! carries `source: "web"` and the engine that answered for it.

use serde::Serialize;

pub mod health;
pub mod searxng;

/// One result from an external provider, as that provider wrote it.
///
/// `snippet` is copied from the provider or left empty. XIRO never synthesises
/// one, and never falls back to fetching the page to build one.
#[derive(Debug, Clone, Serialize)]
pub struct WebResult {
    pub url: String,
    pub title: String,
    pub snippet: String,
    /// The upstream engine SearXNG merged this from (`google`, `brave`, …), or
    /// the provider name when it does not say.
    pub engine: String,
    /// Position within the provider's own list, 1-based.
    pub rank: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ProviderState {
    /// Answered, and the answer was used.
    Ok,
    /// Configured but did not answer in time.
    Timeout,
    /// Configured but returned an error: an HTTP status, an anti-bot page, or
    /// something that was not JSON.
    Failed,
    /// No endpoint is configured. This is the shipped default and it is not a
    /// failure — XIRO simply answers from its own index.
    NotConfigured,
    /// Configured, but the endpoint reported no results for this query.
    Empty,
    /// The breaker is open after repeated failures; the provider is not being
    /// called at all until the cooldown expires.
    Paused,
    /// The page was sent before the provider answered. The web section loads
    /// into the already-rendered page, so a slow or dead endpoint costs the
    /// reader nothing.
    Pending,
}

impl ProviderState {
    pub fn is_success(self) -> bool {
        matches!(self, ProviderState::Ok | ProviderState::Empty)
    }
}

/// Why a provider call failed. Rendered into the page for the person who
/// configured the endpoint, and never into a fake result.
#[derive(Debug, Clone)]
pub enum ProviderFailure {
    /// The endpoint did not answer inside the timeout.
    Timeout,
    /// Non-success HTTP status, with the status and the content type.
    Http { status: u16, content_type: String },
    /// A 200 response that was not JSON — the anti-bot page case, which is the
    /// one that silently breaks naive clients.
    NotJson { status: u16, content_type: String },
    /// JSON, but not the shape SearXNG documents.
    BadShape(String),
    /// The client could not even build or send the request.
    Transport(String),
}

impl ProviderFailure {
    /// Plain-language explanation, shown in the result page's status line.
    pub fn detail(&self) -> String {
        match self {
            ProviderFailure::Timeout => "the web provider did not answer in time".to_string(),
            ProviderFailure::Http { status, content_type } => format!(
                "the web provider answered HTTP {status} ({content_type})"
            ),
            ProviderFailure::NotJson { status, content_type } => format!(
                "the web provider answered HTTP {status} with {content_type} instead of JSON \
                 — many instances disable the JSON API"
            ),
            ProviderFailure::BadShape(what) => format!("the web provider sent {what}"),
            ProviderFailure::Transport(what) => format!("could not reach the web provider: {what}"),
        }
    }

    pub fn state(&self) -> ProviderState {
        match self {
            ProviderFailure::Timeout => ProviderState::Timeout,
            _ => ProviderState::Failed,
        }
    }
}

/// What one provider did for one query. Travels in the response so the API and
/// the page can both say where the results came from.
#[derive(Debug, Clone, Serialize)]
pub struct ProviderReport {
    pub provider: String,
    pub state: ProviderState,
    pub results: usize,
    pub took_ms: f64,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub detail: Option<String>,
    /// Which upstream engines actually contributed, when the provider says.
    #[serde(skip_serializing_if = "Vec::is_empty")]
    pub engines: Vec<String>,
}
