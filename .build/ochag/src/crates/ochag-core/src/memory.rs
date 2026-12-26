//! Memory record standard of Ochag.
//!
//! A memory is a short, self-contained reference card, not a transcript of a
//! session. The validator below rejects noise before it reaches the library:
//! missing reasoning, service prefixes, dates inside the text, secrets, raw
//! dumps and malformed archive summaries.

use serde::{Deserialize, Serialize};
use std::fmt;

pub const TITLE_MIN: usize = 30;
pub const TITLE_MAX: usize = 80;
pub const TITLE_HARD_MAX: usize = 90;
pub const WHAT_MAX: usize = 400;
pub const WHY_MAX: usize = 400;
pub const IMPACT_MAX: usize = 500;
pub const DETAILS_MAX: usize = 8_000;
pub const PROJECT_MAX: usize = 120;
pub const TAGS_MAX: usize = 12;

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq, Hash)]
#[serde(rename_all = "snake_case")]
pub enum Category {
    Decision,
    Bug,
    Pattern,
    Learning,
    Context,
    Playbook,
    KnownFix,
    Constraint,
    ProjectState,
    ActiveWork,
    Summary,
}

impl Category {
    pub const ALL: [Category; 11] = [
        Category::Decision,
        Category::Bug,
        Category::Pattern,
        Category::Learning,
        Category::Context,
        Category::Playbook,
        Category::KnownFix,
        Category::Constraint,
        Category::ProjectState,
        Category::ActiveWork,
        Category::Summary,
    ];

    pub const fn as_str(self) -> &'static str {
        match self {
            Category::Decision => "decision",
            Category::Bug => "bug",
            Category::Pattern => "pattern",
            Category::Learning => "learning",
            Category::Context => "context",
            Category::Playbook => "playbook",
            Category::KnownFix => "known_fix",
            Category::Constraint => "constraint",
            Category::ProjectState => "project_state",
            Category::ActiveWork => "active_work",
            Category::Summary => "summary",
        }
    }

    /// A choice, a failure or a standing rule is useless without its reason.
    pub const fn requires_why(self) -> bool {
        matches!(
            self,
            Category::Decision
                | Category::Bug
                | Category::KnownFix
                | Category::Constraint
                | Category::Summary
        )
    }

    /// What changed and how it was checked.
    pub const fn requires_impact(self) -> bool {
        matches!(
            self,
            Category::Decision
                | Category::Bug
                | Category::KnownFix
                | Category::Playbook
                | Category::ProjectState
                | Category::Summary
        )
    }

    pub const fn is_summary(self) -> bool {
        matches!(self, Category::Summary)
    }
}

#[derive(Clone, Debug, Default, Deserialize, Serialize, PartialEq, Eq)]
pub struct MemoryInput {
    #[serde(default)]
    pub title: String,
    #[serde(default)]
    pub what: String,
    #[serde(default)]
    pub why: Option<String>,
    #[serde(default)]
    pub impact: Option<String>,
    #[serde(default)]
    pub details: Option<String>,
    #[serde(default)]
    pub tags: Vec<String>,
    #[serde(default)]
    pub category: Option<Category>,
    #[serde(default)]
    pub project: String,
    #[serde(default)]
    pub related_files: Vec<String>,
    /// Memory ids folded into an archive summary (`category = summary`).
    #[serde(default)]
    pub covers: Vec<String>,
}

/// The record after whitespace, title and tag normalisation.
#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct NormalizedMemory {
    pub title: String,
    pub what: String,
    pub why: Option<String>,
    pub impact: Option<String>,
    pub details: Option<String>,
    pub tags: Vec<String>,
    pub category: Option<Category>,
    pub project: String,
    pub related_files: Vec<String>,
    pub covers: Vec<String>,
}

impl From<&NormalizedMemory> for MemoryInput {
    fn from(value: &NormalizedMemory) -> Self {
        MemoryInput {
            title: value.title.clone(),
            what: value.what.clone(),
            why: value.why.clone(),
            impact: value.impact.clone(),
            details: value.details.clone(),
            tags: value.tags.clone(),
            category: value.category,
            project: value.project.clone(),
            related_files: value.related_files.clone(),
            covers: value.covers.clone(),
        }
    }
}

