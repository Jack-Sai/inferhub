//! 从引擎日志里发现 WebUI 地址。
//!
//! 引擎启动完成后会打印 `listening on http://127.0.0.1:8080`，前端据此点亮
//! 「打开 WebUI」按钮。只做解析，不关心进程状态，方便单测。

use std::sync::LazyLock;

use regex::Regex;

/// llama.cpp 与 Basalt 都用 `listening on`，个别版本写成 `listening at` 或带冒号。
static LISTENING: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\blistening\s+(?:on|at)\s*:?\s*(https?://[^\s]+)").expect("监听地址正则固定合法")
});

/// 行尾可能跟着逗号、句点或 `- starting server`，这些不属于 URL。
fn trim_tail(raw: &str) -> &str {
    raw.trim_end_matches([',', '.', ';', ')', ']', '>', '"', '\''])
}

pub fn parse_listening_url(line: &str) -> Option<String> {
    let raw = LISTENING.captures(line)?.get(1)?.as_str();
    let trimmed = trim_tail(raw);
    // 监听 0.0.0.0 / [::] 表示"所有网卡"，本机浏览器要访问回环地址
    let url = trimmed
        .replace("://0.0.0.0", "://127.0.0.1")
        .replace("://[::]", "://127.0.0.1");

    // 只有协议没有主机（如 `http://`）交给系统也只会弹错误
    let host = url.split_once("://").map(|(_, rest)| rest).unwrap_or("");
    if host.is_empty() || host.starts_with(':') || host.starts_with('/') {
        return None;
    }
    Some(url)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析_llama_cpp_的启动行() {
        let line = "main: server is listening on http://127.0.0.1:8080 - starting server...";
        assert_eq!(parse_listening_url(line).as_deref(), Some("http://127.0.0.1:8080"));
    }

    #[test]
    fn 解析_basalt_带冒号与句尾标点的写法() {
        assert_eq!(
            parse_listening_url("[basalt] webui listening on: http://127.0.0.1:9090.").as_deref(),
            Some("http://127.0.0.1:9090")
        );
    }

    #[test]
    fn 监听所有网卡时改写成回环地址() {
        // 0.0.0.0 在浏览器里不是可用地址，直接打开只会失败
        assert_eq!(
            parse_listening_url("listening on http://0.0.0.0:8080").as_deref(),
            Some("http://127.0.0.1:8080")
        );
        assert_eq!(
            parse_listening_url("listening at http://[::]:8080").as_deref(),
            Some("http://127.0.0.1:8080")
        );
    }

    #[test]
    fn 普通日志行不会误命中() {
        assert_eq!(parse_listening_url("llama_model_loader: loaded meta data"), None);
        assert_eq!(parse_listening_url("sampling params: temp 0.8"), None);
    }

    #[test]
    fn 只有协议缺少主机时不算有效地址() {
        // 这种行交给系统外壳只会弹一个错误框，不如不点亮按钮
        assert_eq!(parse_listening_url("listening on http://"), None);
        assert_eq!(parse_listening_url("listening on http://:8080"), None);
    }
}
