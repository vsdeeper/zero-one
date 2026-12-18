use serde::{Deserialize, Serialize};
use ts_rs::TS;

use super::hotkeys::HotkeysPrefsDto;
use super::tools::ToolsPrefsDto;

/// 屏幕取色即时生效入参：由 tools + hotkeys 组装，避免命令拆太碎
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize, TS)]
#[serde(rename_all = "camelCase")]
#[ts(
    export,
    export_to = "../../src/lib/api/bindings/ColorPickerApplyDto.ts"
)]
pub struct ColorPickerApplyDto {
    pub enabled: bool,
    pub hotkey: String,
}

impl ColorPickerApplyDto {
    pub fn from_prefs(tools: &ToolsPrefsDto, hotkeys: &HotkeysPrefsDto) -> Self {
        Self {
            enabled: tools.color_picker,
            hotkey: hotkeys.color_picker.clone(),
        }
    }
}

impl Default for ColorPickerApplyDto {
    fn default() -> Self {
        Self::from_prefs(&ToolsPrefsDto::default(), &HotkeysPrefsDto::default())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn from_defaults() {
        let apply = ColorPickerApplyDto::default();
        assert!(apply.enabled);
        assert_eq!(apply.hotkey, "CommandOrControl+Shift+C");
    }
}
