//! The supporters list (useSupporters.js, SupportersContainer.jsx, SupportersWrapper.jsx): data.json and
//! its pictures from the vrct_supporters site, grouped by plan and shuffled every 20 s.
use crate::picture::Png;
use std::collections::HashMap;
use std::path::Path;
use std::process::{Command, Stdio};
use std::sync::Arc;
use std::time::{Duration, Instant};
use vrct_ui_core::{json, Value};

const DATA_URL: &str = "https://shiinasakamoto.github.io/vrct_supporters/assets/supporters/data.json";
const IMAGES_URL: &str = "https://ShiinaSakamoto.github.io/vrct_supporters/assets/supporters";
pub const SHUFFLE_EVERY: Duration = Duration::from_secs(20);
/// The plans, best first (the order the groups are shown in); anything else is a former supporter.
const PLANS: [&str; 4] = ["mogu_2000", "mochi_1000", "fuwa_500", "basic_300"];

/// One supporter of data.json.
#[derive(Debug, Clone, PartialEq)]
pub struct Supporter {
    pub id: String,
    /// "" (the plan's chato picture) or the number of the icon picture
    pub icon: String,
    /// highest_plan_during_the_period ("" for former supporters)
    pub plan: String,
    /// (month, plan) of each month of calc_support_period the supporter supported in
    pub periods: Vec<(String, String)>,
}

/// data.json and the pictures it names (file name to PNG), as downloaded.
pub struct Fetched {
    pub last_updated: String,
    pub chato_count: u32,
    pub supporters: Vec<Supporter>,
    pub images: HashMap<String, Arc<[u8]>>,
}

impl std::fmt::Debug for Fetched {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "Fetched({} supporters, {} pictures)", self.supporters.len(), self.images.len())
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub enum Load {
    #[default]
    None,
    Pending,
    Error,
    Ready,
}

#[derive(Default)]
pub struct Supporters {
    pub load: Load,
    pub data: Option<Arc<Fetched>>,
    /// The shown order: (index in data.supporters, chato expression number); "and you" comes last.
    pub cards: Vec<(usize, u32)>,
    pub shuffled_at: Option<Instant>,
    seed: u64,
}

impl Supporters {
    /// Groups by plan and shuffles each group (recalcAndUpdateSupporters).
    pub fn shuffle(&mut self) {
        let Some(data) = self.data.clone() else { return };
        if self.seed == 0 {
            use std::hash::{BuildHasher, Hasher};
            self.seed = std::collections::hash_map::RandomState::new().build_hasher().finish() | 1;
        }
        let rank = |plan: &str| PLANS.iter().position(|p| *p == plan).unwrap_or(PLANS.len());
        let mut cards: Vec<(usize, u32)> = Vec::with_capacity(data.supporters.len());
        for group in 0..=PLANS.len() {
            let start = cards.len();
            cards.extend((0..data.supporters.len()).filter(|&i| rank(&data.supporters[i].plan) == group).map(|i| (i, 0)));
            for i in (start + 1..cards.len()).rev() {
                let j = start + (self.next() % (i - start + 1) as u64) as usize;
                cards.swap(i, j);
            }
        }
        for card in &mut cards {
            card.1 = 1 + (self.next() % u64::from(data.chato_count.max(1))) as u32;
        }
        self.cards = cards;
        self.shuffled_at = Some(Instant::now());
    }

    /// xorshift64: enough for a shuffle, no dependency.
    fn next(&mut self) -> u64 {
        self.seed ^= self.seed << 13;
        self.seed ^= self.seed >> 7;
        self.seed ^= self.seed << 17;
        self.seed
    }
}

