use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogCost {
    #[serde(default)]
    pub input: f64,
    #[serde(default)]
    pub output: f64,
    #[serde(rename = "cacheRead", default)]
    pub cache_read: Option<f64>,
    #[serde(rename = "cacheWrite", default)]
    pub cache_write: Option<f64>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogModel {
    pub id: String,
    #[serde(default)]
    pub name: Option<String>,
    #[serde(rename = "type", default)]
    pub model_type: String,
    #[serde(default)]
    pub context: Option<u64>,
    #[serde(rename = "maxOutput", default)]
    pub max_output: Option<u64>,
    #[serde(default)]
    pub input: Option<Vec<String>>,
    #[serde(default)]
    pub output: Option<Vec<String>>,
    #[serde(default)]
    pub reasoning: Option<bool>,
    #[serde(rename = "reasoningEfforts", default)]
    pub reasoning_efforts: Option<Vec<String>>,
    #[serde(default)]
    pub tools: Option<bool>,
    #[serde(rename = "structuredOutput", default)]
    pub structured_output: Option<bool>,
    #[serde(rename = "streamUsage", default)]
    pub stream_usage: Option<bool>,
    #[serde(default)]
    pub cost: Option<CatalogCost>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct CatalogProvider {
    #[serde(default)]
    pub name: String,
    #[serde(default)]
    pub models: HashMap<String, CatalogModel>,
}

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Catalog {
    #[serde(rename = "generatedAt", default)]
    pub generated_at: String,
    #[serde(default)]
    pub providers: HashMap<String, CatalogProvider>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CatalogHit {
    pub provider: String,
    #[serde(rename = "providerName")]
    pub provider_name: String,
    pub model: CatalogModel,
}

pub struct CatalogState {
    pub catalog: Catalog,
    pub source: String,
    pub error: Option<String>,
}

impl CatalogState {
    pub fn from_json(raw: &str) -> Self {
        match serde_json::from_str::<Catalog>(raw) {
            Ok(catalog) if !catalog.providers.is_empty() => Self {
                catalog,
                source: "file".to_string(),
                error: None,
            },
            Ok(_) => Self {
                catalog: Catalog::default(),
                source: "empty".to_string(),
                error: Some("catalog has no providers".to_string()),
            },
            Err(error) => Self {
                catalog: Catalog::default(),
                source: "empty".to_string(),
                error: Some(error.to_string()),
            },
        }
    }

    pub fn empty() -> Self {
        Self {
            catalog: Catalog::default(),
            source: "empty".to_string(),
            error: None,
        }
    }

    pub fn find_model(&self, provider: &str, model_id: &str) -> Option<&CatalogModel> {
        if let Some(entry) = self.catalog.providers.get(provider) {
            if let Some(model) = entry.models.get(model_id) {
                return Some(model);
            }
        }
        let lower_provider = provider.to_lowercase();
        let lower_model = model_id.to_lowercase();
        for (provider_id, entry) in &self.catalog.providers {
            if provider_id.to_lowercase() != lower_provider {
                continue;
            }
            if let Some((_, model)) = entry.models.iter().find(|(key, _)| key.to_lowercase() == lower_model) {
                return Some(model);
            }
        }
        for entry in self.catalog.providers.values() {
            if let Some((_, model)) = entry.models.iter().find(|(key, _)| key.to_lowercase() == lower_model) {
                return Some(model);
            }
        }
        None
    }

    pub fn search(
        &self,
        model_type: Option<&str>,
        provider: Option<&str>,
        query: Option<&str>,
        reasoning: bool,
        min_context: Option<u64>,
        limit: Option<usize>,
    ) -> Vec<CatalogHit> {
        let needle = query.map(|q| q.trim().to_lowercase()).unwrap_or_default();
        let mut hits: Vec<CatalogHit> = Vec::new();
        for (provider_id, entry) in &self.catalog.providers {
            if let Some(wanted) = provider {
                if provider_id != wanted {
                    continue;
                }
            }
            for model in entry.models.values() {
                if let Some(wanted_type) = model_type {
                    if model.model_type != wanted_type {
                        continue;
                    }
                }
                if reasoning && !model.reasoning.unwrap_or(false) {
                    continue;
                }
                if let Some(min) = min_context {
                    if model.context.unwrap_or(0) < min {
                        continue;
                    }
                }
                if !needle.is_empty() {
                    let haystack = format!(
                        "{} {} {} {}",
                        provider_id,
                        entry.name,
                        model.id,
                        model.name.clone().unwrap_or_default()
                    )
                    .to_lowercase();
                    if !haystack.contains(&needle) {
                        continue;
                    }
                }
                hits.push(CatalogHit {
                    provider: provider_id.clone(),
                    provider_name: entry.name.clone(),
                    model: model.clone(),
                });
            }
        }
        hits.sort_by(|a, b| b.model.context.unwrap_or(0).cmp(&a.model.context.unwrap_or(0)));
        let cap = limit.unwrap_or(100).clamp(1, 500);
        hits.truncate(cap);
        hits
    }

    pub fn status(&self) -> Value {
        let models: usize = self.catalog.providers.values().map(|p| p.models.len()).sum();
        serde_json::json!({
            "source": self.source,
            "generatedAt": self.catalog.generated_at,
            "providers": self.catalog.providers.len(),
            "models": models,
            "error": self.error,
        })
    }

    pub fn capabilities(&self, provider: &str, model_id: &str) -> Value {
        match self.find_model(provider, model_id) {
            Some(model) => serde_json::json!({
                "known": true,
                "provider": provider,
                "model": model_id,
                "capabilities": model,
            }),
            None => serde_json::json!({
                "known": false,
                "provider": provider,
                "model": model_id,
            }),
        }
    }
}
