//! D-44: secrets sealed in the legacy format are rewritten in the current one at startup, still
//! open for their own row, and a second pass finds nothing to do.

mod common;

use common::*;
use n3xu5_auth::sealed::Reseal;
use n3xu5_web::sealed_rows::reseal_all;

#[tokio::test]
async fn legacy_rows_are_resealed_once_and_still_open() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let seal = &state.0.seal;
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
        .fetch_one(&db)
        .await
        .unwrap();
    let mut rows = Vec::new();
    for (method, aad_of, plain) in [
        ("totp", "totp", &b"JBSWY3DPEHPK3PXP"[..]),
        ("email_code", "email", &b"carol@example.org"[..]),
    ] {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method) VALUES (?, ?) RETURNING id",
        )
        .bind(uid)
        .bind(method)
        .fetch_one(&db)
        .await
        .unwrap();
        let aad = format!("{aad_of}:{uid}:{id}").into_bytes();
        sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
            .bind(seal.seal_legacy(plain, &aad))
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
        rows.push((id, aad, plain));
    }
    // One sealed under another key: left alone and counted, never "fixed".
    let other = n3xu5_auth::sealed::SealKey::from_bytes(&[7u8; 32]);
    let stray: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
    )
    .bind(uid)
    .fetch_one(&db)
    .await
    .unwrap();
    let stray_blob = other.seal_legacy(b"x", format!("totp:{uid}:{stray}").as_bytes());
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(&stray_blob)
        .bind(stray)
        .execute(&db)
        .await
        .unwrap();

    let first = reseal_all(&db, seal).await.unwrap();
    assert_eq!((first.rewritten, first.unopenable), (2, 1), "{first:?}");

    for (id, aad, plain) in &rows {
        let now: Vec<u8> =
            sqlx::query_scalar("SELECT secret_sealed FROM user_factors WHERE id = ?")
                .bind(id)
                .fetch_one(&db)
                .await
                .unwrap();
        assert_eq!(now[0], 2, "current format");
        assert_eq!(seal.reseal(&now, aad), Reseal::Current);
        assert_eq!(seal.open(&now, aad).as_deref(), Some(*plain));
    }
    let kept: Vec<u8> = sqlx::query_scalar("SELECT secret_sealed FROM user_factors WHERE id = ?")
        .bind(stray)
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(kept, stray_blob, "an unopenable row is left as it was");

    let second = reseal_all(&db, seal).await.unwrap();
    assert_eq!(second.rewritten, 0, "nothing left to do: {second:?}");
    assert_eq!(second.unopenable, 1);
}

/// Review of #67: a database whose every sealed row belongs to another key is a wrong key file,
/// which startup refuses rather than locking those members out; one stray row among good ones
/// isn't.
#[tokio::test]
async fn every_row_unopenable_means_the_wrong_key() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
        .fetch_one(&db)
        .await
        .unwrap();
    let other = n3xu5_auth::sealed::SealKey::from_bytes(&[9u8; 32]);
    for _ in 0..2 {
        let id: i64 = sqlx::query_scalar(
            "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
        )
        .bind(uid)
        .fetch_one(&db)
        .await
        .unwrap();
        sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
            .bind(other.seal(b"x", format!("totp:{uid}:{id}").as_bytes()))
            .bind(id)
            .execute(&db)
            .await
            .unwrap();
    }
    let done = reseal_all(&db, &state.0.seal).await.unwrap();
    assert_eq!((done.unopenable, done.rewritten, done.current), (2, 0, 0));
    assert!(done.wrong_key());

    let good: i64 = sqlx::query_scalar(
        "INSERT INTO user_factors (user_id, method) VALUES (?, 'totp') RETURNING id",
    )
    .bind(uid)
    .fetch_one(&db)
    .await
    .unwrap();
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(
            state
                .0
                .seal
                .seal(b"y", format!("totp:{uid}:{good}").as_bytes()),
        )
        .bind(good)
        .execute(&db)
        .await
        .unwrap();
    let done = reseal_all(&db, &state.0.seal).await.unwrap();
    assert_eq!((done.unopenable, done.current), (2, 1));
    assert!(
        !done.wrong_key(),
        "one good row: a stray, not the wrong key"
    );
    assert!(
        !n3xu5_web::sealed_rows::Resealed::default().wrong_key(),
        "no rows at all"
    );
}

