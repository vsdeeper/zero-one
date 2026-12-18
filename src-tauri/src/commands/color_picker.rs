use tauri::AppHandle;

use crate::dto::color_picker::ColorPickerApplyDto;
use crate::error::AppResult;
use crate::shell::color_picker;

/// 应用屏幕取色偏好：注册/注销全局快捷键，并更新托盘菜单
#[tauri::command]
pub fn apply_color_picker_prefs(app: AppHandle, prefs: ColorPickerApplyDto) -> AppResult<()> {
    color_picker::apply_prefs(&app, prefs)
}

/// 开始一次屏幕取色（托盘或前端主动触发）
#[tauri::command]
pub fn start_color_pick(app: AppHandle) -> AppResult<()> {
    color_picker::start_pick(&app)
}
