//! 模型仓储。导入时从文件系统读取元数据，量化类型从文件名推断。

use std::path::Path;
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{params, OptionalExtension, Row};

use super::{map_constraint, now_rfc3339, Db};
use crate::domain::{Model, ModelDraft};
use crate::error::{AppError, Result};

const COLUMNS: &str = "id, name, path, size_bytes, format, quant, engine_kind, created_at";

/// 常见量化标记。长模式放在前面，保证 `Q4_K_M` 不会被 `Q4` 抢先匹配。
static QUANT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(IQ\d+_[A-Z0-9_]+|Q\d+_K_[SML]|Q\d+_K|Q\d+_\d+|BF16|F16|F32)").expect("量化正则固定合法")
});

fn row_to_model(row: &Row<'_>) -> rusqlite::Result<Model> {
    Ok(Model {
        id: row.get(0)?,
        name: row.get(1)?,
        path: row.get(2)?,
        size_bytes: row.get::<_, i64>(3)?.max(0) as u64,
        format: row.get(4)?,
        quant: row.get(5)?,
        engine_kind: row.get(6)?,
        created_at: row.get(7)?,
    })
}

/// 从扩展名推断容器格式。未知扩展名原样返回小写后缀。
pub fn detect_format(path: &str) -> String {
    let ext = Path::new(path)
        .extension()
        .and_then(|e| e.to_str())
        .unwrap_or("")
        .to_ascii_lowercase();
    match ext.as_str() {
        "" => "unknown".to_string(),
        "gguf" => "gguf".to_string(),
        "safetensors" => "safetensors".to_string(),
        other => other.to_string(),
    }
}

/// 从文件名/路径中提取量化类型，如 `qwen2.5-7b-q4_k_m.gguf` → `Q4_K_M`。
pub fn detect_quant(path: &str) -> Option<String> {
    let stem = Path::new(path)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(path);
    QUANT_RE.find(stem).map(|m| m.as_str().to_ascii_uppercase())
}

pub fn list(db: &Db) -> Result<Vec<Model>> {
    let guard = db.lock();
    let mut stmt = guard.prepare(&format!("SELECT {COLUMNS} FROM models ORDER BY id DESC"))?;
    let rows = stmt.query_map([], row_to_model)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

pub fn get(db: &Db, id: i64) -> Result<Model> {
    let guard = db.lock();
    guard
        .query_row(&format!("SELECT {COLUMNS} FROM models WHERE id=?1"), [id], row_to_model)
        .optional()?
        .ok_or_else(|| AppError::NotFound(format!("模型 #{id}")))
}

/// 导入模型。文件必须真实存在，元数据以文件系统为准而不是用户输入。
pub fn import(db: &Db, draft: &ModelDraft) -> Result<Model> {
    let path = draft.path.trim();
    if path.is_empty() {
        return Err(AppError::invalid("模型路径不能为空"));
    }
    let meta = std::fs::metadata(path).map_err(|_| AppError::invalid(format!("模型文件不存在：{path}")))?;
    if !meta.is_file() {
        return Err(AppError::invalid("请选择模型文件而不是目录"));
    }

    let name = match draft.name.trim() {
        "" => Path::new(path)
            .file_name()
            .and_then(|s| s.to_str())
            .unwrap_or("未命名模型")
            .to_string(),
        other => other.to_string(),
    };

    let id = {
        let guard = db.lock();
        guard
            .execute(
                "INSERT INTO models (name, path, size_bytes, format, quant, engine_kind, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    name,
                    path,
                    meta.len() as i64,
                    detect_format(path),
                    detect_quant(path),
                    draft.engine_kind.as_deref().filter(|s| !s.trim().is_empty()),
                    now_rfc3339()
                ],
            )
            .map_err(|e| map_constraint(e, "模型路径"))?;
        guard.last_insert_rowid()
    };

    get(db, id)
}

pub fn delete(db: &Db, id: i64) -> Result<()> {
    let guard = db.lock();
    let affected = guard.execute("DELETE FROM models WHERE id=?1", [id])?;
    if affected == 0 {
        return Err(AppError::NotFound(format!("模型 #{id}")));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 量化类型应从文件名正确推断() {
        assert_eq!(detect_quant("qwen2.5-7b-instruct-q4_k_m.gguf").as_deref(), Some("Q4_K_M"));
        assert_eq!(detect_quant("llama-3-8b.Q8_0.gguf").as_deref(), Some("Q8_0"));
        assert_eq!(detect_quant("deepseek-r1-iq4_xs.gguf").as_deref(), Some("IQ4_XS"));
        assert_eq!(detect_quant("model-f16.safetensors").as_deref(), Some("F16"));
        assert_eq!(detect_quant("plain-model.gguf"), None);
    }

    #[test]
    fn 格式从扩展名推断且大小写不敏感() {
        assert_eq!(detect_format("a/b/model.GGUF"), "gguf");
        assert_eq!(detect_format("a/model.safetensors"), "safetensors");
        assert_eq!(detect_format("noext"), "unknown");
    }

    #[test]
    fn 导入不存在的文件必须失败而不是写脏数据() {
        let db = Db::open_in_memory().unwrap();
        let err = import(
            &db,
            &ModelDraft {
                name: "x".into(),
                path: "E:/definitely/not/here.gguf".into(),
                engine_kind: None,
            },
        )
        .unwrap_err();
        assert!(err.to_string().contains("不存在"), "实际：{err}");
    }

    #[test]
    fn 导入真实文件后元数据来自文件系统() {
        let dir = std::env::temp_dir().join(format!("inferhub-model-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("qwen-7b-q4_k_m.gguf");
        std::fs::write(&file, vec![0u8; 2048]).unwrap();

        let db = Db::open_in_memory().unwrap();
        let model = import(
            &db,
            &ModelDraft {
                name: "  ".into(),
                path: file.to_string_lossy().to_string(),
                engine_kind: Some("llama.cpp".into()),
            },
        )
        .unwrap();

        assert_eq!(model.size_bytes, 2048);
        assert_eq!(model.format, "gguf");
        assert_eq!(model.quant.as_deref(), Some("Q4_K_M"));
        assert_eq!(model.name, "qwen-7b-q4_k_m.gguf", "空名称应回落到文件名");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 重复路径导入会被拒绝() {
        let dir = std::env::temp_dir().join(format!("inferhub-dup-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let file = dir.join("m.gguf");
        std::fs::write(&file, b"x").unwrap();
        let db = Db::open_in_memory().unwrap();
        let d = ModelDraft {
            name: "m".into(),
            path: file.to_string_lossy().to_string(),
            engine_kind: None,
        };
        import(&db, &d).unwrap();
        let err = import(&db, &d).unwrap_err();
        assert!(err.to_string().contains("已存在"), "实际：{err}");
        let _ = std::fs::remove_dir_all(&dir);
    }
}
