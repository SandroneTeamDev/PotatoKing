use crate::types::{AgentRole, ErrorCategory, UsageRecord};
use chrono::{Datelike, TimeZone, Timelike, Utc};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Deserialize)]
pub struct PeakRule {
    #[serde(default)]
    pub days: Option<Vec<String>>,
    #[serde(default)]
    pub windows: Vec<(String, String)>,
    pub factor: f64,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct PriceEntry {
    pub input: f64,
    pub output: f64,
    #[serde(rename = "cacheRead", default)]
    pub cache_read: Option<f64>,
    #[serde(rename = "cacheWrite", default)]
    pub cache_write: Option<f64>,
    #[serde(default)]
    pub peak: Option<PeakRule>,
}

#[derive(Debug, Clone, Default)]
pub struct PriceTable {
    pub entries: HashMap<String, PriceEntry>,
    pub source: String,
    pub loaded_at: i64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct CostBreakdown {
    pub input: f64,
    pub output: f64,
    #[serde(rename = "cacheRead")]
    pub cache_read: f64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: f64,
    pub total: f64,
    pub actual: f64,
    pub multiplier: f64,
    pub priced: bool,
}

impl Default for CostBreakdown {
    fn default() -> Self {
        Self {
            input: 0.0,
            output: 0.0,
            cache_read: 0.0,
            cache_write: 0.0,
            total: 0.0,
            actual: 0.0,
            multiplier: 1.0,
            priced: false,
        }
    }
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct HolidayYear {
    #[serde(default)]
    pub off: Vec<String>,
    #[serde(default)]
    pub work: Vec<String>,
}

#[derive(Debug, Clone, Default, Deserialize)]
pub struct HolidayCalendar {
    #[serde(default)]
    pub source: String,
    #[serde(default)]
    pub years: HashMap<String, HolidayYear>,
}

impl HolidayCalendar {
    pub fn from_json(raw: &str) -> Self {
        serde_json::from_str(raw).unwrap_or_default()
    }

    pub fn day_key(at: i64) -> String {
        let date = Utc.timestamp_millis_opt(at).single().unwrap_or_else(|| Utc.timestamp_millis_opt(0).unwrap());
        format!("{:04}-{:02}-{:02}", date.year(), date.month(), date.day())
    }

    pub fn is_off_day(&self, at: i64) -> bool {
        let key = Self::day_key(at);
        self.years
            .get(&key[..4])
            .map(|year| year.off.iter().any(|day| day == &key))
            .unwrap_or(false)
    }

    pub fn is_makeup_workday(&self, at: i64) -> bool {
        let key = Self::day_key(at);
        self.years
            .get(&key[..4])
            .map(|year| year.work.iter().any(|day| day == &key))
            .unwrap_or(false)
    }
}

fn to_minutes(value: &str) -> i64 {
    let mut parts = value.split(':');
    let hours: i64 = parts.next().and_then(|h| h.parse().ok()).unwrap_or(0);
    let minutes: i64 = parts.next().and_then(|m| m.parse().ok()).unwrap_or(0);
    hours * 60 + minutes
}

const DAY_NAMES: [&str; 7] = ["sun", "mon", "tue", "wed", "thu", "fri", "sat"];

pub fn multiplier_for(entry: &PriceEntry, at: i64, calendar: &HolidayCalendar) -> f64 {
    let Some(rule) = &entry.peak else { return 1.0 };
    if rule.windows.is_empty() {
        return 1.0;
    }
    let date = Utc.timestamp_millis_opt(at).single().unwrap_or_else(|| Utc.timestamp_millis_opt(0).unwrap());
    let weekday = date.weekday().num_days_from_sunday() as usize;
    let day_name = DAY_NAMES[weekday % 7];

    if let Some(days) = &rule.days {
        if !days.is_empty() {
            let named = days.iter().any(|d| d.eq_ignore_ascii_case(day_name));
            let makeup = calendar.is_makeup_workday(at);
            let holiday = calendar.is_off_day(at);
            if holiday {
                return 1.0;
            }
            if !named && !makeup {
                return 1.0;
            }
        }
    }

    let minutes = date.hour() as i64 * 60 + date.minute() as i64;
    for (start, end) in &rule.windows {
        if minutes >= to_minutes(start) && minutes < to_minutes(end) {
            return rule.factor;
        }
    }
    1.0
}

impl PriceTable {
    pub fn from_json(raw: &str) -> Self {
        let value: Value = serde_json::from_str(raw).unwrap_or(Value::Null);
        let mut entries = HashMap::new();
        if let Value::Object(map) = value {
            for (key, item) in map {
                let Ok(entry) = serde_json::from_value::<PriceEntry>(item) else { continue };
                entries.insert(key, entry);
            }
        }
        Self {
            entries,
            source: "file".to_string(),
            loaded_at: crate::types::now_ms(),
            error: None,
        }
    }

