//! Security requirements: the global floor, per-project policies that may only tighten it,
//! how several policies combine, whether a session satisfies them, and advisory suggestions.
//! Design: `tasks/00-RESTACK.md` § "Security requirements per project" (D-22).
//!
//! Pure logic, no IO: the IdP enforces it, and the management UI (and native clients)
//! use the same rules to explain *why* something is required.

use std::fmt;

/// A second-factor method (D-18).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum Method {
    /// WebAuthn. The only phishing-resistant method; can never be excluded.
    Passkey,
    /// Authenticator-app codes (TOTP).
    Totp,
    /// A one-time backup code. Satisfies "required", never "phishing-resistant".
    RecoveryCode,
    /// A code sent to an opt-in outside address.
    EmailCode,
    /// Decrypting a PGP challenge.
    PgpChallenge,
}

impl Method {
    pub const ALL: [Method; 5] = [
        Method::Passkey,
        Method::Totp,
        Method::RecoveryCode,
        Method::EmailCode,
        Method::PgpChallenge,
    ];

    fn bit(self) -> u8 {
        1 << (self as u8)
    }

    /// Only passkeys bind the login to the real site's origin, so a phishing page can't
    /// relay them. Codes and PGP-challenge nonces can be relayed.
    pub fn phishing_resistant(self) -> bool {
        self == Method::Passkey
    }

    pub fn as_str(self) -> &'static str {
        match self {
            Method::Passkey => "passkey",
            Method::Totp => "totp",
            Method::RecoveryCode => "recovery_code",
            Method::EmailCode => "email_code",
            Method::PgpChallenge => "pgp_challenge",
        }
    }
}

impl std::str::FromStr for Method {
    type Err = UnknownName;
    fn from_str(s: &str) -> Result<Method, UnknownName> {
        Method::ALL
            .into_iter()
            .find(|m| m.as_str() == s)
            .ok_or_else(|| UnknownName(s.to_string()))
    }
}

/// A method or level name that isn't one of ours.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct UnknownName(pub String);

impl fmt::Display for UnknownName {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "unknown name {:?}", self.0)
    }
}

/// A set of methods. Always contains [`Method::Passkey`] when it's an *allowed* set (see
/// [`Requirements::allowed`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct Methods(u8);

impl Methods {
    pub const NONE: Methods = Methods(0);

    pub fn all() -> Methods {
        Method::ALL.into_iter().collect()
    }

    pub fn contains(self, m: Method) -> bool {
        self.0 & m.bit() != 0
    }

    pub fn with(self, m: Method) -> Methods {
        Methods(self.0 | m.bit())
    }

    pub fn without(self, m: Method) -> Methods {
        Methods(self.0 & !m.bit())
    }

    pub fn intersect(self, other: Methods) -> Methods {
        Methods(self.0 & other.0)
    }

    pub fn is_empty(self) -> bool {
        self.0 == 0
    }

    pub fn iter(self) -> impl Iterator<Item = Method> {
        Method::ALL.into_iter().filter(move |m| self.contains(*m))
    }

    /// Comma-separated names, in [`Method::ALL`] order (how they're stored).
    pub fn to_csv(self) -> String {
        self.iter()
            .map(Method::as_str)
            .collect::<Vec<_>>()
            .join(",")
    }

    /// Parse a stored or configured list; any unknown name is an error.
    pub fn parse_csv(s: &str) -> Result<Methods, UnknownName> {
        let mut out = Methods::NONE;
        for name in s.split(',').map(str::trim).filter(|n| !n.is_empty()) {
            out = out.with(name.parse()?);
        }
        Ok(out)
    }

    /// The methods a session's `factors_used` record names (unknown entries are ignored, so
    /// an old session never fails to load).
    pub fn from_used(s: &str) -> Methods {
        s.split(',').filter_map(|n| n.parse().ok()).collect()
    }
}

impl FromIterator<Method> for Methods {
    fn from_iter<I: IntoIterator<Item = Method>>(iter: I) -> Methods {
        iter.into_iter().fold(Methods::NONE, Methods::with)
    }
}

