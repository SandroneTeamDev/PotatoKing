use crate::models::ModelProvider;
use crate::types::{FilterRule, Trigger};
use serde_json::Value;
use std::sync::Arc;

#[derive(Clone)]
pub struct TwoLevelFilter {
    program_rules: Vec<FilterRule>,
    semantic_provider: Option<Arc<dyn ModelProvider>>,
    semantic_model_id: Option<String>,
}

impl Default for TwoLevelFilter {
    fn default() -> Self {
        Self::new()
    }
}

impl TwoLevelFilter {
    pub fn new() -> Self {
        Self {
            program_rules: Vec::new(),
            semantic_provider: None,
            semantic_model_id: None,
        }
    }

    pub fn add_program_rule(&mut self, rule: FilterRule) {
        self.program_rules.push(rule);
    }

    pub fn set_semantic_layer(&mut self, provider: Arc<dyn ModelProvider>, model_id: String) {
        self.semantic_provider = Some(provider);
        self.semantic_model_id = Some(model_id);
    }

    pub fn fast_path(&self, trigger: &Trigger) -> String {
        for rule in &self.program_rules {
            if let Some(source) = &rule.source {
                if source.as_str() != "custom_webhook" && *source != trigger.source {
                    continue;
                }
            }
            if self.match_conditions(&rule.conditions, trigger) {
                return rule.action.as_str().to_string();
            }
        }
        "candidate".to_string()
    }

    fn match_conditions(&self, conditions: &std::collections::HashMap<String, Value>, trigger: &Trigger) -> bool {
        for (key, expected) in conditions {
            let actual = trigger.meta.get(key);
            match expected {
                Value::String(want) => {
                    let Some(Value::String(have)) = actual else { return false };
                    if !have.contains(want) {
                        return false;
                    }
                }
                Value::Array(want) => {
                    let Some(have) = actual else { return false };
                    if !want.iter().any(|item| item == have) {
                        return false;
                    }
                }
                other => {
                    let Some(have) = actual else { return false };
                    if have != other {
                        return false;
                    }
                }
            }
        }
        true
    }

    pub async fn slow_path(&self, trigger: &Trigger) -> bool {
        let (Some(provider), Some(model)) = (&self.semantic_provider, &self.semantic_model_id) else {
            return self.fast_path(trigger) != "drop";
        };
        let messages = vec![
            serde_json::json!({
                "role": "system",
                "content": "You are a filter. Given an event, decide if the agent should act on it. Reply \"act\" or \"ignore\" followed by a one-line reason."
            }),
            serde_json::json!({
                "role": "user",
                "content": serde_json::to_string(trigger).unwrap_or_default()
            }),
        ];
        match provider.invoke(model, messages, None).await {
            Ok(response) => response.text.trim().to_lowercase().starts_with("act"),
            Err(_) => self.fast_path(trigger) != "drop",
        }
    }

    pub async fn filter(&self, trigger: &Trigger) -> (String, bool) {
        let fast = self.fast_path(trigger);
        if fast == "drop" {
            return (fast, false);
        }
        if fast == "pass" {
            return (fast, true);
        }
        let should_act = self.slow_path(trigger).await;
        (fast, should_act)
    }
}
