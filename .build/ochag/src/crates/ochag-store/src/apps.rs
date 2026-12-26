//! Application catalogue: presentation metadata published by a machine.
//!
//! Only cards with a name, description, project, availability and an optional
//! PNG icon up to 256×256 are accepted. Launch commands (`argv`, `cwd`,
//! `desktop_id`, `command`) are strictly rejected: the server never executes an
//! application and does not store executable bindings.

use crate::store::now_unix;
use crate::{Store, StoreError};
use base64::Engine;
use rusqlite::params;
use serde_json::{Map, Value, json};
use std::collections::HashSet;

pub const MAX_APPS: usize = 500;
pub const MAX_ICON: usize = 128 * 1024;
const MAX_BODY: usize = 2 * 1024 * 1024;
const FIELDS: [&str; 7] = [
    "id",
    "name",
    "description",
    "project",
    "available",
    "unavailable_reason",
    "icon_png",
];
const REQUIRED: [&str; 6] = [
    "id",
    "name",
    "description",
    "project",
    "available",
    "unavailable_reason",
];

fn valid_id(value: &str) -> bool {
    let mut chars = value.chars();
    match chars.next() {
        Some(first) if first.is_ascii_alphanumeric() => {}
        _ => return false,
    }
    value.chars().count() <= 100
        && chars.all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
}

fn clean_text(
    value: &Value,
    label: &str,
    limit: usize,
    required: bool,
) -> Result<String, StoreError> {
    let Some(text) = value.as_str() else {
        return Err(StoreError::Invalid(format!("{label}: ожидается текст")));
    };
    let text = text.trim();
    if required && text.is_empty() {
        return Err(StoreError::Invalid(format!("{label}: поле обязательно")));
    }
    if text.chars().count() > limit {
        return Err(StoreError::Invalid(format!(
            "{label}: не больше {limit} знаков"
        )));
    }
    if text.chars().any(|c| (c as u32) < 32) {
        return Err(StoreError::Invalid(format!(
            "{label}: управляющие символы запрещены"
        )));
    }
    Ok(text.to_owned())
}

/// Validate a base64 PNG icon and return its raw bytes.
pub fn validate_icon(value: &Value) -> Result<Vec<u8>, StoreError> {
    let Some(encoded) = value.as_str() else {
        return Err(StoreError::Invalid(
            "icon_png: ожидался base64 PNG размером не более 128 КиБ".into(),
        ));
    };
    if encoded.len() > MAX_ICON * 4 / 3 + 8 {
        return Err(StoreError::Invalid(
            "icon_png: ожидался base64 PNG размером не более 128 КиБ".into(),
        ));
    }
    let raw = base64::engine::general_purpose::STANDARD
        .decode(encoded.as_bytes())
        .map_err(|_| StoreError::Invalid("icon_png: неверный base64".into()))?;
    if raw.len() > MAX_ICON || raw.len() < 8 || raw[..8] != *b"\x89PNG\r\n\x1a\n" {
        return Err(StoreError::Invalid(
            "icon_png: ожидался PNG размером не более 128 КиБ".into(),
        ));
    }
    let mut offset = 8usize;
    let mut width: Option<u32> = None;
    let mut has_idat = false;
    let mut has_iend = false;
    let mut idat_ended = false;
    while offset < raw.len() {
        if raw.len() - offset < 12 {
            return Err(StoreError::Invalid("icon_png: неполный блок PNG".into()));
        }
        let size = u32::from_be_bytes(raw[offset..offset + 4].try_into().unwrap()) as usize;
        let kind = &raw[offset + 4..offset + 8];
        let data_start = offset + 8;
        let crc_start = data_start + size;
        let end = crc_start + 4;
        if end > raw.len() {
            return Err(StoreError::Invalid(
                "icon_png: размер блока выходит за границу PNG".into(),
            ));
        }
        let data = &raw[data_start..crc_start];
        let expected_crc = u32::from_be_bytes(raw[crc_start..end].try_into().unwrap());
        let mut hasher = crc32fast::Hasher::new();
        hasher.update(kind);
        hasher.update(data);
        if hasher.finalize() != expected_crc {
            return Err(StoreError::Invalid(
                "icon_png: неверная контрольная сумма блока".into(),
            ));
        }
        if !kind
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_lowercase())
        {
            return Err(StoreError::Invalid("icon_png: неверный тип блока".into()));
        }
        if width.is_none() {
            if kind != b"IHDR" || size != 13 {
                return Err(StoreError::Invalid(
                    "icon_png: первым должен быть блок IHDR размером 13 байт".into(),
                ));
            }
            let w = u32::from_be_bytes(data[0..4].try_into().unwrap());
            let h = u32::from_be_bytes(data[4..8].try_into().unwrap());
            if !(1..=256).contains(&w) || !(1..=256).contains(&h) {
                return Err(StoreError::Invalid(
                    "icon_png: размеры должны быть от 1 до 256 пикселей".into(),
                ));
            }
            width = Some(w);
        } else if kind == b"IHDR" {
            return Err(StoreError::Invalid("icon_png: повторный блок IHDR".into()));
        }
        if kind == b"IDAT" {
            if idat_ended {
                return Err(StoreError::Invalid(
                    "icon_png: блоки IDAT должны идти подряд".into(),
                ));
            }
            has_idat = true;
        } else if has_idat && kind != b"IEND" {
            idat_ended = true;
        }
        if kind == b"IEND" {
            if size != 0 || !has_idat {
                return Err(StoreError::Invalid(
                    "icon_png: после IDAT нужен пустой блок IEND".into(),
                ));
            }
            has_iend = true;
            offset = end;
            if offset != raw.len() {
                return Err(StoreError::Invalid(
                    "icon_png: после блока IEND не должно быть данных".into(),
                ));
            }
            break;
        }
        offset = end;
    }
    if !has_iend {
        return Err(StoreError::Invalid(
            "icon_png: отсутствует завершающий блок IEND".into(),
        ));
    }
    Ok(raw)
}