/// How strong the second factor must be. Ordered weakest → strongest.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum SecondFactor {
    Optional,
    Required,
    PhishingResistant,
}

impl SecondFactor {
    pub const ALL: [SecondFactor; 3] = [
        SecondFactor::Optional,
        SecondFactor::Required,
        SecondFactor::PhishingResistant,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            SecondFactor::Optional => "optional",
            SecondFactor::Required => "required",
            SecondFactor::PhishingResistant => "phishing_resistant",
        }
    }

    /// For people: what the level asks of them.
    pub fn describe(self) -> &'static str {
        match self {
            SecondFactor::Optional => "no second factor",
            SecondFactor::Required => "a second factor",
            SecondFactor::PhishingResistant => "a passkey",
        }
    }
}

impl std::str::FromStr for SecondFactor {
    type Err = UnknownName;
    fn from_str(s: &str) -> Result<SecondFactor, UnknownName> {
        SecondFactor::ALL
            .into_iter()
            .find(|l| l.as_str() == s)
            .ok_or_else(|| UnknownName(s.to_string()))
    }
}

/// One policy: the global floor, a project's, or the combination of several.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Requirements {
    pub second_factor: SecondFactor,
    allowed: Methods,
    /// Longest a session may last, in seconds.
    pub max_session_secs: u32,
    /// For sensitive access: the login must be at most this old, in seconds.
    pub reauth_within_secs: Option<u32>,
}

impl Requirements {
    /// Builds a policy. Passkeys are always added to `allowed`: they can never be excluded,
    /// which keeps every combination satisfiable.
    pub fn new(
        second_factor: SecondFactor,
        allowed: Methods,
        max_session_secs: u32,
        reauth_within_secs: Option<u32>,
    ) -> Requirements {
        Requirements {
            second_factor,
            allowed: allowed.with(Method::Passkey),
            max_session_secs,
            reauth_within_secs,
        }
    }

    /// Methods that may be used under this policy (always includes passkeys).
    pub fn allowed(&self) -> Methods {
        self.allowed
    }

    /// The strictest value of every field (D-22's combination rule).
    pub fn strictest(self, other: Requirements) -> Requirements {
        let reauth = match (self.reauth_within_secs, other.reauth_within_secs) {
            (Some(a), Some(b)) => Some(a.min(b)),
            (a, b) => a.or(b),
        };
        Requirements::new(
            self.second_factor.max(other.second_factor),
            self.allowed.intersect(other.allowed),
            self.max_session_secs.min(other.max_session_secs),
            reauth,
        )
    }

    /// Combine the floor with every applicable project policy.
    pub fn effective<'a>(
        floor: Requirements,
        projects: impl IntoIterator<Item = &'a Requirements>,
    ) -> Requirements {
        projects.into_iter().fold(floor, |acc, p| acc.strictest(*p))
    }

    /// Why `self` (a proposed project policy) would loosen `floor`. Empty = acceptable.
    pub fn loosens(&self, floor: &Requirements) -> Vec<Loosening> {
        let mut out = Vec::new();
        if self.second_factor < floor.second_factor {
            out.push(Loosening::SecondFactor {
                floor: floor.second_factor,
            });
        }
        for m in self.allowed.iter() {
            if !floor.allowed.contains(m) {
                out.push(Loosening::MethodNotAllowedGlobally(m));
            }
        }
        if self.max_session_secs > floor.max_session_secs {
            out.push(Loosening::SessionLonger {
                floor: floor.max_session_secs,
            });
        }
        if let Some(f) = floor.reauth_within_secs
            && self.reauth_within_secs.is_none_or(|p| p > f)
        {
            out.push(Loosening::ReauthLonger { floor: f });
        }
        out
    }
}

/// A way a proposed project policy would be weaker than the global floor.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Loosening {
    SecondFactor { floor: SecondFactor },
    MethodNotAllowedGlobally(Method),
    SessionLonger { floor: u32 },
    ReauthLonger { floor: u32 },
}

