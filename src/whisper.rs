// whisper-rs 封裝：內嵌 whisper.cpp，無外部 server / ffmpeg
// 輸入 16k mono f32，輸出文字。
//
// 「準但快」調校：
//   - flash attention：Metal 上免費加速
//   - suppress_nst / suppress_blank：砍幻聽（字幕、無語音雜訊、誤觸發）
//   - 個人詞庫：塞進 initial_prompt，認得使用者常用技術詞
//   - 維持 greedy 解碼（best_of:1）→ 不犧牲速度

use anyhow::Result;
use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

const BASE_PROMPT: &str = "以下是繁體中文的對話，可能夾雜英文技術名詞。";

pub struct Transcriber {
    ctx: WhisperContext,
    base_prompt: String,
}

impl Transcriber {
    pub fn new(model_path: &str, glossary: &[String]) -> Result<Self> {
        let mut cparams = WhisperContextParameters::default();
        cparams.flash_attn(true); // Metal 免費加速
        let ctx = WhisperContext::new_with_params(model_path, cparams)?;

        let base_prompt = if glossary.is_empty() {
            BASE_PROMPT.to_string()
        } else {
            format!("{BASE_PROMPT} 常用詞：{}。", glossary.join("、"))
        };
        Ok(Self { ctx, base_prompt })
    }

    pub fn transcribe(&self, samples: &[f32]) -> Result<String> {
        self.run(samples, &self.base_prompt)
    }

    /// 增量用：把前面已轉好的文字尾段當 context 餵 whisper，提升跨段接續準度。
    pub fn transcribe_with_context(&self, samples: &[f32], context: &str) -> Result<String> {
        let ctx = context.trim();
        if ctx.is_empty() {
            return self.run(samples, &self.base_prompt);
        }
        let tail: String = ctx.chars().rev().take(150).collect::<Vec<_>>().into_iter().rev().collect();
        let prompt = format!("{} {tail}", self.base_prompt);
        self.run(samples, &prompt)
    }

    fn run(&self, samples: &[f32], initial_prompt: &str) -> Result<String> {
        let mut state = self.ctx.create_state()?;
        let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
        params.set_language(Some("zh"));
        params.set_initial_prompt(initial_prompt);
        params.set_suppress_nst(true); // 砍非語音 token（幻聽、字幕、雜訊）
        params.set_suppress_blank(true);
        params.set_print_progress(false);
        params.set_print_special(false);
        params.set_print_realtime(false);
        params.set_print_timestamps(false);
        params.set_n_threads(8);

        state.full(params, samples)?;

        let n = state.full_n_segments();
        let mut out = String::new();
        for i in 0..n {
            if let Some(seg) = state.get_segment(i) {
                out.push_str(&seg.to_str_lossy()?);
            }
        }
        Ok(out.trim().to_string())
    }
}
