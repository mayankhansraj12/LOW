//! What a session says of its own OS sandbox (`low_types::SessionSandbox`): the chip where
//! its mode is shown, in every mode, and its tooltip; the Allow everything dialog's line;
//! and the mark on a command that ran outside it. Never the sandbox as Settings now has
//! it: a session keeps the one it was opened with.

use crate::words::{self, fill};
use low_types::{NetMode, PermissionMode, SandboxState, SandboxStatus, SessionSandbox};

/// The chip: its words, and whether they take the warning colour (only when commands are
/// refused or there is no sandbox here; on and off are neutral).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Chip {
    pub text: &'static str,
    pub warn: bool,
}

/// "sandbox on", "sandbox on · network", "sandbox off", "sandbox unavailable", …
pub fn chip(s: &SessionSandbox) -> Chip {
    let (text, warn) = match s.state {
        SandboxState::Verified => (
            match s.net {
                NetMode::Off => words::SANDBOX_CHIP_ON,
                NetMode::On => words::SANDBOX_CHIP_ON_NETWORK,
                NetMode::Allowlist => words::SANDBOX_CHIP_ON_ALLOWLIST,
            },
            false,
        ),
        SandboxState::Checking => (words::SANDBOX_CHIP_CHECKING, false),
        SandboxState::Off => (words::SANDBOX_CHIP_OFF, false),
        SandboxState::Unavailable => (words::SANDBOX_CHIP_UNAVAILABLE, true),
        SandboxState::Failed => (words::SANDBOX_CHIP_FAILED, true),
    };
    Chip { text, warn }
}

/// The chip's tooltip: what the session's state means for its commands; in Allow
/// everything with the sandbox on, what happens to a command it stops; and, when `now`
/// (the sandbox as Settings has it) differs from what the session was opened with, that
/// the change applies to new sessions.
pub fn tip(s: &SessionSandbox, mode: PermissionMode, now: Option<&SandboxStatus>) -> String {
    let mut out = match s.state {
        SandboxState::Verified => fill(words::SANDBOX_TIP_ON, &[("network", net_words(s.net))]),
        SandboxState::Checking => words::SANDBOX_TIP_CHECKING.into(),
        SandboxState::Off => words::SANDBOX_TIP_OFF.into(),
        SandboxState::Unavailable => fill(
            words::SANDBOX_TIP_UNAVAILABLE,
            &[("why", s.reason.as_deref().unwrap_or("no mechanism"))],
        ),
        SandboxState::Failed => words::SANDBOX_TIP_FAILED.into(),
    };
    if s.on() && mode == PermissionMode::AllowAll {
        out.push(' ');
        out.push_str(if s.always_ask_to_leave {
            words::SANDBOX_TIP_LEAVE_ASKS
        } else {
            words::SANDBOX_TIP_LEAVE
        });
    }
    if now.is_some_and(|n| changed_since(s, n)) {
        out.push(' ');
        out.push_str(words::SANDBOX_TIP_NEW_SESSIONS);
    }
    out
}

fn net_words(net: NetMode) -> &'static str {
    match net {
        NetMode::Off => words::SANDBOX_TIP_NET_OFF,
        NetMode::On => words::SANDBOX_TIP_NET_ON,
        NetMode::Allowlist => words::SANDBOX_TIP_NET_ALLOWLIST,
    }
}

/// Settings' `[sandbox]` (`now`) is not what the session was opened with: turned on or off,
/// or another network mode.
pub fn changed_since(s: &SessionSandbox, now: &SandboxStatus) -> bool {
    let opened_on = s.state != SandboxState::Off;
    let net_now = now.net.unwrap_or(NetMode::from_bool(now.network));
    opened_on != now.enabled || (s.on() && net_now != s.net)
}

/// The Allow everything dialog's sandbox line, for the session it is chosen in.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum AllowAllLine {
    /// Commands start inside the sandbox (or will, once its check passes): the shield line.
    Shield(String),
    /// They do not: the warning strip, with "Turn on the sandbox".
    Warning(&'static str),
}