impl Store {
    pub fn apps_list(
        &self,
        machine: Option<&str>,
        project: Option<&str>,
    ) -> Result<Value, StoreError> {
        let conn = self.lock()?;
        let mut where_parts = Vec::new();
        let mut filter_params: Vec<String> = Vec::new();
        if let Some(machine) = machine.filter(|v| !v.trim().is_empty()) {
            where_parts.push("machine = ?");
            filter_params.push(machine.trim().to_owned());
        }
        if let Some(project) = project.filter(|v| !v.trim().is_empty()) {
            where_parts.push("project = ?");
            filter_params.push(project.trim().to_owned());
        }
        let clause = if where_parts.is_empty() {
            String::new()
        } else {
            format!(" WHERE {}", where_parts.join(" AND "))
        };
        let sql = format!(
            "SELECT machine, id, name, description, project, available, unavailable_reason,
                    icon_png IS NOT NULL AS has_icon, updated_at
             FROM apps{clause} ORDER BY lower(name), machine, id"
        );
        let mut stmt = conn.prepare(&sql)?;
        let rows = stmt
            .query_map(rusqlite::params_from_iter(filter_params.iter()), |r| {
                let machine: String = r.get(0)?;
                let id: String = r.get(1)?;
                let has_icon: bool = r.get(7)?;
                let icon_url = if has_icon {
                    format!("/api/apps/{machine}/{id}/icon")
                } else {
                    String::new()
                };
                Ok(json!({
                    "machine": machine,
                    "id": id,
                    "name": r.get::<_, String>(2)?,
                    "description": r.get::<_, String>(3)?,
                    "project": r.get::<_, String>(4)?,
                    "available": r.get::<_, i64>(5)? != 0,
                    "unavailable_reason": r.get::<_, String>(6)?,
                    "icon_url": icon_url,
                    "updated_at": r.get::<_, f64>(8)?,
                }))
            })?
            .collect::<Result<Vec<_>, _>>()?;
        let machines: Vec<String> = conn
            .prepare("SELECT DISTINCT machine FROM apps ORDER BY machine")?
            .query_map([], |r| r.get::<_, String>(0))?
            .collect::<Result<Vec<_>, _>>()?;
        Ok(json!({"apps": rows, "machines": machines}))
    }