#[derive(Clone, Copy, Debug, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "snake_case")]
pub enum Severity {
    Error,
    Warning,
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct Violation {
    pub severity: Severity,
    pub code: String,
    pub field: String,
    pub message: String,
}

impl Violation {
    fn error(field: &str, code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Error,
            code: code.to_owned(),
            field: field.to_owned(),
            message: message.into(),
        }
    }

    fn warning(field: &str, code: &str, message: impl Into<String>) -> Self {
        Self {
            severity: Severity::Warning,
            code: code.to_owned(),
            field: field.to_owned(),
            message: message.into(),
        }
    }
}

impl fmt::Display for Violation {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}]: {}", self.field, self.code, self.message)
    }
}

#[derive(Clone, Debug, Deserialize, Serialize, PartialEq, Eq)]
pub struct MemoryCheck {
    pub memory: NormalizedMemory,
    pub errors: Vec<Violation>,
    pub warnings: Vec<Violation>,
}

impl MemoryCheck {
    pub fn accepted(&self) -> bool {
        self.errors.is_empty()
    }

    pub fn into_result(self) -> Result<NormalizedMemory, Vec<Violation>> {
        if self.errors.is_empty() {
            Ok(self.memory)
        } else {
            Err(self.errors)
        }
    }
}

/// Validate and normalise a memory record against the Ochag standard.
///
/// Errors are blocking: the server must refuse the save and explain what to
/// fix. Warnings are returned alongside an accepted record for the author.
pub fn validate_memory(input: MemoryInput) -> MemoryCheck {
    let mut errors = Vec::new();
    let mut warnings = Vec::new();

    let title = clean_title(&input.title);
    let title_len = chars(&title);
    if title.is_empty() {
        errors.push(Violation::error(
            "title",
            "title_required",
            "заголовок обязателен: предмет и главный вывод",
        ));
    } else if title_len > TITLE_HARD_MAX {
        errors.push(Violation::error(
            "title",
            "title_too_long",
            format!("заголовок длиннее {TITLE_HARD_MAX} знаков: оставьте предмет и вывод"),
        ));
    } else {
        if title_len < TITLE_MIN {
            warnings.push(Violation::warning(
                "title",
                "title_short",
                format!("заголовок короче {TITLE_MIN} знаков: назовите предмет точнее"),
            ));
        }
        if title_len > TITLE_MAX {
            warnings.push(Violation::warning(
                "title",
                "title_long",
                format!("заголовок длиннее {TITLE_MAX} знаков: сократите до сути"),
            ));
        }
    }

    let what = squash(&input.what);
    let what_len = chars(&what);
    if what.is_empty() {
        errors.push(Violation::error(
            "what",
            "what_required",
            "суть обязательна: 1–3 предложения о главном",
        ));
    } else if what_len < 15 {
        errors.push(Violation::error(
            "what",
            "what_too_short",
            "суть слишком короткая: одной записи нужен законченный факт",
        ));
    } else if what_len > WHAT_MAX {
        errors.push(Violation::error(
            "what",
            "what_too_long",
            format!("суть длиннее {WHAT_MAX} знаков: оставьте главное, остальное — в подробности"),
        ));
    }
    if starts_with_date(&what) {
        errors.push(Violation::error(
            "what",
            "date_in_what",
            "суть не должна начинаться с даты: дата записи хранится сама",
        ));
    }

    let why = normalize_optional(input.why, WHY_MAX, "why", &mut errors, &mut warnings);
    let impact = normalize_optional(
        input.impact,
        IMPACT_MAX,
        "impact",
        &mut errors,
        &mut warnings,
    );
    let details = normalize_details(input.details, &mut errors);
    let project = input.project.trim().to_owned();
    if project.is_empty() {
        errors.push(Violation::error(
            "project",
            "project_required",
            "проект обязателен",
        ));
    } else if chars(&project) > PROJECT_MAX || project.chars().any(char::is_control) {
        errors.push(Violation::error(
            "project",
            "project_invalid",
            format!("проект: до {PROJECT_MAX} знаков, без управляющих символов"),
        ));
    }

    if input.category.is_none() {
        errors.push(Violation::error(
            "category",
            "category_required",
            "категория обязательна: что это — решение, ошибка, факт, состояние?",
        ));
    }

    if let Some(category) = input.category {
        if category.requires_why() && why.is_none() {
            errors.push(Violation::error(
                "why",
                "why_required",
                format!(
                    "для категории {} поле «почему» обязательно",
                    category.as_str()
                ),
            ));
        }
        if category.requires_impact() && impact.is_none() {
            errors.push(Violation::error(
                "impact",
                "impact_required",
                format!(
                    "для категории {} поле «итог» обязательно",
                    category.as_str()
                ),
            ));
        }
    }

    let covers = clean_ids(input.covers);
    match input.category {
        Some(Category::Summary) if covers.is_empty() => errors.push(Violation::error(
            "covers",
            "covers_required",
            "итоговый пост архива должен перечислить id записей, которые он заменяет",
        )),
        Some(category) if !category.is_summary() && !covers.is_empty() => {
            errors.push(Violation::error(
                "covers",
                "covers_only_for_summary",
                "поле covers существует только у итогового поста (category = summary)",
            ))
        }
        _ => {}
    }

    let tags = normalize_tags(input.tags);
    if tags.len() > TAGS_MAX {
        warnings.push(Violation::warning(
            "tags",
            "too_many_tags",
            format!("тегов больше {TAGS_MAX}: оставьте ключевые"),
        ));
    }
    let related_files = clean_ids(input.related_files);

    let memory = NormalizedMemory {
        title,
        what,
        why,
        impact,
        details,
        tags,
        category: input.category,
        project,
        related_files,
        covers,
    };

    check_shape_language(&memory, &mut warnings);
    check_secrets(&memory, &mut errors);

    MemoryCheck {
        memory,
        errors,
        warnings,
    }
}

