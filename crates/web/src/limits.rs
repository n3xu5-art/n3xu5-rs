//! The operator's limits (`[limits.*]` in `n3xu5d.toml`).
//!
//! Nova, 2026-12-23: the only limits should be what the hardware can take, and abuse limits are
//! the operator's to set. Every limit here was a constant in the code until then. Each default is
//! the value the constant had, so a server that sets nothing behaves as before.
//! `~/DevOps/docs/limits-n3xu5-rs-2026-12-23.md` sorted them. Per-hour request rates live in
//! `rate_limits` instead (`RL_DROP_LEAVE` and the rest), next to the older rates.
//!
//! What stays fixed (encryption sizes, password hashing, standards' line lengths, sign-in time
//! windows, bounds on hostile input) is listed in that doc and isn't here.

use serde::Deserialize;

/// Every limit, by area. Each area and each field may be left out.
#[derive(Debug, Clone, Default, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Limits {
    pub sneakernet: SneakernetLimits,
    pub board: BoardLimits,
    pub groups: GroupLimits,
    pub sites: SiteLimits,
    pub shares: ShareLimits,
    pub mail: MailLimits,
    pub abuse: AbuseLimits,
    pub sign_in: SignInLimits,
    pub jmap: JmapLimits,
    pub files: FileLimits,
    pub games: GameLimits,
    pub retention: Retention,
    pub calendar: CalendarLimits,
    pub store: StoreLimits,
    pub media: MediaLimits,
    pub security: SecurityHints,
}

/// The Sneakernet drop (`apps::sneakernet`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SneakernetLimits {
    /// All bundles held at once, in bytes. When full, new ones are refused until old ones expire.
    pub drop_cap_bytes: u64,
    /// Longest a bundle stays, at the drop or in an inbox, in days, whatever lifetime it asks for.
    pub drop_stay_days: i64,
    /// One post's body, in bytes.
    pub max_post_bytes: usize,
    /// Files in one post.
    pub max_files_per_post: usize,
    /// What one member's inbox holds at once, in bytes. When full, as `drop_cap_bytes`.
    pub inbox_cap_bytes: u64,
    /// Mailboxes one member may register.
    pub max_mailboxes: usize,
}

impl Default for SneakernetLimits {
    fn default() -> Self {
        SneakernetLimits {
            drop_cap_bytes: 512 * 1024 * 1024,
            drop_stay_days: 30,
            max_post_bytes: 64 * 1024 * 1024,
            max_files_per_post: 64,
            inbox_cap_bytes: 128 * 1024 * 1024,
            max_mailboxes: 256,
        }
    }
}

/// The forum (`apps::board`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct BoardLimits {
    /// Posts one member may make in a day (threads and replies, groups included).
    pub posts_per_day: i64,
    /// Characters in a thread title.
    pub max_title_chars: usize,
    /// Characters in one post.
    pub max_post_chars: usize,
}

impl Default for BoardLimits {
    fn default() -> Self {
        BoardLimits {
            posts_per_day: 200,
            max_title_chars: 120,
            max_post_chars: 20_000,
        }
    }
}

/// Groups (`apps::groups`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GroupLimits {
    /// Groups one member may own.
    pub owned_max: i64,
    /// One sealed group message, in bytes.
    pub max_message_bytes: usize,
}

impl Default for GroupLimits {
    fn default() -> Self {
        GroupLimits {
            owned_max: 50,
            max_message_bytes: 256 * 1024,
        }
    }
}

/// Member sites (`apps::sites`, `apps::site_hosts`, `apps::site_pages`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SiteLimits {
    /// Versions kept per site.
    pub max_versions: i64,
    /// Seconds between two go-live requests for one site.
    pub golive_cooldown_secs: i64,
    /// Review notes one draft may collect.
    pub notes_per_draft: i64,
    /// Bytes of uploads one draft may collect from reviewers.
    pub upload_bytes_per_draft: i64,
    /// Characters in an upload's note.
    pub max_upload_note_chars: usize,
    /// One site manifest, in bytes.
    pub max_manifest_bytes: usize,
    /// Files the live-site cache holds (memory).
    pub cache_files: usize,
    /// Sites the live-site cache holds (memory).
    pub cache_entries: usize,
    /// Days a go-live request stays open.
    pub golive_expires_days: i64,
    /// Hours a draft stays open for review.
    pub open_draft_hours: i64,
}

