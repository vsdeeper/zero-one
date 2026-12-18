use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 全局快捷键绑定；与 settings.json 的 hotkeys 字段对齐
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/HotkeysPrefsDto.ts")]
pub struct HotkeysPrefsDto {
    pub color_picker: String,
}

impl Default for HotkeysPrefsDto {
    fn default() -> Self {
        Self {
            color_picker: "CommandOrControl+Shift+C".to_string(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_hotkey() {
        assert_eq!(
            HotkeysPrefsDto::default().color_picker,
            "CommandOrControl+Shift+C"
        );
    }

    #[test]
    fn roundtrip_camel_case_json() {
        let raw = r#"{"colorPicker":"Alt+C"}"#;
        let prefs: HotkeysPrefsDto = serde_json::from_str(raw).unwrap();
        assert_eq!(prefs.color_picker, "Alt+C");
        let value = serde_json::to_value(prefs).unwrap();
        assert_eq!(value["colorPicker"], "Alt+C");
    }

    #[test]
    fn export_default_prefs() {
        let json = serde_json::to_string(&HotkeysPrefsDto::default()).unwrap();
        let body = format!(
            "import type {{ HotkeysPrefsDto }} from '@/lib/api/bindings/HotkeysPrefsDto';\n\n\
             export const HOTKEYS_PREFS_DEFAULT: HotkeysPrefsDto = {json};\n"
        );
        crate::codegen::write_generated_constants("hotkeysPrefsDefault.ts", &body);
    }
}
