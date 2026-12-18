//! 屏幕取色：全局快捷键注册、托盘入口、Windows 取样写入剪贴板。
//! 仅 Windows 支持实际吸色；其它平台返回可读错误。详见 docs/应用平台差异说明.md。

use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Mutex;

use tauri::Emitter;
use tauri::{AppHandle, Manager};
use tauri_plugin_clipboard_manager::ClipboardExt;
use tauri_plugin_global_shortcut::{GlobalShortcutExt, Shortcut, ShortcutState};

use super::system_tray;
use crate::dto::color_picker::ColorPickerApplyDto;
use crate::error::{AppError, AppResult};

const ERROR_EVENT: &str = "color-picker:error";
const HOTKEY_CONFLICT_MSG: &str = "快捷键无法注册，可能已被其他程序占用或组合无效";
const BUSY_MSG: &str = "正在取色，请点击屏幕取样或按 Esc 取消";

/// 取色运行时：当前已注册快捷键 + 是否正在取样
pub struct ColorPickerState {
    registered_hotkey: Mutex<Option<String>>,
    picking: AtomicBool,
}

impl ColorPickerState {
    pub fn new() -> Self {
        Self {
            registered_hotkey: Mutex::new(None),
            picking: AtomicBool::new(false),
        }
    }
}

impl Default for ColorPickerState {
    fn default() -> Self {
        Self::new()
    }
}

/// 启动或设置变更后应用：注册/注销快捷键，并重建托盘菜单项
pub fn apply_prefs(app: &AppHandle, prefs: ColorPickerApplyDto) -> AppResult<()> {
    let state = app.state::<ColorPickerState>();
    unregister_current(app, &state)?;

    if prefs.enabled {
        register_hotkey(app, &prefs.hotkey)?;
        let mut guard = state
            .registered_hotkey
            .lock()
            .unwrap_or_else(|poisoned| poisoned.into_inner());
        *guard = Some(prefs.hotkey);
    }

    system_tray::set_color_pick_visible(app, prefs.enabled)?;
    Ok(())
}

/// 开始一次屏幕取色；成功则写入剪贴板，取消不报错
pub fn start_pick(app: &AppHandle) -> AppResult<()> {
    let state = app.state::<ColorPickerState>();
    if state
        .picking
        .compare_exchange(false, true, Ordering::SeqCst, Ordering::SeqCst)
        .is_err()
    {
        emit_error(app, BUSY_MSG);
        return Err(AppError::InvalidArgument(BUSY_MSG.to_string()));
    }

    let result = (|| {
        let hex = match platform::pick_hex() {
            Ok(Some(hex)) => hex,
            Ok(None) => return Ok(()),
            Err(err) => {
                let tip = match &err {
                    AppError::InvalidArgument(msg) | AppError::Config(msg) => msg.clone(),
                    other => other.to_string(),
                };
                emit_error(app, &tip);
                return Err(err);
            }
        };
        match app.clipboard().write_text(hex) {
            Ok(()) => Ok(()),
            Err(err) => {
                let tip = format!("写入剪贴板失败: {err}");
                emit_error(app, &tip);
                Err(AppError::Config(tip))
            }
        }
    })();

    state.picking.store(false, Ordering::SeqCst);
    result
}

fn register_hotkey(app: &AppHandle, hotkey: &str) -> AppResult<()> {
    let shortcut: Shortcut = hotkey
        .parse()
        .map_err(|_| AppError::InvalidArgument(HOTKEY_CONFLICT_MSG.to_string()))?;

    app.global_shortcut()
        .on_shortcut(shortcut, |app, _shortcut, event| {
            if event.state == ShortcutState::Pressed {
                let handle = app.clone();
                // 取样含阻塞消息循环，放到阻塞池避免卡住主线程事件泵
                tauri::async_runtime::spawn_blocking(move || {
                    let _ = start_pick(&handle);
                });
            }
        })
        .map_err(|_| AppError::InvalidArgument(HOTKEY_CONFLICT_MSG.to_string()))?;
    Ok(())
}

