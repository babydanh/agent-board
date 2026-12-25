//! While the window is minimized its web view is asked to give memory back.

use std::sync::atomic::{AtomicBool, Ordering};

use tauri::{Manager as _, Window};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL,
    ICoreWebView2_19,
};
use windows_core::Interface as _;

/// Call it when the window changed size: minimizing is one of those changes.
pub fn follow(window: &Window) {
    static LOW: AtomicBool = AtomicBool::new(false);
    let low = window.is_minimized().unwrap_or(false);
    if LOW.swap(low, Ordering::Relaxed) == low {
        return;
    }
    let Some(view) = window.get_webview_window(window.label()) else {
        return;
    };
    let asked = view.with_webview(move |view| {
        if let Err(error) = set(&view.controller(), low) {
            eprintln!("[Orchestra] cannot set the memory level: {error}");
        }
    });
    if let Err(error) = asked {
        eprintln!("[Orchestra] cannot reach the web view: {error}");
    }
}

#[expect(unsafe_code, reason = "WebView2 has no safe call for its memory level")]
fn set(
    controller: &webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2Controller,
    low: bool,
) -> windows_core::Result<()> {
    let level = if low {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW
    } else {
        COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL
    };
    // SAFETY: Tauri runs this on the thread that owns the live controller; the level is a plain value.
    unsafe {
        let view: ICoreWebView2_19 = controller.CoreWebView2()?.cast()?;
        view.SetMemoryUsageTargetLevel(level)
    }
}