fn normalize_optional(
    value: Option<String>,
    max: usize,
    field: &str,
    errors: &mut Vec<Violation>,
    warnings: &mut Vec<Violation>,
) -> Option<String> {
    let value = squash(value.as_deref().unwrap_or(""));
    if value.is_empty() {
        return None;
    }
    let len = chars(&value);
    if len > max {
        errors.push(Violation::error(
            field,
            "field_too_long",
            format!("поле {field} длиннее {max} знаков"),
        ));
    }
    if starts_with_date(&value) {
        warnings.push(Violation::warning(
            field,
            "date_at_start",
            format!("поле {field} лучше начинать не с даты"),
        ));
    }
    Some(value)
}

fn normalize_details(value: Option<String>, errors: &mut Vec<Violation>) -> Option<String> {
    let raw = value
        .unwrap_or_default()
        .replace("\r\n", "\n")
        .replace('\r', "\n");
    let mut lines = Vec::new();
    let mut blank = 0usize;
    for line in raw.lines() {
        let line = line.trim_end();
        if line.trim().is_empty() {
            blank += 1;
            if blank <= 2 && !lines.is_empty() {
                lines.push(String::new());
            }
        } else {
            blank = 0;
            lines.push(line.to_owned());
        }
    }
    let text = lines.join("\n").trim().to_owned();
    if text.is_empty() {
        return None;
    }
    if chars(&text) > DETAILS_MAX {
        errors.push(Violation::error(
            "details",
            "details_too_long",
            format!(
                "подробности длиннее {DETAILS_MAX} знаков: перенесите справочный материал по ссылке"
            ),
        ));
    }
    Some(text)
}

/// The canonical title: no service prefixes, no trailing date or period.
pub fn clean_title(title: &str) -> String {
    let mut title = squash(title);
    for _ in 0..2 {
        title = strip_title_prefix(&title).to_owned();
    }
    title = strip_trailing_dates(title.trim_end_matches([' ', '.', ',', ';', ':', '—', '-']));
    let title = title.trim_matches([' ', '—', '-', ':'].as_ref());
    let mut chars = title.chars();
    match chars.next() {
        Some(first) => first.to_uppercase().chain(chars).collect(),
        None => String::new(),
    }
}

fn strip_title_prefix(value: &str) -> &str {
    let lower = value.to_lowercase();
    for prefix in [
        "codex rollout:",
        "codex raw:",
        "codex:",
        "владелец:",
        "пользователь:",
        "owner:",
        "user:",
    ] {
        if lower.starts_with(prefix) {
            let byte = value
                .char_indices()
                .nth(prefix.chars().count())
                .map(|(index, _)| index)
                .unwrap_or(value.len());
            return value[byte..].trim_start();
        }
    }
    if let Some(rest) = value.strip_prefix('[') {
        if let Some(close) = rest.find(']') {
            if close <= 60 {
                return rest[close + 1..].trim_start();
            }
        }
    }
    value
}

