//! 模型仓储。导入时从文件系统读取元数据，量化类型从文件名推断。

use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::LazyLock;

use regex::Regex;
use rusqlite::{params, OptionalExtension, Row};
use serde::Serialize;

use super::{map_constraint, now_rfc3339, Db};
use crate::domain::{Model, ModelDraft};
use crate::error::{AppError, Result};

const COLUMNS: &str = "id, name, path, size_bytes, format, quant, engine_kind, created_at";
/// 递归扫描深度上限：模型目录偶尔会被误选到盘符根，防止扫穿整块磁盘。
const MAX_SCAN_DEPTH: usize = 12;

/// 常见量化标记。长模式放在前面，保证 `Q4_K_M` 不会被 `Q4` 抢先匹配。
static QUANT_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(IQ\d+_[A-Z0-9_]+|Q\d+_K_[SML]|Q\d+_K|Q\d+_\d+|BF16|F16|F32)").expect("量化正则固定合法")
});

/// 分片文件后缀：`model-00001-of-00003`。分片是同一次量化的碎片，不能各算一个模型。
static SHARD_RE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)^(?P<base>.+)-(?P<idx>\d{5})-of-(?P<total>\d{5})$").expect("分片正则固定合法")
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
        "basalt" => "basalt".to_string(),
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

