//! Agent rules: shared parts kept in Ochag and assembled per machine and agent.
//!
//! Parts are `common`, `machine:<host>` and `agent:<claude|codex|cursor|opencode>`.
//! The built file carries the SHA-256 of its body in the same HTML comment the
//! old server used, so existing clients keep detecting hand edits. Every save
//! stores the previous body as a revision.

use crate::{Store, StoreError, token_hash};
use rusqlite::{Connection, OptionalExtension, params};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

pub const AGENTS: [&str; 4] = ["claude", "codex", "cursor", "opencode"];
pub const LIMIT: usize = 24 * 1024;
const HEADER_TAIL: &str = "> Installed by Очаг. Do not edit here: change the rules in Очаг (web or `ochag rules`);\n> every machine picks them up at its next session start.\n\n";

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RulePartSummary {
    pub name: String,
    pub size: usize,
    pub updated_at: String,
    pub updated_by: Option<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RuleRevision {
    pub id: i64,
    pub at: String,
    pub actor: Option<String>,
    pub note: Option<String>,
    pub size: usize,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RulePart {
    pub name: String,
    pub body: String,
    pub updated_at: String,
    pub updated_by: Option<String>,
    pub revisions: Vec<RuleRevision>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct RulesOverview {
    pub parts: Vec<RulePartSummary>,
    pub hosts: Vec<String>,
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct BuiltRules {
    pub host: String,
    pub agent: String,
    pub text: String,
    pub sha: String,
    pub size: usize,
    pub limit: usize,
    pub over_limit: bool,
}

/// Validate a rules part name. Hosts are lowercase ASCII names up to 40 chars.
pub fn valid_part_name(name: &str) -> bool {
    if name == "common" {
        return true;
    }
    if let Some(host) = name.strip_prefix("machine:") {
        let mut chars = host.chars();
        return match chars.next() {
            Some(first) if first.is_ascii_lowercase() || first.is_ascii_digit() => {
                host.chars().count() <= 40
                    && chars.all(|c| c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-')
            }
            _ => false,
        };
    }
    if let Some(agent) = name.strip_prefix("agent:") {
        return AGENTS.contains(&agent);
    }
    false
}

fn header(body: &str) -> String {
    let digest = token_hash(body);
    format!("<!-- agent-rules sha256:{digest} -->\n{HEADER_TAIL}")
}

fn export(conn: &Connection) -> Result<BTreeMap<String, String>, StoreError> {
    let mut stmt = conn.prepare("SELECT name, body FROM rule_parts ORDER BY name")?;
    let rows = stmt.query_map([], |r| Ok((r.get::<_, String>(0)?, r.get::<_, String>(1)?)))?;
    let mut out = BTreeMap::new();
    for row in rows {
        let (name, body) = row?;
        out.insert(name, body);
    }
    Ok(out)
}

fn build_rows(
    rows: &BTreeMap<String, String>,
    host: &str,
    agent: &str,
) -> Result<BuiltRules, StoreError> {
    if !valid_part_name(&format!("agent:{agent}")) {
        return Err(StoreError::Invalid(format!(
            "неизвестный агент {agent}: допустимы {}",
            AGENTS.join(", ")
        )));
    }
    if host.trim().is_empty() || host.len() > 40 {
        return Err(StoreError::Invalid("host: имя машины обязательно".into()));
    }
    let mut missing = Vec::new();
    let mut parts = Vec::new();
    let names = [
        "common".to_owned(),
        format!("machine:{host}"),
        format!("agent:{agent}"),
    ];
    for name in &names {
        if let Some(body) = rows.get(name) {
            parts.push(body.trim_end_matches('\n').to_owned() + "\n");
        } else if name.starts_with("agent:") {
            // A dedicated agent part is optional: shared and machine rules
            // already work, and the heading marks where agent-specific text goes.
            let heading = match agent {
                "codex" => "Codex",
                "cursor" => "Cursor",
                "opencode" => "OpenCode",
                _ => "Claude",
            };
            parts.push(format!("## {heading}\n"));
        } else {
            missing.push(name.as_str());
        }
    }
    if !missing.is_empty() {
        return Err(StoreError::NotFound(format!(
            "нет частей правил: {}",
            missing.join(", ")
        )));
    }
    let body = parts.join("\n");
    let sha = token_hash(&body);
    let text = format!("{}{}", header(&body), body);
    let size = text.len();
    Ok(BuiltRules {
        host: host.to_owned(),
        agent: agent.to_owned(),
        text,
        sha,
        size,
        limit: LIMIT,
        over_limit: size > LIMIT,
    })
}

impl Store {
    pub fn rules_overview(&self) -> Result<RulesOverview, StoreError> {
        let conn = self.lock()?;
        let mut stmt = conn
            .prepare("SELECT name, body, updated_at, updated_by FROM rule_parts ORDER BY name")?;
        let rows = stmt.query_map([], |r| {
            Ok((
                r.get::<_, String>(0)?,
                r.get::<_, String>(1)?,
                r.get::<_, String>(2)?,
                r.get::<_, Option<String>>(3)?,
            ))
        })?;
        let mut parts = Vec::new();
        let mut hosts = Vec::new();
        for row in rows {
            let (name, body, updated_at, updated_by) = row?;
            if let Some(host) = name.strip_prefix("machine:") {
                hosts.push(host.to_owned());
            }
            parts.push(RulePartSummary {
                name,
                size: body.len(),
                updated_at,
                updated_by,
            });
        }
        hosts.sort();
        Ok(RulesOverview { parts, hosts })
    }

    pub fn rule_part(&self, name: &str) -> Result<Option<RulePart>, StoreError> {
        let conn = self.lock()?;
        let row = conn
            .query_row(
                "SELECT name, body, updated_at, updated_by FROM rule_parts WHERE name = ?",
                params![name],
                |r| {
                    Ok((
                        r.get::<_, String>(0)?,
                        r.get::<_, String>(1)?,
                        r.get::<_, String>(2)?,
                        r.get::<_, Option<String>>(3)?,
                    ))
                },
            )
            .optional()?;
        let Some((name, body, updated_at, updated_by)) = row else {
            return Ok(None);
        };
        let mut stmt = conn.prepare(
            "SELECT id, at, actor, note, length(body) FROM rule_revisions
             WHERE name = ? ORDER BY id DESC LIMIT 50",
        )?;
        let revisions = stmt
            .query_map(params![name], |r| {
                Ok(RuleRevision {
                    id: r.get(0)?,
                    at: r.get(1)?,
                    actor: r.get(2)?,
                    note: r.get(3)?,
                    size: r.get(4)?,
                })
            })?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(Some(RulePart {
            name,
            body,
            updated_at,
            updated_by,
            revisions,
        }))
    }

    pub fn rule_save(
        &self,
        name: &str,
        body: &str,
        actor: &str,
        note: Option<&str>,
    ) -> Result<bool, StoreError> {
        if !valid_part_name(name) {
            return Err(StoreError::Invalid(
                "часть правил: common, machine:<машина> или agent:claude|codex|cursor|opencode"
                    .into(),
            ));
        }
        let body = format!("{}\n", body.replace("\r\n", "\n").trim_matches('\n'));
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let before = export(&tx)?;
        let mut candidate = before.clone();
        candidate.insert(name.to_owned(), body.clone());
        let hosts: std::collections::BTreeSet<String> = candidate
            .keys()
            .filter_map(|key| key.strip_prefix("machine:").map(str::to_owned))
            .collect();
        for host in &hosts {
            for agent in AGENTS {
                if let Ok(built) = build_rows(&candidate, host, agent) {
                    if built.over_limit {
                        return Err(StoreError::Invalid(format!(
                            "файл правил {host}/{agent} вырос до {} байт при пределе {LIMIT}",
                            built.size
                        )));
                    }
                }
            }
        }
        let old_body: Option<String> = tx
            .query_row(
                "SELECT body FROM rule_parts WHERE name = ?",
                params![name],
                |r| r.get(0),
            )
            .optional()?;
        if old_body.as_deref() == Some(body.as_str()) {
            return Ok(false);
        }
        let stamp = crate::now_iso();
        if let Some(old) = &old_body {
            tx.execute(
                "INSERT INTO rule_revisions(name, at, actor, body, note) VALUES(?,?,?,?,?)",
                params![name, stamp, actor, old, note],
            )?;
        }
        tx.execute(
            "INSERT INTO rule_parts(name, body, updated_at, updated_by) VALUES(?,?,?,?)
             ON CONFLICT(name) DO UPDATE SET body=excluded.body, updated_at=excluded.updated_at,
             updated_by=excluded.updated_by",
            params![name, body, stamp, actor],
        )?;
        tx.execute(
            "INSERT INTO events(at, kind, project, machine, actor, ref, title) VALUES(?,?,?,?,?,?,?)",
            params![
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map(|d| d.as_secs_f64())
                    .unwrap_or(0.0),
                "rules.changed",
                Option::<String>::None,
                Option::<String>::None,
                actor,
                name,
                note.unwrap_or(name),
            ],
        )?;
        tx.commit()?;
        let _ = before;
        Ok(true)
    }

    pub fn rule_revert(
        &self,
        name: &str,
        revision_id: i64,
        actor: &str,
    ) -> Result<bool, StoreError> {
        let body: Option<String> = {
            let conn = self.lock()?;
            conn.query_row(
                "SELECT body FROM rule_revisions WHERE id = ? AND name = ?",
                params![revision_id, name],
                |r| r.get(0),
            )
            .optional()?
        };
        let Some(body) = body else {
            return Err(StoreError::NotFound(format!(
                "ревизия {revision_id} части {name} не найдена"
            )));
        };
        self.rule_save(
            name,
            &body,
            actor,
            Some(&format!("возврат версии {revision_id}")),
        )
    }

    pub fn rules_build(&self, host: &str, agent: &str) -> Result<BuiltRules, StoreError> {
        let host = host.trim();
        let agent = agent.trim();
        let conn = self.lock()?;
        let rows = export(&conn)?;
        build_rows(&rows, host, agent)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn store_with_parts() -> Store {
        let store = Store::open_in_memory().unwrap();
        store
            .rule_save("common", "## Общее\nПравило первое.", "owner", None)
            .unwrap();
        store
            .rule_save(
                "machine:icebook",
                "## Машина\nПравило машины.",
                "owner",
                None,
            )
            .unwrap();
        store
            .rule_save("agent:codex", "## Codex\nПравило агента.", "owner", None)
            .unwrap();
        store
    }

    #[test]
    fn builds_a_file_with_digest_header_and_keeps_revisions() {
        let store = store_with_parts();
        let built = store.rules_build("icebook", "codex").unwrap();
        assert!(built.text.starts_with("<!-- agent-rules sha256:"));
        assert!(built.text.contains("Правило первое"));
        assert!(built.text.contains("Правило машины"));
        assert!(built.text.contains("Правило агента"));
        assert_eq!(
            built.sha,
            token_hash(built.text.split_once("\n\n").unwrap().1)
        );
        assert!(!built.over_limit);

        assert!(
            store
                .rule_save(
                    "agent:codex",
                    "## Codex\nПравило агента обновлено.",
                    "owner",
                    Some("правка")
                )
                .unwrap()
        );
        assert!(
            !store
                .rule_save(
                    "agent:codex",
                    "## Codex\nПравило агента обновлено.",
                    "owner",
                    None
                )
                .unwrap()
        );
        let part = store.rule_part("agent:codex").unwrap().unwrap();
        assert_eq!(part.revisions.len(), 1);
        assert!(
            part.revisions[0]
                .note
                .as_deref()
                .unwrap()
                .contains("правка")
        );
        store
            .rule_revert("agent:codex", part.revisions[0].id, "owner")
            .unwrap();
        assert!(
            store
                .rule_part("agent:codex")
                .unwrap()
                .unwrap()
                .body
                .contains("Правило агента.")
        );
    }

    #[test]
    fn missing_agent_part_falls_back_with_a_heading() {
        let store = store_with_parts();
        let opencode = store.rules_build("icebook", "opencode").unwrap();
        assert!(opencode.text.contains("## OpenCode"));
        let claude = store.rules_build("icebook", "claude").unwrap();
        assert!(claude.text.contains("## Claude"));
        assert!(store.rules_build("unknown-host", "codex").is_err());
    }

    #[test]
    fn imports_live_rules_when_provided() {
        let Ok(path) = std::env::var("OCHAG_LIVE_RULES") else {
            return;
        };
        let raw = std::fs::read_to_string(path).unwrap();
        let value: serde_json::Value = serde_json::from_str(&raw).unwrap();
        let store = Store::open_in_memory().unwrap();
        for part in value["parts"].as_array().unwrap() {
            let name = part["name"].as_str().unwrap();
            let body = part["body"].as_str().unwrap();
            store
                .rule_save(name, body, "live-import", Some("smoke"))
                .unwrap();
        }
        let overview = store.rules_overview().unwrap();
        assert!(overview.parts.iter().any(|p| p.name == "common"));
        assert!(!overview.hosts.is_empty());
        let host = overview.hosts[0].clone();
        for agent in ["codex", "opencode"] {
            let built = store.rules_build(&host, agent).unwrap();
            assert!(built.text.starts_with("<!-- agent-rules sha256:"));
            assert!(!built.over_limit);
        }
    }

    #[test]
    fn rejects_invalid_names_and_oversized_files() {
        let store = store_with_parts();
        assert!(store.rule_save("bad", "текст", "owner", None).is_err());
        assert!(
            store
                .rule_save("agent:неизвестный", "текст", "owner", None)
                .is_err()
        );
        let huge = "а".repeat(LIMIT + 100);
        assert!(store.rule_save("common", &huge, "owner", None).is_err());
        // The rejected write did not replace the old part.
        assert!(
            store
                .rule_part("common")
                .unwrap()
                .unwrap()
                .body
                .contains("Правило первое")
        );
    }
}
