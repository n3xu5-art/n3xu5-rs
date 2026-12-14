On the desktop, eframe publishes egui's accessibility tree through AccessKit. On the web it doesn't: a page built with eframe's `WebRunner` is one `<canvas>`, and a screen reader finds a single unnamed element with no menus, buttons, text fields or headings inside it.

What the fork has today (`next` at 2bb73d8):

- `egui::Context` builds the tree every frame (`PlatformOutput::accesskit_update`) when AccessKit is enabled.
- `crates/eframe/src/web/app_runner.rs` destructures `PlatformOutput` and drops it: `accesskit_update: _, // not currently implemented`.
- eframe's `accesskit` feature is `egui-winit/accesskit` only; there is no web adapter in the dependency tree.
- The `web_screen_reader` feature speaks text through `SpeechSynthesis`. That helps some people, but it doesn't work with the person's own screen reader, braille display, switch access or voice control.
- The text agent (`web/text_agent.rs`), a hidden `<input>`, isn't exposed as a labelled control.

What it would take:

1. A web adapter: a small one in eframe that mirrors each `accesskit::TreeUpdate` into a visually hidden DOM subtree beside the canvas (AccessKit has no web platform adapter that I know of).
2. In the mirror: roles mapped to ARIA (`button`, `textbox`, `menuitem`, `heading` with its level, `checkbox` with `aria-checked`, `slider` with `aria-valuenow` and so on), names from the node labels, a live region for announcements, and the focused node as DOM focus so the screen reader follows it.
3. Actions back: a click, focus or text input from assistive technology on a mirrored element becomes the matching `accesskit::ActionRequest`, as `accesskit_winit` does on the desktop.
4. `WebRunner` wiring, opt-in through a feature or a `WebOptions` flag because the tree costs time every frame, with the text agent taking part (name, role and value of the focused text field).
5. Tests: the mirroring function fed a known `TreeUpdate` without a browser, and a `wasm-bindgen-test` for the real DOM.

Meanwhile WebCraft, a site builder I maintain on these libraries, labels its web build a preview and says on the page, above the canvas, that it isn't yet usable with a screen reader and that the desktop app is. We haven't mirrored the interface into the DOM ourselves, because the work belongs in the runner, where every eframe web app gets it and the tree and the DOM can't drift apart.

Questions: is a web adapter wanted in this fork, or only upstream in emilk/egui? And opt-in by feature or by `WebOptions`?

Written with Claude Code, an AI coding assistant.
