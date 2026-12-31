//! What the devices say to each other. All of it is hostile until it is examined, so it is little and strict.
//!
//! **With the meeting point** (`n3xu5-meet/1`): one stream, one line of JSON each way. A node says [`Say::Here`] and
//! stays. A computer that wants a file says [`Say::Ask`] and gets [`Nodes`]. At the same moment each of these nodes gets a
//! [`Meeting`], and sends a packet to that computer, which opens its own router for the answer.
//!
//! **With a node** (`n3xu5-pieces/1`): one stream for each piece. The request is [`Request`], always 52 bytes, and the
//! answer is the piece, or the stream ends with a number.

use std::net::{Ipv4Addr, SocketAddrV4};

use serde::{Deserialize, Serialize};

pub const MEET: &[u8] = b"n3xu5-meet/1";
pub const PIECES: &[u8] = b"n3xu5-pieces/1";
/// No line is longer.
pub const LINE: usize = 2048;
/// How many nodes one question gives.
pub const NODES: usize = 3;

pub type Token = [u8; 16];

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase", deny_unknown_fields)]
pub enum Say {
    /// This device has the files of the list with this number. `id` is the hash of its certificate.
    Here { pass: String, id: String, list: u64 },
    /// Who has the files of this list?
    Ask { pass: String, list: u64 },
}

/// To a node: somebody comes from this address, and says this token.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Meeting {
    pub from: SocketAddrV4,
    pub token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Nodes {
    pub nodes: Vec<Node>,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Node {
    pub at: SocketAddrV4,
    pub id: String,
    pub token: String,
}

/// "Piece 7 of file X."
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Request {
    pub token: Token,
    /// The SHA-256 of the full file.
    pub file: [u8; 32],
    pub piece: u32,
}

impl Request {
    pub const LEN: usize = 52;

    pub fn bytes(&self) -> [u8; Self::LEN] {
        let mut b = [0; Self::LEN];
        b[..16].copy_from_slice(&self.token);
        b[16..48].copy_from_slice(&self.file);
        b[48..].copy_from_slice(&self.piece.to_be_bytes());
        b
    }

    pub fn read(b: &[u8; Self::LEN]) -> Request {
        let (token, rest) = b.split_at(16);
        let (file, piece) = rest.split_at(32);
        Request {
            token: token.try_into().unwrap_or_default(),
            file: file.try_into().unwrap_or_default(),
            piece: u32::from_be_bytes(piece.try_into().unwrap_or_default()),
        }
    }
}

/// Whether an address is one of the open internet. A node and the meeting point never send a packet to another one, so
/// nobody can use them to touch a home network.
pub fn is_public(ip: Ipv4Addr) -> bool {
    let [a, b, c, _] = ip.octets();
    !(ip.is_private()
        || ip.is_loopback()
        || ip.is_link_local()
        || ip.is_multicast()
        || ip.is_documentation()
        || a == 0
        || a >= 240
        || (a == 100 && (64..128).contains(&b))
        || (a == 192 && b == 0 && c == 0)
        || (a == 192 && b == 88 && c == 99)
        || (a == 198 && (18..20).contains(&b)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn only_addresses_of_the_open_internet_are_public() {
        for ip in [
            "1.1.1.1",
            "100.63.0.1",
            "100.128.0.1",
            "172.32.0.1",
            "192.0.1.1",
            "239.0.0.1",
        ] {
            let public = ip != "239.0.0.1";
            assert_eq!(is_public(ip.parse().unwrap()), public, "{ip}");
        }
        for ip in [
            "10.0.0.1",
            "172.16.0.1",
            "172.31.255.255",
            "192.168.1.1",
            "127.0.0.1",
            "169.254.1.1",
            "100.64.0.1",
            "100.127.255.255",
            "0.0.0.0",
            "0.1.2.3",
            "255.255.255.255",
            "240.0.0.1",
            "224.0.0.1",
            "192.0.0.8",
            "192.0.2.1",
            "198.18.0.1",
            "198.19.255.1",
            "203.0.113.9",
        ] {
            assert!(!is_public(ip.parse().unwrap()), "{ip}");
        }
    }

    #[test]
    fn a_request_is_the_same_on_the_two_sides() {
        let r = Request {
            token: [7; 16],
            file: [9; 32],
            piece: 0x0102_0304,
        };
        let b = r.bytes();
        assert_eq!(Request::read(&b), r);
        assert_eq!(b[48..], [1, 2, 3, 4]);
    }

    #[test]
    fn the_words_are_strict() {
        let here = r#"{"here":{"pass":"p","id":"i","list":7}}"#;
        assert!(serde_json::from_str::<Say>(here).is_ok());
        for bad in [
            r#"{"here":{"pass":"p","id":"i","list":7,"name":"sam"}}"#,
            r#"{"here":{"pass":"p","id":"i","list":-1}}"#,
            r#"{"run":{}}"#,
            "",
        ] {
            assert!(serde_json::from_str::<Say>(bad).is_err(), "{bad}");
        }
        let v6 = r#"{"from":"[::1]:5","token":""}"#;
        assert!(serde_json::from_str::<Meeting>(v6).is_err());
    }
}
