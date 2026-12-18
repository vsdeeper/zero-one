use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 启动与关闭偏好；由 ts-rs 生成前端类型，与 settings.json 的 startup 字段对齐
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/StartupPrefsDto.ts")]
pub struct StartupPrefsDto {
    pub autostart: bool,
    pub close_to_tray: bool,
    pub start_in_tray: bool,
}

impl Default for StartupPrefsDto {
    fn default() -> Self {
        Self {
            autostart: true,
            close_to_tray: true,
            start_in_tray: false,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_prefs_match_product_defaults() {
        let prefs = StartupPrefsDto::default();
        assert!(prefs.autostart);
        assert!(prefs.close_to_tray);
        assert!(!prefs.start_in_tray);
    }

    #[test]
    fn roundtrip_camel_case_json() {
        let raw = r#"{"autostart":false,"closeToTray":true,"startInTray":true}"#;
        let prefs: StartupPrefsDto = serde_json::from_str(raw).unwrap();
        assert!(!prefs.autostart);
        assert!(prefs.close_to_tray);
        assert!(prefs.start_in_tray);
        let value = serde_json::to_value(prefs).unwrap();
        assert_eq!(value["closeToTray"], true);
        assert_eq!(value["startInTray"], true);
    }

    /// 默认值以 Rust 为唯一来源：随 cargo test 生成到前端，CI 校验无漂移
    #[test]
    fn export_default_prefs() {
        let json = serde_json::to_string(&StartupPrefsDto::default()).unwrap();
        let body = format!(
            "import type {{ StartupPrefsDto }} from '@/lib/api/bindings/StartupPrefsDto';\n\n\
             export const STARTUP_PREFS_DEFAULT: StartupPrefsDto = {json};\n"
        );
        crate::codegen::write_generated_constants("startupPrefsDefault.ts", &body);
    }
}
