//! Operator alerts over ntfy (PLAN-2026-11, before launch): the urgent abuse reports a person
//! must see quickly. Configured by `[alerts] ntfy_url` (a full topic URL; treat it as a secret).
//! An alert says *that* something needs attention and where to look, never the content: a
//! report's "where" could itself be a link to abuse material, which must not travel to a
//! notification service.

use std::time::Duration;

use crate::state::AppState;

/// Send an alert in the background, with some more tries if it fails; failures are logged, never shown to the member.
pub fn notify(state: &AppState, title: &str, message: String) {
    let Some(url) = state.0.config.alerts.as_ref().map(|a| a.ntfy_url.clone()) else {
        return;
    };
    if state.0.config.test_mode {
        // Tests record instead of sending.
        if let Ok(mut sent) = state.0.alerts_sent.lock() {
            sent.push(format!("{title}: {message}"));
        }
        return;
    }
    let title = title.to_string();
    tokio::spawn(async move {
        let client = reqwest::Client::builder()
            .timeout(Duration::from_secs(20))
            .build();
        let Ok(client) = client else { return };
        for wait in [0, 30, 300, 1800] {
            tokio::time::sleep(Duration::from_secs(wait)).await;
            let r = client
                .post(&url)
                .header("Title", &title)
                .header("Priority", "high")
                .header("Tags", "warning")
                .body(message.clone())
                .send()
                .await;
            // The topic URL is the secret: reqwest's errors print it unless told not to.
            match r.and_then(reqwest::Response::error_for_status) {
                Ok(_) => return,
                Err(e) => {
                    let e = e.without_url();
                    tracing::warn!(error = %e, "alert not delivered");
                }
            }
        }
        tracing::error!("an alert was not delivered in four tries");
    });
}