    pub fn resolve<'a>(&'a self, provider: &str, model: &str) -> Option<&'a PriceEntry> {
        let compound = format!("{provider}/{model}");
        if let Some(entry) = self.entries.get(&compound) {
            return Some(entry);
        }
        if let Some(entry) = self.entries.get(model) {
            return Some(entry);
        }
        let lower = model.to_lowercase();
        self.entries
            .iter()
            .find(|(key, _)| key.to_lowercase() == lower)
            .map(|(_, entry)| entry)
    }

    pub fn estimate(
        &self,
        provider: &str,
        model: &str,
        tokens_in: u64,
        tokens_out: u64,
        cache_read: u64,
        cache_write: u64,
        at: i64,
        calendar: &HolidayCalendar,
    ) -> CostBreakdown {
        let Some(entry) = self.resolve(provider, model) else {
            return CostBreakdown::default();
        };
        let cache_read_rate = entry.cache_read.unwrap_or(entry.input);
        let cache_write_rate = entry.cache_write.unwrap_or(entry.input);
        let input = (tokens_in as f64 / 1_000_000.0) * entry.input;
        let output = (tokens_out as f64 / 1_000_000.0) * entry.output;
        let cache_read_cost = (cache_read as f64 / 1_000_000.0) * cache_read_rate;
        let cache_write_cost = (cache_write as f64 / 1_000_000.0) * cache_write_rate;
        let total = input + output + cache_read_cost + cache_write_cost;
        let multiplier = multiplier_for(entry, at, calendar);
        CostBreakdown {
            input,
            output,
            cache_read: cache_read_cost,
            cache_write: cache_write_cost,
            total,
            actual: total * multiplier,
            multiplier,
            priced: true,
        }
    }

