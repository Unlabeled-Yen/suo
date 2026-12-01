// 麥克風擷取 + 降混單聲道 + 重採樣 16k + RMS 靜音偵測（VAD）
// 跨平台：cpal 走 CoreAudio(Mac) / WASAPI(Win)
//
// 兩種用法：
//   record_until_silence() — 單發（P1 CLI）
//   Recorder               — 持續擷取、可隨時 snapshot（P2 智慧送出引擎）
//                            cpal 在獨立音訊執行緒擷取，轉譯時錄音不中斷

use anyhow::{anyhow, Result};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::SampleFormat;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

struct Shared {
    samples: Arc<Mutex<Vec<f32>>>,
    has_spoken: Arc<AtomicBool>,
    last_voice_ms: Arc<AtomicU64>,
    start: Instant,
    in_rate: u32,
}

/// 建立並啟動麥克風 stream，回傳 stream + 共享狀態。
fn build_stream(silence_rms: f32) -> Result<(cpal::Stream, Shared)> {
    let host = cpal::default_host();
    let device = host
        .default_input_device()
        .ok_or_else(|| anyhow!("找不到輸入裝置（麥克風）"))?;
    let supported = device.default_input_config()?;
    let sample_format = supported.sample_format();
    let channels = supported.channels() as usize;
    let in_rate = supported.sample_rate();
    let config: cpal::StreamConfig = supported.into();

    let samples = Arc::new(Mutex::new(Vec::<f32>::new()));
    let has_spoken = Arc::new(AtomicBool::new(false));
    let last_voice_ms = Arc::new(AtomicU64::new(0));
    let start = Instant::now();

    let push = {
        let samples = samples.clone();
        let has_spoken = has_spoken.clone();
        let last_voice_ms = last_voice_ms.clone();
        move |mono: &[f32]| {
            let mut sum = 0.0f32;
            for &s in mono {
                sum += s * s;
            }
            let rms = (sum / mono.len().max(1) as f32).sqrt();
            if rms > silence_rms {
                has_spoken.store(true, Ordering::Relaxed);
                last_voice_ms.store(start.elapsed().as_millis() as u64, Ordering::Relaxed);
            }
            samples.lock().unwrap().extend_from_slice(mono);
        }
    };

    let err_fn = |e| eprintln!("[audio] stream error: {e}");
    let stream = match sample_format {
        SampleFormat::F32 => {
            let push = push.clone();
            device.build_input_stream(
                config,
                move |data: &[f32], _: &_| push(&downmix(data, channels)),
                err_fn,
                None,
            )?
        }
        SampleFormat::I16 => {
            let push = push.clone();
            device.build_input_stream(
                config,
                move |data: &[i16], _: &_| {
                    let f: Vec<f32> = data.iter().map(|&s| s as f32 / 32768.0).collect();
                    push(&downmix(&f, channels));
                },
                err_fn,
                None,
            )?
        }
        SampleFormat::U16 => {
            let push = push.clone();
            device.build_input_stream(
                config,
                move |data: &[u16], _: &_| {
                    let f: Vec<f32> = data.iter().map(|&s| (s as f32 - 32768.0) / 32768.0).collect();
                    push(&downmix(&f, channels));
                },
                err_fn,
                None,
            )?
        }
        other => return Err(anyhow!("不支援的取樣格式: {other:?}")),
    };
    stream.play()?;

    Ok((
        stream,
        Shared { samples, has_spoken, last_voice_ms, start, in_rate },
    ))
}

/// 持續擷取的錄音器。drop 時自動停止。
/// cpal 在獨立音訊執行緒擷取 → 主執行緒轉譯時錄音不中斷。
pub struct Recorder {
    _stream: cpal::Stream,
    shared: Shared,
}

impl Recorder {
    pub fn start(silence_rms: f32) -> Result<Self> {
        let (stream, shared) = build_stream(silence_rms)?;
        Ok(Self { _stream: stream, shared })
    }
    pub fn has_spoken(&self) -> bool {
        self.shared.has_spoken.load(Ordering::Relaxed)
    }
    pub fn elapsed_ms(&self) -> u64 {
        self.shared.start.elapsed().as_millis() as u64
    }
    pub fn silence_ms(&self) -> u64 {
        self.elapsed_ms()
            .saturating_sub(self.shared.last_voice_ms.load(Ordering::Relaxed))
    }
    /// 目前累積音訊重採樣成 16k mono
    pub fn snapshot_16k(&self) -> Vec<f32> {
        let raw = self.shared.samples.lock().unwrap().clone();
        resample_to_16k(&raw, self.shared.in_rate)
    }

    /// 增量用：取 raw[from..] 重採樣成 16k，回傳 (16k samples, 新的 raw 結束位置)。
    /// 下次傳回傳的結束位置當 from，就只會拿到新講的那一段。
    pub fn snapshot_16k_from(&self, from: usize) -> (Vec<f32>, usize) {
        let guard = self.shared.samples.lock().unwrap();
        let end = guard.len();
        let slice: Vec<f32> = if from < end {
            guard[from..end].to_vec()
        } else {
            Vec::new()
        };
        drop(guard);
        (resample_to_16k(&slice, self.shared.in_rate), end)
    }
}

/// 單發：錄到「講過話之後」靜音超過 silence_ms。回傳 16k mono。
pub fn record_until_silence(silence_ms: u64) -> Result<Vec<f32>> {
    let rec = Recorder::start(0.018)?;
    loop {
        std::thread::sleep(Duration::from_millis(60));
        if rec.has_spoken() && rec.silence_ms() > silence_ms {
            break;
        }
        if rec.elapsed_ms() > 60_000 {
            break;
        }
    }
    Ok(rec.snapshot_16k())
}

fn downmix(interleaved: &[f32], channels: usize) -> Vec<f32> {
    if channels <= 1 {
        return interleaved.to_vec();
    }
    interleaved
        .chunks(channels)
        .map(|frame| frame.iter().sum::<f32>() / channels as f32)
        .collect()
}

/// 線性內插重採樣到 16k（P1/P2 夠用，之後可換 rubato）
fn resample_to_16k(input: &[f32], in_rate: u32) -> Vec<f32> {
    if in_rate == 16000 || input.is_empty() {
        return input.to_vec();
    }
    let ratio = 16000.0 / in_rate as f32;
    let out_len = (input.len() as f32 * ratio) as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let src = i as f32 / ratio;
        let idx = src.floor() as usize;
        let frac = src - idx as f32;
        let a = input.get(idx).copied().unwrap_or(0.0);
        let b = input.get(idx + 1).copied().unwrap_or(a);
        out.push(a + (b - a) * frac);
    }
    out
}
