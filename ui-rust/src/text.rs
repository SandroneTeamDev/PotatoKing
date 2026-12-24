use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum Language {
    Chinese,
    English,
}

impl Default for Language {
    fn default() -> Self {
        Language::Chinese
    }
}

pub fn tr(language: Language, chinese: &'static str, english: &'static str) -> &'static str {
    match language {
        Language::Chinese => chinese,
        Language::English => english,
    }
}

pub fn status(language: Language, value: &str) -> String {
    let text = match value {
        "online" => ("在线", "online"),
        "offline" => ("离线", "offline"),
        "ready" => ("就绪", "ready"),
        "healthy" => ("正常", "healthy"),
        "attention" => ("需注意", "attention"),
        "queued" => ("已排队", "queued"),
        "assigned" => ("已分派", "assigned"),
        "running" => ("运行中", "running"),
        "done" => ("已完成", "done"),
        "failed" => ("失败", "failed"),
        "error" => ("错误", "error"),
        "idle" => ("空闲", "idle"),
        "blocked" => ("已阻塞", "blocked"),
        "cancelled" => ("已取消", "cancelled"),
        "pending_configuration" => ("等待模型配置", "model configuration required"),
        "accepted" => ("已接受", "accepted"),
        "worker" => ("执行体", "worker"),
        "router" => ("路由", "router"),
        "watchdog" => ("看门狗", "watchdog"),
        "subagent" => ("子代理", "subagent"),
        "trigger" => ("触发", "trigger"),
        "router_decision" => ("路由决策", "router decision"),
        "worker_start" => ("执行体启动", "worker start"),
        "worker_done" => ("执行体完成", "worker done"),
        "tool_call" => ("工具调用", "tool call"),
        "watchdog_alert" => ("看门狗告警", "watchdog alert"),
        "speculative" => ("投机执行", "speculative"),
        _ => return value.to_string(),
    };
    tr(language, text.0, text.1).to_string()
}

pub fn error_label(language: Language, value: &str) -> String {
    let text = match value {
        "network" => ("网络", "network"),
        "rate_limit" => ("限流", "rate limit"),
        "context_limit" => ("上下文超限", "context limit"),
        "tool_failure" => ("工具失败", "tool failure"),
        "aborted" => ("已中止", "aborted"),
        "provider_error" => ("服务商错误", "provider error"),
        "unknown" => ("未知", "unknown"),
        "none" => ("无错误", "none"),
        _ => return value.to_string(),
    };
    tr(language, text.0, text.1).to_string()
}

pub fn format_count(value: u64) -> String {
    if value >= 1_000_000_000 {
        format!("{:.2}B", value as f64 / 1_000_000_000.0)
    } else if value >= 1_000_000 {
        format!("{:.2}M", value as f64 / 1_000_000.0)
    } else if value >= 10_000 {
        format!("{:.1}K", value as f64 / 1000.0)
    } else if value >= 1000 {
        format!("{:.2}K", value as f64 / 1000.0)
    } else {
        value.to_string()
    }
}

pub fn format_cost(value: f64) -> String {
    if value == 0.0 {
        "$0.00".to_string()
    } else if value.abs() < 0.0001 {
        format!("${value:.8}")
    } else if value.abs() < 0.01 {
        format!("${value:.6}")
    } else {
        format!("${value:.4}")
    }
}

pub fn format_duration(ms: i64) -> String {
    let seconds = (ms.max(0) / 1000) as u64;
    if seconds < 60 {
        format!("{seconds}s")
    } else if seconds < 3600 {
        format!("{}m {}s", seconds / 60, seconds % 60)
    } else if seconds < 86400 {
        format!("{}h {}m", seconds / 3600, (seconds % 3600) / 60)
    } else {
        format!("{}d {}h", seconds / 86400, (seconds % 86400) / 3600)
    }
}

pub fn format_relative(timestamp: i64, now: i64) -> String {
    format_relative_for(Language::English, timestamp, now)
}

pub fn format_relative_for(language: Language, timestamp: i64, now: i64) -> String {
    if timestamp <= 0 {
        return "—".to_string();
    }
    let delta = ((now - timestamp).max(0) / 1000) as u64;
    let (amount, chinese, english) = if delta < 60 {
        (delta, "秒前", "s ago")
    } else if delta < 3600 {
        (delta / 60, "分钟前", "m ago")
    } else if delta < 86400 {
        (delta / 3600, "小时前", "h ago")
    } else {
        (delta / 86400, "天前", "d ago")
    };
    format!("{amount}{}", tr(language, chinese, english))
}

pub fn now_ms() -> i64 {
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis() as i64
}

pub fn short_id(value: &str, length: usize) -> String {
    value.chars().take(length).collect()
}

pub fn format_percent(value: f64) -> String {
    format!("{:.1}%", value * 100.0)
}
