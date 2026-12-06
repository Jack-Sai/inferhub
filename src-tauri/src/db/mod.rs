//! SQLite 持久化层。
//!
//! 连接以 `Mutex` 共享：写操作都在短临界区内完成，配合 WAL 让读不阻塞写。
//! 迁移用 `PRAGMA user_version` 递增，避免引入额外迁移工具。

pub mod engines;
pub mod history;
pub mod models;
pub mod profiles;
pub mod settings;

use std::path::Path;

use parking_lot::{Mutex, MutexGuard};
use rusqlite::Connection;

use crate::error::{AppError, Result};

const MIGRATIONS: &[&str] = &[include_str!("migrations/001_init.sql")];

pub struct Db {
    conn: Mutex<Connection>,
}

impl Db {
    pub fn open(path: &Path) -> Result<Self> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        Self::init(Connection::open(path)?)
    }

    #[cfg(test)]
    pub fn open_in_memory() -> Result<Self> {
        Self::init(Connection::open_in_memory()?)
    }

    fn init(conn: Connection) -> Result<Self> {
        // WAL 是并发读写的前提；内存库不支持 WAL，返回值分别是 "wal" / "memory"，此处不校验。
        let _mode: String = conn.query_row("PRAGMA journal_mode=WAL", [], |row| row.get(0))?;
        conn.execute_batch("PRAGMA foreign_keys=ON; PRAGMA synchronous=NORMAL; PRAGMA busy_timeout=5000;")?;

        let version: i64 = conn.query_row("PRAGMA user_version", [], |row| row.get(0))?;
        for (idx, sql) in MIGRATIONS.iter().enumerate() {
            let target = (idx + 1) as i64;
            if version < target {
                // 迁移整体放在事务里：中途失败不会留下半套表结构
                conn.execute_batch(&format!("BEGIN;{sql}PRAGMA user_version={target};COMMIT;"))?;
            }
        }

        Ok(Self {
            conn: Mutex::new(conn),
        })
    }

    pub fn lock(&self) -> MutexGuard<'_, Connection> {
        self.conn.lock()
    }

    /// 当前 schema 版本，供启动自检与测试断言使用。
    pub fn schema_version(&self) -> Result<i64> {
        Ok(self.lock().query_row("PRAGMA user_version", [], |row| row.get(0))?)
    }

    pub fn journal_mode(&self) -> Result<String> {
        Ok(self.lock().query_row("PRAGMA journal_mode", [], |row| row.get(0))?)
    }
}

pub(crate) fn now_rfc3339() -> String {
    chrono::Utc::now().to_rfc3339()
}

/// 把 rusqlite 的约束错误翻译成用户能看懂的提示。
pub(crate) fn map_constraint(err: rusqlite::Error, what: &str) -> AppError {
    let text = err.to_string();
    if text.contains("UNIQUE") {
        AppError::Invalid(format!("{what}已存在，请换一个名称或路径"))
    } else {
        AppError::Db(err)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 迁移后版本号与各表齐全() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(db.schema_version().unwrap(), 1);
        let guard = db.lock();
        for table in ["engines", "models", "profiles", "app_settings", "launch_history"] {
            let count: i64 = guard
                .query_row(
                    "SELECT count(*) FROM sqlite_master WHERE type='table' AND name=?1",
                    [table],
                    |row| row.get(0),
                )
                .unwrap();
            assert_eq!(count, 1, "缺少表 {table}");
        }
    }

    #[test]
    fn 文件库应启用_wal_模式() {
        let dir = std::env::temp_dir().join(format!("inferhub-test-{}", std::process::id()));
        let path = dir.join("t.db");
        let _ = std::fs::remove_dir_all(&dir);
        let db = Db::open(&path).unwrap();
        assert_eq!(db.journal_mode().unwrap().to_lowercase(), "wal", "WAL 未生效");
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn 重复迁移不会重复执行() {
        let dir = std::env::temp_dir().join(format!("inferhub-test-mig-{}", std::process::id()));
        let path = dir.join("t.db");
        let _ = std::fs::remove_dir_all(&dir);
        {
            let _db = Db::open(&path).unwrap();
        }
        // 第二次打开不应因为表已存在而报错
        let db = Db::open(&path).unwrap();
        assert_eq!(db.schema_version().unwrap(), 1);
        drop(db);
        let _ = std::fs::remove_dir_all(&dir);
    }
}