fn unregister_current(app: &AppHandle, state: &ColorPickerState) -> AppResult<()> {
    let mut guard = state
        .registered_hotkey
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(hotkey) = guard.take() {
        let Ok(shortcut) = hotkey.parse::<Shortcut>() else {
            return Ok(());
        };
        let _ = app.global_shortcut().unregister(shortcut);
    }
    Ok(())
}

fn emit_error(app: &AppHandle, message: &str) {
    let _ = app.emit(ERROR_EVENT, message.to_string());
}

#[cfg(windows)]
mod platform {
    use std::sync::atomic::{AtomicI32, AtomicU32, Ordering};
    use std::time::Duration;

    use windows::core::w;
    use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows::Win32::Graphics::Gdi::{
        GetDC, GetPixel, InvalidateRect, ReleaseDC, UpdateWindow, CLR_INVALID,
    };
    use windows::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE, VK_LBUTTON};
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DefWindowProcW, DestroyWindow, DispatchMessageW, GetCursorPos,
        GetSystemMetrics, LoadCursorW, PeekMessageW, PostQuitMessage, RegisterClassW, SetCursor,
        SetLayeredWindowAttributes, ShowWindow, TranslateMessage, CS_HREDRAW, CS_VREDRAW,
        IDC_CROSS, LWA_ALPHA, MSG, PM_REMOVE, SM_CXVIRTUALSCREEN, SM_CYVIRTUALSCREEN,
        SM_XVIRTUALSCREEN, SM_YVIRTUALSCREEN, SW_HIDE, SW_SHOW, WINDOW_EX_STYLE, WINDOW_STYLE,
        WM_DESTROY, WM_KEYDOWN, WM_LBUTTONDOWN, WM_QUIT, WM_SETCURSOR, WNDCLASSW, WS_EX_LAYERED,
        WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
    };

    use crate::error::{AppError, AppResult};

    const RESULT_PENDING: i32 = 0;
    const RESULT_CANCEL: i32 = 1;
    const RESULT_PICKED: i32 = 2;

    static PICK_RESULT: AtomicI32 = AtomicI32::new(RESULT_PENDING);
    static PICKED_COLOR: AtomicU32 = AtomicU32::new(0);

    /// 全屏半透明顶层窗捕获点击；Esc 取消。返回 Some(#RRGGBB) 或 None（取消）
    pub fn pick_hex() -> AppResult<Option<String>> {
        PICK_RESULT.store(RESULT_PENDING, Ordering::SeqCst);
        PICKED_COLOR.store(0, Ordering::SeqCst);

        // 等托盘/快捷键触发时的按键释放，避免立刻取样
        wait_buttons_up();

        unsafe { run_picker_window() }?;

        match PICK_RESULT.load(Ordering::SeqCst) {
            RESULT_PICKED => {
                let color = PICKED_COLOR.load(Ordering::SeqCst);
                Ok(Some(colorref_to_hex(COLORREF(color))))
            }
            RESULT_CANCEL => Ok(None),
            _ => Err(AppError::Config("取色未完成".to_string())),
        }
    }

    fn wait_buttons_up() {
        for _ in 0..100 {
            let left = unsafe { GetAsyncKeyState(VK_LBUTTON.0 as i32) };
            if left >= 0 {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn colorref_to_hex(color: COLORREF) -> String {
        let value = color.0;
        let r = value & 0xff;
        let g = (value >> 8) & 0xff;
        let b = (value >> 16) & 0xff;
        format!("#{r:02X}{g:02X}{b:02X}")
    }

    unsafe fn run_picker_window() -> AppResult<()> {
        let class_name = w!("ZeroOneSkeletonColorPicker");
        let hinstance = windows::Win32::Foundation::HINSTANCE::default();

        let wc = WNDCLASSW {
            style: CS_HREDRAW | CS_VREDRAW,
            lpfnWndProc: Some(picker_wnd_proc),
            hInstance: hinstance,
            hCursor: LoadCursorW(None, IDC_CROSS).unwrap_or_default(),
            lpszClassName: class_name,
            ..Default::default()
        };
        let _ = RegisterClassW(&wc);

        let x = GetSystemMetrics(SM_XVIRTUALSCREEN);
        let y = GetSystemMetrics(SM_YVIRTUALSCREEN);
        let width = GetSystemMetrics(SM_CXVIRTUALSCREEN);
        let height = GetSystemMetrics(SM_CYVIRTUALSCREEN);

        let hwnd = CreateWindowExW(
            WINDOW_EX_STYLE(WS_EX_TOPMOST.0 | WS_EX_LAYERED.0 | WS_EX_TOOLWINDOW.0),
            class_name,
            w!(""),
            WINDOW_STYLE(WS_POPUP.0),
            x,
            y,
            width,
            height,
            None,
            None,
            Some(hinstance),
            None,
        )
        .map_err(|err| AppError::Config(format!("创建取色窗口失败: {err}")))?;

        // 几乎全透明，仍接收鼠标，底下内容可见
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 1, LWA_ALPHA);
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = InvalidateRect(Some(hwnd), None, true);

        // PeekMessage + 短 sleep：失焦时仍能轮询 Esc；取色结束后即退出
        let mut msg = MSG::default();
        loop {
            while PeekMessageW(&mut msg, None, 0, 0, PM_REMOVE).into() {
                if msg.message == WM_QUIT {
                    return Ok(());
                }
                let _ = TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            if PICK_RESULT.load(Ordering::SeqCst) != RESULT_PENDING {
                return Ok(());
            }

            // 覆盖层无焦点时 WM_KEYDOWN 可能收不到，用异步键态兜底
            if GetAsyncKeyState(VK_ESCAPE.0 as i32) < 0 {
                PICK_RESULT.store(RESULT_CANCEL, Ordering::SeqCst);
                let _ = DestroyWindow(hwnd);
                continue;
            }

            std::thread::sleep(Duration::from_millis(10));
        }
    }

    unsafe extern "system" fn picker_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_SETCURSOR => {
                if let Ok(cursor) = LoadCursorW(None, IDC_CROSS) {
                    let _ = SetCursor(Some(cursor));
                }
                return LRESULT(1);
            }
            WM_LBUTTONDOWN => {
                // 先藏覆盖层再取样，避免 GetPixel 采到 layered 窗自身
                let _ = ShowWindow(hwnd, SW_HIDE);
                let _ = UpdateWindow(hwnd);
                if let Some(color) = sample_under_cursor() {
                    PICKED_COLOR.store(color.0, Ordering::SeqCst);
                    PICK_RESULT.store(RESULT_PICKED, Ordering::SeqCst);
                    let _ = DestroyWindow(hwnd);
                } else {
                    let _ = ShowWindow(hwnd, SW_SHOW);
                }
                return LRESULT(0);
            }
            WM_KEYDOWN => {
                if wparam.0 == VK_ESCAPE.0 as usize {
                    PICK_RESULT.store(RESULT_CANCEL, Ordering::SeqCst);
                    let _ = DestroyWindow(hwnd);
                }
                return LRESULT(0);
            }
            WM_DESTROY => {
                if PICK_RESULT.load(Ordering::SeqCst) == RESULT_PENDING {
                    PICK_RESULT.store(RESULT_CANCEL, Ordering::SeqCst);
                }
                PostQuitMessage(0);
                return LRESULT(0);
            }
            _ => {}
        }
        DefWindowProcW(hwnd, msg, wparam, lparam)
    }

    unsafe fn sample_under_cursor() -> Option<COLORREF> {
        let mut point = POINT::default();
        GetCursorPos(&mut point).ok()?;
        let hdc = GetDC(None);
        if hdc.is_invalid() {
            return None;
        }
        let color = GetPixel(hdc, point.x, point.y);
        let _ = ReleaseDC(None, hdc);
        if color == COLORREF(CLR_INVALID) {
            return None;
        }
        Some(color)
    }
}

#[cfg(not(windows))]
mod platform {
    use crate::error::{AppError, AppResult};

    const UNSUPPORTED: &str = "屏幕取色仅支持 Windows";

    pub fn pick_hex() -> AppResult<Option<String>> {
        Err(AppError::InvalidArgument(UNSUPPORTED.to_string()))
    }
}