fn strip_trailing_dates(mut value: &str) -> String {
    loop {
        let trimmed = value.trim_end();
        let candidate = if let Some(inner) = trimmed.strip_suffix(')') {
            inner.rfind('(').map(|at| &inner[at + 1..])
        } else if let Some(inner) = trimmed.strip_suffix(']') {
            inner.rfind('[').map(|at| &inner[at + 1..])
        } else {
            trimmed
                .rsplit_once(char::is_whitespace)
                .map(|(_, last)| last)
        };
        let Some(candidate) = candidate else {
            return trimmed.to_owned();
        };
        if is_date(candidate.trim()) {
            let without_sep = trimmed[..trimmed.rfind(candidate).unwrap_or(0)].trim_end();
            value = without_sep.trim_end_matches(['(', '[', ' ', '—', '-', ',', ':']);
            if value.is_empty() {
                return trimmed.to_owned();
            }
        } else {
            return trimmed.to_owned();
        }
    }
}

fn is_date(value: &str) -> bool {
    let b = value.as_bytes();
    match b.len() {
        10 if b[4] == b'-' && b[7] == b'-' => {
            digits(&b[0..4]) && digits(&b[5..7]) && digits(&b[8..10])
        }
        10 if b[2] == b'.' && b[5] == b'.' => {
            digits(&b[0..2]) && digits(&b[3..5]) && digits(&b[6..10])
        }
        8 if b[2] == b'.' && b[5] == b'.' => {
            digits(&b[0..2]) && digits(&b[3..5]) && digits(&b[6..8])
        }
        _ => false,
    }
}

fn starts_with_date(value: &str) -> bool {
    let first = value.split_whitespace().next().unwrap_or("");
    if is_date(first) {
        return true;
    }
    // A date followed immediately by a comma or a colon is still a date.
    for sep in [',', ';', ':'] {
        if let Some(head) = first.strip_suffix(sep) {
            if is_date(head) {
                return true;
            }
        }
    }
    first.get(..10).is_some_and(is_date)
}

fn digits(bytes: &[u8]) -> bool {
    !bytes.is_empty() && bytes.iter().all(u8::is_ascii_digit)
}

fn chars(value: &str) -> usize {
    value.chars().count()
}

