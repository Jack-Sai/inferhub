//! 启动预设仓储。

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension, Row};
use serde_json::Value;

use super::{map_constraint, now_rfc3339, Db};
use crate::domain::{Profile, ProfileDraft};
use crate::error::{AppError, Result};

const COLUMNS: &str = "id, name, engine_id, model_id, params_json, created_at";

fn row_to_profile(row: &Row<'_>) -> rusqlite::Result<Profile> {
    let raw: String = row.get(4)?;
    let params: BTreeMap<String, Value> = serde_json::from_str(&raw).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(4, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Profile {
        id: row.get(0)?,
        name: row.get(1)?,
        engine_id: row.get(2)?,
        model_id: row.get(3)?,
        params,
        created_at: row.get(5)?,
    })
}

pub fn list(db: &Db) -> Result<Vec<Profile>> {
    let guard = db.lock();
    let mut stmt = guard.prepare(&format!("SELECT {COLUMNS} FROM profiles ORDER BY id ASC"))?;
    let rows = stmt.query_map([], row_to_profile)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get(db: &Db, id: i64) -> Result<Profile> {
    let guard = db.lock();
    guard
        .query_row(&format!("SELECT {COLUMNS} FROM profiles WHERE id=?1"), [id], row_to_profile)
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("预设 #{id}")))
}

pub fn upsert(db: &Db, id: Option<i64>, draft: &ProfileDraft) -> Result<Profile> {
    if draft.name.trim().is_empty() {
        return Err(AppError::invalid("预设名称不能为空"));
    }
    let params_json = serde_json::to_string(&draft.params)?;

    let new_id = {
        let guard = db.lock();
        // 提前检查关联对象，避免把外键错误直接抛给用户
        let engine_exists: i64 =
            guard.query_row("SELECT count(*) FROM engines WHERE id=?1", [draft.engine_id], |r| r.get(0))?;
        if engine_exists == 0 {
            return Err(AppError::NotFound(format!("引擎 #{}", draft.engine_id)));
        }
        if let Some(mid) = draft.model_id {
            let model_exists: i64 =
                guard.query_row("SELECT count(*) FROM models WHERE id=?1", [mid], |r| r.get(0))?;
            if model_exists == 0 {
                return Err(AppError::NotFound(format!("模型 #{mid}")));
            }
        }

        match id {
            Some(existing) => {
                let affected = guard
                    .execute(
                        "UPDATE profiles SET name=?1, engine_id=?2, model_id=?3, params_json=?4 WHERE id=?5",
                        params![draft.name.trim(), draft.engine_id, draft.model_id, params_json, existing],
                    )
                    .map_err(|e| map_constraint(e, "预设名称"))?;
                if affected == 0 {
                    return Err(AppError::NotFound(format!("预设 #{existing}")));
                }
                existing
            }
            None => {
                guard
                    .execute(
                        "INSERT INTO profiles (name, engine_id, model_id, params_json, created_at) VALUES (?1,?2,?3,?4,?5)",
                        params![draft.name.trim(), draft.engine_id, draft.model_id, params_json, now_rfc3339()],
                    )
                    .map_err(|e| map_constraint(e, "预设名称"))?;
                guard.last_insert_rowid()
            }
        }
    };

    get(db, new_id)
}

pub fn delete(db: &Db, id: i64) -> Result<()> {
    let guard = db.lock();
    let affected = guard.execute("DELETE FROM profiles WHERE id=?1", [id])?;
    if affected == 0 {
        return Err(AppError::NotFound(format!("预设 #{id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db::{engines, models};

    fn seed(db: &Db) -> i64 {
        engines::upsert(
            db,
            None,
            &crate::domain::EngineDraft {
                name: "llama".into(),
                executable: "llama-server".into(),
                working_dir: ".".into(),
                interpreter: None,
                env: BTreeMap::new(),
                params: vec![],
            },
        )
        .unwrap()
        .id
    }

    fn draft(engine_id: i64, name: &str) -> ProfileDraft {
        ProfileDraft {
            name: name.into(),
            engine_id,
            model_id: None,
            params: BTreeMap::from([
                ("--ctx-size".to_string(), Value::from(8192)),
                ("--port".to_string(), Value::from(9090)),
            ]),
        }
    }

    #[test]
    fn 预设参数以_json_往返不丢类型() {
        let db = Db::open_in_memory().unwrap();
        let eid = seed(&db);
        let created = upsert(&db, None, &draft(eid, "默认")).unwrap();
        let back = get(&db, created.id).unwrap();
        assert_eq!(back.params.get("--ctx-size"), Some(&Value::from(8192)));
        assert_eq!(back.params.get("--port"), Some(&Value::from(9090)));
    }

    #[test]
    fn 关联不存在的引擎应报未找到而不是外键错误() {
        let db = Db::open_in_memory().unwrap();
        let err = upsert(&db, None, &draft(777, "x")).unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)), "实际：{err}");
    }

    #[test]
    fn 关联不存在的模型应报未找到() {
        let db = Db::open_in_memory().unwrap();
        let eid = seed(&db);
        let mut d = draft(eid, "x");
        d.model_id = Some(4242);
        let err = upsert(&db, None, &d).unwrap_err();
        assert!(err.to_string().contains("模型"), "实际：{err}");
    }

    #[test]
    fn 删除被预设引用的模型会把引用置空而不是删预设() {
        let db = Db::open_in_memory().unwrap();
        let eid = seed(&db);
        let file = std::env::temp_dir().join(format!("inferhub-p-{}.gguf", std::process::id()));
        std::fs::write(&file, b"x").unwrap();
        let model = models::import(
            &db,
            &crate::domain::ModelDraft {
                name: "m".into(),
                path: file.to_string_lossy().to_string(),
                engine_kind: None,
            },
        )
        .unwrap();
        let mut d = draft(eid, "x");
        d.model_id = Some(model.id);
        let profile = upsert(&db, None, &d).unwrap();
        models::delete(&db, model.id).unwrap();
        assert_eq!(get(&db, profile.id).unwrap().model_id, None, "模型删除后预设应保留且引用置空");
        let _ = std::fs::remove_file(&file);
    }
}
