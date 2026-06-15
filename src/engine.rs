// 智慧送出狀態機（移植自原型 main.js，改寫成 Rust）
//
// 規則：
//   - 停頓 >PARTIAL_MS → 背景轉譯一次，檢查結尾觸發詞
//   - 結尾是觸發詞（送出/傳送/…）→ 去掉觸發詞 → 注入
//   - 否則記著 pending；繼續講就被新的覆蓋
//   - 徹底靜音 >FALLBACK_MS → 保險送出 pending
//
// cpal 在獨立音訊執行緒擷取，轉譯時錄音不中斷（比 JS 版更乾淨，不掉音訊）。

use crate::audio::Recorder;
use crate::config::Config;
use crate::convert;
use crate::whisper::Transcriber;
use anyhow::Result;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

const NEVER_SPOKE_TIMEOUT_MS: u64 = 8000; // 按了熱鍵但一直沒講話就放棄

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum State {
    Idle,
    Recording,
    Transcribing,
}

/// 去掉尾端標點
fn strip_tail_punct(s: &str) -> &str {
    s.trim_end_matches(|c: char| {
        matches!(c, '，' | '。' | '、' | '？' | '！' | ',' | '.' | '!' | '?' | ' ' | '\n')
    })
}

/// 偵測結尾觸發詞。回傳 Some(去掉觸發詞後的內容) 或 None。
fn detect_trigger(text: &str, triggers: &[String]) -> Option<String> {
    let tail = strip_tail_punct(text);
    let lower = tail.to_lowercase();
    for t in triggers {
        let t = t.as_str();
        if lower.ends_with(t) {
            // 從原文（保留大小寫）砍掉尾端 t.chars().count() 個字
            let keep = tail.chars().count().saturating_sub(t.chars().count());
            let cleaned: String = tail.chars().take(keep).collect();
            return Some(strip_tail_punct(&cleaned).trim().to_string());
        }
    }
    None
}

/// 跑一輪智慧送出：錄音 → 偵測觸發詞/靜音 → 回傳要注入的文字（或 None）。
/// on_state 回呼讓外層（CLI/tray）即時更新狀態顯示。
/// force_stop：外部（再按一次熱鍵）設 true → 立刻轉譯目前 buffer 並送出。
pub fn run_once<F: Fn(State)>(
    transcriber: &Transcriber,
    cfg: &Config,
    on_state: &F,
    force_stop: &AtomicBool,
) -> Result<Option<String>> {
    let finalize = |text: String| -> Option<String> {
        let t = if cfg.convert_traditional {
            convert::to_traditional(&text)
        } else {
            text
        };
        let t = t.trim().to_string();
        if t.is_empty() {
            None
        } else {
            Some(t)
        }
    };

    let rec = Recorder::start(cfg.silence_rms)?;
    on_state(State::Recording);

    let mut pending: Option<String> = None;
    let mut pause_handled = false; // 這個停頓是否已轉譯過（每個停頓只轉一次）

    loop {
        std::thread::sleep(Duration::from_millis(80));

        // 強制送出（再按一次熱鍵）：轉譯目前所有音訊、去掉觸發詞、送
        if force_stop.load(Ordering::Relaxed) {
            on_state(State::Transcribing);
            let text = transcriber.transcribe(&rec.snapshot_16k())?;
            on_state(State::Idle);
            let out = detect_trigger(&text, &cfg.triggers).unwrap_or(text);
            return Ok(finalize(out));
        }

        if !rec.has_spoken() {
            if rec.elapsed_ms() > NEVER_SPOKE_TIMEOUT_MS {
                on_state(State::Idle);
                return Ok(None);
            }
            continue;
        }

        let silence = rec.silence_ms();

        // 還在講話（或剛開口接續）→ 重置，下個停頓重新轉譯
        if silence < cfg.partial_ms {
            pause_handled = false;
            continue;
        }

        // 進入停頓：只在「這個停頓第一次」轉譯，檢查觸發詞
        if !pause_handled {
            pause_handled = true;
            on_state(State::Transcribing);
            let text = transcriber.transcribe(&rec.snapshot_16k())?;
            on_state(State::Recording);

            if let Some(cleaned) = detect_trigger(&text, &cfg.triggers) {
                on_state(State::Idle);
                return Ok(finalize(cleaned));
            } else if !text.is_empty() {
                pending = Some(text);
            }
        }

        // 已處理過此停頓 → 等「徹底靜音保險送出」或「你又開口」
        if silence > cfg.fallback_ms {
            on_state(State::Idle);
            return Ok(pending.take().and_then(finalize));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn trigger_strip() {
        let tg: Vec<String> = vec!["送出去".into(), "送出".into(), "傳送".into()];
        assert_eq!(detect_trigger("幫我看這個檔案送出", &tg).as_deref(), Some("幫我看這個檔案"));
        assert_eq!(detect_trigger("幫我看這個檔案，送出。", &tg).as_deref(), Some("幫我看這個檔案"));
        assert_eq!(detect_trigger("今天天氣如何", &tg).as_deref(), None);
        assert_eq!(detect_trigger("送出", &tg).as_deref(), Some(""));
    }
}
