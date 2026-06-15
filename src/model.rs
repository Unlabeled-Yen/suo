// 模型管理：自動找各 OS 標準快取夾，缺模型就下載 + SHA256 校驗。
// 拿掉「寫死路徑」依賴 —— 任何人下載 Suo 都能用。

use anyhow::{anyhow, bail, Result};
use sha2::{Digest, Sha256};
use std::fs;
use std::io::{Read, Write};
use std::path::PathBuf;

/// 內建模型登錄。預設 small（速度/精度甜蜜點）。
pub struct ModelInfo {
    pub name: &'static str,
    pub file: &'static str,
    pub url: &'static str,
    pub sha256: &'static str,
    pub size: u64,
}

pub const SMALL: ModelInfo = ModelInfo {
    name: "small",
    file: "ggml-small.bin",
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.bin",
    sha256: "1be3a9b2063867b937e64e2ec7483364a79917e157fa98c5d94b5c1fffea987b",
    size: 487601967,
};

fn model_dir() -> Result<PathBuf> {
    let base = dirs::cache_dir().ok_or_else(|| anyhow!("找不到快取目錄"))?;
    let dir = base.join("suo").join("models");
    fs::create_dir_all(&dir)?;
    Ok(dir)
}

fn sha256_file(path: &PathBuf) -> Result<String> {
    let mut f = fs::File::open(path)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1 << 16];
    loop {
        let n = f.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    Ok(hex(&hasher.finalize()))
}

fn hex(bytes: &[u8]) -> String {
    bytes.iter().map(|b| format!("{b:02x}")).collect()
}

/// 確保模型在本機；缺或損壞就下載。回傳模型檔路徑。
/// progress(downloaded, total) 讓外層顯示進度。
pub fn ensure<F: Fn(u64, u64)>(info: &ModelInfo, progress: &F) -> Result<PathBuf> {
    let path = model_dir()?.join(info.file);

    // 已存在且 SHA 對 → 直接用
    if path.exists() {
        if let Ok(meta) = fs::metadata(&path) {
            if meta.len() == info.size && sha256_file(&path)? == info.sha256 {
                return Ok(path);
            }
        }
        // 壞檔，刪掉重抓
        let _ = fs::remove_file(&path);
    }

    // 下載到 .part 再 rename（避免半截檔被當成功）
    let part = path.with_extension("part");
    let mut res = ureq::get(info.url)
        .call()
        .map_err(|e| anyhow!("下載失敗: {e}"))?;
    let total: u64 = res
        .headers()
        .get("content-length")
        .and_then(|v| v.to_str().ok())
        .and_then(|s| s.parse().ok())
        .unwrap_or(info.size);

    let mut reader = res.body_mut().as_reader();
    let mut out = fs::File::create(&part)?;
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 1 << 16];
    let mut got: u64 = 0;
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        out.write_all(&buf[..n])?;
        hasher.update(&buf[..n]);
        got += n as u64;
        progress(got, total);
    }
    out.flush()?;
    drop(out);

    let digest = hex(&hasher.finalize());
    if digest != info.sha256 {
        let _ = fs::remove_file(&part);
        bail!("SHA256 不符（下載損壞）：expected {} got {}", info.sha256, digest);
    }
    fs::rename(&part, &path)?;
    Ok(path)
}

/// 解析模型路徑：環境變數 SUO_MODEL 優先（開發用），否則確保預設模型在快取夾。
pub fn resolve<F: Fn(u64, u64)>(progress: &F) -> Result<PathBuf> {
    if let Ok(p) = std::env::var("SUO_MODEL") {
        let pb = PathBuf::from(p);
        if pb.exists() {
            return Ok(pb);
        }
    }
    ensure(&SMALL, progress)
}
