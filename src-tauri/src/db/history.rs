//! 启动历史。用于统计与排错，不影响主流程：写入失败也不应阻断启动。

use rusqlite::{params, Row};
use serde::Serialize;

use super::{now_rfc3339, Db};
use crate::error::Result;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct LaunchRecord {
    pub id: i64,
    pub profile_id: Option<i64>,
    pub engine_id: Option<i64>,
    pub started_at: String,
    pub ended_at: Option<String>,
    pub exit_code: Option<i32>,
    pub status: String,
}

fn row_to_record(row: &Row<'_>) -> rusqlite::Result<LaunchRecord> {
    Ok(LaunchRecord {
        id: row.get(0)?,
        profile_id: row.get(1)?,
        engine_id: row.get(2)?,
        started_at: row.get(3)?,
        ended_at: row.get(4)?,
        exit_code: row.get(5)?,
        status: row.get(6)?,
    })
}

pub fn start(db: &Db, profile_id: Option<i64>, engine_id: Option<i64>) -> Result<i64> {
    let guard = db.lock();
    guard.execute(
        "INSERT INTO launch_history (profile_id, engine_id, started_at, status) VALUES (?1,?2,?3,'running')",
        params![profile_id, engine_id, now_rfc3339()],
    )?;
    Ok(guard.last_insert_rowid())
}

pub fn finish(db: &Db, id: i64, exit_code: Option<i32>, status: &str) -> Result<()> {
    let guard = db.lock();
    guard.execute(
        "UPDATE launch_history SET ended_at=?1, exit_code=?2, status=?3 WHERE id=?4",
        params![now_rfc3339(), exit_code, status, id],
    )?;
    Ok(())
}

pub fn recent(db: &Db, limit: usize) -> Result<Vec<LaunchRecord>> {
    let guard = db.lock();
    let mut stmt = guard.prepare(
        "SELECT id, profile_id, engine_id, started_at, ended_at, exit_code, status FROM launch_history ORDER BY id DESC LIMIT ?1",
    )?;
    let rows = stmt.query_map([limit as i64], row_to_record)?;
    Ok(rows.collect::<rusqlite::Result<Vec<_>>>()?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 启动到结束的状态流转可被查询到() {
        let db = Db::open_in_memory().unwrap();
        let id = start(&db, Some(1), Some(2)).unwrap();
        finish(&db, id, Some(0), "exited").unwrap();

        let records = recent(&db, 10).unwrap();
        assert_eq!(records.len(), 1);
        assert_eq!(records[0].status, "exited");
        assert_eq!(records[0].exit_code, Some(0));
        assert!(records[0].ended_at.is_some(), "结束后必须写入结束时间");
    }

    #[test]
    fn 最近的记录排在最前面() {
        let db = Db::open_in_memory().unwrap();
        let first = start(&db, Some(1), None).unwrap();
        let second = start(&db, Some(2), None).unwrap();
        let records = recent(&db, 10).unwrap();
        assert_eq!(records[0].id, second);
        assert_eq!(records[1].id, first);
    }

    #[test]
    fn limit_生效() {
        let db = Db::open_in_memory().unwrap();
        for _ in 0..5 {
            start(&db, None, None).unwrap();
        }
        assert_eq!(recent(&db, 2).unwrap().len(), 2);
    }
}