pub fn allow_all_line(s: &SessionSandbox) -> AllowAllLine {
    match s.state {
        SandboxState::Verified => AllowAllLine::Shield(fill(
            words::ALLOW_ALL_SANDBOX_ON,
            &[
                (
                    "network",
                    match s.net {
                        NetMode::Off => words::ALLOW_ALL_NET_OFF,
                        NetMode::On => "",
                        NetMode::Allowlist => words::ALLOW_ALL_NET_ALLOWLIST,
                    },
                ),
                (
                    "leave",
                    if s.always_ask_to_leave {
                        words::ALLOW_ALL_LEAVE_ASKS
                    } else {
                        words::ALLOW_ALL_LEAVE
                    },
                ),
            ],
        )),
        SandboxState::Checking => AllowAllLine::Shield(words::ALLOW_ALL_SANDBOX_CHECKING.into()),
        SandboxState::Off => AllowAllLine::Warning(words::ALLOW_ALL_SANDBOX_OFF),
        SandboxState::Unavailable => AllowAllLine::Warning(words::ALLOW_ALL_SANDBOX_UNAVAILABLE),
        SandboxState::Failed => AllowAllLine::Warning(words::ALLOW_ALL_SANDBOX_FAILED),
    }
}

/// A `bash` call that asked to run outside the sandbox (`outside_sandbox: true`).
pub fn asks_outside(name: &str, input: &serde_json::Value) -> bool {
    let parsed = match input {
        serde_json::Value::String(s) => serde_json::from_str::<serde_json::Value>(s).ok(),
        _ => None,
    };
    let input = parsed.as_ref().unwrap_or(input);
    name == "bash" && input.get("outside_sandbox").and_then(|v| v.as_bool()) == Some(true)
}

/// The mark on a command row ([`words::OUTSIDE_SANDBOX`]): the session's commands start
/// inside the sandbox, and this one ran outside it (`outside`: it asked to, and was not
/// denied).
pub fn outside_mark(s: Option<&SessionSandbox>, outside: bool) -> Option<&'static str> {
    (outside && s.is_some_and(SessionSandbox::on)).then_some(words::OUTSIDE_SANDBOX)
}

/// The state Settings › Permissions › Sandbox says under "Run commands in the OS
/// sandbox": with the switch on and no sandbox here, that commands run unsandboxed, so
/// the switch's "on" is not read as "sandboxed".
pub fn status_word(s: &SandboxStatus) -> &'static str {
    match s.state {
        SandboxState::Off => words::SANDBOX_OFF,
        SandboxState::Checking => words::SANDBOX_CHECKING,
        SandboxState::Verified => words::SANDBOX_VERIFIED,
        SandboxState::Failed => words::SANDBOX_FAILED,
        SandboxState::Unavailable if s.enabled => words::SANDBOX_SWITCH_UNAVAILABLE,
        SandboxState::Unavailable => words::SANDBOX_UNAVAILABLE,
    }
}

