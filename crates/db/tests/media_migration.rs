//! 0041 (members' Jellyfin links) went out ahead of 0038 to 0040, which were waiting for their
//! own window: a lower number that arrives later must still be applied.

use std::borrow::Cow;

use sqlx::migrate::Migrator;

#[tokio::test]
async fn a_lower_number_that_arrives_later_is_applied() {
    let all: Vec<_> = n3xu5_db::MIGRATOR.iter().cloned().collect();
    let late = 36;
    let without = Migrator {
        migrations: Cow::Owned(all.iter().filter(|m| m.version != late).cloned().collect()),
        ..Migrator::DEFAULT
    };
    let db = n3xu5_db::open_memory_with(&without).await.unwrap();
    n3xu5_db::MIGRATOR.run(&db).await.unwrap();
    let applied: i64 =
        sqlx::query_scalar("SELECT COUNT(*) FROM _sqlx_migrations WHERE success = 1")
            .fetch_one(&db)
            .await
            .unwrap();
    assert_eq!(usize::try_from(applied).unwrap(), all.len());
    sqlx::query("SELECT refresh FROM sso_clients")
        .fetch_all(&db)
        .await
        .expect("what the late one added");
}
