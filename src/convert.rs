// 簡轉繁（台灣正體）—— 純 Rust zhconv，免 C++ opencc，跨平台無痛。
// whisper prompt 多數時候已吐繁體；這是「偶爾滑成簡體」時的保險。

use zhconv::{zhconv, Variant};

pub fn to_traditional(text: &str) -> String {
    zhconv(text, Variant::ZhTW)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn simp_to_trad_tw() {
        // 主要目標：消除簡體；常見台灣詞（電腦/軟體）也轉
        assert_eq!(to_traditional("我用电脑写软件"), "我用電腦寫軟體");
        assert_eq!(to_traditional("这个需要优化"), "這個需要優化");
        assert_eq!(to_traditional("已经是繁體"), "已經是繁體");
    }
}
