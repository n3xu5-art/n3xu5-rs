//! A test server that keeps its database and its objects in a folder, as the real one does, and can
//! be reached over real connections.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::time::Duration;

use n3xu5_store::{Namespace, Store};
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

use super::{COOP, HOST, ROOT};

/// A server whose store is a folder of its own, which goes with it.
pub struct Box {
    pub state: AppState,
    pub dir: PathBuf,
}

impl Drop for Box {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.dir);
    }
}

/// `files` is `[files]`, `limits` `[limits.files]`, `more` whole tables.
pub async fn on_disk(files: &str, limits: &str, more: &str) -> Box {
    let dir = Path::new(env!("CARGO_TARGET_TMPDIR")).join(format!("up-{}", uuid::Uuid::new_v4()));
    std::fs::create_dir_all(&dir).unwrap();
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        data_dir = "{}"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        [files]
        {files}
        [limits.files]
        {limits}
        {more}
        "#,
        dir.display()
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    // As the server runs, but for its keys and mail: the database and the store in that folder.
    let db = n3xu5_db::open_file(&dir.join("n3xu5.db")).await.unwrap();
    let store = Store::local(&dir.join("objects")).unwrap();
    let seed = state.0.seed.as_ref().unwrap();
    seed.apply(&db, &store).await.unwrap();
    for (key, _) in store.list(Namespace::Mail, "").await.unwrap() {
        store.delete(Namespace::Mail, &key).await.unwrap();
    }
    {
        let mut live = state.0.live.write().await;
        (live.db, live.store) = (db, store);
    }
    Box { state, dir }
}

impl Box {
    /// Every file in the store's folder, the ones still being written too.
    pub fn files(&self) -> Vec<PathBuf> {
        let mut out = Vec::new();
        let mut dirs = vec![self.dir.join("objects")];
        while let Some(d) = dirs.pop() {
            for e in std::fs::read_dir(d).unwrap() {
                let e = e.unwrap();
                match e.file_type().unwrap().is_dir() {
                    true => dirs.push(e.path()),
                    false => out.push(e.path()),
                }
            }
        }
        out
    }

    pub async fn rows(&self, table: &'static str) -> i64 {
        sqlx::query_scalar(sqlx::AssertSqlSafe(format!("SELECT COUNT(*) FROM {table}")))
            .fetch_one(&self.state.db().await)
            .await
            .unwrap()
    }

    /// Nothing on disk, no row, no room still kept: waits, since an upload is cleared up after the
    /// request it came in has ended.
    pub async fn nothing_kept(&self) {
        until("the upload is cleared up", || {
            self.files().is_empty() && self.state.0.arriving.load(Ordering::SeqCst) == 0
        })
        .await;
        assert_eq!(self.rows("user_files").await, 0);
        assert_eq!(self.rows("group_files").await, 0);
        assert!(self.state.0.upload_slots.lock().unwrap().is_empty());
    }

    pub async fn serve(&self) -> std::net::SocketAddr {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let addr = listener.local_addr().unwrap();
        let app = n3xu5_web::router(self.state.clone());
        tokio::spawn(async move {
            axum::serve(
                listener,
                app.into_make_service_with_connect_info::<std::net::SocketAddr>(),
            )
            .await
        });
        addr
    }
}

pub async fn until(what: &str, mut done: impl FnMut() -> bool) {
    for _ in 0..500 {
        if done() {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
    panic!("never: {what}");
}
