//! SQLite storage of Ochag: a clean, self-contained `ochag.db` schema.
//!
//! Every database carries the Ochag application id and schema version; foreign
//! or legacy Sota files are rejected instead of being migrated automatically.

pub mod apps;
pub mod board;
pub mod rules;
mod store;
pub mod text;

pub use board::{BoardAgent, Note, SendNoteOutcome};
pub use rules::{AGENTS as RULE_AGENTS, BuiltRules, RulePart, RulePartSummary, RulesOverview};
pub use store::{
    ArchiveOutcome, ContextView, MemoryView, SaveOutcome, SearchOptions, StatsView, Store,
    StoreError, TokenInfo,
};

pub use ochag_core::{Category, MemoryInput, Violation};

pub fn now_iso() -> String {
    use time::macros::format_description;
    const FORMAT: &[time::format_description::FormatItem<'_>] =
        format_description!("[year]-[month]-[day]T[hour]:[minute]:[second]+00:00");
    time::OffsetDateTime::now_utc()
        .format(FORMAT)
        .unwrap_or_else(|_| "1970-01-01T00:00:00+00:00".to_owned())
}

pub fn bytes_hash(bytes: &[u8]) -> String {
    use sha2::{Digest, Sha256};
    let mut hasher = Sha256::new();
    hasher.update(bytes);
    hex::encode(hasher.finalize())
}

pub fn token_hash(token: &str) -> String {
    bytes_hash(token.as_bytes())
}

pub fn new_token() -> String {
    format!(
        "ochag_{}{}",
        uuid::Uuid::new_v4().simple(),
        uuid::Uuid::new_v4().simple()
    )
}
