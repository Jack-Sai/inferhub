//! 全局设置仓储。键值对形式，值由上层解释（主题、默认端口、日志路径等）。

use std::collections::BTreeMap;

use rusqlite::params;

use super::Db;
use crate::error::Result;

pub fn all(db: &Db) -> Result<BTreeMap<String, String>> {
    let guard = db.lock();
    let mut stmt = guard.prepare("SELECT key, value FROM app_settings")?;
    let rows = stmt.query_map([], |row| Ok((row.get::<_, String>(0)?, row.get::<_, String>(1)?)))?;
    Ok(rows.collect::<rusqlite::Result<BTreeMap<_, _>>>()?)
}

pub fn get(db: &Db, key: &str) -> Result<Option<String>> {
    let guard = db.lock();
    let mut stmt = guard.prepare("SELECT value FROM app_settings WHERE key=?1")?;
    let mut rows = stmt.query([key])?;
    match rows.next()? {
        Some(row) => Ok(Some(row.get(0)?)),
        None => Ok(None),
    }
}

pub fn set(db: &Db, key: &str, value: &str) -> Result<()> {
    let guard = db.lock();
    guard.execute(
        "INSERT INTO app_settings (key, value) VALUES (?1, ?2) ON CONFLICT(key) DO UPDATE SET value=excluded.value",
        params![key, value],
    )?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 重复写入同一键是覆盖而不是插入两行() {
        let db = Db::open_in_memory().unwrap();
        set(&db, "theme", "dark").unwrap();
        set(&db, "theme", "light").unwrap();
        assert_eq!(get(&db, "theme").unwrap().as_deref(), Some("light"));
        assert_eq!(all(&db).unwrap().len(), 1);
    }

    #[test]
    fn 未设置的键返回_none() {
        let db = Db::open_in_memory().unwrap();
        assert_eq!(get(&db, "missing").unwrap(), None);
    }
}
