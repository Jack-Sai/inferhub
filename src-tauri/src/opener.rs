//! 用系统默认浏览器打开链接。
//!
//! 只放行 http/https：地址来自引擎日志（外部输入），最终会交给系统外壳处理，
//! 必须先把 `file://`、`javascript:` 这类挡在门外。

use crate::error::{AppError, Result};

/// 校验待打开的地址。返回规范化后的值，便于调用方直接使用。
pub fn validate(url: &str) -> Result<&str> {
    let url = url.trim();
    if !(url.starts_with("http://") || url.starts_with("https://")) {
        return Err(AppError::invalid("只能打开 http/https 链接"));
    }
    if url.chars().any(|c| c.is_whitespace() || c.is_control()) {
        return Err(AppError::invalid("链接里不能包含空白或控制字符"));
    }
    let host = url.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    if host.is_empty() || host.starts_with(':') || host.starts_with('/') {
        return Err(AppError::invalid("链接缺少主机名"));
    }
    Ok(url)
}

#[cfg(target_os = "windows")]
fn spawn(url: &str) -> std::io::Result<()> {
    // 不用 `cmd /C start`：那会再走一遍命令行解析，URL 里的 `&` 会被当成命令分隔符。
    // rundll32 接收的是离散参数，不经过 shell。
    std::process::Command::new("rundll32")
        .args(["url.dll,FileProtocolHandler", url])
        .spawn()
        .map(|_| ())
}

#[cfg(target_os = "macos")]
fn spawn(url: &str) -> std::io::Result<()> {
    std::process::Command::new("open").arg(url).spawn().map(|_| ())
}

#[cfg(all(unix, not(target_os = "macos")))]
fn spawn(url: &str) -> std::io::Result<()> {
    std::process::Command::new("xdg-open").arg(url).spawn().map(|_| ())
}

pub fn open(url: &str) -> Result<()> {
    let url = validate(url)?;
    spawn(url).map_err(|e| AppError::Process(format!("打开浏览器失败：{e}")))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 只放行_http_与_https() {
        assert!(validate("https://github.com/Jack-Sai/inferhub").is_ok());
        assert!(validate("http://127.0.0.1:8080/").is_ok());

        for bad in ["file:///C:/Windows/System32", "javascript:alert(1)", "ftp://x/y", ""] {
            assert!(validate(bad).is_err(), "{bad} 不应被放行");
        }
    }

    #[test]
    fn 拒绝空白与控制字符() {
        // 控制字符可能被系统外壳当成参数分隔
        assert!(validate("http://127.0.0.1:8080/a b").is_err());
        assert!(validate("http://127.0.0.1:8080/\u{0000}").is_err());
    }

    #[test]
    fn 缺少主机名的链接直接拒绝() {
        assert!(validate("http://").is_err());
        assert!(validate("http://:8080").is_err());
    }
}
