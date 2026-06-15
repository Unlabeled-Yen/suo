// 鍵盤注入：把文字打進目前 focus 的 app + 按 Enter
// 跨平台：enigo 走各 OS 原生事件（Mac CGEvent / Win SendInput）

use anyhow::{anyhow, Result};
use enigo::{Direction, Enigo, Key, Keyboard, Settings};
use std::time::Duration;

pub fn inject(text: &str, auto_enter: bool) -> Result<()> {
    if text.trim().is_empty() {
        return Ok(());
    }
    let mut enigo = Enigo::new(&Settings::default()).map_err(|e| anyhow!("enigo init: {e}"))?;
    enigo.text(text).map_err(|e| anyhow!("type: {e}"))?;
    if auto_enter {
        std::thread::sleep(Duration::from_millis(80));
        enigo
            .key(Key::Return, Direction::Click)
            .map_err(|e| anyhow!("return: {e}"))?;
    }
    Ok(())
}
