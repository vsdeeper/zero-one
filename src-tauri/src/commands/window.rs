use tauri::AppHandle;

use crate::error::AppResult;
use crate::shell::title_bar;

/// 按前端主题设置系统标题栏底色与文字色（`#RRGGBB`），仅 Windows 11 生效
#[tauri::command]
pub fn set_title_bar_color(app: AppHandle, caption: String, text: String) -> AppResult<()> {
    title_bar::apply_colors(&app, &caption, &text)
}
