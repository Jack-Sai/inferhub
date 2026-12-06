//! 统一错误类型。Tauri command 的 Err 需要可序列化，这里统一转成人类可读字符串。

use serde::{Serialize, Serializer};

pub type Result<T> = std::result::Result<T, AppError>;

#[derive(Debug, thiserror::Error)]
pub enum AppError {
    #[error("数据库错误：{0}")]
    Db(#[from] rusqlite::Error),
    #[error("文件读写失败：{0}")]
    Io(#[from] std::io::Error),
    #[error("数据格式错误：{0}")]
    Serde(#[from] serde_json::Error),
    #[error("{0}")]
    Invalid(String),
    #[error("未找到：{0}")]
    NotFound(String),
    #[error("启动前检查未通过：{0}")]
    Preflight(String),
    #[error("进程操作失败：{0}")]
    Process(String),
}

impl AppError {
    pub fn invalid(msg: impl Into<String>) -> Self {
        AppError::Invalid(msg.into())
    }
}

impl Serialize for AppError {
    fn serialize<S: Serializer>(&self, serializer: S) -> std::result::Result<S::Ok, S::Error> {
        serializer.serialize_str(&self.to_string())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 错误序列化为可读中文而非结构体() {
        let err = AppError::NotFound("引擎 #3".into());
        let json = serde_json::to_string(&err).unwrap();
        assert_eq!(json, "\"未找到：引擎 #3\"");
    }
}