impl fmt::Display for Loosening {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Loosening::SecondFactor { floor } => {
                write!(f, "the instance already requires {}", floor.describe())
            }
            Loosening::MethodNotAllowedGlobally(m) => {
                write!(f, "{} isn't allowed on this instance", m.as_str())
            }
            Loosening::SessionLonger { floor } => {
                write!(
                    f,
                    "sessions can't last longer than the instance's {floor} seconds"
                )
            }
            Loosening::ReauthLonger { floor } => write!(
                f,
                "the instance requires signing in again within {floor} seconds"
            ),
        }
    }
}

/// What a session has proven.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct AuthState {
    /// Second-factor methods completed for this session (not merely enrolled).
    pub used: Methods,
    /// Methods the member has enrolled and could use to step up.
    pub enrolled: Methods,
    /// When the member last entered their password (unix seconds).
    pub auth_time: i64,
    /// When the session started (unix seconds).
    pub session_started: i64,
}

/// The outcome of checking a session against requirements.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Decision {
    Allow,
    /// Sign in again (session too long, or the login is too old for sensitive access).
    Reauthenticate,
    /// Use one of these (enrolled and allowed) methods now.
    StepUp(Methods),
    /// No enrolled method satisfies the requirement: enrol one of these first.
    Enroll(Methods),
}

/// Methods that satisfy `level` among `allowed`.
fn qualifying(level: SecondFactor, allowed: Methods) -> Methods {
    match level {
        SecondFactor::Optional => allowed,
        SecondFactor::Required => allowed,
        SecondFactor::PhishingResistant => {
            allowed.iter().filter(|m| m.phishing_resistant()).collect()
        }
    }
}

/// Does this session satisfy `req` at `now`? Session age and login freshness are checked
/// first: no factor makes up for a stale login.
pub fn check(state: &AuthState, req: &Requirements, now: i64) -> Decision {
    if now - state.session_started > i64::from(req.max_session_secs) {
        return Decision::Reauthenticate;
    }
    if let Some(within) = req.reauth_within_secs
        && now - state.auth_time > i64::from(within)
    {
        return Decision::Reauthenticate;
    }
    if req.second_factor == SecondFactor::Optional {
        return Decision::Allow;
    }
    let ok = qualifying(req.second_factor, req.allowed);
    if !state.used.intersect(ok).is_empty() {
        return Decision::Allow;
    }
    let can = state.enrolled.intersect(ok);
    if can.is_empty() {
        Decision::Enroll(ok)
    } else {
        Decision::StepUp(can)
    }
}

/// Facts about a project that suggestions are drawn from. All counts, no member identities.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct ProjectFacts {
    pub members: u32,
    /// Members holding `manage`, who can add or remove others.
    pub managers: u32,
    /// The project receives mail at an alias reachable from outside.
    pub public_mail_alias: bool,
    /// External apps sign in through this project (OIDC clients bound to it).
    pub oidc_clients: u32,
    /// The project has a shared encrypted space (files, crew board).
    pub encrypted_space: bool,
}

/// One piece of advice, with its reason. Advisory only.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Suggestion {
    /// Stable id, for "don't show this again".
    pub id: &'static str,
    pub advice: &'static str,
    pub reason: String,
}

/// Members at which requiring a second factor is suggested, unless the operator sets another.
pub const MANY_MEMBERS: u32 = 10;

