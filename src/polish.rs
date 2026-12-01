// 「整理給 AI」：把口語逐字稿整理成 context-engineering 友善的結構化文字。
//
// 可插拔後端（config.polish_backend）：
//   "claude-cli" — 本機 Claude Code CLI（吃訂閱，免 key）
//   "api"        — OpenAI 相容 API（貼 key 即用；也可指本機 ollama）
//   "local"      — 內嵌本機 LLM（尚未實作，fallback 到 claude-cli/原文）
//
// 任一後端失敗都回原文（優雅降級，永不擋注入）。

use crate::config::Config;
use anyhow::Result;
use std::path::PathBuf;
use std::process::Command;

const SYSTEM: &str = "\
你是一個把『口語逐字稿』整理成『餵給 AI 的高品質 context』的編輯器。\n\
規則：\n\
1. 去掉口語冗餘（嗯、那個、就是說、然後然後、重複、自我修正的廢句）。\n\
2. 保留所有有意義的資訊與意圖，不要自行增刪內容、不要回答或評論。\n\
3. 整理段落結構：相關內容歸段；有並列項就用條列；有先後/因果就理清順序。\n\
4. 若內容本身是一個要給 AI 的指令或問題，輸出成清晰、無歧義、結構化的 prompt。\n\
5. 維持原語言（繁體中文為主，技術詞保留英文）。\n\
6. 只輸出整理後的文字本身，不要任何前言、解釋、或 markdown 程式碼框。";

/// 整理逐字稿。依 config.polish_backend 分派；失敗回原文。
pub fn polish_for_ai(text: &str, cfg: &Config) -> Result<String> {
    let result = match cfg.polish_backend.as_str() {
        "api" => via_api(text, cfg),
        "local" => via_local(text, cfg),
        _ => via_claude_cli(text), // "claude-cli"（預設）
    };
    Ok(result.unwrap_or_else(|_| text.to_string()))
}

// ----------------------------------------------------------------------------
// 後端 1：claude CLI（吃訂閱）
// ----------------------------------------------------------------------------
fn claude_bin() -> PathBuf {
    if let Some(home) = dirs::home_dir() {
        let p = home.join(".local/bin/claude");
        if p.exists() {
            return p;
        }
    }
    PathBuf::from("claude")
}

fn via_claude_cli(text: &str) -> Result<String> {
    let bin = claude_bin();
    let prompt = format!("{SYSTEM}\n\n----- 逐字稿 -----\n{text}");
    let dir = bin.parent().map(|p| p.to_string_lossy().to_string()).unwrap_or_default();
    let path_env = format!("{dir}:{}", std::env::var("PATH").unwrap_or_default());

    let out = Command::new(&bin)
        .args(["--model", "sonnet", "--setting-sources", "", "--output-format", "text", "-p", &prompt])
        .current_dir(std::env::temp_dir())
        .env("PATH", path_env)
        .output()?;
    if !out.status.success() {
        anyhow::bail!("claude cli failed");
    }
    let cleaned = String::from_utf8_lossy(&out.stdout).trim().to_string();
    if cleaned.is_empty() {
        anyhow::bail!("empty");
    }
    Ok(cleaned)
}

// ----------------------------------------------------------------------------
// 後端 2：OpenAI 相容 API（貼 key 即用；也吃 ollama / OpenRouter / Groq…）
// ----------------------------------------------------------------------------
fn via_api(text: &str, cfg: &Config) -> Result<String> {
    if cfg.api_key.trim().is_empty() && !cfg.api_base_url.contains("localhost") {
        anyhow::bail!("api_key 未設定");
    }
    let url = format!("{}/chat/completions", cfg.api_base_url.trim_end_matches('/'));
    let body = serde_json::json!({
        "model": cfg.api_model,
        "temperature": 0.3,
        "messages": [
            { "role": "system", "content": SYSTEM },
            { "role": "user", "content": text }
        ]
    });

    let resp = ureq::post(&url)
        .header("Authorization", &format!("Bearer {}", cfg.api_key))
        .header("Content-Type", "application/json")
        .send_json(&body)?;
    let json: serde_json::Value = resp.into_body().read_json()?;
    let content = json["choices"][0]["message"]["content"]
        .as_str()
        .unwrap_or("")
        .trim()
        .to_string();
    if content.is_empty() {
        anyhow::bail!("api 回應為空");
    }
    Ok(content)
}

// ----------------------------------------------------------------------------
// 後端 3：內嵌本機 LLM（llama.cpp）—— 尚未實作
// ----------------------------------------------------------------------------
fn via_local(text: &str, _cfg: &Config) -> Result<String> {
    // TODO: llama-cpp-2 + 小型 instruct 模型（自動下載，同 whisper 模式）
    // 暫時 fallback：有 claude CLI 就用它，否則回原文。
    eprintln!("[polish] local LLM 後端尚未實作，fallback claude-cli");
    via_claude_cli(text)
}
