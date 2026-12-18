use serde::{Deserialize, Serialize};
use ts_rs::TS;

/// 实用工具开关；与 settings.json 的 tools 字段对齐
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(export, export_to = "../../src/lib/api/bindings/ToolsPrefsDto.ts")]
pub struct ToolsPrefsDto {
    pub color_picker: bool,
}

impl Default for ToolsPrefsDto {
    fn default() -> Self {
        Self { color_picker: true }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_enables_color_picker() {
        assert!(ToolsPrefsDto::default().color_picker);
    }

    #[test]
    fn roundtrip_camel_case_json() {
        let raw = r#"{"colorPicker":false}"#;
        let prefs: ToolsPrefsDto = serde_json::from_str(raw).unwrap();
        assert!(!prefs.color_picker);
        let value = serde_json::to_value(prefs).unwrap();
        assert_eq!(value["colorPicker"], false);
    }

    #[test]
    fn export_default_prefs() {
        let json = serde_json::to_string(&ToolsPrefsDto::default()).unwrap();
        let body = format!(
            "import type {{ ToolsPrefsDto }} from '@/lib/api/bindings/ToolsPrefsDto';\n\n\
             export const TOOLS_PREFS_DEFAULT: ToolsPrefsDto = {json};\n"
        );
        crate::codegen::write_generated_constants("toolsPrefsDefault.ts", &body);
    }
}