/// The picture files the list needs: the cards, labels, icons, chato faces and the period label.
pub fn picture_names(supporters: &[Supporter], chato_count: u32) -> Vec<String> {
    let mut names: Vec<String> = ["supporter_cards/mogu_card", "supporter_cards/mochi_card", "supporter_cards/fuwa_card", "supporter_cards/basic_card"]
        .into_iter()
        .chain(["supporters_labels/and_you", "calc_period_label"])
        .map(String::from)
        .collect();
    names.extend((1..=chato_count).map(|n| format!("chato_expressions/chato_expression_{n}")));
    for s in supporters {
        names.push(format!("supporters_labels/supporter_{}", s.id));
        if !s.icon.is_empty() && PLANS[..2].contains(&s.plan.as_str()) {
            names.push(format!("supporters_icons/supporter_icon_{}", s.icon));
        }
    }
    names.dedup();
    names
}

/// The file name a picture is kept under ("supporter_cards/basic_card" -> "basic_card").
pub fn file_name(path: &str) -> &str {
    path.rsplit('/').next().unwrap_or(path)
}

/// data.json as the list needs it. Ids end up in URLs and file names, so only plain ones are kept.
pub fn parse(data: &Value) -> Option<(String, u32, Vec<Supporter>)> {
    let settings = data.get("supporters_settings")?;
    let text = |v: &Value| match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => n.to_string(),
        _ => String::new(),
    };
    let plain = |s: &str| s.len() <= 64 && s.chars().all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-');
    let months: Vec<&str> = settings.get("calc_support_period")?.as_array()?.iter().filter_map(Value::as_str).collect();
    let supporters = data
        .get("supporters_data")?
        .as_array()?
        .iter()
        .take(2000)
        .filter_map(|s| {
            let supporter = Supporter {
                id: text(s.get("supporter_id")?),
                icon: text(s.get("supporter_icon_id").unwrap_or(&json!(""))),
                plan: text(s.get("highest_plan_during_the_period").unwrap_or(&json!(""))),
                periods: months
                    .iter()
                    .filter_map(|m| Some((m.to_string(), s.get(*m)?.as_str().filter(|p| !p.is_empty())?.to_string())))
                    .collect(),
            };
            (plain(&supporter.id) && plain(&supporter.icon)).then_some(supporter)
        })
        .collect();
    let last_updated = settings.get("last_updated_utc_date").and_then(Value::as_str).unwrap_or("").to_string();
    let chato_count = settings.get("chato_ex_count").and_then(Value::as_u64).unwrap_or(1).clamp(1, 50) as u32;
    Some((last_updated, chato_count, supporters))
}

/// Downloads data.json and its pictures (blocking: run it in a thread). None when data.json fails;
/// a picture that fails is left out (React shows a broken image).
pub fn fetch() -> Option<Fetched> {
    let dir = std::env::temp_dir().join(format!("vrct-supporters-{}", std::process::id()));
    let result = fetch_into(&dir);
    let _ = std::fs::remove_dir_all(&dir);
    result
}

fn fetch_into(dir: &Path) -> Option<Fetched> {
    std::fs::create_dir_all(dir).ok()?;
    download(&[DATA_URL.to_string()], dir);
    let data: Value = serde_json::from_slice(&std::fs::read(dir.join("data.json")).ok()?).ok()?;
    let (utc, chato_count, supporters) = parse(&data)?;
    let paths = picture_names(&supporters, chato_count);
    download(&paths.iter().map(|p| format!("{IMAGES_URL}/{p}.png")).collect::<Vec<_>>(), dir);
    let images = paths
        .iter()
        .filter_map(|p| {
            let name = file_name(p);
            Some((name.to_string(), Arc::from(std::fs::read(dir.join(format!("{name}.png"))).ok()?)))
        })
        .collect();
    Some(Fetched { last_updated: local_time(&utc), chato_count, supporters, images })
}

