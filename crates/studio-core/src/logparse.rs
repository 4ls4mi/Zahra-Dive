//! Live numbers from the model log (`basalt.log`): Basalt's `live` and `done` lines and
//! llama.cpp's timing lines.

use regex::Regex;
use serde_json::{Value, json};
use std::sync::LazyLock;

/// The app's own suggestion requests use this many output tokens; their lines are not a chat's.
pub const SUGGEST_MAX: u64 = 41;

static LIVE: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"live \| s\d+ tg=(\d+)/(\d+) ([\d.]+)t/s").unwrap());
static DONE: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"done\s+pp=(\d+)/(\d+)c ([\d.]+)s(?: (\d+)t/s)?\s+tg=(\d+) ([\d.]+)t/s.*?ttft=([\d.]+)s").unwrap()
});
static LLAMA: LazyLock<Regex> = LazyLock::new(|| {
    Regex::new(r"(^|[^t] )eval time =\s*[\d.]+ ms /\s*(\d+) tokens \([^,]+,\s*([\d.]+) tokens per second").unwrap()
});
static LLAMA_PP: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"prompt eval time =\s*[\d.]+ ms /\s*(\d+) tokens").unwrap());
static RAM_STOP: LazyLock<Regex> =
    LazyLock::new(|| Regex::new(r"RAM (?:low|critical) \((\d+) MiB free.*request stopped").unwrap());
static LAST_TPS: LazyLock<Regex> = LazyLock::new(|| Regex::new(r"tg=(\d+) ([\d.]+)t/s").unwrap());

fn num<T: std::str::FromStr + Default>(c: &regex::Captures, i: usize) -> T {
    c.get(i).and_then(|m| m.as_str().parse().ok()).unwrap_or_default()
}

/// `model_stats` events for the new part of the log, as the Python engine sends them.
pub fn stats_events(chunk: &str, suggestion_recent: bool) -> Vec<Value> {
    let mut out = Vec::new();
    for line in chunk.lines() {
        if let Some(c) = LIVE.captures(line) {
            if num::<u64>(&c, 2) == SUGGEST_MAX {
                continue;
            }
            out.push(json!({"type": "model_stats", "live": true, "output": num::<u64>(&c, 1),
                            "max": num::<u64>(&c, 2), "tps": num::<f64>(&c, 3)}));
            continue;
        }
        if let Some(c) = LLAMA.captures(line) {
            let n: u64 = num(&c, 2);
            if n < 30 || (suggestion_recent && n <= SUGGEST_MAX) {
                continue;
            }
            let mut ev = json!({"type": "model_stats", "live": false, "output": n, "tps": num::<f64>(&c, 3)});
            if let Some(pp) = LLAMA_PP.captures_iter(chunk).last() {
                ev["prompt"] = num::<u64>(&pp, 1).into();
            }
            out.push(ev);
            continue;
        }
        if let Some(c) = DONE.captures(line) {
            if suggestion_recent && num::<u64>(&c, 5) <= SUGGEST_MAX {
                continue;
            }
            out.push(json!({"type": "model_stats", "live": false, "prompt": num::<u64>(&c, 1),
                            "cached": num::<u64>(&c, 2), "prompt_secs": num::<f64>(&c, 3),
                            "prompt_tps": num::<u64>(&c, 4), "output": num::<u64>(&c, 5),
                            "tps": num::<f64>(&c, 6), "ttft": num::<f64>(&c, 7)}));
        }
    }
    out
}

/// Free MiB reported when the engine stopped a request for lack of RAM.
pub fn ram_stop(chunk: &str) -> Option<u64> {
    RAM_STOP.captures(chunk).map(|c| num(&c, 1))
}

/// The writing speed of the last reply of at least 30 tokens in the log tail.
pub fn last_tps(tail: &str) -> f64 {
    let mut best = 0.0;
    for c in LAST_TPS.captures_iter(tail) {
        if num::<u64>(&c, 1) >= 30 {
            best = num(&c, 2);
        }
    }
    for c in LLAMA.captures_iter(tail) {
        if num::<u64>(&c, 2) >= 30 {
            best = num(&c, 3);
        }
    }
    best
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_basalt_lines() {
        let log = "live | s0 tg=120/8192 106.4t/s\n\
                   done pp=37000/36000c 2.10s 512t/s tg=880 113.8t/s slot=0 ttft=2.30s\n\
                   live | s1 tg=10/41 90.0t/s\n";
        let ev = stats_events(log, false);
        assert_eq!(ev.len(), 2);
        assert_eq!(ev[0]["tps"], 106.4);
        assert_eq!(ev[1]["output"], 880);
        assert_eq!(ev[1]["ttft"], 2.3);
        assert_eq!(last_tps(log), 113.8);
    }

    #[test]
    fn ignores_prompt_eval_for_output() {
        let log = "prompt eval time = 100.0 ms / 500 tokens ( 0.2 ms per token, 5000 tokens per second)\n\
                   eval time = 2000.0 ms / 200 tokens ( 10 ms per token, 100.0 tokens per second)\n";
        let ev = stats_events(log, false);
        assert_eq!(ev.len(), 1);
        assert_eq!(ev[0]["prompt"], 500);
        assert_eq!(ev[0]["tps"], 100.0);
    }
}
