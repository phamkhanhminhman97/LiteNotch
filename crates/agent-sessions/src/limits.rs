//! How much of an AI plan is used, from numbers that other programs already wrote to this Mac.
//!
//! OpenCodex keeps the limits of the accounts it routes to in two cache files, as percentages and
//! reset times. Without it, Codex writes its own limits next to the token counts in its rollouts.
//! Nothing here reads a sign-in file or uses the network.

use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;

use serde_json::Value;

use crate::{AgentKind, Stamp};

/// The one layout of the cache files this code knows.
const VERSION: i64 = 1;
/// Times from here on are in milliseconds. In seconds this would be the year 5138.
const MILLISECONDS_FROM: f64 = 1e11;
/// A limit is worth a word from this share on.
pub const NEARLY_USED: f64 = 80.0;
pub const USED_UP: f64 = 100.0;
/// Two reset times this close are the same period, read twice.
const SAME_PERIOD_SECONDS: f64 = 300.0;

#[derive(Debug, Clone, PartialEq)]
pub struct Window {
    /// Length of the period in short form, for example "5h".
    pub label: &'static str,
    /// Percent of the limit that is used.
    pub used: f64,
    /// Unix seconds. None when the source does not say.
    pub resets_at: Option<f64>,
}

impl Window {
    /// The window as it is now. A reset that has passed means it is empty, whatever was read before.
    fn at(&self, now: f64) -> Window {
        match self.resets_at {
            Some(reset) if reset <= now => Window {
                used: 0.0,
                resets_at: None,
                ..self.clone()
            },
            _ => self.clone(),
        }
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Account {
    pub kind: AgentKind,
    /// Counts from 1 when there are several accounts of this kind, otherwise 0.
    pub number: usize,
    pub windows: Vec<Window>,
    /// Unix seconds at which the source learned the numbers.
    pub read_at: f64,
    /// Tells accounts apart. Not for display.
    id: String,
}

impl Account {
    /// For example "Claude 2".
    pub fn name(&self) -> String {
        let name = match self.kind {
            AgentKind::ClaudeCode => "Claude",
            AgentKind::Codex => "Codex",
        };
        match self.number {
            0 => name.to_owned(),
            n => format!("{name} {n}"),
        }
    }
}

/// Reads the cache files again only when they changed.
pub struct Limits {
    codex: Source,
    providers: Source,
}

struct Source {
    path: PathBuf,
    stamp: Option<Stamp>,
    accounts: Vec<Account>,
    parse: fn(&Value) -> Vec<Account>,
}

impl Source {
    fn refresh(&mut self) {
        let stamp = fs::metadata(&self.path).ok().map(|m| crate::stamp(&m));
        if stamp == self.stamp {
            return;
        }
        self.stamp = stamp;
        let cache: Option<Value> = fs::read(&self.path)
            .ok()
            .and_then(|bytes| serde_json::from_slice(&bytes).ok());
        self.accounts = cache
            .filter(|cache| cache["version"] == VERSION)
            .map(|cache| (self.parse)(&cache))
            .unwrap_or_default();
    }
}

impl Limits {
    /// Uses ~/.opencodex.
    pub fn new() -> Self {
        let home = PathBuf::from(std::env::var_os("HOME").unwrap_or_default());
        Self::with_root(home.join(".opencodex"))
    }

    pub fn with_root(dir: PathBuf) -> Self {
        let source = |name: &str, parse| Source {
            path: dir.join(name),
            stamp: None,
            accounts: Vec::new(),
            parse,
        };
        Self {
            codex: source("codex-quota-cache.json", codex_accounts),
            providers: source("provider-account-quota-cache.json", claude_accounts),
        }
    }

    /// Every known account as of now, Claude first. Rollout is what Codex itself logged, which
    /// counts only while OpenCodex knows nothing about Codex.
    pub fn read(&mut self, rollout: Option<Account>, now: f64) -> Vec<Account> {
        self.codex.refresh();
        self.providers.refresh();
        let mut accounts = numbered(self.providers.accounts.clone());
        if self.codex.accounts.is_empty() {
            accounts.extend(rollout);
        } else {
            accounts.extend(numbered(self.codex.accounts.clone()));
        }
        for account in &mut accounts {
            for window in &mut account.windows {
                *window = window.at(now);
            }
        }
        accounts
    }
}

impl Default for Limits {
    fn default() -> Self {
        Self::new()
    }
}

fn numbered(mut accounts: Vec<Account>) -> Vec<Account> {
    if accounts.len() > 1 {
        for (index, account) in accounts.iter_mut().enumerate() {
            account.number = index + 1;
        }
    }
    accounts
}

fn seconds(value: &Value) -> Option<f64> {
    let time = value.as_f64().filter(|time| *time > 0.0)?;
    Some(if time >= MILLISECONDS_FROM {
        time / 1000.0
    } else {
        time
    })
}

fn account(
    kind: AgentKind,
    id: &str,
    row: &Value,
    fields: &[(&'static str, &str)],
) -> Option<Account> {
    let windows: Vec<Window> = fields
        .iter()
        .filter_map(|&(label, field)| {
            Some(Window {
                label,
                used: row[format!("{field}Percent")].as_f64()?,
                resets_at: seconds(&row[format!("{field}ResetAt")]),
            })
        })
        .collect();
    (!windows.is_empty()).then(|| Account {
        kind,
        number: 0,
        windows,
        read_at: seconds(&row["updatedAt"]).unwrap_or(0.0),
        id: id.to_owned(),
    })
}

fn codex_accounts(cache: &Value) -> Vec<Account> {
    let fields = [("5h", "short"), ("Week", "weekly"), ("Month", "monthly")];
    let rows = cache["quotas"].as_object().into_iter().flatten();
    rows.filter_map(|(id, row)| account(AgentKind::Codex, id, row, &fields))
        .collect()
}

fn claude_accounts(cache: &Value) -> Vec<Account> {
    let fields = [("5h", "fiveHour"), ("Week", "weekly")];
    let rows = cache["rows"].as_object().into_iter().flatten();
    // A key is the provider, a NUL character, and a hash of the account.
    rows.filter(|(id, _)| id.split('\0').next() == Some("anthropic"))
        .filter_map(|(id, row)| account(AgentKind::ClaudeCode, id, row, &fields))
        .collect()
}

/// The limits in a token_count record of a Codex rollout. None when Codex talks to anything but its
/// own service, which leaves them empty, and for the separate limit of a single model.
pub(crate) fn from_rollout(record: &Value) -> Option<Account> {
    let limits = &record["payload"]["rate_limits"];
    if !matches!(limits["limit_id"].as_str(), None | Some("codex")) {
        return None;
    }
    let windows: Vec<Window> = ["primary", "secondary"]
        .iter()
        .filter_map(|name| {
            let window = &limits[*name];
            Some(Window {
                label: match window["window_minutes"].as_f64()? {
                    ..1440.0 => "5h",
                    ..40_000.0 => "Week",
                    _ => "Month",
                },
                used: window["used_percent"].as_f64()?,
                resets_at: seconds(&window["resets_at"]),
            })
        })
        .collect();
    (!windows.is_empty()).then(|| Account {
        kind: AgentKind::Codex,
        number: 0,
        windows,
        read_at: record["timestamp"]
            .as_str()
            .and_then(unix_time)
            .unwrap_or(0.0),
        id: "rollout".to_owned(),
    })
}

/// Unix seconds of a UTC time such as 2026-11-07T14:16:23.712Z.
fn unix_time(iso: &str) -> Option<f64> {
    let number = |from: usize, to: usize| iso.get(from..to)?.parse::<i64>().ok();
    let (year, month, day) = (number(0, 4)?, number(5, 7)?, number(8, 10)?);
    let (hour, minute, second) = (number(11, 13)?, number(14, 16)?, number(17, 19)?);
    // Counts days in years that start in March, so that a leap day comes last.
    let (year, month) = if month > 2 {
        (year, month - 3)
    } else {
        (year - 1, month + 9)
    };
    let leap_days = year / 4 - year / 100 + year / 400;
    let days = year * 365 + leap_days + (153 * month + 2) / 5 + day - 719_469;
    Some((days * 86_400 + hour * 3600 + minute * 60 + second) as f64)
}

#[derive(Debug, Clone, PartialEq)]
pub enum Notice {
    /// Account and window, for example "Claude 2" and "5h", with the percent used.
    Nearly(String, &'static str, u32),
    UsedUp(String, &'static str),
    /// A limit that was used up has been reset.
    Back(String),
}

/// Decides when a limit is worth a word. Each level is announced once per period.
#[derive(Default)]
pub struct Watch {
    seen: HashMap<(String, &'static str), Seen>,
}

#[derive(Clone, Copy)]
struct Seen {
    /// The highest share seen in this period. A reading that dips and climbs again stays quiet.
    top: f64,
    resets_at: Option<f64>,
}

impl Watch {
    /// The most important news since the last call. What is true at the first call is not news.
    pub fn news(&mut self, accounts: &[Account]) -> Option<Notice> {
        let mut news: Option<(u8, Notice)> = None;
        for account in accounts {
            for window in &account.windows {
                let key = (account.id.clone(), window.label);
                let before = self.seen.get(&key).copied();
                let same_period = before.is_some_and(|b| match (b.resets_at, window.resets_at) {
                    (Some(old), Some(new)) => (new - old).abs() < SAME_PERIOD_SECONDS,
                    (None, None) => true,
                    _ => false,
                });
                let base = before.filter(|_| same_period).map_or(0.0, |b| b.top);
                self.seen.insert(
                    key,
                    Seen {
                        top: base.max(window.used),
                        resets_at: window.resets_at,
                    },
                );
                let Some(before) = before else { continue };
                let crossed = |level: f64| base < level && window.used >= level;
                let found = if crossed(USED_UP) {
                    (3, Notice::UsedUp(account.name(), window.label))
                } else if crossed(NEARLY_USED) {
                    let percent = window.used as u32;
                    (2, Notice::Nearly(account.name(), window.label, percent))
                } else if !same_period && before.top >= USED_UP && window.used < NEARLY_USED {
                    (1, Notice::Back(account.name()))
                } else {
                    continue;
                };
                if news.as_ref().is_none_or(|(rank, _)| found.0 > *rank) {
                    news = Some(found);
                }
            }
        }
        news.map(|(_, notice)| notice)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    const NOW: f64 = 1_798_190_333.0;

    // The layout of the files of OpenCodex 2.100, with made-up account hashes.
    fn claude_cache() -> Value {
        json!({"version": 1, "rows": {
            "anthropic\u{0}aaaa": {"fiveHourPercent": 71, "fiveHourResetAt": 1_798_201_800_000_i64,
                "weeklyPercent": 10, "weeklyResetAt": 1_798_567_200_000_i64, "updatedAt": 1_798_190_333_047_i64},
            "anthropic\u{0}bbbb": {"fiveHourPercent": 87, "fiveHourResetAt": 1_798_190_000_000_i64,
                "weeklyPercent": 12, "weeklyResetAt": 1_798_581_600_000_i64, "updatedAt": 1_798_189_191_959_i64},
            "kiro\u{0}cccc": {"fiveHourPercent": 5, "updatedAt": 1_798_189_191_959_i64}}})
    }

    fn codex_cache() -> Value {
        json!({"version": 1, "quotas": {"__main__": {"updatedAt": 1_798_190_273_543_i64,
            "monthlyPercent": 86, "monthlyResetAt": 1_798_463_814, "monthlyIsPrimaryWindow": true}}})
    }

    fn write(name: &str, codex: &Value, claude: &Value) -> PathBuf {
        let dir = std::env::temp_dir().join(format!("limits-{name}-{}", std::process::id()));
        fs::create_dir_all(&dir).unwrap();
        fs::write(dir.join("codex-quota-cache.json"), codex.to_string()).unwrap();
        fs::write(
            dir.join("provider-account-quota-cache.json"),
            claude.to_string(),
        )
        .unwrap();
        dir
    }

    #[test]
    fn reads_the_opencodex_caches() {
        let dir = write("caches", &codex_cache(), &claude_cache());
        let accounts = Limits::with_root(dir.clone()).read(None, NOW);
        fs::remove_dir_all(dir).unwrap();
        let names: Vec<String> = accounts.iter().map(Account::name).collect();
        assert_eq!(names, ["Claude 1", "Claude 2", "Codex"]);
        assert_eq!(
            accounts[0].windows[0],
            Window {
                label: "5h",
                used: 71.0,
                resets_at: Some(1_798_201_800.0)
            }
        );
        // The second account's five hours were over before now, so nothing of them is used.
        assert_eq!(accounts[1].windows[0].used, 0.0);
        assert_eq!(accounts[1].windows[1].used, 12.0);
        // This file gives its reset time in seconds and its other times in milliseconds.
        assert_eq!(accounts[2].windows[0].resets_at, Some(1_798_463_814.0));
        assert_eq!(accounts[2].windows[0].label, "Month");
        assert!((accounts[2].read_at - 1_798_190_273.543).abs() < 0.001);
    }

    #[test]
    fn ignores_a_layout_it_does_not_know() {
        let mut claude = claude_cache();
        claude["version"] = json!(2);
        let dir = write("version", &json!([1, 2]), &claude);
        assert_eq!(Limits::with_root(dir.clone()).read(None, NOW), []);
        fs::remove_dir_all(dir).unwrap();
        let missing = PathBuf::from("/nonexistent");
        assert_eq!(Limits::with_root(missing).read(None, NOW), []);
    }

    #[test]
    fn reads_what_codex_logs() {
        let record = |limits: Value| {
            json!({"timestamp": "2026-11-07T14:16:23.712Z", "type": "event_msg",
                "payload": {"type": "token_count", "rate_limits": limits}})
        };
        // From a rollout of 7 November 2026.
        let limits = json!({"limit_id": "codex", "limit_name": null,
            "primary": {"used_percent": 17.0, "window_minutes": 300, "resets_at": 1_794_078_435},
            "secondary": {"used_percent": 3.0, "window_minutes": 10080, "resets_at": 1_794_665_612}});
        let account = from_rollout(&record(limits)).unwrap();
        let labels: Vec<_> = account.windows.iter().map(|w| (w.label, w.used)).collect();
        assert_eq!(labels, [("5h", 17.0), ("Week", 3.0)]);
        assert_eq!(account.read_at, 1_794_060_983.0);
        let empty = json!({"limit_id": "codex", "primary": null, "secondary": null});
        assert_eq!(from_rollout(&record(empty)), None);
        let model =
            json!({"limit_id": "o9", "primary": {"used_percent": 1, "window_minutes": 300}});
        assert_eq!(from_rollout(&record(model)), None);
    }

    #[test]
    fn reads_utc_times() {
        assert_eq!(unix_time("1970-01-01T00:00:00Z"), Some(0.0));
        assert_eq!(unix_time("2024-02-29T12:00:00Z"), Some(1_709_208_000.0));
        assert_eq!(unix_time("2026-12-25T09:12:13Z"), Some(1_798_189_933.0));
        assert_eq!(unix_time("yesterday"), None);
    }

    fn reading(used: f64, resets_at: f64) -> Vec<Account> {
        vec![Account {
            kind: AgentKind::ClaudeCode,
            number: 0,
            windows: vec![Window {
                label: "5h",
                used,
                resets_at: (resets_at > 0.0).then_some(resets_at),
            }],
            read_at: 0.0,
            id: "a".to_owned(),
        }]
    }

    #[test]
    fn announces_each_level_once_per_period() {
        let mut watch = Watch::default();
        let claude = || "Claude".to_owned();
        // Already high when the app starts, which is not news.
        assert_eq!(watch.news(&reading(85.0, 1000.0)), None);
        assert_eq!(watch.news(&reading(79.0, 1000.0)), None);
        assert_eq!(watch.news(&reading(83.0, 1010.0)), None);
        let used_up = Some(Notice::UsedUp(claude(), "5h"));
        assert_eq!(watch.news(&reading(100.0, 1000.0)), used_up);
        assert_eq!(watch.news(&reading(100.0, 1000.0)), None);
        // The period is over. The next one has no reset time until the plan is used again.
        assert_eq!(watch.news(&reading(0.0, 0.0)), Some(Notice::Back(claude())));
        assert_eq!(watch.news(&reading(0.0, 0.0)), None);
        assert_eq!(watch.news(&reading(3.0, 19_000.0)), None);
        assert_eq!(
            watch.news(&reading(81.5, 19_000.0)),
            Some(Notice::Nearly(claude(), "5h", 81))
        );
        assert_eq!(watch.news(&reading(90.0, 19_000.0)), None);
    }
}
