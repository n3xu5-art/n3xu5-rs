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