// ── `n3x seal prune` (review of #67): rows no key opens, counted and removed ─────────────

use n3xu5_web::sealed_rows::{KeyLost, PruneError, prune, short_fingerprint};

/// Adds a factor for carol sealed under `key` (bound to its own row) and returns its id.
async fn factor(db: &sqlx::SqlitePool, key: &n3xu5_auth::sealed::SealKey, method: &str) -> i64 {
    let uid: i64 = sqlx::query_scalar("SELECT id FROM users WHERE handle = 'carol'")
        .fetch_one(db)
        .await
        .unwrap();
    let id: i64 =
        sqlx::query_scalar("INSERT INTO user_factors (user_id, method) VALUES (?, ?) RETURNING id")
            .bind(uid)
            .bind(method)
            .fetch_one(db)
            .await
            .unwrap();
    let label = if method == "totp" { "totp" } else { "email" };
    sqlx::query("UPDATE user_factors SET secret_sealed = ? WHERE id = ?")
        .bind(key.seal(b"x", format!("{label}:{uid}:{id}").as_bytes()))
        .bind(id)
        .execute(db)
        .await
        .unwrap();
    id
}

async fn factors(db: &sqlx::SqlitePool) -> i64 {
    sqlx::query_scalar("SELECT count(*) FROM user_factors WHERE secret_sealed IS NOT NULL")
        .fetch_one(db)
        .await
        .unwrap()
}

#[tokio::test]
async fn prune_counts_then_removes_only_the_rows_no_key_opens() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let seal = &state.0.seal;
    let other = n3xu5_auth::sealed::SealKey::from_bytes(&[5u8; 32]);
    factor(&db, seal, "totp").await;
    factor(&db, seal, "email_code").await;
    let stray = factor(&db, &other, "email_code").await;
    sqlx::query(
        "INSERT INTO email_codes (factor_id, code_hash, expires_at, sent_at) VALUES (?, 'h', 0, 0)",
    )
    .bind(stray)
    .execute(&db)
    .await
    .unwrap();

    let counted = prune(&db, seal, None, false).await.unwrap();
    assert_eq!(
        (counted.opened, counted.unopenable, counted.removed),
        (2, 1, 0)
    );
    assert_eq!(factors(&db).await, 3, "counting changes nothing");

    let done = prune(&db, seal, None, true).await.unwrap();
    assert_eq!((done.removed, done.fingerprint_removed), (1, false));
    assert_eq!(factors(&db).await, 2, "the two good ones stay");
    let codes: i64 = sqlx::query_scalar("SELECT count(*) FROM email_codes")
        .fetch_one(&db)
        .await
        .unwrap();
    assert_eq!(codes, 0, "its pending code went with it");
}

fn lost(recorded: &str, expect: Option<u64>) -> KeyLost {
    KeyLost {
        recorded: recorded.into(),
        expect,
    }
}

async fn record(db: &sqlx::SqlitePool, key: &n3xu5_auth::sealed::SealKey) {
    sqlx::query(
        "INSERT INTO instance_keys (purpose, fingerprint, first_seen) VALUES ('seal', ?, 0)",
    )
    .bind(key.fingerprint().as_slice())
    .execute(db)
    .await
    .unwrap();
}