/// Context suggestions for a project's policy, skipping anything `current` already does.
/// `many_members` is where a second factor starts being suggested ([`MANY_MEMBERS`] by default).
pub fn suggestions(
    facts: &ProjectFacts,
    current: &Requirements,
    many_members: u32,
) -> Vec<Suggestion> {
    let mut out = Vec::new();
    let no_2fa = current.second_factor == SecondFactor::Optional;
    if no_2fa && facts.members >= many_members {
        out.push(Suggestion {
            id: "require-2fa-many-members",
            advice: "Require a second factor",
            reason: format!(
                "{} members share this project; one guessed password exposes it to all of them",
                facts.members
            ),
        });
    }
    if no_2fa && facts.oidc_clients > 0 {
        out.push(Suggestion {
            id: "require-2fa-external-apps",
            advice: "Require a second factor",
            reason: format!(
                "{} outside app(s) sign members in through this project",
                facts.oidc_clients
            ),
        });
    }
    if current.second_factor < SecondFactor::PhishingResistant && facts.managers > 0 {
        out.push(Suggestion {
            id: "passkeys-for-managers",
            advice: "Ask managers to use passkeys",
            reason: "managers can add and remove members; passkeys can't be phished".to_string(),
        });
    }
    if facts.public_mail_alias && current.allowed().contains(Method::EmailCode) {
        out.push(Suggestion {
            id: "exclude-email-codes-public-mail",
            advice: "Don't allow email codes",
            reason: "this project gets mail from outside; whoever controls a member's mailbox could sign in as them".to_string(),
        });
    }
    if facts.encrypted_space && current.reauth_within_secs.is_none() {
        out.push(Suggestion {
            id: "reauth-encrypted-space",
            advice: "Ask for a recent sign-in before opening encrypted files",
            reason: "it limits what a stolen, still-open session can reach".to_string(),
        });
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u32 = 86_400;

    fn floor() -> Requirements {
        Requirements::new(SecondFactor::Optional, Methods::all(), DAY, None)
    }

    #[test]
    fn names_round_trip_and_unknowns_are_refused() {
        for m in Method::ALL {
            assert_eq!(m.as_str().parse::<Method>(), Ok(m));
        }
        for l in SecondFactor::ALL {
            assert_eq!(l.as_str().parse::<SecondFactor>(), Ok(l));
        }
        let set = Methods::NONE.with(Method::Totp).with(Method::Passkey);
        assert_eq!(set.to_csv(), "passkey,totp");
        assert_eq!(Methods::parse_csv(" totp, passkey ,"), Ok(set));
        assert!(Methods::parse_csv("totp,sms").is_err());
        assert_eq!(
            Methods::from_used("totp,sms,"),
            Methods::NONE.with(Method::Totp)
        );
        assert!("strong".parse::<SecondFactor>().is_err());
    }

    #[test]
    fn passkeys_can_never_be_excluded() {
        let p = Requirements::new(
            SecondFactor::Required,
            Methods::NONE.with(Method::Totp),
            DAY,
            None,
        );
        assert!(p.allowed().contains(Method::Passkey));
        let q = Requirements::new(
            SecondFactor::Required,
            Methods::NONE.with(Method::EmailCode),
            DAY,
            None,
        );
        assert_eq!(
            p.strictest(q).allowed(),
            Methods::NONE.with(Method::Passkey),
            "always satisfiable"
        );
    }

    #[test]
    fn combination_takes_the_strictest_of_every_field() {
        let a = Requirements::new(
            SecondFactor::Required,
            Methods::all().without(Method::EmailCode),
            DAY,
            Some(3600),
        );
        let b = Requirements::new(
            SecondFactor::PhishingResistant,
            Methods::all(),
            3600,
            Some(600),
        );
        let e = Requirements::effective(floor(), [&a, &b]);
        assert_eq!(e.second_factor, SecondFactor::PhishingResistant);
        assert!(!e.allowed().contains(Method::EmailCode));
        assert_eq!(
            (e.max_session_secs, e.reauth_within_secs),
            (3600, Some(600))
        );
        assert_eq!(Requirements::effective(floor(), []), floor());
    }

    #[test]
    fn projects_can_only_tighten() {
        let strict_floor = Requirements::new(
            SecondFactor::Required,
            Methods::all().without(Method::EmailCode),
            DAY,
            Some(3600),
        );
        let weaker = Requirements::new(SecondFactor::Optional, Methods::all(), 2 * DAY, None);
        let reasons = weaker.loosens(&strict_floor);
        assert_eq!(reasons.len(), 4, "{reasons:?}");
        let tighter = Requirements::new(
            SecondFactor::PhishingResistant,
            Methods::NONE,
            3600,
            Some(600),
        );
        assert!(tighter.loosens(&strict_floor).is_empty());
    }

    fn state(used: Methods, enrolled: Methods) -> AuthState {
        AuthState {
            used,
            enrolled,
            auth_time: 1000,
            session_started: 1000,
        }
    }

    #[test]
    fn checking_a_session() {
        let req = Requirements::new(SecondFactor::Required, Methods::all(), DAY, None);
        let totp = Methods::NONE.with(Method::Totp);
        assert_eq!(check(&state(totp, totp), &req, 2000), Decision::Allow);
        assert_eq!(
            check(&state(Methods::NONE, totp), &req, 2000),
            Decision::StepUp(totp)
        );
        assert_eq!(
            check(&state(Methods::NONE, Methods::NONE), &req, 2000),
            Decision::Enroll(req.allowed())
        );
        // a recovery code satisfies "required" (D-21: so do email codes)
        let rc = Methods::NONE.with(Method::RecoveryCode);
        assert_eq!(check(&state(rc, rc), &req, 2000), Decision::Allow);
    }

    #[test]
    fn phishing_resistant_means_passkeys_only() {
        let req = Requirements::new(SecondFactor::PhishingResistant, Methods::all(), DAY, None);
        let strong: Methods = [Method::Totp, Method::PgpChallenge, Method::EmailCode]
            .into_iter()
            .collect();
        let pk = Methods::NONE.with(Method::Passkey);
        assert_eq!(
            check(&state(strong, strong), &req, 2000),
            Decision::Enroll(pk)
        );
        assert_eq!(
            check(&state(strong, strong.with(Method::Passkey)), &req, 2000),
            Decision::StepUp(pk)
        );
        assert_eq!(check(&state(pk, pk), &req, 2000), Decision::Allow);
    }

    #[test]
    fn stale_logins_need_reauthentication_whatever_the_factor() {
        let pk = Methods::NONE.with(Method::Passkey);
        let req = Requirements::new(
            SecondFactor::PhishingResistant,
            Methods::all(),
            3600,
            Some(600),
        );
        assert_eq!(
            check(&state(pk, pk), &req, 1000 + 601),
            Decision::Reauthenticate,
            "login too old"
        );
        let req = Requirements::new(SecondFactor::Optional, Methods::all(), 3600, None);
        assert_eq!(
            check(&state(pk, pk), &req, 1000 + 3601),
            Decision::Reauthenticate,
            "session too long"
        );
        assert_eq!(
            check(&state(pk, pk), &req, 1000 + 3600),
            Decision::Allow,
            "boundary is inclusive"
        );
    }

    #[test]
    fn excluded_methods_dont_count_even_if_used() {
        let req = Requirements::new(
            SecondFactor::Required,
            Methods::all().without(Method::EmailCode),
            DAY,
            None,
        );
        let email = Methods::NONE.with(Method::EmailCode);
        assert_eq!(
            check(&state(email, email), &req, 2000),
            Decision::Enroll(req.allowed())
        );
    }

    #[test]
    fn suggestions_follow_the_facts_and_skip_what_is_already_done() {
        let facts = ProjectFacts {
            members: 12,
            managers: 2,
            public_mail_alias: true,
            oidc_clients: 1,
            encrypted_space: true,
        };
        let ids: Vec<_> = suggestions(&facts, &floor(), MANY_MEMBERS)
            .iter()
            .map(|s| s.id)
            .collect();
        assert_eq!(
            ids,
            [
                "require-2fa-many-members",
                "require-2fa-external-apps",
                "passkeys-for-managers",
                "exclude-email-codes-public-mail",
                "reauth-encrypted-space",
            ]
        );
        let done = Requirements::new(
            SecondFactor::PhishingResistant,
            Methods::all().without(Method::EmailCode),
            DAY,
            Some(900),
        );
        assert!(suggestions(&facts, &done, MANY_MEMBERS).is_empty());
        assert!(
            suggestions(&ProjectFacts::default(), &floor(), MANY_MEMBERS).is_empty(),
            "a tiny, quiet project gets no nagging"
        );
    }
}
