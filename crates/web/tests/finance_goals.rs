//! Funding goals on /finances (Nova, 2026-11-04: "pick one as the first upgrade then monthly
//! goal for the finances page"). Absent: the reference's page, unchanged.

mod common;

use common::*;
use n3xu5_web::config::Config;
use n3xu5_web::state::AppState;

#[tokio::test]
async fn configured_goals_show_under_the_balance() {
    let config = Config::from_toml(&format!(
        r#"
        listen = "127.0.0.1:0"
        static_dir = "{ROOT}/static"
        test_mode = true
        seed = "{ROOT}/scenarios/seed.json"
        [[finances.goal]]
        title = "Move the core to a privacy-respecting host"
        monthly_usd = 12.5
        note = "a <b>privacy</b> jurisdiction"
        [[tenant]]
        domain = "{HOST}"
        kind = "idp"
        [[tenant]]
        domain = "{COOP}"
        kind = "coop"
        idp = "{HOST}"
        sso_client = "n3xu5-apex"
        "#
    ))
    .unwrap();
    let state = AppState::build(config).await.unwrap();
    let mut c = Client::on(&state);
    c.host = COOP.into();
    let page = c.get("/finances").await;
    assert!(
        page.body.contains("<h2>what we're raising for</h2>"),
        "{}",
        page.body
    );
    assert!(
        page.body
            .contains("<td>Move the core to a privacy-respecting host</td><td>$12.50/month</td>")
    );
    // The note is escaped with `apps::esc` (tested there); this client decodes entities in
    // every body, so here we can only see that the note is shown.
    assert!(page.body.contains("a <b>privacy</b> jurisdiction"));
    let goals_at = page.body.find("what we're raising for").unwrap();
    let donate_at = page.body.find("<h2>donate</h2>").unwrap();
    assert!(goals_at < donate_at, "right under the balance");

    let (mut plain, _) = Client::new().await;
    plain.host = COOP.into();
    assert!(!plain.get("/finances").await.body.contains("raising for"));
}
