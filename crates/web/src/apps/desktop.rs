//! `/desktop`, open to anyone: which file of the desktop app to take, and what the computer asks the
//! first time (`docs/design/DESKTOP.md`, D-4). The files are a GitHub release that `packaging/desktop`
//! makes, so n3xu5's own server never hands out the program that holds a member's keys.

use axum::Router;
use axum::http::StatusCode;
use axum::response::Response;
use axum::routing::get;

use super::App;
use crate::state::AppState;

/// The newest release. The names of its files stay the same from one release to the next.
const RELEASE: &str = "https://github.com/n3xu5-art/n3xu5-rs/releases/latest";

pub fn routes() -> Router<AppState> {
    Router::new().route("/desktop", get(page))
}

async fn page(app: App) -> Response {
    let file = |name: &str| format!("{RELEASE}/download/n3xu5-{name}");
    let body = format!(
        "<h1>The desktop app</h1>
<p>Mail, calendar and files in one window on your computer. It opens them there with your keys, and the keys stay on it.</p>
<p><strong>This is an early version.</strong> Keep a copy of files that you cannot lose. A browser shows a file larger than 96 MB as a folder of parts, so open it with the app.</p>
<h2>Before you start</h2>
<p>You need an account (<a href=\"/join\">join</a>). Then <a href=\"/mail\">open your mail</a> in a browser one time, because the browser makes your keys.</p>
<h2>Windows 10 or 11</h2>
<p><a class=\"btn\" href=\"{windows}\">Download for Windows</a></p>
<p>Open the file. If Windows says that it protected your PC, press <strong>More info</strong>, then <strong>Run anyway</strong>. After that, n3xu5 is in the Start menu.</p>
<h2>Mac, macOS 11 or newer</h2>
<p><a class=\"btn\" href=\"{mac}\">Download for Mac</a></p>
<p>Open the file, drag n3xu5 to Applications, and open it there. The Mac refuses one time. Open <strong>System Settings</strong>, then <strong>Privacy &amp; Security</strong>, and press <strong>Open Anyway</strong>.</p>
<h2>Linux</h2>
<p><a class=\"btn\" href=\"{deb}\">Download for Ubuntu, Debian or Mint</a></p>
<p>Open the file and press <strong>Install</strong>.</p>
<p><a class=\"btn\" href=\"{appimage}\">Download for other Linux systems</a></p>
<p>In the properties of the file, permit it to run as a program. Then open it.</p>
<p class=\"hint\">For an ARM processor: <a href=\"{deb_arm}\">.deb</a>, <a href=\"{appimage_arm}\">AppImage</a>.</p>
<h2>Why the computer asks</h2>
<p>Windows and the Mac know a program by a paid signature with a legal name. n3xu5 does not use one. The app is made in public from <a href=\"https://github.com/n3xu5-art/n3xu5-rs\">its source</a>, and the <a href=\"{RELEASE}\">release page</a> tells you how to check that a file is ours.</p>",
        windows = file("windows-setup.exe"),
        mac = file("macos.dmg"),
        deb = file("linux-x86_64.deb"),
        appimage = file("linux-x86_64.AppImage"),
        deb_arm = file("linux-aarch64.deb"),
        appimage_arm = file("linux-aarch64.AppImage"),
    );
    let sess = app.session.as_ref();
    super::doc("desktop app", &body, StatusCode::OK, sess, "")
}