/// Downloads `urls` into `dir`, each under the last part of its path.
// shortcut: needs curl (else wget) on PATH, as the WebKit UI fetched by itself; use an HTTP crate if a system has neither
fn download(urls: &[String], dir: &Path) {
    let quiet = |command: &mut Command| command.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).status();
    let curl = quiet(Command::new("curl").args(["-fsSL", "--max-time", "60", "--parallel", "--remote-name-all", "--output-dir"]).arg(dir).args(urls));
    if curl.is_err() {
        let _ = quiet(Command::new("wget").args(["-q", "-T", "60", "-P"]).arg(dir).args(urls));
    }
}

/// The UTC time of data.json in local time (`new Date(..).toLocaleString()`), through date(1).
fn local_time(utc: &str) -> String {
    let fallback = || utc.replace('T', " ").replace(".000Z", " UTC");
    if utc.is_empty() || !utc.chars().all(|c| c.is_ascii_alphanumeric() || "-:.+".contains(c)) {
        return fallback();
    }
    Command::new("date")
        .args(["-d", utc, "+%Y/%m/%d %H:%M:%S"])
        .stderr(Stdio::null())
        .output()
        .ok()
        .filter(|out| out.status.success())
        .and_then(|out| String::from_utf8(out.stdout).ok())
        .map(|s| s.trim().to_string())
        .unwrap_or_else(fallback)
}

/// The PNG of a downloaded picture.
pub fn remote(data: &Fetched, name: &str) -> Option<Png> {
    data.images.get(name).map(|bytes| Png::Remote(bytes.clone()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn data() -> Value {
        json!({
            "supporters_settings": {"last_updated_utc_date": "2026-12-07T03:59:59.000Z", "calc_support_period": ["2026-11", "2026-12"], "chato_ex_count": 7},
            "supporters_data": [
                {"supporter_id": 4, "supporter_icon_id": 10, "2026-11": "mogu_2000", "2026-12": "", "highest_plan_during_the_period": "mogu_2000"},
                {"supporter_id": 9, "supporter_icon_id": "", "2026-12": "fuwa_500", "highest_plan_during_the_period": "fuwa_500"},
                {"supporter_id": 12, "supporter_icon_id": "", "highest_plan_during_the_period": ""},
                {"supporter_id": "../x", "supporter_icon_id": "", "highest_plan_during_the_period": "basic_300"},
                {"supporter_id": 7, "supporter_icon_id": 3, "highest_plan_during_the_period": "basic_300"}
            ]
        })
    }

    #[test]
    fn data_json_is_read_and_unsafe_ids_dropped() {
        let (utc, chato, supporters) = parse(&data()).unwrap();
        assert_eq!((utc.as_str(), chato, supporters.len()), ("2026-12-07T03:59:59.000Z", 7, 4));
        assert_eq!(supporters[0].periods, [("2026-11".to_string(), "mogu_2000".to_string())]);
        assert_eq!(supporters[0].icon, "10");
        let names = picture_names(&supporters, chato);
        assert!(names.contains(&"supporters_icons/supporter_icon_10".to_string()));
        // icons only for the plans that show one
        assert!(!names.iter().any(|n| n.ends_with("supporter_icon_3")));
        assert!(names.contains(&"supporters_labels/supporter_12".to_string()));
        assert_eq!(file_name("supporter_cards/basic_card"), "basic_card");
    }

    #[test]
    fn shuffling_keeps_the_plan_order() {
        let (last_updated, chato_count, supporters) = parse(&data()).unwrap();
        let mut list = Supporters {
            data: Some(Arc::new(Fetched { last_updated, chato_count, supporters, images: HashMap::new() })),
            ..Supporters::default()
        };
        for _ in 0..20 {
            list.shuffle();
            let plans: Vec<&str> = list.cards.iter().map(|(i, _)| list.data.as_ref().unwrap().supporters[*i].plan.as_str()).collect();
            assert_eq!(plans, ["mogu_2000", "fuwa_500", "basic_300", ""]);
            assert!(list.cards.iter().all(|(_, chato)| (1..=7).contains(chato)));
        }
    }
}