#[tokio::test]
async fn prune_refuses_a_key_that_looks_wrong_rather_than_lost() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let seal = &state.0.seal;
    let other = n3xu5_auth::sealed::SealKey::from_bytes(&[6u8; 32]);
    factor(&db, &other, "totp").await;
    factor(&db, &other, "totp").await;

    // Not one opens and nothing on record: refused, even with --apply.
    let Err(PruneError::NothingOpens(2)) = prune(&db, seal, None, true).await else {
        panic!("a key that opens nothing looks wrong");
    };
    // Declared lost, but without the exact count: refused.
    let Err(PruneError::LostUnconfirmed(_)) =
        prune(&db, seal, Some(&lost("none", Some(1))), true).await
    else {
        panic!("--expect must be the exact count");
    };
    assert_eq!(factors(&db).await, 2);

    // Another key's fingerprint on record: refused, naming both.
    record(&db, &other).await;
    let Err(PruneError::KeyMismatch { this, recorded }) = prune(&db, seal, None, true).await else {
        panic!("another key's fingerprint must refuse");
    };
    assert_eq!(this, short_fingerprint(seal.fingerprint()));
    assert_eq!(recorded, short_fingerprint(other.fingerprint()));
    assert_eq!(factors(&db).await, 2);
}

/// Second review, S1: the right key is on record and a wrong key file is used by mistake. Saying
/// "lost" isn't enough; only naming the key on record is.
#[tokio::test]
async fn a_wrong_key_file_cant_pass_for_a_lost_key() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let right = &state.0.seal;
    let wrong = n3xu5_auth::sealed::SealKey::from_bytes(&[7u8; 32]);
    factor(&db, right, "totp").await;
    factor(&db, right, "email_code").await;
    record(&db, right).await;

    for named in ["none", "0000000000000000", "abc"] {
        let Err(PruneError::LostUnconfirmed(_)) =
            prune(&db, &wrong, Some(&lost(named, Some(2))), true).await
        else {
            panic!("{named}: must name the key on record");
        };
    }
    assert_eq!(factors(&db).await, 2, "nothing removed");

    // Naming it is the operator's word that it's gone: then every row it sealed goes.
    let full = short_fingerprint(right.fingerprint());
    let counted = prune(&db, &wrong, Some(&lost(&full[..8], None)), false)
        .await
        .unwrap();
    assert_eq!((counted.unopenable, counted.removed), (2, 0));
    let done = prune(&db, &wrong, Some(&lost(&full.to_uppercase(), None)), true)
        .await
        .unwrap();
    assert_eq!((done.removed, done.fingerprint_removed), (2, true));
    assert_eq!(factors(&db).await, 0);
}

#[tokio::test]
async fn a_lost_key_with_nothing_on_record_needs_the_exact_count() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let seal = &state.0.seal;
    let other = n3xu5_auth::sealed::SealKey::from_bytes(&[9u8; 32]);
    factor(&db, &other, "totp").await;
    let Err(PruneError::LostUnconfirmed(_)) =
        prune(&db, seal, Some(&lost("none", None)), true).await
    else {
        panic!("--expect is needed");
    };
    let done = prune(&db, seal, Some(&lost("none", Some(1))), true)
        .await
        .unwrap();
    assert_eq!((done.removed, done.fingerprint_removed), (1, false));
    assert_eq!(factors(&db).await, 0);
}

#[tokio::test]
async fn key_lost_is_refused_when_the_key_still_opens_something() {
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let seal = &state.0.seal;
    let other = n3xu5_auth::sealed::SealKey::from_bytes(&[8u8; 32]);
    factor(&db, seal, "totp").await;
    factor(&db, &other, "totp").await;
    let Err(PruneError::NotLost(1)) = prune(&db, seal, Some(&lost("none", Some(1))), true).await
    else {
        panic!("a key that opens a row isn't lost");
    };
    assert_eq!(factors(&db).await, 2);

    // Nothing sealed, but this key's own fingerprint on record: not lost either.
    let (_c, state) = Client::new().await;
    let db = state.db().await;
    let seal = &state.0.seal;
    record(&db, seal).await;
    let full = short_fingerprint(seal.fingerprint());
    let Err(PruneError::NotLost(0)) = prune(&db, seal, Some(&lost(&full, None)), true).await else {
        panic!("a key matching the fingerprint isn't lost");
    };
}
