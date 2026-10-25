//! The encrypted crew board's JSON API (crew only). The plaintext forum at `/board` is HTML.

use serde::{Deserialize, Serialize};

use crate::endpoint::endpoint;
use crate::rows::BoardPostMeta;
use crate::wire::Ack;

#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct PostRequest {
    /// Ciphertext, encrypted client-side to every recipient.
    #[serde(default)]
    pub body: Option<String>,
}

endpoint!(ListBoard: Get "/api/board/list", () => Vec<BoardPostMeta>);
endpoint!(PostBoard: Post "/api/board/post", PostRequest => Ack);
