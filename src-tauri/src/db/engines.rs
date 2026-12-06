//! 引擎仓储。

use std::collections::BTreeMap;

use rusqlite::{params, OptionalExtension, Row};

use super::{map_constraint, now_rfc3339, Db};
use crate::domain::params::{is_basalt, parse_schema, ParamDef};
use crate::domain::{Engine, EngineDraft};
use crate::error::{AppError, Result};

const COLUMNS: &str = "id, name, executable, working_dir, interpreter, env_json, param_schema_json, created_at";

fn row_to_engine(row: &Row<'_>) -> rusqlite::Result<Engine> {
    let env_json: String = row.get(5)?;
    let schema_json: String = row.get(6)?;
    let env: BTreeMap<String, String> = serde_json::from_str(&env_json).unwrap_or_default();
    // Schema 解析失败属于数据损坏，必须暴露而不是静默当成空参数
    let params: Vec<ParamDef> = serde_json::from_str(&schema_json).map_err(|e| {
        rusqlite::Error::FromSqlConversionFailure(6, rusqlite::types::Type::Text, Box::new(e))
    })?;
    Ok(Engine {
        id: row.get(0)?,
        name: row.get(1)?,
        executable: row.get(2)?,
        working_dir: row.get(3)?,
        interpreter: row.get(4)?,
        env,
        params,
        created_at: row.get(7)?,
    })
}

fn validate(draft: &EngineDraft) -> Result<()> {
    if draft.name.trim().is_empty() {
        return Err(AppError::invalid("引擎名称不能为空"));
    }
    if draft.executable.trim().is_empty() {
        return Err(AppError::invalid("可执行文件路径不能为空"));
    }
    // 走一遍与运行时相同的校验，避免存进去一份启动时才炸的 Schema
    let raw = serde_json::to_string(&draft.params)?;
    parse_schema(&raw).map_err(AppError::Invalid)?;

    if draft.working_dir.trim().is_empty() {
        // Basalt 依赖工作目录定位 Python 环境与运行时资源，单独给出明确的拒绝理由
        return if is_basalt(&draft.params) {
            Err(AppError::invalid("Basalt 引擎必须填写工作目录：它从该目录加载 Python 环境与运行时资源"))
        } else {
            Err(AppError::invalid("工作目录不能为空"))
        };
    }
    Ok(())
}

pub fn list(db: &Db) -> Result<Vec<Engine>> {
    let guard = db.lock();
    let mut stmt = guard.prepare(&format!("SELECT {COLUMNS} FROM engines ORDER BY id ASC"))?;
    let rows = stmt.query_map([], row_to_engine)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get(db: &Db, id: i64) -> Result<Engine> {
    let guard = db.lock();
    guard
        .query_row(&format!("SELECT {COLUMNS} FROM engines WHERE id=?1"), [id], row_to_engine)
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("引擎 #{id}")))
}

/// 新增或更新。`id` 为 `None` 时插入。
pub fn upsert(db: &Db, id: Option<i64>, draft: &EngineDraft) -> Result<Engine> {
    validate(draft)?;
    let env_json = serde_json::to_string(&draft.env)?;
    let schema_json = serde_json::to_string(&draft.params)?;
    let interp = draft.interpreter.as_ref().map(|s| s.trim()).filter(|s| !s.is_empty());

    let new_id = {
        let guard = db.lock();
        match id {
            Some(existing) => {
                let affected = guard
                    .execute(
                        "UPDATE engines SET name=?1, executable=?2, working_dir=?3, interpreter=?4, env_json=?5, param_schema_json=?6 WHERE id=?7",
                        params![
                            draft.name.trim(),
                            draft.executable.trim(),
                            draft.working_dir.trim(),
                            interp,
                            env_json,
                            schema_json,
                            existing
                        ],
                    )
                    .map_err(|e| map_constraint(e, "引擎名称"))?;
                if affected == 0 {
                    return Err(AppError::NotFound(format!("引擎 #{existing}")));
                }
                existing
            }
            None => {
                guard
                    .execute(
                        "INSERT INTO engines (name, executable, working_dir, interpreter, env_json, param_schema_json, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                        params![
                            draft.name.trim(),
                            draft.executable.trim(),
                            draft.working_dir.trim(),
                            interp,
                            env_json,
                            schema_json,
                            now_rfc3339()
                        ],
                    )
                    .map_err(|e| map_constraint(e, "引擎名称"))?;
                guard.last_insert_rowid()
            }
        }
    };

    get(db, new_id)
}