/// 扫描到的一个模型（分片已合并）。
#[derive(Debug, Clone, PartialEq)]
pub struct GgufEntry {
    pub name: String,
    /// 多分片模型指向第一片，引擎按它加载会自动找其余分片
    pub path: PathBuf,
    pub size_bytes: u64,
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct BulkImportResult {
    pub imported: Vec<Model>,
    pub skipped: usize,
}

/// 递归扫描目录下的 `.gguf`，同一模型的多个分片合并成一条。
pub fn scan_gguf(dir: &Path) -> Vec<GgufEntry> {
    let mut files = Vec::new();
    walk_gguf(dir, 0, &mut files);

    struct Group {
        path: PathBuf,
        first_index: u32,
        size_bytes: u64,
    }

    let mut groups: BTreeMap<(PathBuf, String), Group> = BTreeMap::new();
    for file in files {
        let stem = file.file_stem().and_then(|s| s.to_str()).unwrap_or_default().to_string();
        let (base, index) = match SHARD_RE.captures(&stem) {
            Some(caps) => (
                caps.name("base").map(|m| m.as_str().to_string()).unwrap_or_else(|| stem.clone()),
                caps.name("idx")
                    .and_then(|m| m.as_str().parse::<u32>().ok())
                    .unwrap_or(u32::MAX),
            ),
            None => (stem.clone(), 0),
        };
        let size_bytes = std::fs::metadata(&file).map(|m| m.len()).unwrap_or(0);
        let parent = file.parent().map(Path::to_path_buf).unwrap_or_default();

        let slot = groups.entry((parent, base)).or_insert_with(|| Group {
            path: file.clone(),
            first_index: u32::MAX,
            size_bytes: 0,
        });
        if index < slot.first_index {
            slot.first_index = index;
            slot.path = file;
        }
        // 分片体积相加才是这个模型的实际大小
        slot.size_bytes += size_bytes;
    }

    let mut entries: Vec<GgufEntry> = groups
        .into_iter()
        .map(|((_, base), group)| GgufEntry {
            name: format!("{base}.gguf"),
            path: group.path,
            size_bytes: group.size_bytes,
        })
        .collect();
    entries.sort_by(|a, b| a.name.cmp(&b.name));
    entries
}

fn walk_gguf(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
    if depth > MAX_SCAN_DEPTH {
        return;
    }
    let Ok(read) = std::fs::read_dir(dir) else {
        // 单个子目录没有权限不应中断整次扫描
        return;
    };
    for entry in read.flatten() {
        let path = entry.path();
        if path.is_dir() {
            walk_gguf(&path, depth + 1, out);
        } else if path
            .extension()
            .and_then(|e| e.to_str())
            .is_some_and(|e| e.eq_ignore_ascii_case("gguf"))
        {
            out.push(path);
        }
    }
}

/// 批量导入整个目录。整批插入放在一个事务里：几千个文件只刷一次盘，
/// 中途失败也不会留下半套登记。
pub fn bulk_import(db: &Db, dir: &str, engine_kind: Option<&str>) -> Result<BulkImportResult> {
    let dir = dir.trim();
    if dir.is_empty() {
        return Err(AppError::invalid("请选择一个包含模型的文件夹"));
    }
    let root = Path::new(dir);
    if !root.is_dir() {
        return Err(AppError::invalid(format!("目录不存在：{dir}")));
    }

    let entries = scan_gguf(root);
    let kind = engine_kind.map(str::trim).filter(|s| !s.is_empty());
    let created_at = now_rfc3339();

    let mut imported = Vec::new();
    let mut skipped = 0usize;
    {
        let mut guard = db.lock();
        let tx = guard.transaction()?;
        for entry in entries {
            let path = entry.path.to_string_lossy().to_string();
            let format = detect_format(&path);
            let quant = detect_quant(&path);
            // 路径上有 UNIQUE 约束，OR IGNORE 把"已导入过"变成可统计的跳过
            let affected = tx.execute(
                "INSERT OR IGNORE INTO models (name, path, size_bytes, format, quant, engine_kind, created_at) VALUES (?1,?2,?3,?4,?5,?6,?7)",
                params![
                    entry.name,
                    path,
                    entry.size_bytes as i64,
                    format,
                    quant,
                    kind,
                    created_at
                ],
            )?;
            if affected == 0 {
                skipped += 1;
                continue;
            }
            imported.push(Model {
                id: tx.last_insert_rowid(),
                name: entry.name,
                path,
                size_bytes: entry.size_bytes,
                format,
                quant,
                engine_kind: kind.map(str::to_string),
                created_at: created_at.clone(),
            });
        }
        tx.commit()?;
    }

    Ok(BulkImportResult { imported, skipped })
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
        assert_eq!(detect_format("a/model.BASALT"), "basalt");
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

    #[test]
    fn 扫描目录时合并分片并累加大小() {
        let dir = std::env::temp_dir().join(format!("inferhub-shard-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("sub")).unwrap();

        std::fs::write(dir.join("qwen-7b-q4_k_m-00001-of-00002.gguf"), vec![0u8; 100]).unwrap();
        std::fs::write(dir.join("qwen-7b-q4_k_m-00002-of-00002.gguf"), vec![0u8; 50]).unwrap();
        std::fs::write(dir.join("sub").join("llama-3-8b-q8_0.gguf"), vec![0u8; 30]).unwrap();
        std::fs::write(dir.join("readme.txt"), b"ignore me").unwrap();

        let entries = scan_gguf(&dir);
        assert_eq!(entries.len(), 2, "两个模型 + 一个非 gguf 文件，实际：{entries:?}");

        let sharded = entries.iter().find(|e| e.name.starts_with("qwen")).expect("分片必须被识别");
        assert_eq!(sharded.name, "qwen-7b-q4_k_m.gguf", "名称要去掉分片后缀");
        assert_eq!(sharded.size_bytes, 150, "分片大小必须累加");
        assert!(
            sharded.path.to_string_lossy().ends_with("-00001-of-00002.gguf"),
            "应指向第一片，引擎才能自动加载其余分片：{:?}",
            sharded.path
        );

        assert!(entries.iter().any(|e| e.name == "llama-3-8b-q8_0.gguf"), "子目录也要扫到");
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 批量导入入库且重复导入全部跳过() {
        let dir = std::env::temp_dir().join(format!("inferhub-bulk-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join("a-q4_k_m.gguf"), vec![0u8; 64]).unwrap();
        std::fs::write(dir.join("b-q8_0.gguf"), vec![0u8; 32]).unwrap();

        let db = Db::open_in_memory().unwrap();
        let first = bulk_import(&db, dir.to_string_lossy().as_ref(), Some("llama.cpp")).unwrap();
        assert_eq!(first.imported.len(), 2);
        assert_eq!(first.skipped, 0);

        let saved = first.imported.iter().find(|m| m.name == "a-q4_k_m.gguf").unwrap();
        assert_eq!(saved.size_bytes, 64, "大小必须来自文件系统");
        assert_eq!(saved.quant.as_deref(), Some("Q4_K_M"));
        assert_eq!(saved.format, "gguf");
        assert_eq!(saved.engine_kind.as_deref(), Some("llama.cpp"));

        // 第二次导入同一目录：一条都不新增，全部计入跳过
        let second = bulk_import(&db, dir.to_string_lossy().as_ref(), Some("llama.cpp")).unwrap();
        assert!(second.imported.is_empty(), "重复导入不应新增记录");
        assert_eq!(second.skipped, 2);
        assert_eq!(list(&db).unwrap().len(), 2, "库里仍应只有两条");

        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 目录不存在时批量导入报错而不是静默成功() {
        let db = Db::open_in_memory().unwrap();
        let err = bulk_import(&db, "E:/definitely/not/here", None).unwrap_err();
        assert!(err.to_string().contains("不存在"), "实际：{err}");
    }
}
