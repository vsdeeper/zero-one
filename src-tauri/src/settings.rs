//! 本机设置 settings.json 的只读访问。写入方始终是前端（tauri-plugin-store），
//! Rust 只在启动时读取需要即时生效的分组。

use std::fs;
use std::path::Path;

use crate::db::paths::SETTINGS_FILE_NAME;
use crate::dto::color_picker::ColorPickerApplyDto;
use crate::dto::hotkeys::HotkeysPrefsDto;
use crate::dto::startup::StartupPrefsDto;
use crate::dto::tools::ToolsPrefsDto;

/// settings.json 中启动与关闭偏好的顶层键；随 cargo test 导出给前端，避免两侧手工对齐
pub const STARTUP_SETTINGS_KEY: &str = "startup";
/// 实用工具开关分组键
pub const TOOLS_SETTINGS_KEY: &str = "tools";
/// 全局快捷键分组键
pub const HOTKEYS_SETTINGS_KEY: &str = "hotkeys";

/// 从应用数据根的 settings.json 读取启动与关闭偏好；文件、字段缺失或结构不合法时用默认值
pub fn load_startup_prefs(app_dir: &Path) -> StartupPrefsDto {
    let path = app_dir.join(SETTINGS_FILE_NAME);
    let Ok(raw) = fs::read_to_string(path) else {
        return StartupPrefsDto::default();
    };
    parse_startup_prefs(&raw)
}

/// 从应用数据根的 settings.json 组装屏幕取色生效参数
pub fn load_color_picker_apply(app_dir: &Path) -> ColorPickerApplyDto {
    let path = app_dir.join(SETTINGS_FILE_NAME);
    let Ok(raw) = fs::read_to_string(path) else {
        return ColorPickerApplyDto::default();
    };
    parse_color_picker_apply(&raw)
}

fn parse_startup_prefs(raw: &str) -> StartupPrefsDto {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return StartupPrefsDto::default();
    };
    value
        .get(STARTUP_SETTINGS_KEY)
        .and_then(|startup| serde_json::from_value::<StartupPrefsDto>(startup.clone()).ok())
        .unwrap_or_default()
}

fn parse_tools_prefs(raw: &str) -> ToolsPrefsDto {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return ToolsPrefsDto::default();
    };
    value
        .get(TOOLS_SETTINGS_KEY)
        .and_then(|tools| serde_json::from_value::<ToolsPrefsDto>(tools.clone()).ok())
        .unwrap_or_default()
}

fn parse_hotkeys_prefs(raw: &str) -> HotkeysPrefsDto {
    let Ok(value) = serde_json::from_str::<serde_json::Value>(raw) else {
        return HotkeysPrefsDto::default();
    };
    value
        .get(HOTKEYS_SETTINGS_KEY)
        .and_then(|hotkeys| serde_json::from_value::<HotkeysPrefsDto>(hotkeys.clone()).ok())
        .unwrap_or_default()
}

fn parse_color_picker_apply(raw: &str) -> ColorPickerApplyDto {
    ColorPickerApplyDto::from_prefs(&parse_tools_prefs(raw), &parse_hotkeys_prefs(raw))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parse_missing_startup_uses_defaults() {
        let prefs = parse_startup_prefs(r#"{"appearance":{"themeMode":"dark"}}"#);
        assert_eq!(prefs, StartupPrefsDto::default());
    }

    #[test]
    fn parse_invalid_json_uses_defaults() {
        let prefs = parse_startup_prefs("not-json");
        assert_eq!(prefs, StartupPrefsDto::default());
    }

    #[test]
    fn parse_startup_object() {
        let prefs = parse_startup_prefs(
            r#"{"startup":{"autostart":false,"closeToTray":false,"startInTray":true}}"#,
        );
        assert!(!prefs.autostart);
        assert!(!prefs.close_to_tray);
        assert!(prefs.start_in_tray);
    }

    #[test]
    fn parse_color_picker_from_tools_and_hotkeys() {
        let apply = parse_color_picker_apply(
            r#"{"tools":{"colorPicker":false},"hotkeys":{"colorPicker":"Alt+X"}}"#,
        );
        assert!(!apply.enabled);
        assert_eq!(apply.hotkey, "Alt+X");
    }

    #[test]
    fn parse_color_picker_missing_uses_defaults() {
        let apply = parse_color_picker_apply(r#"{"appearance":{"themeMode":"dark"}}"#);
        assert_eq!(apply, ColorPickerApplyDto::default());
    }

    /// 设置文件名与 Rust 会读取的分组键以 Rust 为唯一来源，随 cargo test 生成到前端
    #[test]
    fn export_settings_constants() {
        use crate::codegen::{ts_string, write_generated_constants};
        let body = format!(
            "\nexport const SETTINGS_FILE_NAME = {};\n\
             export const STARTUP_SETTINGS_KEY = {};\n\
             export const TOOLS_SETTINGS_KEY = {};\n\
             export const HOTKEYS_SETTINGS_KEY = {};\n",
            ts_string(SETTINGS_FILE_NAME),
            ts_string(STARTUP_SETTINGS_KEY),
            ts_string(TOOLS_SETTINGS_KEY),
            ts_string(HOTKEYS_SETTINGS_KEY),
        );
        write_generated_constants("settingsConstants.ts", &body);
    }
}
