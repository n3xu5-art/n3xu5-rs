//! Blobs the browser's primitives made (`scripts/udk-vectors.mjs`), opened here.

use base64::Engine as _;
use base64::engine::general_purpose::STANDARD;
use n3xu5_client::{
    ClientError, Kdf, KeyInfo, data_private_key, normalize_phrase, open_as, open_blob, seal_as,
    seal_blob, split_password, unlock, verifier,
};
use serde_json::Value;

fn vectors() -> (Value, KeyInfo, [u8; 32]) {
    let v: Value =
        serde_json::from_str(include_str!("fixtures/browser-vectors.json")).expect("fixture");
    let info: KeyInfo = serde_json::from_value(v["info"].clone()).expect("info");
    let udk: [u8; 32] = STANDARD
        .decode(v["udk"].as_str().unwrap())
        .unwrap()
        .try_into()
        .unwrap();
    (v, info, udk)
}

#[test]
fn every_wrapper_the_browser_makes_opens_here() {
    let (v, info, udk) = vectors();
    for name in ["phrase", "recovery", "password"] {
        let typed = v[name].as_str().unwrap();
        assert_eq!(unlock(typed, &info).as_ref(), Ok(&udk), "{name}");
    }
}

#[test]
fn a_wrong_answer_opens_nothing() {
    let (_, info, _) = vectors();
    assert_eq!(unlock("not it", &info), Err(ClientError::NotOpened));
}

#[test]
fn the_rest_of_the_browsers_formats_match() {
    let (v, info, udk) = vectors();
    assert_eq!(
        normalize_phrase(v["phrase"].as_str().unwrap()),
        v["normalized"]
    );
    assert_eq!(verifier(&udk), v["verifier"]);
    assert_eq!(
        data_private_key(&udk, &info).unwrap(),
        "-----BEGIN TEST KEY-----"
    );
    let blob = STANDARD
        .decode(v["file"]["blob"].as_str().unwrap())
        .unwrap();
    assert_eq!(
        open_blob(&udk, &blob).unwrap(),
        v["file"]["plain"].as_str().unwrap().as_bytes()
    );
}

#[test]
fn a_sealed_blob_opens_and_tampering_is_caught() {
    let key = [7u8; 32];
    let mut blob = seal_blob(&key, b"hello").unwrap();
    assert_eq!(open_blob(&key, &blob).unwrap(), b"hello");
    blob[14] ^= 1;
    assert_eq!(open_blob(&key, &blob), Err(ClientError::NotOpened));
    assert_eq!(open_blob(&key, b"short"), Err(ClientError::NotOpened));
}

#[test]
fn a_hostile_server_cant_demand_absurd_settings() {
    let (_, mut info, _) = vectors();
    let kdf = info.kdf.as_mut().unwrap();
    kdf.m = u32::MAX;
    info.login_kdf = None;
    info.recovery_kdf = None;
    assert_eq!(unlock("x", &info), Err(ClientError::BadSettings));
}

#[test]
fn the_password_splits_as_it_does_in_the_browser() {
    let (v, _, udk) = vectors();
    let password = v["password"].as_str().unwrap();
    let split = &v["split"];
    let keys = split_password(password, split["salt"].as_str().unwrap()).unwrap();
    assert_eq!(keys.auth, split["auth"]);

    let kdf: Kdf = serde_json::from_value(split["kdf"].clone()).unwrap();
    let info = KeyInfo {
        login_kdf: Some(kdf),
        udk_login_wrapped: split["wrapped"].as_str().map(String::from),
        ..KeyInfo::default()
    };
    assert_eq!(unlock(password, &info).as_ref(), Ok(&udk));
    assert_eq!(unlock("not it", &info), Err(ClientError::NotOpened));
}

#[test]
fn a_sealed_thing_opens_only_as_what_it_is() {
    let key = [7u8; 32];
    let part = seal_as(&key, b"part", b"body").unwrap();
    assert_eq!(open_as(&key, b"part", &part).unwrap(), b"body");
    assert!(open_as(&key, b"list", &part).is_err());
    assert!(open_blob(&key, &part).is_err());
    // With nothing said, it's the seal that the browser makes.
    let plain = seal_as(&key, b"", b"body").unwrap();
    assert_eq!(open_blob(&key, &plain).unwrap(), b"body");
}
