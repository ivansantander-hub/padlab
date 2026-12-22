//! How much each app is used, to order the switcher.
//!
//! Every time an app comes to the front it gains a point. Points fade with a half-life of a
//! week ("frecency": frequent and recent), so an app used a lot last month slowly gives way to
//! what is used now. The ranking of frequent apps is only recomputed every hour, so their places
//! in the switcher stay put while you work and the pad's muscle memory keeps working.
//!
//! Saved to `usage.json` next to the other settings.

use std::collections::HashMap;
use std::sync::{LazyLock, Mutex};
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde::{Deserialize, Serialize};

use crate::switcher::AppInfo;

/// Points halve after a week.
const HALF_LIFE: f64 = 7.0 * 24.0 * 3600.0;
/// How often the frequent ranking is recomputed, in seconds.
const RERANK: u64 = 3600;
/// Points an app needs to count as frequent (about three recent uses).
const MIN_SCORE: f64 = 2.5;
/// At most this many frequent apps.
pub const MAX_FREQUENT: usize = 6;
/// Apps not used for this long are forgotten, in seconds (90 days).
const FORGET: u64 = 90 * 24 * 3600;

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
struct Stat {
    /// Points as of `at`.
    score: f64,
    /// When `score` was last brought up to date (Unix seconds).
    at: u64,
    /// When the app last came to the front (Unix seconds).
    last_used: u64,
}

#[derive(Clone, Debug, Default, PartialEq, Serialize, Deserialize)]
pub struct Usage {
    version: u32,
    apps: HashMap<String, Stat>,
    /// Bundle ids of the frequent apps, best first, as of `ranked_at`.
    ranking: Vec<String>,
    ranked_at: u64,
}

fn decayed(score: f64, from: u64, now: u64) -> f64 {
    let age = now.saturating_sub(from) as f64;
    score * 0.5_f64.powf(age / HALF_LIFE)
}

impl Usage {
    /// An app came to the front.
    pub fn record(&mut self, bundle: &str, now: u64) {
        if bundle.is_empty() {
            return;
        }
        let stat = self.apps.entry(bundle.to_string()).or_default();
        stat.score = decayed(stat.score, stat.at, now) + 1.0;
        stat.at = now;
        stat.last_used = now;
    }

    pub fn score(&self, bundle: &str, now: u64) -> f64 {
        self.apps
            .get(bundle)
            .map_or(0.0, |s| decayed(s.score, s.at, now))
    }

    pub fn last_used(&self, bundle: &str) -> u64 {
        self.apps.get(bundle).map_or(0, |s| s.last_used)
    }

    /// The frequent apps, best first. Recomputed at most once an hour so they keep their places.
    pub fn frequent(&mut self, now: u64) -> &[String] {
        if self.ranking.is_empty() || now.saturating_sub(self.ranked_at) >= RERANK {
            self.apps
                .retain(|_, s| now.saturating_sub(s.last_used) < FORGET);
            let mut ranked: Vec<(String, f64)> = self
                .apps
                .keys()
                .map(|b| (b.clone(), self.score(b, now)))
                .filter(|(_, score)| *score >= MIN_SCORE)
                .collect();
            ranked.sort_by(|a, b| b.1.total_cmp(&a.1).then_with(|| a.0.cmp(&b.0)));
            self.ranking = ranked.into_iter().map(|(b, _)| b).collect();
            self.ranked_at = now;
        }
        &self.ranking
    }

    /// Orders the open apps in four zones and returns where zones 2, 3 and 4 start:
    /// 1. the app in front; 2. the previous one (most recently used); 3. the frequent apps, in
    ///    their hourly ranking; 4. the rest, most recently used first.
    ///
    /// `apps` comes in on-screen window order, which breaks ties for apps never seen before.
    pub fn arrange(
        &mut self,
        mut apps: Vec<AppInfo>,
        front: Option<i32>,
        now: u64,
    ) -> (Vec<AppInfo>, [usize; 3]) {
        if let Some(i) = front.and_then(|pid| apps.iter().position(|a| a.pid == pid)) {
            let app = apps.remove(i);
            apps.insert(0, app);
        }
        if apps.len() <= 1 {
            let n = apps.len();
            return (apps, [n; 3]);
        }
        let first = apps.remove(0);
        // Most recently used first; stable, so unseen apps keep the window order.
        apps.sort_by_key(|a| std::cmp::Reverse(self.last_used(&a.bundle)));
        let previous = apps.remove(0);
        let ranking = self.frequent(now).to_vec();
        let mut frequent = Vec::new();
        for bundle in ranking {
            if frequent.len() == MAX_FREQUENT {
                break;
            }
            if let Some(i) = apps.iter().position(|a| a.bundle == bundle) {
                frequent.push(apps.remove(i));
            }
        }
        let zones = [1, 2, 2 + frequent.len()];
        let mut out = Vec::with_capacity(apps.len() + 2 + frequent.len());
        out.push(first);
        out.push(previous);
        out.extend(frequent);
        out.extend(apps);
        (out, zones)
    }
}

/// At most this many closed apps (or commands) are offered first, by use.
pub const MAX_USED: usize = 8;

impl Usage {
    /// Splits the installed apps that are not open into the ones used lately (best first) and
    /// the rest (they keep their A to Z order).
    pub fn split_closed(&self, apps: Vec<AppInfo>, now: u64) -> (Vec<AppInfo>, Vec<AppInfo>) {
        let (used, mut rest) = self.split(apps, |a| &a.bundle, now);
        rest.sort_by_key(|a| a.name.to_lowercase());
        (used, rest)
    }

