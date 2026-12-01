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
const MAX_RECORDING_MS: u64 = 300_000; // manual 模式安全上限：5 分鐘強制結束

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
fn finalize_text(cfg: &Config, text: String) -> Option<String> {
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
}

/// 回傳 (整理後文字, 是否經由觸發詞送出)。
/// via_trigger=true → 使用者明確說了「送出」；false → 靜音自動結束 / 強制送出。
/// incremental=true（綁定「整理給 AI」模式）→ 每次只轉新音訊、累積，長錄不卡。
pub fn run_once<F: Fn(State)>(
    transcriber: &Transcriber,
    cfg: &Config,
    on_state: &F,
    force_stop: &AtomicBool,
    incremental: bool,
) -> Result<Option<(String, bool)>> {
    if incremental {
        run_incremental(transcriber, cfg, on_state, force_stop)
    } else {
        run_full(transcriber, cfg, on_state, force_stop)
    }
}

/// 全量：每次停頓重轉整段。短指令快又準（預設）。
fn run_full<F: Fn(State)>(
    transcriber: &Transcriber,
    cfg: &Config,
    on_state: &F,
    force_stop: &AtomicBool,
) -> Result<Option<(String, bool)>> {
    let finalize = |text: String| finalize_text(cfg, text);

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
            let hit = detect_trigger(&text, &cfg.triggers);
            let via = hit.is_some();
            let out = hit.unwrap_or(text);
            return Ok(finalize(out).map(|t| (t, via)));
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
                return Ok(finalize(cleaned).map(|t| (t, true))); // 觸發詞 → 會按 Enter
            } else if !text.is_empty() {
                pending = Some(text);
            }
        }

        // manual 模式：不靠靜音結束（只認觸發詞/熱鍵），但有 5 分安全上限
        if cfg.end_mode == "manual" {
            if rec.elapsed_ms() > MAX_RECORDING_MS {
                on_state(State::Idle);
                return Ok(pending.take().and_then(finalize).map(|t| (t, false)));
            }
            continue;
        }

        // auto 模式：已處理過此停頓 → 等「徹底靜音保險送出」或「你又開口」
        if silence > cfg.fallback_ms {
            on_state(State::Idle);
            // 靜音自動結束 → 只填字不送（via_trigger=false）
            return Ok(pending.take().and_then(finalize).map(|t| (t, false)));
        }
    }
}

/// 增量：每次停頓只轉「上次之後的新音訊」，累積成全文。長錄不卡。
/// 接縫由「整理給 AI」抹平（兩者綁定使用）。
fn run_incremental<F: Fn(State)>(
    transcriber: &Transcriber,
    cfg: &Config,
    on_state: &F,
    force_stop: &AtomicBool,
) -> Result<Option<(String, bool)>> {
    const MIN_SLICE: usize = 4000; // 16k 下約 0.25 秒，太短的不轉

    let rec = Recorder::start(cfg.silence_rms)?;
    on_state(State::Recording);

    let mut consumed = 0usize; // 已轉譯到的 raw 位置
    let mut acc = String::new(); // 累積全文
    let mut pause_handled = false;

    // 轉新音訊片段、接到 acc。回傳 Some(true) 表片段含觸發詞（acc 已含去詞後內容）。
    let transcribe_new =
        |rec: &Recorder, consumed: &mut usize, acc: &mut String| -> Result<bool> {
            let (slice, end) = rec.snapshot_16k_from(*consumed);
            *consumed = end;
            if slice.len() < MIN_SLICE {
                return Ok(false);
            }
            let piece = transcriber.transcribe_with_context(&slice, acc)?;
            let piece = piece.trim();
            if piece.is_empty() {
                return Ok(false);
            }
            if let Some(stripped) = detect_trigger(piece, &cfg.triggers) {
                acc.push_str(&stripped);
                Ok(true)
            } else {
                acc.push_str(piece);
                Ok(false)
            }
        };

    loop {
        std::thread::sleep(Duration::from_millis(80));

        if force_stop.load(Ordering::Relaxed) {
            on_state(State::Transcribing);
            let _ = transcribe_new(&rec, &mut consumed, &mut acc)?;
            on_state(State::Idle);
            // 強制送：看全文結尾是否觸發詞決定 via
            let hit = detect_trigger(&acc, &cfg.triggers);
            let via = hit.is_some();
            let out = hit.unwrap_or_else(|| acc.clone());
            return Ok(finalize_text(cfg, out).map(|t| (t, via)));
        }

        if !rec.has_spoken() {
            if rec.elapsed_ms() > NEVER_SPOKE_TIMEOUT_MS {
                on_state(State::Idle);
                return Ok(None);
            }
            continue;
        }

        let silence = rec.silence_ms();
        if silence < cfg.partial_ms {
            pause_handled = false;
            continue;
        }

        if !pause_handled {
            pause_handled = true;
            on_state(State::Transcribing);
            let triggered = transcribe_new(&rec, &mut consumed, &mut acc)?;
            on_state(State::Recording);
            if triggered {
                on_state(State::Idle);
                return Ok(finalize_text(cfg, acc).map(|t| (t, true)));
            }
        }

        // manual 模式：不靠靜音結束（只認觸發詞/熱鍵），5 分安全上限
        if cfg.end_mode == "manual" {
            if rec.elapsed_ms() > MAX_RECORDING_MS {
                on_state(State::Idle);
                return Ok(finalize_text(cfg, acc).map(|t| (t, false)));
            }
            continue;
        }

        if silence > cfg.fallback_ms {
            on_state(State::Idle);
            return Ok(finalize_text(cfg, acc).map(|t| (t, false)));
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
