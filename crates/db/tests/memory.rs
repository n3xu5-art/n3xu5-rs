//! The database in memory, which tests and the sample server use.

use std::time::Duration;

/// A browser that goes to a different page breaks its requests off, in the middle of a question.
#[tokio::test(flavor = "multi_thread")]
async fn a_question_that_breaks_off_does_not_empty_it() {
    let db = n3xu5_db::open_memory().await.unwrap();
    // At each moment of a question: also while the pool looks if its connection is well.
    for i in 0..1000_u64 {
        let db = db.clone();
        let count = "SELECT COUNT(*) FROM users";
        let asks = tokio::spawn(async move { sqlx::query(count).fetch_all(&db).await });
        tokio::time::sleep(Duration::from_micros(i % 100)).await;
        asks.abort();
    }
    let there = sqlx::query_scalar::<_, i64>("SELECT COUNT(*) FROM users");
    assert_eq!(there.fetch_one(&db).await.unwrap(), 0);
}

#[tokio::test]
async fn each_one_is_a_different_one() {
    let (one, two) = (n3xu5_db::open_memory().await, n3xu5_db::open_memory().await);
    let (one, two) = (one.unwrap(), two.unwrap());
    sqlx::query("CREATE TABLE only_here (x)")
        .execute(&one)
        .await
        .unwrap();
    assert!(
        sqlx::query("SELECT * FROM only_here")
            .fetch_all(&two)
            .await
            .is_err()
    );
}
