use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet, VecDeque};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct InlineRef {
    pub id: String,
    pub summary: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub next: Option<Vec<InlineRef>>,
}

pub struct InlineSpillManager {
    refs: HashMap<String, InlineRef>,
    max_inline_chars: usize,
}

impl Default for InlineSpillManager {
    fn default() -> Self {
        Self::new(500)
    }
}

impl InlineSpillManager {
    pub fn new(max_inline_chars: usize) -> Self {
        Self { refs: HashMap::new(), max_inline_chars }
    }

    pub fn inline(&mut self, object_id: &str, summary: &str, next: &[String]) {
        let truncated: String = summary.chars().take(self.max_inline_chars).collect();
        let next_refs = if next.is_empty() {
            None
        } else {
            Some(
                next.iter()
                    .map(|id| InlineRef { id: id.clone(), summary: String::new(), next: None })
                    .collect(),
            )
        };
        self.refs.insert(
            object_id.to_string(),
            InlineRef { id: object_id.to_string(), summary: truncated, next: next_refs },
        );
    }

    pub fn spill(&mut self, object_id: &str, truncated_summary: &str) {
        self.refs.insert(
            object_id.to_string(),
            InlineRef {
                id: object_id.to_string(),
                summary: format!("{truncated_summary} [spilled - call read to get full content]"),
                next: None,
            },
        );
    }

    pub fn recall(&self, object_id: &str) -> Option<InlineRef> {
        self.refs.get(object_id).cloned()
    }

    pub fn chain_recall(&self, start_id: &str, depth: usize) -> Vec<InlineRef> {
        let mut results = Vec::new();
        let mut visited: HashSet<String> = HashSet::new();
        let mut queue: VecDeque<(InlineRef, usize)> = VecDeque::new();
        if let Some(start) = self.recall(start_id) {
            queue.push_back((start, 0));
        }
        while let Some((reference, level)) = queue.pop_front() {
            if visited.contains(&reference.id) {
                continue;
            }
            visited.insert(reference.id.clone());
            let next_list = reference.next.clone();
            results.push(reference);
            if level < depth {
                if let Some(next_list) = next_list {
                    for item in next_list {
                        let resolved = self.recall(&item.id).unwrap_or(item);
                        queue.push_back((resolved, level + 1));
                    }
                }
            }
        }
        results
    }

    pub fn list(&self) -> Vec<InlineRef> {
        self.refs.values().cloned().collect()
    }
}