impl Default for SiteLimits {
    fn default() -> Self {
        SiteLimits {
            max_versions: 200,
            golive_cooldown_secs: 600,
            notes_per_draft: 500,
            upload_bytes_per_draft: 1 << 30,
            max_upload_note_chars: 300,
            max_manifest_bytes: 8 * 1024 * 1024,
            cache_files: 250_000,
            cache_entries: 256,
            golive_expires_days: 14,
            open_draft_hours: 24,
        }
    }
}

/// Sharing (`apps::share`, SHARING.md §4.1).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct ShareLimits {
    /// Links to one thing that work at the same time.
    pub links_per_object: i64,
    /// Links one member has working at the same time, to everything together.
    pub links_per_member: i64,
}

impl Default for ShareLimits {
    fn default() -> Self {
        ShareLimits {
            links_per_object: 20,
            links_per_member: 500,
        }
    }
}

/// Members' mail (`apps::mail_send`, `mail_bridge`, `ratelimit`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MailLimits {
    /// Attachments held for a member's unsent letters.
    pub stash_per_member: usize,
    /// Bytes of attachments held for everyone's unsent letters (disk).
    pub stash_total_bytes: usize,
    /// One letter's attachments, in bytes. Keep at or below the mail relay's own ceiling: it takes
    /// a letter in one piece, so sending one holds a few times this in memory.
    pub max_attachment_bytes: usize,
    /// Characters in a subject.
    pub max_subject_chars: usize,
    /// Characters in a guest's contact message.
    pub guest_message_max_chars: usize,
    /// One bridged inbound letter, in bytes.
    pub bridge_max_body_bytes: usize,
    /// Bytes of mail to the role addresses kept at once. Anyone can write to them; past this, new
    /// mail is refused and its sender hears so.
    pub role_mail_total_bytes: i64,
    /// Sends each member keeps once the day's site-wide mail is running short (D-54).
    pub share_per_member: u32,
    /// The operator is told when the share was in force on this many days...
    pub short_alert_days: usize,
    /// ...of the last this many days (and at most once in that many days).
    pub short_alert_window_days: i64,
}

impl Default for MailLimits {
    fn default() -> Self {
        MailLimits {
            stash_per_member: 2,
            stash_total_bytes: 256 * 1024 * 1024,
            max_attachment_bytes: 20 * 1024 * 1024,
            max_subject_chars: 300,
            guest_message_max_chars: n3xu5_core::policy::GUEST_MESSAGE_MAX,
            bridge_max_body_bytes: 40 * 1024 * 1024,
            role_mail_total_bytes: 64 * 1024 * 1024,
            share_per_member: 10,
            short_alert_days: 3,
            short_alert_window_days: 7,
        }
    }
}

/// Links to members' Jellyfin servers (`media`). Speeds default to 0, which means no cap: the
/// server's own line is the limit.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct MediaLimits {
    /// Megabits a second one link may send to viewers, all its streams together. 0: no cap.
    pub mbit_per_link: u32,
    /// Megabits a second all links may send together. 0: no cap.
    pub mbit_total: u32,
    /// Requests one link may have open at once, streams and event sockets included, so one
    /// member's computer that never answers can't use up the server's connections. 0: no cap.
    pub requests_per_link: usize,
    /// People on one link. 0: no cap.
    pub people_per_link: i64,
    /// Days an invitation works.
    pub invite_days: i64,
    /// Days a browser stays signed in to `/watch` with an account an invitation made, until it is
    /// finished. Browsers keep a cookie at most 400.
    pub guest_days: i64,
}

impl Default for MediaLimits {
    fn default() -> Self {
        MediaLimits {
            mbit_per_link: 0,
            mbit_total: 0,
            requests_per_link: 1000,
            people_per_link: 0,
            invite_days: 14,
            guest_days: 365,
        }
    }
}

/// Abuse reports (`abuse`, `apps::safety`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct AbuseLimits {
    /// Distinct counted reporters that slow a member.
    pub reporters: i64,
    /// Days an undecided report counts.
    pub window_days: i64,
    /// Days old a reporter's account must be for the report to count.
    pub reporter_min_age_days: i64,
    /// Things one CSAM report may name and still have them held automatically, and addresses in one
    /// report of an intimate image.
    pub max_auto_holds: usize,
    /// Things hidden by machine after reports of intimate images, with no decision yet. From this many
    /// on, a new report hides nothing for 36 hours, unless an admin decides.
    pub max_hidden_waiting: i64,
}

impl Default for AbuseLimits {
    fn default() -> Self {
        AbuseLimits {
            reporters: 3,
            window_days: 30,
            reporter_min_age_days: 7,
            max_auto_holds: 5,
            max_hidden_waiting: 20,
        }
    }
}

