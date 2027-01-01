//! The names of the places, buttons and labels in mail, the calendar and Drive, once, for the
//! website and the desktop app (`docs/design/WEB-AND-APP.md`). Rust uses the constants; the
//! website's scripts import the same names from `/words.mjs`.
//!
//! Nova, 2026-12-30: small letters for buttons and names. A full sentence keeps its capitals, and
//! what a person named (a file, an event, themselves) stays as they typed it.

macro_rules! words {
    ($($name:ident = $text:literal;)*) => {
        $(pub const $name: &str = $text;)*
        /// Every one of them, by its name.
        pub const ALL: &[(&str, &str)] = &[$((stringify!($name), $text)),*];
    };
}

words! {
    // Places, and the way in and out.
    MAIL = "mail";
    CALENDAR = "calendar";
    DRIVE = "drive";
    ACCOUNT = "account";
    SIGN_IN = "sign in";
    SIGN_OUT = "sign out";
    UNLOCK = "unlock";

    // Everywhere.
    CANCEL = "cancel";
    CLOSE = "close";
    SAVE = "save";
    CHANGE = "change";
    DELETE = "delete";
    UNDO = "undo";
    TRASH = "trash";
    RESTORE = "restore";
    MOVE_TO_TRASH = "move to trash";
    NAME = "name";

    // Mail.
    COMPOSE = "compose";
    INBOX = "inbox";
    UNREAD = "unread";
    NEWEST_FIRST = "sort: newest first";
    OLDEST_FIRST = "sort: oldest first";
    SEARCH_MAIL = "search senders and subjects";
    CHOOSE_A_MESSAGE = "Choose a message to read it here.";
    LOOK_AT_OLDER = "look at older messages";
    ATTACH_FILES = "attach files";
    REPLY = "reply";
    RENDER_MARKDOWN = "render markdown";
    SHOW_PLAIN_TEXT = "show plain text";
    FORMAT_MARKDOWN = "format with markdown";
    PREVIEW = "preview";
    MARK_READ = "mark read";
    MARK_UNREAD = "mark unread";
    TO = "to";
    SUBJECT = "subject";
    MESSAGE = "message";
    SEND = "send";
    NO_SUBJECT = "(no subject)";

    // The calendar.
    JUST_ME = "just me";
    NEW_EVENT = "new event";
    TODAY = "today";
    TITLE = "title";
    STARTS = "starts";
    ENDS = "ends (optional)";
    LOCATION = "location";
    DESCRIPTION = "description";
    REPEATS = "repeats";
    GOING = "going";
    MAYBE = "maybe";
    NOT_GOING = "not going";

    // Drive.
    NEW = "+ new";
    MY_DRIVE = "my drive";
    SHARED_FILES = "shared files";
    SEARCH_FILES = "search your files";
    MODIFIED = "modified";
    SIZE = "size";
    UPLOAD_FOLDER = "upload folder";
    NEW_FOLDER = "new folder";
    UPLOAD_FILES = "upload files";
    OPEN = "open";
    DOWNLOAD = "download";
    RENAME = "rename";
    MOVE = "move";
    SHARE = "share";
    PEOPLE = "people";
    LEAVE = "leave";
    REMOVE = "remove";
    DELETE_FOR_EVERYONE = "delete for everyone";
    WITH_A_LINK = "with a link";
    WITH_MEMBERS = "with members";
    MAKE_A_LINK = "make a link";
    COPY_LINK = "copy the link";
    SHARE_WITH_THEM = "share with them";
    HAS_A_LINK = "has a link";

    // Sentences that both say.
    DELETE_FOREVER = "delete forever";
    STOP = "stop";
    EMPTY_TRASH = "empty trash";
    TRASH_IS_EMPTY = "The trash is empty.";
    NOTHING_MATCHES = "Nothing matches that.";
    DROP_HERE = "Nothing here yet. Drop files here to upload them.";
    KEPT_30_DAYS = "What is in the trash counts as used space. It goes for good after 30 days.";
}

/// The same as a module for the website's scripts.
pub fn module() -> String {
    let line = |(name, text): &(&str, &str)| format!("export const {name} = {text:?};\n");
    ALL.iter().map(line).collect()
}

/// A size as people read it. 1 KB is 1,024 bytes, as in a member's quota.
pub fn size(bytes: i64) -> String {
    let b = bytes.max(0) as f64;
    match b {
        b if b < 1024.0 => format!("{b:.0} bytes"),
        // Whole KB and not "0 KB"; what would round up to 1024 KB is already an MB.
        b if b < 1023.5 * 1024.0 => format!("{:.0} KB", b / 1024.0),
        b if b < 1023.95 * 1_048_576.0 => format!("{:.1} MB", b / 1_048_576.0),
        b if b < 1023.95 * 1_073_741_824.0 => format!("{:.1} GB", b / 1_073_741_824.0),
        b => format!("{:.2} TB", b / 1_099_511_627_776.0),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_has_small_letters_and_a_sentence_has_its_own() {
        for (name, text) in ALL {
            let sentence = text.ends_with('.');
            let first = text.trim_start_matches('(').chars().next();
            let first = first.expect("a word");
            assert_eq!(first.is_uppercase(), sentence, "{name}: {text}");
            assert!(sentence || *text == text.to_lowercase(), "{name}: {text}");
        }
    }

    /// Two names for one thing is how the two sides drift apart.
    #[test]
    fn nothing_is_there_twice() {
        let mut texts: Vec<_> = ALL.iter().map(|(_, t)| t).collect();
        texts.sort();
        let all = texts.len();
        texts.dedup();
        assert_eq!(texts.len(), all);
    }

    #[test]
    fn sizes_read_like_sizes() {
        for (bytes, says) in [
            (-1, "0 bytes"),
            (1023, "1023 bytes"),
            (1024, "1 KB"),
            (248_000, "242 KB"),
            (1_048_575, "1.0 MB"),
            (12_300_000, "11.7 MB"),
            (1_073_741_823, "1.0 GB"),
            (10_737_418_240, "10.0 GB"),
            (2_199_023_255_552, "2.00 TB"),
        ] {
            assert_eq!(size(bytes), says);
        }
    }
}
