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
    /// 何時結束錄音：
    ///   "auto"   — 靜音 fallback_ms 或說觸發詞就結束（預設，適合短指令）
    ///   "manual" — 只有說觸發詞（送出）或再按一次熱鍵才結束；停頓多久都不切（適合長篇口述）
    pub end_mode: String,
    /// 觸發詞（結尾命中即送，會被去掉）
    pub triggers: Vec<String>,
    /// 個人詞庫：你常講的技術詞/人名/產品名。會餵給 whisper，提升這些詞的辨識率。
    pub glossary: Vec<String>,
    /// 何時自動按 Enter 送出：
    ///   "on_trigger" — 只有說了觸發詞（送出）才按 Enter；靜音自動結束只填字不送（預設）
    ///   "always"     — 一律按 Enter
    ///   "never"      — 一律不按，只填字
    pub enter_mode: String,
    /// 是否簡轉繁（whisper 偶爾吐簡體時的保險）
    pub convert_traditional: bool,
    /// 「整理給 AI」模式：注入前先用 LLM 去冗餘＋結構化（context-engineering 格式）。
    /// 透過選單列右鍵切換。實際走哪個 LLM 由 polish_backend 決定。
    pub polish_for_ai: bool,

    /// 整理後端：
    ///   "claude-cli" — 本機 Claude Code CLI（吃訂閱，免 API key；需裝 claude）
    ///   "api"        — OpenAI 相容 API（貼 api_key 即用；也可指 ollama 等本機 server）
    ///   "local"      — 內嵌本機 LLM（零依賴；尚未實作，會 fallback）
    pub polish_backend: String,
    /// api 後端設定（polish_backend = "api" 時用）。base_url 用 OpenAI 相容端點：
    ///   OpenAI:     https://api.openai.com/v1
    ///   本機 ollama: http://localhost:11434/v1
    ///   OpenRouter: https://openrouter.ai/api/v1
    pub api_base_url: String,
    pub api_key: String,
    pub api_model: String,
}

impl Default for Config {
    fn default() -> Self {
        Self {
            partial_ms: 1200,
            fallback_ms: 4000,
            silence_rms: 0.018,
            end_mode: "auto".into(),
            triggers: vec![
                "送出給ai".into(),
                "傳送給ai".into(),
                "傳送出去".into(),
                "送出去".into(),
                "傳出去".into(),
                "送出".into(),
                "傳送".into(),
            ],
            glossary: vec![], // 例：["Duffy", "yen-hub", "cpal", "Claude Code"]
            enter_mode: "on_trigger".into(),
            convert_traditional: true,
            polish_for_ai: false,
            polish_backend: "claude-cli".into(),
            api_base_url: "https://api.openai.com/v1".into(),
            api_key: String::new(),
            api_model: "gpt-4o-mini".into(),
        }
    }
}

impl Config {
    /// 依「是否經由觸發詞送出」決定要不要按 Enter。
    pub fn should_enter(&self, via_trigger: bool) -> bool {
        match self.enter_mode.as_str() {
            "always" => true,
            "never" => false,
            _ => via_trigger, // "on_trigger"（預設）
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

    /// 切換「整理給 AI」並持久化（讀現有設定→改單欄→存，不動其他欄）。
    pub fn persist_polish(enabled: bool) {
        let mut c = Self::load_or_default();
        c.polish_for_ai = enabled;
        let _ = c.save();
    }
}