pub fn squash(value: &str) -> String {
    value.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn normalize_tags(tags: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for tag in tags {
        let tag = tag.trim().trim_start_matches('#').to_lowercase();
        let tag: String = tag
            .chars()
            .map(|c| if c.is_whitespace() { '-' } else { c })
            .collect();
        let tag = tag.trim_matches('-').to_owned();
        if !tag.is_empty() && tag.chars().count() <= 40 && seen.insert(tag.clone()) {
            out.push(tag);
        }
    }
    out
}

fn clean_ids(values: Vec<String>) -> Vec<String> {
    let mut seen = std::collections::HashSet::new();
    let mut out = Vec::new();
    for value in values {
        let value = value.trim().to_owned();
        if !value.is_empty() && seen.insert(value.clone()) {
            out.push(value);
        }
    }
    out
}

fn check_shape_language(memory: &NormalizedMemory, warnings: &mut Vec<Violation>) {
    let probe = format!(
        "{} {}",
        memory.title,
        memory.what,
        // why and details may legitimately quote code or paths, so only the
        // title and gist are checked for the document language.
    );
    let mut letters = 0usize;
    let mut latin = 0usize;
    let mut in_code = false;
    for c in probe.chars() {
        if c == '`' {
            in_code = !in_code;
            continue;
        }
        if in_code {
            continue;
        }
        if c.is_ascii_alphabetic() {
            letters += 1;
            latin += 1;
        } else if matches!(c, 'А'..='я' | 'Ё' | 'ё') {
            letters += 1;
        }
    }
    if letters > 20 && latin * 10 > letters * 6 {
        warnings.push(Violation::warning(
            "title",
            "not_russian",
            "запись не по-русски: память ведётся по-русски, команды и пути — как есть",
        ));
    }
    if let Some(details) = &memory.details {
        let code_lines = details
            .lines()
            .filter(|l| l.trim_start().starts_with("```"))
            .count();
        if code_lines > 2 {
            warnings.push(Violation::warning(
                "details",
                "raw_dump",
                "в подробностях большой блок кода: оставьте вывод и ссылку, а не сырой дамп",
            ));
        }
    }
}

fn check_secrets(memory: &NormalizedMemory, errors: &mut Vec<Violation>) {
    let fields: [(&str, Option<&str>); 5] = [
        ("title", Some(&memory.title)),
        ("what", Some(&memory.what)),
        ("why", memory.why.as_deref()),
        ("impact", memory.impact.as_deref()),
        ("details", memory.details.as_deref()),
    ];
    for (field, value) in fields {
        if let Some(value) = value {
            if contains_secret(value) {
                errors.push(Violation::error(
                    field,
                    "secret_detected",
                    "похоже на секрет: токены, ключи и пароли в память не записываются",
                ));
            }
        }
    }
}

/// A conservative scan for credential shapes. Message never echoes the value.
pub fn contains_secret(text: &str) -> bool {
    if text.contains("PRIVATE KEY-----") && text.contains("-----BEGIN ") {
        return true;
    }
    for (prefix, min_tail) in [
        ("ghp_", 20),
        ("gho_", 20),
        ("ghu_", 20),
        ("ghs_", 20),
        ("github_pat_", 20),
        ("glpat-", 20),
        ("sk-", 20),
        ("sota_", 30),
        ("ochag_", 30),
    ] {
        let mut start = 0;
        while let Some(at) = text[start..].find(prefix) {
            let tail = &text[start + at + prefix.len()..];
            let run = tail
                .chars()
                .take_while(|c| c.is_ascii_alphanumeric() || matches!(c, '_' | '-'))
                .count();
            if run >= min_tail {
                return true;
            }
            start += at + prefix.len();
            if start >= text.len() {
                break;
            }
        }
    }
    let lower = text.to_lowercase();
    for keyword in [
        "password",
        "passwd",
        "пароль",
        "secret",
        "api_key",
        "apikey",
        "api-key",
        "token",
    ] {
        let mut start = 0;
        while let Some(at) = lower[start..].find(keyword) {
            let rest = &text[start + at + keyword.len()..];
            let rest = rest.trim_start();
            let Some(after_sep) = rest.strip_prefix(['=', ':']) else {
                start += at + keyword.len();
                continue;
            };
            let value = after_sep.trim_start().trim_start_matches(['"', '\'']);
            let candidate: String = value
                .chars()
                .take_while(|c| !c.is_whitespace() && !matches!(c, '"' | '\'' | '`' | ',' | ';'))
                .collect();
            if candidate.chars().count() >= 12
                && candidate.chars().any(|c| c.is_ascii_digit())
                && !candidate.starts_with('<')
            {
                return true;
            }
            start += at + keyword.len();
            if start >= lower.len() {
                break;
            }
        }
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn good_decision() -> MemoryInput {
        MemoryInput {
            title: "Очаг: память хранится в SQLite в режиме WAL".into(),
            what: "Основная база памяти живёт одним файлом SQLite в WAL и переживает перезапуск контейнера.".into(),
            why: Some("Один файл проще резервировать и переносить между машинами.".into()),
            impact: Some("Схема создаётся миграцией; проверено открытием существующей копии базы.".into()),
            details: None,
            tags: vec!["SQLite".into(), " ##Память ".into(), "sqlite".into()],
            category: Some(Category::Decision),
            project: "Sota".into(),
            related_files: vec!["crates/ochag-store".into(), "crates/ochag-store".into()],
            covers: vec![],
        }
    }

    #[test]
    fn accepts_a_good_record_and_normalises_it() {
        let check = validate_memory(good_decision());
        assert!(check.accepted(), "{:?}", check.errors);
        assert!(check.warnings.is_empty(), "{:?}", check.warnings);
        assert_eq!(check.memory.tags, vec!["sqlite", "память"]);
        assert_eq!(check.memory.related_files, vec!["crates/ochag-store"]);
    }

    #[test]
    fn strips_service_prefix_and_trailing_date_from_title() {
        assert_eq!(
            clean_title("Codex: Сборка клиента под Windows (2026-12-26)."),
            "Сборка клиента под Windows"
        );
        assert_eq!(
            clean_title("[УТОЧНЕНО] Роутер Keenetic: ядро Mihomo"),
            "Роутер Keenetic: ядро Mihomo"
        );
        assert_eq!(
            clean_title("Codex rollout: Сборка клиента под Windows (2026-12-26)."),
            "Сборка клиента под Windows"
        );
    }

    #[test]
    fn requires_why_for_decisions_and_bugs() {
        let mut input = good_decision();
        input.why = None;
        let check = validate_memory(input);
        assert!(!check.accepted());
        assert!(check.errors.iter().any(|e| e.code == "why_required"));

        let mut input = good_decision();
        input.why = Some("   ".into());
        input.category = Some(Category::KnownFix);
        input.impact = None;
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "why_required"));
        assert!(check.errors.iter().any(|e| e.code == "impact_required"));
    }

    #[test]
    fn requires_impact_for_project_state() {
        let mut input = good_decision();
        input.category = Some(Category::ProjectState);
        input.impact = None;
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "impact_required"));
    }

    #[test]
    fn rejects_dates_in_what_and_secrets() {
        let mut input = good_decision();
        input.what = "2026-12-26 перенесли базу на новый том и проверили восстановление.".into();
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "date_in_what"));

        let mut input = good_decision();
        input.details = Some("токен ghp_abcdefghijklmnopqrstuvwxyz0123456789".into());
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "secret_detected"));

        let mut input = good_decision();
        input.why = Some("В конфиге лежал password=SuperSecret123.".into());
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "secret_detected"));
    }

    #[test]
    fn rejects_short_and_endless_texts() {
        let mut input = good_decision();
        input.what = "готово".into();
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "what_too_short"));

        let mut input = good_decision();
        input.what = "слово ".repeat(120).trim().to_owned();
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "what_too_long"));

        let mut input = good_decision();
        input.title = "Слишком ".repeat(20).trim().to_owned();
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "title_too_long"));
    }

    #[test]
    fn summary_requires_covers_and_other_categories_forbid_it() {
        let mut input = good_decision();
        input.category = Some(Category::Summary);
        input.covers.clear();
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "covers_required"));

        let mut input = good_decision();
        input.covers = vec!["abc123".into(), "def456".into(), "abc123".into()];
        let check = validate_memory(input);
        assert!(
            check
                .errors
                .iter()
                .any(|e| e.code == "covers_only_for_summary")
        );

        let mut input = good_decision();
        input.category = Some(Category::Summary);
        input.covers = vec!["abc123".into(), "def456".into(), "abc123".into()];
        let check = validate_memory(input);
        assert!(check.accepted(), "{:?}", check.errors);
        assert_eq!(check.memory.covers, vec!["abc123", "def456"]);
    }

    #[test]
    fn warns_about_language_and_short_title() {
        let mut input = good_decision();
        input.title = "Short title".into();
        input.what =
            "This record is written in English instead of Russian, which the standard asks for."
                .into();
        input.why = Some("Reason".into());
        let check = validate_memory(input);
        assert!(check.accepted(), "{:?}", check.errors);
        assert!(check.warnings.iter().any(|w| w.code == "not_russian"));
        assert!(check.warnings.iter().any(|w| w.code == "title_short"));
    }

    #[test]
    fn rejects_missing_category_and_project() {
        let mut input = good_decision();
        input.category = None;
        input.project.clear();
        let check = validate_memory(input);
        assert!(check.errors.iter().any(|e| e.code == "category_required"));
        assert!(check.errors.iter().any(|e| e.code == "project_required"));
    }

    #[test]
    fn strips_cyrillic_title_prefixes_without_slicing_utf8_bytes() {
        assert_eq!(
            clean_title("Владелец: чистый заголовок записи памяти"),
            "Чистый заголовок записи памяти"
        );
        assert_eq!(
            clean_title("Пользователь: ещё один заголовок для проверки"),
            "Ещё один заголовок для проверки"
        );
    }

    #[test]
    fn cyrillic_start_around_ten_bytes_does_not_panic() {
        let mut input = good_decision();
        input.what =
            "Веб-центр сворачивает активные записи проекта в один итоговый пост архива.".into();
        let check = validate_memory(input);
        assert!(check.accepted(), "{:?}", check.errors);
        assert!(!check.warnings.iter().any(|w| w.code == "date_at_start"));
    }

    #[test]
    fn does_not_mistake_regular_code_identifiers_for_secrets() {
        assert!(!contains_secret(
            "Вызовы sota_status, memory_save и file_path=что-то безопасны."
        ));
        assert!(!contains_secret("token = <токен>"));
        assert!(contains_secret(
            "Authorization: Bearer sota_0123456789abcdef0123456789abcdef"
        ));
        assert!(contains_secret(
            "Authorization: Bearer ochag_0123456789abcdef0123456789abcdef0123456789"
        ));
    }
}
