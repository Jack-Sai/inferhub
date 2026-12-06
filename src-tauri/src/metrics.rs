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
/// 注意 `tok/s` 与 `tokens/s` 都要覆盖：前者是 llama.cpp 的惯例写法，后者是 vLLM 的；
/// `t/s` 是部分客户端的简写，Basalt 也会用它。斜杠两侧允许空格，兼容 `tok / s` 这类排版。
static TOKENS_PER_SEC: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)(\d+(?:\.\d+)?)\s*(?:tok(?:en)?s?\s*/\s*s(?:ec(?:ond)?)?|t\s*/\s*s|tokens?\s+per\s+second)")
        .expect("tok/s 正则固定合法")
});

/// 基准测试行：`tg128 42.30 t/s, pp512 512.00 t/s`。
///
/// tg 是生成速度、pp 是预填充速度，直接取行内第一个数字会把 pp 当成吞吐（量级差一个
/// 数量级），所以必须先单独抓 tg，抓不到再退回通用匹配。
static BENCH_TG: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)\btg\s*\d*\s*[:=]?\s*(\d+(?:\.\d+)?)\s*(?:t\s*/\s*s|tok(?:en)?s?\s*/\s*s)")
        .expect("tg 正则固定合法")
});

/// `prompt eval time =   200.00 ms /   10 tokens` 的总耗时，作为首 token 延迟。
static PROMPT_EVAL_TIME: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)prompt\s+eval\s+time\s*=\s*(\d+(?:\.\d+)?)\s*ms").expect("prompt eval 正则固定合法")
});

/// `TTFT: 120 ms` / `ttft = 0.12s`
static TTFT: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(?i)ttft\s*[:=]?\s*(\d+(?:\.\d+)?)\s*(ms|s)?\b").expect("TTFT 正则固定合法")
});

/// 解析单行日志。同时命中两项时返回完整样本，只命中一项也可返回。
pub fn parse_line(line: &str, ts_ms: i64) -> Option<ThroughputSample> {
    // llama.cpp 的 prompt eval 是预填充阶段，其 tokens/s 与生成阶段量级差一倍以上，
    // 混进同一条曲线会呈现锯齿。这里只用它产出 TTFT（预填充耗时），不产出生成吞吐。
    if let Some(caps) = PROMPT_EVAL_TIME.captures(line) {
        let ms = caps.get(1)?.as_str().parse::<f64>().ok()?;
        if !ms.is_finite() {
            return None;
        }
        return Some(ThroughputSample {
            ts_ms,
            tokens_per_second: None,
            ttft_ms: Some(ms),
            source: truncate(line, 240),
        });
    }

    let tps = BENCH_TG
        .captures(line)
        .or_else(|| TOKENS_PER_SEC.captures(line))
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
    fn 解析_t_s_简写() {
        let sample = parse_line("generation: 62.5 t/s", 11).unwrap();
        assert_eq!(sample.tokens_per_second, Some(62.5));
    }

    #[test]
    fn 解析_basalt_的单行摘要() {
        // Basalt 把生成与预填充速度打在同一行，取前者（生成阶段）
        let line = "[basalt] decode 42.30 tok/s | prefill 512.00 tok/s";
        let sample = parse_line(line, 20).unwrap();
        assert_eq!(sample.tokens_per_second, Some(42.30));
    }

    #[test]
    fn 基准行优先取_tg_而不是_pp() {
        // pp 在 tg 前面，直接取行内第一个数字会拿到预填充速度（比生成速度大一个数量级）
        let line = "pp512 512.00 t/s, tg128 42.30 t/s";
        let sample = parse_line(line, 21).unwrap();
        assert_eq!(sample.tokens_per_second, Some(42.30), "必须取 tg 而不是第一个数字");
    }

    #[test]
    fn 斜杠两侧带空格的写法也能识别() {
        let sample = parse_line("speed 18.5 tok / s", 22).unwrap();
        assert_eq!(sample.tokens_per_second, Some(18.5));
    }

    #[test]
    fn 解析新版_llama_perf_context_print_格式() {
        let line = "llama_perf_context_print:        eval time =    8765.43 ms /   128 runs (   68.48 ms per token,    14.60 tokens per second)";
        let sample = parse_line(line, 12).unwrap();
        assert_eq!(sample.tokens_per_second, Some(14.60));
    }

    #[test]
    fn prompt_eval_行只产出_ttft_不污染生成吞吐曲线() {
        // 预填充吞吐通常是生成吞吐的数倍，混进同一条曲线会呈锯齿
        let line = "llama_perf_context_print: prompt eval time =     512.00 ms /    32 tokens (   16.00 ms per token,    62.50 tokens per second)";
        let sample = parse_line(line, 13).unwrap();
        assert_eq!(sample.ttft_ms, Some(512.0), "预填充耗时应当作首 token 延迟");
        assert_eq!(sample.tokens_per_second, None, "prompt 阶段不能产出生成吞吐");
    }

    #[test]
    fn 同一行里的毫秒每_token_不会被误当成吞吐() {
        // `15.62 ms per token` 后面紧跟 `64.02 tokens per second`，只能取后者
        let line = "eval time =    1234.56 ms /   100 runs (   15.62 ms per token,    64.02 tokens per second)";
        let sample = parse_line(line, 14).unwrap();
        assert_eq!(sample.tokens_per_second, Some(64.02));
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
