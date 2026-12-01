// 梭 (Suo) — P1 CLI：驗證 cpal 錄音 → whisper-rs 轉譯 → enigo 注入 全鏈
//
// 用法：
//   suo [模型路徑] [--inject]
//   - 模型路徑省略時用 SUO_MODEL 環境變數，再省略用內建預設
//   - --inject：把結果打進「3 秒後你切過去的那個 app」（測試用）

use anyhow::Result;
use std::time::Duration;
use suo::{audio, config::Config, engine, inject, model, whisper};

const SILENCE_MS: u64 = 1500;

fn main() -> Result<()> {
    let args: Vec<String> = std::env::args().collect();
    let do_inject = args.iter().any(|a| a == "--inject");
    let cfg = Config::load_or_default();

    // 模型：.bin 引數 > SUO_MODEL > 自動下載到快取夾
    let model_path = if let Some(p) = args.iter().skip(1).find(|a| a.ends_with(".bin")) {
        std::path::PathBuf::from(p)
    } else {
        let last = std::cell::Cell::new(0u64);
        model::resolve(&|got, total| {
            let pct = if total > 0 { got * 100 / total } else { 0 };
            if pct != last.get() && pct % 5 == 0 {
                eprintln!("  下載模型 {pct}%");
                last.set(pct);
            }
        })?
    };

    eprintln!("梭 · 載入模型: {}", model_path.display());
    let t0 = std::time::Instant::now();
    let transcriber = whisper::Transcriber::new(&model_path.to_string_lossy(), &cfg.glossary)?;
    eprintln!("模型載入完成 ({} ms)", t0.elapsed().as_millis());

    // --smart：跑智慧送出引擎（停頓偵測 + 觸發詞「送出」 + 靜音保險）
    if args.iter().any(|a| a == "--smart") {
        eprintln!("\n🎤 智慧送出模式：講話，說「送出」即送，或靜音 4 秒自動送…");
        let stop = std::sync::atomic::AtomicBool::new(false);
        let text = engine::run_once(&transcriber, &cfg, &|s| eprintln!("  [{s:?}]"), &stop, cfg.polish_for_ai)?;
        match text {
            Some((mut t, via_trigger)) => {
                if cfg.polish_for_ai {
                    eprintln!("  [整理給 AI…]");
                    t = suo::polish::polish_for_ai(&t, &cfg).unwrap_or(t);
                }
                println!("📝 {t}");
                if do_inject && !t.is_empty() {
                    eprintln!("3 秒後注入，快切到目標 app…");
                    std::thread::sleep(Duration::from_secs(3));
                    inject::inject(&t, cfg.should_enter(via_trigger))?;
                    eprintln!("已注入。");
                }
            }
            None => eprintln!("（沒有內容）"),
        }
        return Ok(());
    }

    // --wav <file>：跳過麥克風，直接轉譯一個 16k mono wav（測試/CI 用）
    if let Some(pos) = args.iter().position(|a| a == "--wav") {
        let wav = args.get(pos + 1).cloned().expect("--wav 後面要接檔案路徑");
        let samples = read_wav_16k_mono(&wav)?;
        eprintln!("讀入 {} samples，轉譯…", samples.len());
        let t = std::time::Instant::now();
        let text = transcriber.transcribe(&samples)?;
        eprintln!("轉譯完成 ({} ms)\n", t.elapsed().as_millis());
        println!("📝 {text}");
        return Ok(());
    }

    eprintln!("\n🎤 開始講話…（靜音 {SILENCE_MS}ms 後自動結束）");
    let rec_start = std::time::Instant::now();
    let samples = audio::record_until_silence(SILENCE_MS)?;
    let secs = samples.len() as f32 / 16000.0;
    eprintln!("錄到 {:.1}s 音訊（{} samples），開始轉譯…", secs, samples.len());

    let tr_start = std::time::Instant::now();
    let text = transcriber.transcribe(&samples)?;
    eprintln!(
        "轉譯完成 ({} ms)。錄音→文字總計 {} ms\n",
        tr_start.elapsed().as_millis(),
        rec_start.elapsed().as_millis()
    );

    println!("📝 {text}");

    if do_inject && !text.is_empty() {
        eprintln!("\n3 秒後注入到目前 focus 的 app，快切過去…");
        std::thread::sleep(Duration::from_secs(3));
        inject::inject(&text, cfg.should_enter(false))?;
        eprintln!("已注入。");
    }

    Ok(())
}

/// 讀 16k mono wav（pcm_s16le 或 f32）成 f32。測試/CI 用。
fn read_wav_16k_mono(path: &str) -> Result<Vec<f32>> {
    let mut reader = hound::WavReader::open(path)?;
    let spec = reader.spec();
    let samples: Vec<f32> = match spec.sample_format {
        hound::SampleFormat::Int => reader
            .samples::<i16>()
            .filter_map(|s| s.ok())
            .map(|s| s as f32 / 32768.0)
            .collect(),
        hound::SampleFormat::Float => reader.samples::<f32>().filter_map(|s| s.ok()).collect(),
    };
    Ok(samples)
}
