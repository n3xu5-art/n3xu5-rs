//! The n3xu5 desktop app (`docs/design/CLIENT-AND-TOOLS.md` step 4). All Rust, and it needs no GPU.

use iced::widget::{column, text};
use iced::{Element, Task};

#[derive(Default)]
struct App;

#[derive(Debug, Clone)]
enum Message {}

fn update(_: &mut App, message: Message) -> Task<Message> {
    match message {}
}

fn view(_: &App) -> Element<'_, Message> {
    column![text("n3xu5")].padding(24).into()
}

fn main() -> iced::Result {
    iced::application(App::default, update, view)
        .title("n3xu5")
        .run()
}
