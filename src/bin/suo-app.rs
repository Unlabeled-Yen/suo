// 梭 (Suo) — 原生選單列 app（P2b）
//
// 100% 原生 Rust，零 WebView：
//   tao        事件迴圈（macOS NSApplication / Windows）
//   tray-icon  系統列圓點（動態變色）
//   global-hotkey  Cmd+Shift+Space
//   suo lib    錄音 / whisper / 智慧送出引擎 / 注入
//
// 流程：按熱鍵 → 引擎在背景執行緒跑（錄音→觸發詞/靜音→注入）。
//        引擎透過 channel 回報狀態，主執行緒更新系統列圓點顏色。
//        錄音中再按一次熱鍵 = 強制送出。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc;
use std::sync::Arc;

use global_hotkey::{
    hotkey::{Code, HotKey, Modifiers},
    GlobalHotKeyEvent, GlobalHotKeyManager,
};
use suo::config::Config;
use suo::engine::{self, State};
use suo::{inject, model, whisper::Transcriber};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tray_icon::{
    menu::{CheckMenuItem, Menu, MenuEvent, MenuItem},
    Icon, TrayIconBuilder,
};

/// 在程式內畫一顆彩色圓點（rgba），免外部 PNG 檔。
fn dot_icon(r: u8, g: u8, b: u8) -> Icon {
    let size = 32usize;
    let mut rgba = vec![0u8; size * size * 4];
    let c = (size as f32 - 1.0) / 2.0;
    let radius = 11.0f32;
    for y in 0..size {
        for x in 0..size {
            let dx = x as f32 - c;
            let dy = y as f32 - c;
            let dist = (dx * dx + dy * dy).sqrt();
            // 抗鋸齒邊緣
            let alpha = ((radius - dist) + 0.5).clamp(0.0, 1.0);
            let i = (y * size + x) * 4;
            rgba[i] = r;
            rgba[i + 1] = g;
            rgba[i + 2] = b;
            rgba[i + 3] = (alpha * 255.0) as u8;
        }
    }
    Icon::from_rgba(rgba, size as u32, size as u32).expect("valid icon")
}

fn icon_for(state: State) -> Icon {
    match state {
        State::Idle => dot_icon(63, 185, 80),         // 綠
        State::Recording => dot_icon(248, 81, 73),    // 紅
        State::Transcribing => dot_icon(210, 153, 34), // 黃
    }
}

enum Msg {
    State(State),
    Done,
}