pub fn delete(db: &Db, id: i64) -> Result<()> {
    let guard = db.lock();
    let affected = guard.execute("DELETE FROM engines WHERE id=?1", [id])?;
    if affected == 0 {
        return Err(AppError::NotFound(format!("引擎 #{id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::db;

    fn draft(name: &str) -> EngineDraft {
        EngineDraft {
            name: name.into(),
            executable: "C:\\llama\\server.exe".into(),
            working_dir: "C:\\llama".into(),
            interpreter: None,
            env: BTreeMap::from([("CUDA_VISIBLE_DEVICES".to_string(), "0".to_string())]),
            params: crate::domain::params::llama_cpp_preset(),
        }
    }

    #[test]
    fn 新增后可按_id_读回且环境变量与参数完整() {
        let db = Db::open_in_memory().unwrap();
        let created = upsert(&db, None, &draft("llama")).unwrap();
        assert!(created.id > 0);
        let fetched = get(&db, created.id).unwrap();
        assert_eq!(fetched.env.get("CUDA_VISIBLE_DEVICES").map(String::as_str), Some("0"));
        // 参数是整块 JSON 落库的：不钉死数量（模板会演进），而是核对键集合完全一致
        let preset = draft("llama");
        let expected: Vec<&str> = preset.params.iter().map(|p| p.key.as_str()).collect();
        let actual: Vec<&str> = fetched.params.iter().map(|p| p.key.as_str()).collect();
        assert_eq!(actual, expected, "参数定义必须原样往返");
        for key in ["-m", "-c", "-ngl", "--port"] {
            assert!(actual.contains(&key), "模板应包含核心参数 {key}");
        }
        assert_eq!(fetched.name, "llama");
    }

    #[test]
    fn 重名引擎会被拒绝并给出可读提示() {
        let db = Db::open_in_memory().unwrap();
        upsert(&db, None, &draft("llama")).unwrap();
        let err = upsert(&db, None, &draft("llama")).unwrap_err();
        assert!(err.to_string().contains("已存在"), "实际：{err}");
    }

    #[test]
    fn basalt_引擎缺少工作目录时必须拒绝保存() {
        let db = Db::open_in_memory().unwrap();
        let mut d = draft("basalt");
        d.params = crate::domain::params::basalt_preset();
        d.working_dir = "   ".into();
        let err = upsert(&db, None, &d).unwrap_err();
        assert!(err.to_string().contains("Basalt"), "提示要说明是 Basalt 的硬要求，实际：{err}");
        assert!(err.to_string().contains("工作目录"), "实际：{err}");
    }

    #[test]
    fn 更新不存在的引擎返回未找到() {
        let db = Db::open_in_memory().unwrap();
        let err = upsert(&db, Some(999), &draft("x")).unwrap_err();
        assert!(matches!(err, AppError::NotFound(_)));
    }

    #[test]
    fn 删除引擎会级联清理其预设() {
        let db = Db::open_in_memory().unwrap();
        let engine = upsert(&db, None, &draft("llama")).unwrap();
        crate::db::profiles::upsert(
            &db,
            None,
            &crate::domain::ProfileDraft {
                name: "默认".into(),
                engine_id: engine.id,
                model_id: None,
                params: BTreeMap::new(),
            },
        )
        .unwrap();
        delete(&db, engine.id).unwrap();
        assert!(db::profiles::list(&db).unwrap().is_empty(), "引擎删除后预设应一并清理");
    }

    #[test]
    fn 空工作目录在保存阶段就被拒绝() {
        let db = Db::open_in_memory().unwrap();
        let mut d = draft("x");
        d.working_dir = " ".into();
        assert!(upsert(&db, None, &d).is_err(), "工作目录是硬性要求");
    }
}