    /// The ones used lately, best first and at most [`MAX_USED`], and the others. `key` is what
    /// each was recorded as.
    pub fn split<T>(&self, list: Vec<T>, key: impl Fn(&T) -> &str, now: u64) -> (Vec<T>, Vec<T>) {
        let (mut used, mut rest): (Vec<T>, Vec<T>) =
            list.into_iter().partition(|x| self.is_used(key(x), now));
        used.sort_by(|a, b| self.score(key(b), now).total_cmp(&self.score(key(a), now)));
        rest.extend(used.split_off(used.len().min(MAX_USED)));
        (used, rest)
    }

    /// Whether it was used enough lately to go first.
    pub fn is_used(&self, key: &str, now: u64) -> bool {
        self.score(key, now) >= 0.5
    }
}

/// [`Usage::split_closed`] on the shared, saved usage.
pub fn split_closed(apps: Vec<AppInfo>) -> (Vec<AppInfo>, Vec<AppInfo>) {
    match SHARED.lock() {
        Ok(shared) => shared.usage.split_closed(apps, now()),
        Err(_) => (Vec::new(), apps),
    }
}

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs())
}

fn file() -> Option<std::path::PathBuf> {
    crate::controller::settings_dir().map(|d| d.join("usage.json"))
}

fn load() -> Usage {
    file()
        .and_then(|f| std::fs::read_to_string(f).ok())
        .and_then(|text| serde_json::from_str(&text).ok())
        .unwrap_or_default()
}

struct Shared {
    usage: Usage,
    /// The app last seen in front, so a point is only given when it changes.
    front: String,
    dirty: bool,
    saved: Instant,
}

static SHARED: LazyLock<Mutex<Shared>> = LazyLock::new(|| {
    Mutex::new(Shared {
        usage: load(),
        front: String::new(),
        dirty: false,
        saved: Instant::now(),
    })
});

/// Called about once a second with the app in front; counts a use when it changed and saves
/// now and then.
pub fn seen_in_front(bundle: &str) {
    let Ok(mut shared) = SHARED.lock() else {
        return;
    };
    if shared.front != bundle {
        shared.front = bundle.to_string();
        if bundle != "local.padlab" {
            shared.usage.record(bundle, now());
            shared.dirty = true;
        }
    }
    if shared.dirty && shared.saved.elapsed() >= Duration::from_secs(30) {
        shared.usage.version = 1;
        if let (Some(path), Ok(text)) = (file(), serde_json::to_string_pretty(&shared.usage)) {
            if let Some(dir) = path.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let _ = std::fs::write(path, text + "\n");
        }
        shared.dirty = false;
        shared.saved = Instant::now();
    }
}

/// [`Usage::arrange`] on the shared, saved usage.
pub fn arrange(apps: Vec<AppInfo>, front: Option<i32>) -> (Vec<AppInfo>, [usize; 3]) {
    match SHARED.lock() {
        Ok(mut shared) => shared.usage.arrange(apps, front, now()),
        Err(_) => {
            let n = apps.len();
            (apps, [n.min(1), n.min(2), n.min(2)])
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const DAY: u64 = 24 * 3600;

    fn app(bundle: &str, pid: i32) -> AppInfo {
        AppInfo {
            name: bundle.into(),
            pid,
            bundle: bundle.into(),
            path: String::new(),
            icon: None,
        }
    }

    fn order(apps: &[AppInfo]) -> Vec<&str> {
        apps.iter().map(|a| a.bundle.as_str()).collect()
    }

    #[test]
    fn points_halve_after_a_week() {
        let mut u = Usage::default();
        u.record("a", 0);
        u.record("a", 0);
        assert!((u.score("a", 7 * DAY) - 1.0).abs() < 1e-9);
    }

    #[test]
    fn four_zones() {
        let mut u = Usage::default();
        let t = 100 * DAY;
        for _ in 0..10 {
            u.record("mail", t - 3 * DAY);
        }
        for _ in 0..5 {
            u.record("notes", t - DAY);
        }
        u.record("music", t - 100);
        u.record("chat", t - 10);
        // Window order: editor (front), music, notes, chat, mail, maps (never seen).
        let apps = ["editor", "music", "notes", "chat", "mail", "maps"]
            .iter()
            .zip(1..)
            .map(|(b, pid)| app(b, pid))
            .collect();
        let (out, zones) = u.arrange(apps, Some(1), t);
        assert_eq!(
            order(&out),
            ["editor", "chat", "mail", "notes", "music", "maps"]
        );
        assert_eq!(zones, [1, 2, 4]);
    }

    #[test]
    fn the_frequent_ranking_holds_for_an_hour() {
        let mut u = Usage::default();
        for _ in 0..3 {
            u.record("a", 0);
        }
        for _ in 0..4 {
            u.record("b", 0);
        }
        assert_eq!(u.frequent(10), ["b", "a"]);
        for _ in 0..5 {
            u.record("a", 20);
        }
        assert_eq!(u.frequent(30), ["b", "a"], "still the same order");
        assert_eq!(u.frequent(RERANK + 20), ["a", "b"]);
    }

    #[test]
    fn the_front_app_goes_first_even_without_windows() {
        let mut u = Usage::default();
        let apps = vec![app("x", 1), app("y", 2), app("z", 3)];
        let (out, _) = u.arrange(apps, Some(3), 0);
        assert_eq!(order(&out)[0], "z");
    }
}
