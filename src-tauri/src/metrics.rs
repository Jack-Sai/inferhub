//! 吞吐指标解析。
//!
//! 各引擎输出格式不一，这里用一组宽松正则覆盖常见写法（llama.cpp / vLLM / 通用 tok/s），
//! 命中即产生一个采样点，供 UI 绘制速度曲线。

use std::sync::LazyLock;

use regex::Regex;
use serde::Serialize;

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ThroughputSample {
    pub ts_ms: i64,
    pub tokens_per_second: Option<f64>,
    /// 首 token 延迟，统一折算为毫秒。
    pub ttft_ms: Option<f64>,
    /// 命中的原始行（截断），便于用户核对解析结果。
    pub source: String,
}

/// `123.45 tok/s`、`45.3 tokens/s`、`81.05 tokens per second` 等写法。
///
/// 注意 `tok/s` 与 `tokens/s` 都要覆盖：前者是 llama.cpp 的惯例写法，后者是 vLLM 的。
static TOKENS_PER_SEC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*(?:tok(?:en)?s?/s(?:ec)?|tokens?\s+per\s+second)")
        .expect("tok/s 正则固定合法")
});

/// `TTFT: 120 ms` / `ttft = 0.12s`
static TTFT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)ttft\s*[:=]?\s*(\d+(?:\.\d+)?)\s*(ms|s)?\b").expect("TTFT 正则固定合法")
});

/// 解析单行日志。同时命中两项时返回完整样本，只命中一项也可返回。
pub fn parse_line(line: &str, ts_ms: i64) -> Option<ThroughputSample> {
    let tps = TOKENS_PER_SEC
        .captures(line)
        .and_then(|caps| caps.get(1))
        .and_then(|m| m.as_str().parse::<f64>().ok())
        .filter(|v| v.is_finite() && *v >= 0.0);

    let ttft = TTFT.captures(line).and_then(|caps| {
        let raw = caps.get(1)?.as_str().parse::<f64>().ok()?;
        if !raw.is_finite() {
            return None;
        }
        let unit = caps.get(2).map(|m| m.as_str().to_ascii_lowercase());
        Some(match unit.as_deref() {
            Some("s") => raw * 1000.0,
            _ => raw,
        })
    });

    if tps.is_none() && ttft.is_none() {
        return None;
    }

    Some(ThroughputSample {
        ts_ms,
        tokens_per_second: tps,
        ttft_ms: ttft,
        source: truncate(line, 240),
    })
}

fn truncate(text: &str, max_chars: usize) -> String {
    // 按字符截断：按字节截断会切在多字节字符中间直接 panic
    if text.chars().count() <= max_chars {
        return text.to_string();
    }
    let mut out: String = text.chars().take(max_chars).collect();
    out.push('…');
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn 解析_llama_cpp_的_eval_time_行() {
        let line = "llama_print_timings:        eval time =    1234.56 ms /   100 runs (   12.34 ms per token,    81.05 tokens per second)";
        let sample = parse_line(line, 1).expect("应命中吞吐指标");
        assert_eq!(sample.tokens_per_second, Some(81.05));
        assert_eq!(sample.ttft_ms, None);
    }

    #[test]
    fn 解析_vllm_的_tokens_每秒写法() {
        let sample = parse_line("Avg generation throughput: 45.3 tokens/s, Running: 1 reqs", 2).unwrap();
        assert_eq!(sample.tokens_per_second, Some(45.3));
    }

    #[test]
    fn 解析_llama_cpp_常见的_tok_缩写() {
        let sample = parse_line("12.5 tok/s", 9).unwrap();
        assert_eq!(sample.tokens_per_second, Some(12.5));
        assert_eq!(parse_line("7 tok/sec", 10).unwrap().tokens_per_second, Some(7.0));
    }

    #[test]
    fn ttft_秒单位会折算成毫秒() {
        let sample = parse_line("TTFT: 0.12 s", 3).unwrap();
        assert_eq!(sample.ttft_ms, Some(120.0), "0.12s 应为 120ms");
    }

    #[test]
    fn ttft_毫秒单位保持原值() {
        let sample = parse_line("ttft=85ms", 4).unwrap();
        assert_eq!(sample.ttft_ms, Some(85.0));
    }

    #[test]
    fn 普通日志行不会误报() {
        assert!(parse_line("llama_model_loader: loaded meta data", 5).is_none());
        assert!(parse_line("slot release: id 3 | task -1", 6).is_none());
        // "100 tokens" 没有单位后缀，不应被当成吞吐
        assert!(parse_line("processed 100 tokens in 2s", 7).is_none());
    }

    #[test]
    fn 超长行截断不会在多字节字符中间崩溃() {
        let long = format!("中文前缀{} 12.5 tok/s", "测".repeat(500));
        let sample = parse_line(&long, 8).unwrap();
        assert!(sample.source.ends_with('…'));
        assert!(sample.source.chars().count() <= 241);
    }
}