fn main() {
    let cfg = Arc::new(Config::load_or_default());

    // 首次啟動自動下載模型（各 OS 標準快取夾）
    eprintln!("梭 · 準備模型…");
    let last_pct = std::cell::Cell::new(0u64);
    let model = model::resolve(&|got, total| {
        let pct = if total > 0 { got * 100 / total } else { 0 };
        if pct != last_pct.get() && pct % 5 == 0 {
            eprintln!("  下載模型 {pct}%");
            last_pct.set(pct);
        }
    })
    .expect("取得模型失敗");
    eprintln!("梭 · 載入模型: {}", model.display());
    let transcriber = Arc::new(Transcriber::new(&model.to_string_lossy(), &cfg.glossary).expect("載入模型失敗"));
    eprintln!("就緒。按 Cmd+Shift+Space 開始。");

    // 事件迴圈。macOS：設 Accessory → 不進 Dock（像 Hammerspoon，純選單列 app）
    #[allow(unused_mut)]
    let mut event_loop = EventLoopBuilder::new().build();
    #[cfg(target_os = "macos")]
    {
        use tao::platform::macos::{ActivationPolicy, EventLoopExtMacOS};
        event_loop.set_activation_policy(ActivationPolicy::Accessory);
    }

    // 「整理給 AI」執行期開關（從 config 初始化，選單可切，持久化回 config.json）
    let polish_enabled = Arc::new(AtomicBool::new(cfg.polish_for_ai));

    // 系統列
    let menu = Menu::new();
    let polish_item = CheckMenuItem::new(
        "整理給 AI（去冗餘＋結構化）",
        true,
        polish_enabled.load(Ordering::Relaxed),
        None,
    );
    let quit_item = MenuItem::new("結束 Suo", true, None);
    menu.append(&polish_item).unwrap();
    menu.append(&quit_item).unwrap();
    let tray = TrayIconBuilder::new()
        .with_menu(Box::new(menu))
        .with_tooltip("梭 (Suo) — ⌘⇧Space 錄音")
        .with_icon(icon_for(State::Idle))
        .build()
        .expect("建立系統列失敗");

    // 全域熱鍵
    let hotkey_mgr = GlobalHotKeyManager::new().expect("hotkey manager");
    let hotkey = HotKey::new(Some(Modifiers::SUPER | Modifiers::SHIFT), Code::Space);
    hotkey_mgr.register(hotkey).expect("註冊熱鍵失敗");

    let hotkey_rx = GlobalHotKeyEvent::receiver();
    let menu_rx = MenuEvent::receiver();
    let (state_tx, state_rx) = mpsc::channel::<Msg>();

    // session 狀態
    let active = Arc::new(AtomicBool::new(false));
    let force_stop = Arc::new(AtomicBool::new(false));
    let quit_id = quit_item.id().clone();
    let polish_id = polish_item.id().clone();

    event_loop.run(move |_event, _window, control_flow| {
        *control_flow = ControlFlow::WaitUntil(
            std::time::Instant::now() + std::time::Duration::from_millis(50),
        );

        // 選單事件
        if let Ok(ev) = menu_rx.try_recv() {
            if ev.id == quit_id {
                *control_flow = ControlFlow::Exit;
                return;
            }
            if ev.id == polish_id {
                let now = !polish_enabled.load(Ordering::Relaxed);
                polish_enabled.store(now, Ordering::Relaxed);
                polish_item.set_checked(now);
                Config::persist_polish(now);
            }
        }

        // 熱鍵
        if let Ok(ev) = hotkey_rx.try_recv() {
            if ev.state == global_hotkey::HotKeyState::Pressed {
                if active.load(Ordering::Relaxed) {
                    // 錄音中 → 強制送出
                    force_stop.store(true, Ordering::Relaxed);
                } else {
                    // 啟動一輪 session
                    active.store(true, Ordering::Relaxed);
                    force_stop.store(false, Ordering::Relaxed);
                    let tr = transcriber.clone();
                    let tx = state_tx.clone();
                    let fs = force_stop.clone();
                    let act = active.clone();
                    let cfg = cfg.clone();
                    let polish = polish_enabled.load(Ordering::Relaxed);
                    std::thread::spawn(move || {
                        let on_state = |s: State| {
                            let _ = tx.send(Msg::State(s));
                        };
                        // 增量轉譯綁定 polish：開整理時才走增量（長錄不卡，接縫由 polish 抹平）
                        match engine::run_once(&tr, &cfg, &on_state, &fs, polish) {
                            Ok(Some((mut text, via_trigger))) => {
                                // 「整理給 AI」：注入前先過 LLM（黃點期間）
                                if polish {
                                    let _ = tx.send(Msg::State(State::Transcribing));
                                    text = suo::polish::polish_for_ai(&text, &cfg).unwrap_or(text);
                                }
                                // 只有說了「送出」才按 Enter；靜音自動結束只填字
                                let _ = inject::inject(&text, cfg.should_enter(via_trigger));
                            }
                            Ok(None) => {}
                            Err(e) => eprintln!("[engine] {e}"),
                        }
                        act.store(false, Ordering::Relaxed);
                        let _ = tx.send(Msg::Done);
                    });
                }
            }
        }

        // 引擎狀態 → 更新系統列圓點（必須在主執行緒）
        while let Ok(msg) = state_rx.try_recv() {
            match msg {
                Msg::State(s) => {
                    let _ = tray.set_icon(Some(icon_for(s)));
                }
                Msg::Done => {
                    let _ = tray.set_icon(Some(icon_for(State::Idle)));
                }
            }
        }
    });
}
