//! 系统标题栏壳层：按前端主题设置 Windows 11 标题栏底色与文字色。
//! Windows 10 不支持该 DWM 属性，调用失败时保持系统亮/暗色，不视为错误。
//! 非 Windows 为 no-op。详见 docs/应用平台差异说明.md。

use tauri::{AppHandle, Manager};

use crate::error::{AppError, AppResult};

/// 设置主窗口标题栏底色与文字色；颜色为 `#RRGGBB`
pub fn apply_colors(app: &AppHandle, caption: &str, text: &str) -> AppResult<()> {
    let caption = parse_hex_color(caption)?;
    let text = parse_hex_color(text)?;
    let Some(window) = app.get_webview_window("main") else {
        return Ok(());
    };
    platform::apply(&window, caption, text);
    Ok(())
}

/// 解析 `#RRGGBB` 为 Win32 COLORREF 布局（0x00BBGGRR）
fn parse_hex_color(value: &str) -> AppResult<u32> {
    let invalid = || AppError::InvalidArgument(format!("颜色格式应为 #RRGGBB: {value}"));
    let hex = value.strip_prefix('#').ok_or_else(invalid)?;
    if hex.len() != 6 {
        return Err(invalid());
    }
    let rgb = u32::from_str_radix(hex, 16).map_err(|_| invalid())?;
    let (r, g, b) = ((rgb >> 16) & 0xff, (rgb >> 8) & 0xff, rgb & 0xff);
    Ok((b << 16) | (g << 8) | r)
}

#[cfg(windows)]
mod platform {
    use std::ffi::c_void;

    use tauri::WebviewWindow;
    use windows::Win32::Foundation::COLORREF;
    use windows::Win32::Graphics::Dwm::{
        DwmSetWindowAttribute, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWINDOWATTRIBUTE,
    };

    pub fn apply(window: &WebviewWindow, caption: u32, text: u32) {
        let Ok(hwnd) = window.hwnd() else {
            return;
        };
        for (attribute, color) in [(DWMWA_CAPTION_COLOR, caption), (DWMWA_TEXT_COLOR, text)] {
            if let Err(err) = set_color(hwnd, attribute, color) {
                tracing::debug!("设置标题栏颜色失败（Windows 11 以下不支持）: {err}");
                return;
            }
        }
    }

    fn set_color(
        hwnd: windows::Win32::Foundation::HWND,
        attribute: DWMWINDOWATTRIBUTE,
        color: u32,
    ) -> windows::core::Result<()> {
        let value = COLORREF(color);
        // SAFETY: hwnd 来自存活的 Tauri 窗口，value 在调用期间有效，长度与 COLORREF 一致
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attribute,
                &value as *const COLORREF as *const c_void,
                std::mem::size_of::<COLORREF>() as u32,
            )
        }
    }
}

#[cfg(not(windows))]
mod platform {
    use tauri::WebviewWindow;

    pub fn apply(_window: &WebviewWindow, _caption: u32, _text: u32) {}
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_hex_into_colorref_order() {
        assert_eq!(parse_hex_color("#0d0d0d").unwrap(), 0x000d0d0d);
        assert_eq!(parse_hex_color("#112233").unwrap(), 0x00332211);
    }

    #[test]
    fn rejects_invalid_hex() {
        assert!(parse_hex_color("0d0d0d").is_err());
        assert!(parse_hex_color("#fff").is_err());
        assert!(parse_hex_color("#gggggg").is_err());
    }
}