    pub fn model_count(&self) -> usize {
        self.entries.len()
    }
}

#[derive(Debug, Clone, Default, Serialize)]
pub struct UsageBucket {
    pub tokens: u64,
    #[serde(rename = "tokensIn")]
    pub tokens_in: u64,
    #[serde(rename = "tokensOut")]
    pub tokens_out: u64,
    #[serde(rename = "cacheHits")]
    pub cache_hits: u64,
    #[serde(rename = "cacheWriteTokens")]
    pub cache_write_tokens: u64,
    pub cost: f64,
    #[serde(rename = "actualCost")]
    pub actual_cost: f64,
    pub requests: u64,
    pub failures: u64,
}

impl UsageBucket {
    fn add(&mut self, record: &UsageRecord) {
        self.tokens_in += record.tokens_in;
        self.tokens_out += record.tokens_out;
        self.cache_hits += record.cache_hits;
        self.cache_write_tokens += record.cache_write_tokens;
        self.tokens += record.tokens_in + record.tokens_out + record.cache_hits + record.cache_write_tokens;
        self.cost += record.cost.total;
        self.actual_cost += record.cost.actual;
        self.requests += 1;
        if record.error_category.is_some() {
            self.failures += 1;
        }
    }
}

const DAY_MS: i64 = 86_400_000;

pub fn start_of_day(at: i64) -> i64 {
    let date = Utc.timestamp_millis_opt(at).single().unwrap_or_else(|| Utc.timestamp_millis_opt(0).unwrap());
    Utc.with_ymd_and_hms(date.year(), date.month(), date.day(), 0, 0, 0)
        .single()
        .map(|d| d.timestamp_millis())
        .unwrap_or(0)
}

pub fn day_key(at: i64) -> String {
    HolidayCalendar::day_key(at)
}

pub fn range_window(range: &str, now: i64) -> i64 {
    match range {
        "today" => start_of_day(now),
        "7d" => start_of_day(now - 6 * DAY_MS),
        "30d" => start_of_day(now - 29 * DAY_MS),
        _ => 0,
    }
}

fn point_key(at: i64, granularity: &str) -> String {
    let date = Utc.timestamp_millis_opt(at).single().unwrap_or_else(|| Utc.timestamp_millis_opt(0).unwrap());
    match granularity {
        "hour" => format!("{} {:02}:00", day_key(at), date.hour()),
        "week" => {
            let weekday = date.weekday().num_days_from_monday() as i64;
            day_key(start_of_day(at) - weekday * DAY_MS)
        }
        _ => day_key(at),
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct UsagePoint {
    pub key: String,
    pub label: String,
    #[serde(flatten)]
    pub bucket: UsageBucket,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageSessionBucket {
    #[serde(rename = "sessionId")]
    pub session_id: String,
    #[serde(rename = "workerId", skip_serializing_if = "Option::is_none")]
    pub worker_id: Option<String>,
    pub role: String,
    pub models: Vec<String>,
    #[serde(rename = "lastActivity")]
    pub last_activity: i64,
    #[serde(rename = "avgDurationMs")]
    pub avg_duration_ms: u64,
    #[serde(rename = "toolCalls")]
    pub tool_calls: u64,
    #[serde(flatten)]
    pub bucket: UsageBucket,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageModelBucket {
    pub model: String,
    pub provider: String,
    pub priced: bool,
    #[serde(flatten)]
    pub bucket: UsageBucket,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageSummary {
    pub range: String,
    pub granularity: String,
    pub from: i64,
    pub to: i64,
    pub totals: UsageTotals,
    pub composition: Composition,
    #[serde(rename = "costBreakdown")]
    pub cost_breakdown: CostBucket,
    #[serde(rename = "byPoint")]
    pub by_point: Vec<UsagePoint>,
    #[serde(rename = "bySession")]
    pub by_session: Vec<UsageSessionBucket>,
    #[serde(rename = "byModel")]
    pub by_model: Vec<UsageModelBucket>,
    #[serde(rename = "byRole")]
    pub by_role: Vec<UsagePoint>,
    #[serde(rename = "byError")]
    pub by_error: Vec<ErrorCount>,
    pub heatmap: Vec<HeatCell>,
    #[serde(rename = "statsUpdatedAt")]
    pub stats_updated_at: i64,
}

#[derive(Debug, Clone, Serialize)]
pub struct UsageTotals {
    #[serde(flatten)]
    pub bucket: UsageBucket,
    pub priced: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct Composition {
    pub input: u64,
    pub output: u64,
    #[serde(rename = "cacheRead")]
    pub cache_read: u64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: u64,
}

#[derive(Debug, Clone, Serialize, Default)]
pub struct CostBucket {
    pub input: f64,
    pub output: f64,
    #[serde(rename = "cacheRead")]
    pub cache_read: f64,
    #[serde(rename = "cacheWrite")]
    pub cache_write: f64,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorCount {
    pub category: String,
    pub requests: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct HeatCell {
    pub date: String,
    pub requests: u64,
    pub tokens: u64,
    pub cost: f64,
}

pub fn summarize(records: &[UsageRecord], range: &str, granularity: &str, now: i64) -> UsageSummary {
    let from = range_window(range, now);
    let mut totals = UsageBucket::default();
    let mut priced = true;
    let mut points: HashMap<String, UsageBucket> = HashMap::new();
    let mut sessions: HashMap<String, (UsageSessionBucket, Vec<String>, u64)> = HashMap::new();
    let mut models: HashMap<String, UsageModelBucket> = HashMap::new();
    let mut roles: HashMap<String, UsageBucket> = HashMap::new();
    let mut errors: HashMap<String, u64> = HashMap::new();
    let mut days: HashMap<String, HeatCell> = HashMap::new();
    let mut cost_breakdown = CostBucket::default();

    for record in records {
        if record.timestamp < from || record.timestamp > now {
            continue;
        }
        if !record.priced {
            priced = false;
        }
        totals.add(record);
        cost_breakdown.input += record.cost.input;
        cost_breakdown.output += record.cost.output;
        cost_breakdown.cache_read += record.cost.cache_read;
        cost_breakdown.cache_write += record.cost.cache_write;

        let key = point_key(record.timestamp, granularity);
        points.entry(key.clone()).or_default().add(record);

        let session_key = if record.session_id.is_empty() {
            "unassigned".to_string()
        } else {
            record.session_id.clone()
        };
        let entry = sessions.entry(session_key.clone()).or_insert_with(|| (
            UsageSessionBucket {
                session_id: session_key.clone(),
                worker_id: record.worker_id.clone(),
                role: record.role.as_str().to_string(),
                models: Vec::new(),
                last_activity: 0,
                avg_duration_ms: 0,
                tool_calls: 0,
                bucket: UsageBucket::default(),
            },
            Vec::new(),
            0,
        ));
        entry.0.bucket.add(record);
        if !entry.1.iter().any(|m| m == &record.model) {
            entry.1.push(record.model.clone());
        }
        entry.0.last_activity = entry.0.last_activity.max(record.timestamp);
        entry.2 += record.duration_ms;
        entry.0.tool_calls += record.tool_calls;

        let model_key = format!("{}/{}", record.provider, record.model);
        let model_entry = models.entry(model_key).or_insert_with(|| UsageModelBucket {
            model: record.model.clone(),
            provider: record.provider.clone(),
            priced: record.priced,
            bucket: UsageBucket::default(),
        });
        model_entry.bucket.add(record);
        if !record.priced {
            model_entry.priced = false;
        }

        roles
            .entry(record.role.as_str().to_string())
            .or_default()
            .add(record);

        if let Some(category) = &record.error_category {
            *errors.entry(category.as_str().to_string()).or_insert(0) += 1;
        }

        let dk = day_key(record.timestamp);
        let cell = days.entry(dk.clone()).or_insert(HeatCell {
            date: dk,
            requests: 0,
            tokens: 0,
            cost: 0.0,
        });
        cell.requests += 1;
        cell.tokens += record.tokens_in + record.tokens_out + record.cache_hits + record.cache_write_tokens;
        cell.cost += record.cost.actual;
    }

    let mut by_point: Vec<UsagePoint> = points
        .into_iter()
        .map(|(key, bucket)| UsagePoint { label: key.clone(), key, bucket })
        .collect();
    by_point.sort_by(|a, b| a.key.cmp(&b.key));

    let mut by_session: Vec<UsageSessionBucket> = sessions
        .into_iter()
        .map(|(_, (mut bucket, model_list, duration_total))| {
            bucket.models = model_list;
            bucket.avg_duration_ms = if bucket.bucket.requests > 0 {
                duration_total / bucket.bucket.requests
            } else {
                0
            };
            bucket
        })
        .collect();
    by_session.sort_by(|a, b| b.last_activity.cmp(&a.last_activity));

    let mut by_model: Vec<UsageModelBucket> = models.into_values().collect();
    by_model.sort_by(|a, b| b.bucket.tokens.cmp(&a.bucket.tokens));

    let mut by_role: Vec<UsagePoint> = roles
        .into_iter()
        .map(|(key, bucket)| UsagePoint { label: key.clone(), key, bucket })
        .collect();
    by_role.sort_by(|a, b| b.bucket.tokens.cmp(&a.bucket.tokens));

    let mut by_error: Vec<ErrorCount> = errors
        .into_iter()
        .map(|(category, requests)| ErrorCount { category, requests })
        .collect();
    by_error.sort_by(|a, b| b.requests.cmp(&a.requests));

    let heat_start = start_of_day(now) - 83 * DAY_MS;
    let mut heatmap = Vec::new();
    for offset in 0..84 {
        let stamp = heat_start + offset * DAY_MS;
        let key = day_key(stamp);
        heatmap.push(days.remove(&key).unwrap_or(HeatCell {
            date: key,
            requests: 0,
            tokens: 0,
            cost: 0.0,
        }));
    }

    UsageSummary {
        range: range.to_string(),
        granularity: granularity.to_string(),
        from,
        to: now,
        totals: UsageTotals { bucket: totals.clone(), priced },
        composition: Composition {
            input: totals.tokens_in,
            output: totals.tokens_out,
            cache_read: totals.cache_hits,
            cache_write: totals.cache_write_tokens,
        },
        cost_breakdown,
        by_point,
        by_session,
        by_model,
        by_role,
        by_error,
        heatmap,
        stats_updated_at: now,
    }
}

#[derive(Debug, Clone, Serialize)]
pub struct ToolStat {
    pub tool: String,
    pub calls: u64,
    pub failures: u64,
    #[serde(rename = "avgDurationMs")]
    pub avg_duration_ms: u64,
    #[serde(rename = "totalDurationMs")]
    pub total_duration_ms: u64,
}

pub fn tool_stats(entries: &[(String, bool, u64, i64)], from: i64, to: i64) -> Vec<ToolStat> {
    let mut map: HashMap<String, (u64, u64, u64, u64)> = HashMap::new();
    for (tool, ok, duration, at) in entries {
        if *at < from || *at > to {
            continue;
        }
        let entry = map.entry(tool.clone()).or_insert((0, 0, 0, 0));
        entry.0 += 1;
        if !ok {
            entry.1 += 1;
        }
        entry.2 += duration;
        entry.3 += 1;
    }
    let mut stats: Vec<ToolStat> = map
        .into_iter()
        .map(|(tool, (calls, failures, total, count))| ToolStat {
            tool,
            calls,
            failures,
            avg_duration_ms: if count > 0 { total / count } else { 0 },
            total_duration_ms: total,
        })
        .collect();
    stats.sort_by(|a, b| b.calls.cmp(&a.calls));
    stats
}

pub fn error_breakdown(records: &[UsageRecord], from: i64, to: i64) -> Vec<ErrorCount> {
    let mut counts: HashMap<String, u64> = HashMap::new();
    for record in records {
        if record.timestamp < from || record.timestamp > to {
            continue;
        }
        let category = record
            .error_category
            .map(|value| value.as_str().to_string())
            .unwrap_or_else(|| "none".to_string());
        *counts.entry(category).or_insert(0) += 1;
    }
    let mut out: Vec<ErrorCount> = counts
        .into_iter()
        .map(|(category, requests)| ErrorCount { category, requests })
        .collect();
    out.sort_by(|a, b| b.requests.cmp(&a.requests));
    out
}

fn csv_escape(value: &str) -> String {
    if value.contains(',') || value.contains('"') || value.contains('\n') {
        format!("\"{}\"", value.replace('"', "\"\""))
    } else {
        value.to_string()
    }
}

pub fn export_csv(records: &[UsageRecord]) -> (usize, String) {
    let header = [
        "timestamp","session_id","worker_id","role","provider","model","requested_model","reasoning_effort",
        "stream","stop_reason","tokens_in","tokens_out","cache_read","cache_write",
        "cost_input","cost_output","cost_cache_read","cost_cache_write","cost_total","cost_actual",
        "price_multiplier","priced","duration_ms","tool_calls","retries","error_category",
    ]
    .join(",");
    let mut lines = vec![header];
    for record in records {
        let timestamp = chrono::DateTime::from_timestamp_millis(record.timestamp)
            .map(|d| d.to_rfc3339())
            .unwrap_or_default();
        let fields = vec![
            timestamp,
            record.session_id.clone(),
            record.worker_id.clone().unwrap_or_default(),
            record.role.as_str().to_string(),
            record.provider.clone(),
            record.model.clone(),
            record.requested_model.clone().unwrap_or_default(),
            record.reasoning_effort.clone().unwrap_or_default(),
            record.stream.to_string(),
            record.stop_reason.clone().unwrap_or_default(),
            record.tokens_in.to_string(),
            record.tokens_out.to_string(),
            record.cache_hits.to_string(),
            record.cache_write_tokens.to_string(),
            record.cost.input.to_string(),
            record.cost.output.to_string(),
            record.cost.cache_read.to_string(),
            record.cost.cache_write.to_string(),
            record.cost.total.to_string(),
            record.cost.actual.to_string(),
            record.price_multiplier.to_string(),
            record.priced.to_string(),
            record.duration_ms.to_string(),
            record.tool_calls.to_string(),
            record.retries.to_string(),
            record.error_category.map(|c| c.as_str().to_string()).unwrap_or_default(),
        ];
        lines.push(fields.iter().map(|f| csv_escape(f)).collect::<Vec<_>>().join(","));
    }
    (records.len(), lines.join("\n"))
}

pub fn role_of(value: &str) -> AgentRole {
    match value {
        "router" => AgentRole::Router,
        "watchdog" => AgentRole::Watchdog,
        "subagent" => AgentRole::Subagent,
        _ => AgentRole::Worker,
    }
}

pub fn error_category_of(value: &str) -> Option<ErrorCategory> {
    let parsed: Result<ErrorCategory, _> = serde_json::from_value(Value::String(value.to_string()));
    parsed.ok()
}

pub fn format_uptime(ms: u64) -> String {
    let seconds = ms / 1000;
    if seconds < 60 {
        format!("{}s", seconds)
    } else if seconds < 3600 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else if seconds < 86400 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else {
        format!("{}d {}h", seconds / 86400, (seconds % 86400) / 3600)
    }
}
