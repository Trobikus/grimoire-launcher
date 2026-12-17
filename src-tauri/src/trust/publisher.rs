//! Publisher-Register: wer darf welche Repositories veröffentlichen.

use serde::Deserialize;

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Publisher {
    pub id: String,
    #[allow(dead_code)] // Anzeigename, für spätere UI-Anzeige
    pub name: String,
    /// Erlaubte Repositories als `owner/name` (Groß-/Kleinschreibung egal).
    pub repos: Vec<String>,
}

#[derive(Debug, Clone, Default)]
pub struct PublisherRegistry {
    publishers: Vec<Publisher>,
}

impl PublisherRegistry {
    pub fn new(publishers: Vec<Publisher>) -> Self {
        Self { publishers }
    }
    pub fn get(&self, id: &str) -> Option<&Publisher> {
        self.publishers.iter().find(|p| p.id == id)
    }
    pub fn owns_repo(&self, publisher_id: &str, owner: &str, name: &str) -> bool {
        let wanted = format!("{owner}/{name}").to_lowercase();
        self.get(publisher_id)
            .is_some_and(|p| p.repos.iter().any(|r| r.to_lowercase() == wanted))
    }
}