/// Attempts at sign-in steps. Sign-in: weigh any change on deploy day.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SignInLimits {
    /// Wrong tries at one emailed code before it's spent (at least 1).
    #[serde(deserialize_with = "at_least_one")]
    pub email_code_tries: i64,
    /// Seconds before another code may be emailed (0 or more).
    #[serde(deserialize_with = "not_negative")]
    pub email_code_resend_secs: i64,
    /// Wrong tries at one recovery link before it's spent (at least 1).
    #[serde(deserialize_with = "at_least_one")]
    pub recover_attempts: i64,
    /// Wrong second-factor codes per half-finished sign-in (at least 1).
    #[serde(deserialize_with = "at_least_one")]
    pub second_factor_attempts: i64,
}

/// A count of tries: 0 or less would lock everyone out, so the server refuses to start.
fn at_least_one<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let n = i64::deserialize(d)?;
    if n < 1 {
        return Err(serde::de::Error::custom("must be at least 1"));
    }
    Ok(n)
}

fn not_negative<'de, D: serde::Deserializer<'de>>(d: D) -> Result<i64, D::Error> {
    let n = i64::deserialize(d)?;
    if n < 0 {
        return Err(serde::de::Error::custom("must not be negative"));
    }
    Ok(n)
}

impl Default for SignInLimits {
    fn default() -> Self {
        SignInLimits {
            email_code_tries: 5,
            email_code_resend_secs: 60,
            recover_attempts: 5,
            second_factor_attempts: 5,
        }
    }
}

/// JMAP (`jmap`). The first six are advertised to clients in the session object.
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct JmapLimits {
    pub max_concurrent_uploads: u64,
    pub max_concurrent_requests: u64,
    pub max_size_request: u64,
    pub max_calls_in_request: u64,
    pub max_objects_in_get: u64,
    pub max_objects_in_set: u64,
    /// Body-value bytes one `Email/get` answer carries.
    pub max_body_values_bytes: usize,
    /// Unexpired tokens one member may hold.
    pub max_live_tokens: i64,
}

impl Default for JmapLimits {
    fn default() -> Self {
        JmapLimits {
            max_concurrent_uploads: 1,
            max_concurrent_requests: 4,
            max_size_request: 1_000_000,
            max_calls_in_request: 16,
            max_objects_in_get: 500,
            max_objects_in_set: 500,
            max_body_values_bytes: 16 * 1024 * 1024,
            max_live_tokens: 20,
        }
    }
}

/// Drive (`apps::files`, `apps::drive`, `apps::groups`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct FileLimits {
    /// One upload, in bytes. It goes to disk as it arrives, so the disk is what bounds this.
    pub max_upload_bytes: u64,
    /// Files one member (or group) may keep.
    pub max_files: i64,
    /// Folders one member may keep.
    pub max_folders: i64,
    /// Uploads of any kind arriving at once, the server's all together. Each holds about 3 MiB of
    /// memory (`limits.store.parts_in_flight`), a Sneakernet post up to 16 MiB more, and sending a letter with
    /// attachments takes eight turns for what it holds. One past
    /// this waits up to `upload_idle_secs` for its turn.
    pub uploads_at_once: usize,
    /// Seconds an upload may send nothing before it is dropped.
    pub upload_idle_secs: u64,
    /// The slowest an upload may be on average, in bytes a second, once it has run for
    /// `upload_idle_secs`: one that trickles would hold its turn for good. 0: no floor.
    pub upload_min_bytes_per_sec: u64,
}

impl Default for FileLimits {
    fn default() -> Self {
        FileLimits {
            max_upload_bytes: n3xu5_core::policy::FILES_MAX_UPLOAD,
            max_files: 10_000,
            max_folders: 20_000,
            uploads_at_once: 64,
            upload_idle_secs: 60,
            upload_min_bytes_per_sec: 1024,
        }
    }
}

/// Games (`apps::games`, `apps::place`, `apps::collection`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct GameLimits {
    /// Search depth of the computer player.
    pub computer_depth: u32,
    /// Positions the computer player may look at per move (CPU per move).
    pub computer_budget: u32,
    /// Characters in a replayed Commons, Conquest or Late Stage Capitalism game link.
    pub max_replay_chars: usize,
    /// Characters in a collection link.
    pub max_collection_chars: usize,
    /// Characters in a Place game link.
    pub max_place_chars: usize,
    /// Games with friends one member may be in at once.
    pub friend_games: i64,
    /// Moves a game with friends may hold, the computers' too. Every page of it plays them all again.
    pub friend_moves: usize,
    /// Hours a turn may last before the others can let the computer play for that player.
    pub turn_hours: i64,
    /// Days a game with friends is kept: if it never starts, after its last move, and once it's over.
    pub open_days: i64,
    pub idle_days: i64,
    pub kept_days: i64,
}