/// A row's details with the mark after them: `exit 1 · 3.2 s · outside the sandbox`.
pub fn with_mark(details: String, mark: Option<&str>) -> String {
    match mark {
        Some(m) if details.is_empty() => m.to_string(),
        Some(m) => format!("{details} · {m}"),
        None => details,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn on(net: NetMode) -> SessionSandbox {
        SessionSandbox {
            state: SandboxState::Verified,
            net,
            ..Default::default()
        }
    }

    #[test]
    fn the_chip_says_the_session_s_own_state() {
        let c = |s: &SessionSandbox| (chip(s).text, chip(s).warn);
        assert_eq!(c(&on(NetMode::Off)), ("sandbox on", false));
        assert_eq!(c(&on(NetMode::On)), ("sandbox on · network", false));
        assert_eq!(
            c(&on(NetMode::Allowlist)),
            ("sandbox on · allowlist", false)
        );
        assert_eq!(c(&SessionSandbox::default()), ("sandbox off", false));
        let mut s = SessionSandbox {
            state: SandboxState::Unavailable,
            reason: Some("LOW_SANDBOX_MECHANISM is set to none".into()),
            ..Default::default()
        };
        assert_eq!(c(&s), ("sandbox unavailable", true));
        assert!(
            tip(&s, PermissionMode::Ask, None)
                .ends_with("there is none here (LOW_SANDBOX_MECHANISM is set to none).")
        );
        s.state = SandboxState::Failed;
        assert_eq!(c(&s), ("sandbox check failed", true));
        s.state = SandboxState::Checking;
        assert_eq!(c(&s), ("sandbox checking", false));
    }

    #[test]
    fn the_tip_says_what_happens_and_when_settings_changed() {
        let s = on(NetMode::Off);
        assert_eq!(
            tip(&s, PermissionMode::Ask, None),
            "Commands start inside the OS sandbox: they write only in the project and the \
             temporary folders, and cannot use the network."
        );
        assert!(tip(&s, PermissionMode::AllowAll, None).ends_with(words::SANDBOX_TIP_LEAVE));
        let asks = SessionSandbox {
            always_ask_to_leave: true,
            ..s.clone()
        };
        assert!(
            tip(&asks, PermissionMode::AllowAll, None)
                .ends_with("A command that leaves the sandbox asks first.")
        );
        // Opened with the sandbox off; Settings has it on now.
        let now = SandboxStatus {
            enabled: true,
            state: SandboxState::Verified,
            ..Default::default()
        };
        let off = SessionSandbox::default();
        assert!(changed_since(&off, &now));
        assert!(tip(&off, PermissionMode::AllowAll, Some(&now)).ends_with(
            "Settings have changed since this session opened; the change applies to new \
             sessions."
        ));
        assert!(!changed_since(&s, &now));
        let mut net = now.clone();
        net.net = Some(NetMode::Allowlist);
        assert!(changed_since(&s, &net), "another network mode");
        assert!(!changed_since(&off, &SandboxStatus::default()));
    }

    #[test]
    fn allow_everything_says_what_the_session_does() {
        assert_eq!(
            allow_all_line(&on(NetMode::Off)),
            AllowAllLine::Shield(
                "Sandbox on: commands start inside it and can write only inside this project \
                 and cannot use the network. One the sandbox stops may run again outside it \
                 without asking, unless it reads credentials, runs as administrator or runs \
                 what LOW cannot read."
                    .into()
            )
        );
        let AllowAllLine::Shield(allow) = allow_all_line(&on(NetMode::Allowlist)) else {
            panic!("shield");
        };
        assert!(
            allow.contains("and reach only the allowed domains."),
            "{allow}"
        );
        assert!(!allow.contains("cannot use the network"));
        let mut s = on(NetMode::On);
        s.always_ask_to_leave = true;
        assert_eq!(
            allow_all_line(&s),
            AllowAllLine::Shield(
                "Sandbox on: commands start inside it and can write only inside this \
                 project. Leaving the sandbox still asks."
                    .into()
            )
        );
        let warn = |state| {
            allow_all_line(&SessionSandbox {
                state,
                ..Default::default()
            })
        };
        assert_eq!(
            warn(SandboxState::Off),
            AllowAllLine::Warning("Sandbox off: commands can change anything you can")
        );
        assert_eq!(
            warn(SandboxState::Failed),
            AllowAllLine::Warning("Sandbox check failed: commands are refused until it passes")
        );
        assert!(matches!(
            warn(SandboxState::Unavailable),
            AllowAllLine::Warning(w) if w.starts_with("No sandbox")
        ));
        assert!(matches!(
            warn(SandboxState::Checking),
            AllowAllLine::Shield(_)
        ));
    }

    #[test]
    fn a_command_outside_is_marked_only_in_a_sandboxed_session() {
        let input = serde_json::json!({"command": "npm i", "outside_sandbox": true});
        assert!(asks_outside("bash", &input));
        assert!(asks_outside("bash", &serde_json::json!(input.to_string())));
        assert!(!asks_outside("bash", &serde_json::json!({"command": "ls"})));
        assert!(!asks_outside("read", &input));
        let s = on(NetMode::Off);
        assert_eq!(outside_mark(Some(&s), true), Some("outside the sandbox"));
        assert_eq!(outside_mark(Some(&s), false), None);
        assert_eq!(outside_mark(Some(&SessionSandbox::default()), true), None);
        assert_eq!(outside_mark(None, true), None);
        assert_eq!(
            with_mark("exit 1".into(), Some(words::OUTSIDE_SANDBOX)),
            "exit 1 · outside the sandbox"
        );
        assert_eq!(with_mark(String::new(), Some("m")), "m");
        assert_eq!(with_mark("exit 0".into(), None), "exit 0");
    }

    #[test]
    fn settings_say_on_but_unsandboxed_with_no_sandbox_here() {
        let mut s = SandboxStatus {
            state: SandboxState::Unavailable,
            enabled: true,
            ..Default::default()
        };
        assert_eq!(
            status_word(&s),
            "On, but there is no sandbox on this computer: commands run unsandboxed"
        );
        s.enabled = false;
        assert_eq!(status_word(&s), "Not available on this computer");
        s.state = SandboxState::Verified;
        assert_eq!(status_word(&s), "Verified");
    }
}