    pub fn apps_icon(&self, machine: &str, app_id: &str) -> Result<Option<Vec<u8>>, StoreError> {
        let conn = self.lock()?;
        let icon: Option<Option<Vec<u8>>> = conn
            .query_row(
                "SELECT icon_png FROM apps WHERE machine = ? AND id = ?",
                params![machine, app_id],
                |r| r.get(0),
            )
            .ok();
        Ok(icon.flatten())
    }

    /// Replace the full catalogue snapshot of one machine.
    pub fn apps_publish(&self, machine: &str, payload: &Value) -> Result<Value, StoreError> {
        let body = payload
            .as_object()
            .ok_or_else(|| StoreError::Invalid("ожидается JSON-объект с полем apps".into()))?;
        if body.len() != 1 || !body.contains_key("apps") {
            return Err(StoreError::Invalid(
                "ожидается объект только с полем apps-массивом".into(),
            ));
        }
        let items = body
            .get("apps")
            .and_then(Value::as_array)
            .ok_or_else(|| StoreError::Invalid("apps: ожидается массив".into()))?;
        if items.len() > MAX_APPS {
            return Err(StoreError::Invalid(format!(
                "не больше {MAX_APPS} приложений за публикацию"
            )));
        }
        struct Card {
            id: String,
            name: String,
            description: String,
            project: String,
            available: bool,
            reason: String,
            icon: Option<Vec<u8>>,
        }
        let mut cards = Vec::with_capacity(items.len());
        let mut ids = HashSet::new();
        for item in items {
            let object: &Map<String, Value> = item
                .as_object()
                .ok_or_else(|| StoreError::Invalid("карточка должна быть JSON-объектом".into()))?;
            for key in object.keys() {
                if !FIELDS.contains(&key.as_str()) {
                    return Err(StoreError::Invalid(format!(
                        "карточка содержит недопустимое или неизвестное поле: {key}"
                    )));
                }
            }
            for key in REQUIRED {
                if !object.contains_key(key) {
                    return Err(StoreError::Invalid(format!(
                        "карточка должна содержать поле {key}"
                    )));
                }
            }
            let id = object.get("id").and_then(Value::as_str).unwrap_or("");
            if !valid_id(id) {
                return Err(StoreError::Invalid(
                    "id: нужны 1–100 латинских букв, цифр, точек, дефисов или подчёркиваний".into(),
                ));
            }
            if !ids.insert(id.to_owned()) {
                return Err(StoreError::Invalid(format!(
                    "повторяется id приложения: {id}"
                )));
            }
            let name = clean_text(object.get("name").unwrap(), "name", 120, true)?;
            let description = clean_text(
                object.get("description").unwrap(),
                "description",
                1000,
                false,
            )?;
            let project = clean_text(object.get("project").unwrap(), "project", 120, false)?;
            if project.contains('/') || project.contains('\\') {
                return Err(StoreError::Invalid(
                    "project: нужно имя проекта, не путь".into(),
                ));
            }
            let available = object
                .get("available")
                .and_then(Value::as_bool)
                .ok_or_else(|| StoreError::Invalid("available: ожидается true или false".into()))?;
            let reason = clean_text(
                object.get("unavailable_reason").unwrap(),
                "unavailable_reason",
                300,
                false,
            )?;
            let icon = match object.get("icon_png") {
                Some(value) => Some(validate_icon(value)?),
                None => None,
            };
            cards.push(Card {
                id: id.to_owned(),
                name,
                description,
                project,
                available,
                reason,
                icon,
            });
        }
        let _ = MAX_BODY;
        let stamp = now_unix();
        let mut conn = self.lock()?;
        let tx = conn.transaction()?;
        let mut retained = std::collections::HashMap::new();
        for card in &cards {
            if card.icon.is_none() {
                let row: Option<Option<Vec<u8>>> = tx
                    .query_row(
                        "SELECT icon_png FROM apps WHERE machine = ? AND id = ?",
                        params![machine, card.id],
                        |r| r.get(0),
                    )
                    .ok();
                retained.insert(card.id.clone(), row.flatten());
            }
        }
        tx.execute("DELETE FROM apps WHERE machine = ?", params![machine])?;
        for card in &cards {
            let icon = card
                .icon
                .as_ref()
                .or_else(|| retained.get(&card.id).and_then(Option::as_ref));
            tx.execute(
                "INSERT INTO apps(machine, id, name, description, project, available,
                 unavailable_reason, icon_png, updated_at) VALUES(?,?,?,?,?,?,?,?,?)",
                params![
                    machine,
                    card.id,
                    card.name,
                    card.description,
                    card.project,
                    i64::from(card.available),
                    card.reason,
                    icon,
                    stamp
                ],
            )?;
        }
        let count = cards.len();
        tx.execute(
            "INSERT INTO events(at, kind, project, machine, actor, ref, title) VALUES(?,?,?,?,?,?,?)",
            params![
                stamp,
                "apps.published",
                Option::<String>::None,
                machine,
                machine,
                machine,
                format!("карточек: {count}")
            ],
        )?;
        tx.commit()?;
        Ok(json!({"count": count, "machine": machine}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png_1x1() -> String {
        // A minimal valid 1×1 RGBA PNG.
        let raw = [
            0x89, 0x50, 0x4e, 0x47, 0x0d, 0x0a, 0x1a, 0x0a, 0x00, 0x00, 0x00, 0x0d, 0x49, 0x48,
            0x44, 0x52, 0x00, 0x00, 0x00, 0x01, 0x00, 0x00, 0x00, 0x01, 0x08, 0x06, 0x00, 0x00,
            0x00, 0x1f, 0x15, 0xc4, 0x89, 0x00, 0x00, 0x00, 0x0a, 0x49, 0x44, 0x41, 0x54, 0x78,
            0x9c, 0x63, 0x00, 0x01, 0x00, 0x00, 0x05, 0x00, 0x01, 0x0d, 0x0a, 0x2d, 0xb4, 0x00,
            0x00, 0x00, 0x00, 0x49, 0x45, 0x4e, 0x44, 0xae, 0x42, 0x60, 0x82,
        ];
        base64::engine::general_purpose::STANDARD.encode(raw)
    }

    #[test]
    fn validates_png_and_rejects_broken_icons() {
        let good = json!(png_1x1());
        let bytes = validate_icon(&good).unwrap();
        assert!(bytes.starts_with(b"\x89PNG"));
        assert!(validate_icon(&json!("не base64")).is_err());
        let mut broken = bytes.clone();
        broken[20] ^= 0xff;
        let encoded = base64::engine::general_purpose::STANDARD.encode(broken);
        assert!(validate_icon(&json!(encoded)).is_err());
    }

    #[test]
    fn publish_list_retains_icons_and_rejects_launch_fields() {
        let store = Store::open_in_memory().unwrap();
        let card = json!({
            "id": "com.example.app",
            "name": "Пример",
            "description": "Карточка приложения",
            "project": "Sota",
            "available": true,
            "unavailable_reason": "",
            "icon_png": png_1x1(),
        });
        let result = store
            .apps_publish("icebook", &json!({"apps": [card.clone()]}))
            .unwrap();
        assert_eq!(result["count"], 1);
        let listed = store.apps_list(Some("icebook"), None).unwrap();
        assert_eq!(listed["apps"][0]["name"], "Пример");
        assert_eq!(
            listed["apps"][0]["icon_url"],
            "/api/apps/icebook/com.example.app/icon"
        );
        assert!(
            store
                .apps_icon("icebook", "com.example.app")
                .unwrap()
                .is_some()
        );

        let mut without_icon = card.clone();
        without_icon.as_object_mut().unwrap().remove("icon_png");
        store
            .apps_publish("icebook", &json!({"apps": [without_icon]}))
            .unwrap();
        assert!(
            store
                .apps_icon("icebook", "com.example.app")
                .unwrap()
                .is_some()
        );

        let mut bad = card.clone();
        bad["argv"] = json!(["sh", "-c", "echo pwned"]);
        assert!(
            store
                .apps_publish("icebook", &json!({"apps": [bad]}))
                .is_err()
        );
        let bad = json!({
            "id": "bad id",
            "name": "Плохой id",
            "description": "",
            "project": "Sota",
            "available": true,
            "unavailable_reason": "",
        });
        assert!(
            store
                .apps_publish("icebook", &json!({"apps": [bad]}))
                .is_err()
        );
    }
}