impl Default for GameLimits {
    fn default() -> Self {
        GameLimits {
            computer_depth: 6,
            computer_budget: 40_000,
            max_replay_chars: 24_000,
            max_collection_chars: 600,
            max_place_chars: 300,
            friend_games: 50,
            friend_moves: 20_000,
            turn_hours: 72,
            open_days: 7,
            idle_days: 30,
            kept_days: 7,
        }
    }
}

/// How long things are kept before the sweeper removes them (`purge`, `apps::group_drive`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct Retention {
    /// Hours an upload that was never attached to anything is kept.
    pub unclaimed_upload_hours: i64,
    /// Seconds a replaced site file is kept, so pages already loading finish.
    pub site_blob_grace_secs: i64,
    /// Days a group's deleted file stays in its trash.
    pub group_trash_days: i64,
    /// Days a finished support ticket's words are kept after the last change to it.
    pub closed_ticket_days: i64,
    /// Days the record of a used or expired invite is kept.
    pub used_invite_days: i64,
    /// Days mail to a role address (abuse@ and the rest) is kept, and days once it has been opened.
    pub role_mail_days: i64,
    pub role_mail_opened_days: i64,
}

impl Default for Retention {
    fn default() -> Self {
        Retention {
            unclaimed_upload_hours: 24,
            site_blob_grace_secs: 3600,
            group_trash_days: 30,
            closed_ticket_days: 30,
            used_invite_days: 30,
            role_mail_days: 30,
            role_mail_opened_days: 7,
        }
    }
}

/// The calendar connector (`mcp`) and events (`apps::calendar`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct CalendarLimits {
    /// Widest range one listing may ask for, in days.
    pub max_range_days: i64,
    /// Occurrences one listing returns.
    pub max_occurrences: usize,
    /// Characters in an event's text.
    pub max_event_text_chars: usize,
}

impl Default for CalendarLimits {
    fn default() -> Self {
        CalendarLimits {
            max_range_days: 366,
            max_occurrences: 500,
            max_event_text_chars: 200,
        }
    }
}

/// The object store (`n3xu5_store`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct StoreLimits {
    /// Parts of one upload written at once; each holds 1 MiB in memory (5 MiB to S3 or R2).
    pub parts_in_flight: usize,
}

impl Default for StoreLimits {
    fn default() -> Self {
        StoreLimits { parts_in_flight: 2 }
    }
}

/// Suggestions the admin pages make (`n3xu5_core::security`).
#[derive(Debug, Clone, Deserialize)]
#[serde(default, deny_unknown_fields)]
pub struct SecurityHints {
    /// Members at which the admin page suggests requiring a second factor.
    pub suggest_second_factor_at: u32,
}

impl Default for SecurityHints {
    fn default() -> Self {
        SecurityHints {
            suggest_second_factor_at: n3xu5_core::security::MANY_MEMBERS,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn empty_and_partial_tables_keep_the_old_values() {
        let l: Limits = toml::from_str("").unwrap();
        assert_eq!(l.board.posts_per_day, 200);
        let l: Limits = toml::from_str("[board]\nposts_per_day = 5000\n").unwrap();
        assert_eq!(l.board.posts_per_day, 5000);
        assert_eq!(l.board.max_title_chars, 120);
        assert_eq!(l.groups.owned_max, 50);
    }

    #[test]
    fn a_misspelt_limit_is_refused() {
        assert!(toml::from_str::<Limits>("[board]\nposts_a_day = 1\n").is_err());
    }

    #[test]
    fn sign_in_tries_below_one_are_refused() {
        assert!(toml::from_str::<Limits>("[sign_in]\nemail_code_tries = 0\n").is_err());
        assert!(toml::from_str::<Limits>("[sign_in]\nsecond_factor_attempts = -1\n").is_err());
        assert!(toml::from_str::<Limits>("[sign_in]\nemail_code_resend_secs = -5\n").is_err());
        let l: Limits = toml::from_str("[sign_in]\nemail_code_resend_secs = 0\n").unwrap();
        assert_eq!(l.sign_in.email_code_resend_secs, 0);
        assert_eq!(l.sign_in.recover_attempts, 5);
    }
}
