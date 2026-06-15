// 使用者設定：存各 OS 標準設定夾的 config.json，首次自動建預設。
// macOS: ~/Library/Application Support/suo/config.json
// Win:   %APPDATA%\suo\config.json

use anyhow::{anyhow, Result};
use serde::{Deserialize, Serialize};
use std::fs;
use std::path::PathBuf;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct Config {
    /// 停頓多久(ms)就背景轉譯檢查觸發詞
    pub partial_ms: u64,
    /// 徹底靜音多久(ms)保險送出
    pub fallback_ms: u64,
    /// RMS 靜音門檻（越低越靈敏）
    pub silence_rms: f32,
    /// 觸發詞（結尾命中即送，會被去掉）
    pub triggers: Vec<String>,
    /// 注入後是否自動按 Enter
    pub auto_enter: bool,
    /// 是否簡轉繁（whisper 偶爾吐簡體時的保險）
    pub convert_traditional: bool,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            partial_ms: 1200,
            fallback_ms: 4000,
            silence_rms: 0.018,
            triggers: vec![
                "送出給ai".into(),
                "傳送給ai".into(),
                "傳送出去".into(),
                "送出去".into(),
                "傳出去".into(),
                "送出".into(),
                "傳送".into(),
            ],
            auto_enter: true,
            convert_traditional: true,
        }
    }
}

fn config_path() -> Result<PathBuf> {
    let base = dirs::config_dir().ok_or_else(|| anyhow!("找不到設定目錄"))?;
    let dir = base.join("suo");
    fs::create_dir_all(&dir)?;
    Ok(dir.join("config.json"))
}

impl Config {
    /// 載入設定；不存在就寫一份預設並回傳。
    pub fn load_or_default() -> Self {
        match Self::try_load() {
            Ok(c) => c,
            Err(_) => {
                let c = Self::default();
                let _ = c.save();
                c
            }
        }
    }

    fn try_load() -> Result<Self> {
        let path = config_path()?;
        let text = fs::read_to_string(&path)?;
        Ok(serde_json::from_str(&text)?)
    }

    pub fn save(&self) -> Result<()> {
        let path = config_path()?;
        fs::write(&path, serde_json::to_string_pretty(self)?)?;
        Ok(())
    }
}
