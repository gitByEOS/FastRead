// 读系统当前选中文本：模拟复制 → 读剪贴板 → 还原
// mac 模拟 Cmd+C 需辅助功能权限；Win 模拟 Ctrl+C

use anyhow::{bail, Context, Result};
use arboard::Clipboard;
use std::thread;
use std::time::{Duration, Instant};

const COPY_WAIT: Duration = Duration::from_millis(80);
const POLL_INTERVAL: Duration = Duration::from_millis(30);
const POLL_TIMEOUT: Duration = Duration::from_millis(500);

/// 直接读取当前剪贴板文本（不模拟复制）
pub fn get_clipboard_text() -> Result<Option<String>> {
    let mut clipboard = Clipboard::new().context("无法访问剪贴板")?;
    match clipboard.get_text() {
        Ok(text) if !text.trim().is_empty() => Ok(Some(text)),
        Ok(_) => Ok(None),
        Err(_) => Ok(None),
    }
}

/// 返回当前选中文本，无选中或读不到返回 None
pub fn get_selected_text() -> Result<Option<String>> {
    #[cfg(target_os = "macos")]
    {
        if !is_accessibility_granted() {
            bail!("未开启辅助功能权限，无法朗读选中文字");
        }
    }

    let mut clipboard = Clipboard::new().context("无法访问剪贴板")?;
    let backup = clipboard.get_text().ok();

    // 清空后再复制，便于判断是否真正拷到选中内容
    let _ = clipboard.set_text("");
    thread::sleep(COPY_WAIT);

    simulate_copy().context("无法获取选中文字，请确认已开启辅助功能")?;

    let text = poll_clipboard_text(&mut clipboard)?;
    restore_clipboard(&mut clipboard, backup.as_deref());

    Ok(text.filter(|s| !s.trim().is_empty()))
}

fn poll_clipboard_text(clipboard: &mut Clipboard) -> Result<Option<String>> {
    let deadline = Instant::now() + POLL_TIMEOUT;
    while Instant::now() < deadline {
        if let Ok(text) = clipboard.get_text() {
            if !text.is_empty() {
                return Ok(Some(text));
            }
        }
        thread::sleep(POLL_INTERVAL);
    }
    Ok(None)
}

fn restore_clipboard(clipboard: &mut Clipboard, backup: Option<&str>) {
    match backup {
        Some(text) => {
            let _ = clipboard.set_text(text);
        }
        None => {
            let _ = clipboard.clear();
        }
    }
}

fn simulate_copy() -> Result<()> {
    use enigo::{
        Direction::{Click, Press, Release},
        Enigo, Key, Keyboard, Settings,
    };

    let mut enigo = Enigo::new(&Settings::default()).context("无法模拟按键")?;
    #[cfg(target_os = "macos")]
    let modifier = Key::Meta;
    #[cfg(not(target_os = "macos"))]
    let modifier = Key::Control;

    enigo.key(modifier, Press)?;
    enigo.key(Key::Unicode('c'), Click)?;
    enigo.key(modifier, Release)?;
    Ok(())
}

/// 是否已获得模拟按键所需权限（mac 为辅助功能）
pub fn is_accessibility_granted() -> bool {
    #[cfg(target_os = "macos")]
    {
        return unsafe { ax_is_process_trusted() != 0 };
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// 触发系统授权弹窗（仅 mac），返回是否已授权
pub fn prompt_accessibility() -> bool {
    #[cfg(target_os = "macos")]
    {
        return unsafe { ax_is_process_trusted_with_prompt() != 0 };
    }
    #[cfg(not(target_os = "macos"))]
    {
        true
    }
}

/// 打开系统辅助功能设置页
pub fn open_accessibility_settings() -> Result<()> {
    #[cfg(target_os = "macos")]
    {
        let _ = prompt_accessibility();
        std::process::Command::new("open")
            .arg("x-apple.systempreferences:com.apple.preference.security?Privacy_Accessibility")
            .spawn()?;
        return Ok(());
    }
    #[cfg(target_os = "windows")]
    {
        return Ok(());
    }
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    {
        Ok(())
    }
}

pub fn is_macos() -> bool {
    cfg!(target_os = "macos")
}

#[cfg(target_os = "macos")]
mod mac {
    use core_foundation::base::TCFType;
    use core_foundation::boolean::CFBoolean;
    use core_foundation::dictionary::CFDictionary;
    use core_foundation::string::CFString;
    use std::os::raw::c_void;

    type Boolean = u8;

    #[link(name = "ApplicationServices", kind = "framework")]
    extern "C" {
        fn AXIsProcessTrusted() -> Boolean;
        fn AXIsProcessTrustedWithOptions(options: *const c_void) -> Boolean;
    }

    pub(super) unsafe fn check_trusted() -> Boolean {
        AXIsProcessTrusted()
    }

    pub(super) unsafe fn check_trusted_with_prompt() -> Boolean {
        let key = CFString::new("AXTrustedCheckOptionPrompt");
        let val = CFBoolean::true_value();
        let dict = CFDictionary::from_CFType_pairs(&[(key.as_CFType(), val.as_CFType())]);
        AXIsProcessTrustedWithOptions(dict.as_concrete_TypeRef() as *const c_void)
    }
}

#[cfg(target_os = "macos")]
unsafe fn ax_is_process_trusted() -> u8 {
    mac::check_trusted()
}

#[cfg(target_os = "macos")]
unsafe fn ax_is_process_trusted_with_prompt() -> u8 {
    mac::check_trusted_with_prompt()
}
