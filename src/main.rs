#![windows_subsystem = "windows"]

mod config;
mod monitor;

use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use std::ptr::{null, null_mut};

use config::Config;
use monitor::{Metrics, Monitor};
use windows_sys::Win32::Foundation::{
    CloseHandle, GetLastError, HANDLE, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM,
};
use windows_sys::Win32::Graphics::Gdi::{
    BeginPaint, BitBlt, CreateBitmap, CreateCompatibleBitmap, CreateCompatibleDC, CreateFontW,
    CreateSolidBrush, DeleteDC, DeleteObject, Ellipse, EndPaint, FillRect, GetDC, GetStockObject,
    GetTextExtentPoint32W, Polygon, Rectangle, ReleaseDC, RoundRect, SelectObject, SetBkMode,
    SetTextColor, TextOutW, UpdateWindow, DEFAULT_GUI_FONT, HBITMAP, HDC, PAINTSTRUCT, SRCCOPY,
    TRANSPARENT,
};
use windows_sys::Win32::System::LibraryLoader::GetModuleFileNameW;
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Registry::{
    RegCloseKey, RegDeleteValueW, RegOpenKeyExW, RegSetValueExW, HKEY, HKEY_CURRENT_USER,
    KEY_SET_VALUE, REG_SZ,
};
use windows_sys::Win32::System::Threading::CreateMutexW;
use windows_sys::Win32::UI::Controls::{
    InitCommonControlsEx, HKM_GETHOTKEY, HKM_SETHOTKEY, HOTKEYF_ALT, HOTKEYF_CONTROL,
    HOTKEYF_SHIFT, HOTKEY_CLASS, ICC_HOTKEY_CLASS, INITCOMMONCONTROLSEX,
};
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, ReleaseCapture, SetCapture, SetFocus, UnregisterHotKey, MOD_ALT, MOD_CONTROL,
    MOD_SHIFT,
};
use windows_sys::Win32::UI::Shell::{
    Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    AppendMenuW, CheckMenuItem, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon,
    DestroyMenu, DestroyWindow, DispatchMessageW, GetClientRect, GetCursorPos, GetDlgItem,
    GetMessageW, GetWindowLongPtrW, GetWindowRect, GetWindowTextLengthW, GetWindowTextW,
    IsWindowVisible, KillTimer, LoadCursorW, LoadIconW, MessageBoxW, PostMessageW, PostQuitMessage,
    RegisterClassW, SendMessageW, SetLayeredWindowAttributes, SetTimer, SetWindowLongPtrW,
    SetWindowPos, ShowWindow, TrackPopupMenu, TranslateMessage, BS_AUTOCHECKBOX, BS_PUSHBUTTON,
    CREATESTRUCTW, ES_AUTOHSCROLL, ES_NUMBER, GWLP_USERDATA, HICON, HMENU, HWND_NOTOPMOST,
    HWND_TOPMOST, ICONINFO, IDC_ARROW, IDI_APPLICATION, LWA_ALPHA, LWA_COLORKEY, MB_ICONWARNING,
    MB_OK, MF_CHECKED, MF_SEPARATOR, MF_STRING, MF_UNCHECKED, MSG, SWP_NOACTIVATE, SWP_NOMOVE,
    SWP_NOSIZE, SW_HIDE, SW_SHOW, TPM_RETURNCMD, WM_APP, WM_CLOSE, WM_COMMAND, WM_CONTEXTMENU,
    WM_CREATE, WM_DESTROY, WM_ERASEBKGND, WM_HOTKEY, WM_LBUTTONDBLCLK, WM_LBUTTONDOWN,
    WM_LBUTTONUP, WM_MOUSEMOVE, WM_NCCREATE, WM_PAINT, WM_RBUTTONUP, WM_TIMER, WNDCLASSW,
    WS_CAPTION, WS_CHILD, WS_EX_CLIENTEDGE, WS_EX_LAYERED, WS_EX_TOOLWINDOW, WS_OVERLAPPED,
    WS_POPUP, WS_SYSMENU, WS_TABSTOP, WS_VISIBLE,
};

const TIMER_ID: usize = 1;
const TRAY_ID: u32 = 1;
const TRAY_MESSAGE: u32 = WM_APP + 1;
const HOTKEY_ID: i32 = 1;
const MENU_SETTINGS: usize = 1001;
const MENU_PAUSE: usize = 1002;
const MENU_TOPMOST: usize = 1003;
const MENU_EXIT: usize = 1004;
const CONTROL_REFRESH: usize = 2001;
const CONTROL_DISK_IO: usize = 2002;
const CONTROL_DISK_SPACE: usize = 2003;
const CONTROL_SIZE: usize = 2004;
const CONTROL_OPACITY: usize = 2005;
const CONTROL_TEXT_SIZE: usize = 2006;
const CONTROL_TOPMOST: usize = 2007;
const CONTROL_AUTOSTART: usize = 2008;
const CONTROL_SAVE: usize = 2009;
const CONTROL_CPU_ALERT: usize = 2010;
const CONTROL_MEMORY_ALERT: usize = 2011;
const CONTROL_DISK_ALERT: usize = 2012;
const CONTROL_HOTKEY: usize = 2013;
const ALERT_WIDTH: i32 = 220;
const SETTINGS_WIDTH: i32 = 380;
const SETTINGS_HEIGHT: i32 = 500;

/// 程序运行时的全部状态，生命周期与主窗口一致。
struct Runtime {
    hwnd: HWND,
    settings_hwnd: HWND,
    config: Config,
    metrics: Metrics,
    monitor: Monitor,
    paused: bool,
    show_detail: bool,
    dragging: bool,
    moved: bool,
    drag_start: POINT,
    drag_offset: POINT,
    mutex: HANDLE,
    tray_icon: HICON,
    alert_text: String,
    hotkey_registered: bool,
}

/// 创建一个宽字符串，并以零结尾供 Win32 API 使用。
fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain(std::iter::once(0)).collect()
}

/// 初始化原生快捷键控件所需的公共控件类。
unsafe fn initialize_common_controls() {
    let controls = INITCOMMONCONTROLSEX {
        dwSize: size_of::<INITCOMMONCONTROLSEX>() as u32,
        dwICC: ICC_HOTKEY_CLASS,
    };
    InitCommonControlsEx(&controls);
}

/// 程序入口：创建单实例、注册窗口类并运行消息循环。
fn main() {
    unsafe {
        initialize_common_controls();
        let mutex_name = wide("Local\\sys_pet.SingleInstance");
        let mutex = CreateMutexW(null(), 0, mutex_name.as_ptr());
        if mutex.is_null() {
            return;
        }
        if GetLastError() == 183 {
            CloseHandle(mutex);
            return;
        }

        let instance = GetModuleHandleW(null());
        let class_name = wide("sys_pet.MainWindow");
        let settings_class_name = wide("sys_pet.SettingsWindow");
        let cursor = LoadCursorW(null_mut(), IDC_ARROW);
        let icon = LoadIconW(null_mut(), IDI_APPLICATION);
        let main_class = WNDCLASSW {
            style: 0x0003,
            lpfnWndProc: Some(main_window_proc),
            hInstance: instance,
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: class_name.as_ptr(),
            ..zeroed()
        };
        let settings_class = WNDCLASSW {
            style: 0x0003,
            lpfnWndProc: Some(settings_window_proc),
            hInstance: instance,
            hIcon: icon,
            hCursor: cursor,
            lpszClassName: settings_class_name.as_ptr(),
            ..zeroed()
        };
        RegisterClassW(&main_class);
        RegisterClassW(&settings_class);

        let config = Config::load();
        let mut runtime = Box::new(Runtime {
            hwnd: null_mut(),
            settings_hwnd: null_mut(),
            monitor: Monitor::new(),
            config,
            metrics: Metrics::default(),
            paused: false,
            show_detail: false,
            dragging: false,
            moved: false,
            drag_start: POINT { x: 0, y: 0 },
            drag_offset: POINT { x: 0, y: 0 },
            mutex,
            tray_icon: null_mut(),
            alert_text: String::new(),
            hotkey_registered: false,
        });
        let runtime_ptr: *mut Runtime = &mut *runtime;
        let title = wide("sys_pet");
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOOLWINDOW,
            class_name.as_ptr(),
            title.as_ptr(),
            WS_POPUP,
            runtime.config.window_x,
            runtime.config.window_y,
            runtime.config.size,
            runtime.config.size,
            null_mut(),
            null_mut(),
            instance,
            runtime_ptr.cast::<c_void>(),
        );
        if hwnd.is_null() {
            CloseHandle(mutex);
            return;
        }
        runtime.hwnd = hwnd;
        runtime.hotkey_registered = register_global_hotkey(
            hwnd,
            runtime.config.hotkey_modifiers,
            runtime.config.hotkey_vk,
        );
        set_autostart(runtime.config.autostart);
        SetLayeredWindowAttributes(
            hwnd,
            0x00FF00FF,
            runtime.config.opacity,
            LWA_COLORKEY | LWA_ALPHA,
        );
        apply_topmost(runtime.as_mut());
        runtime.tray_icon = create_pet_icon();
        add_tray_icon(hwnd, runtime.tray_icon);
        SetTimer(hwnd, TIMER_ID, 250, None);
        ShowWindow(hwnd, SW_SHOW);
        UpdateWindow(hwnd);

        let mut message: MSG = zeroed();
        while GetMessageW(&mut message, null_mut(), 0, 0) > 0 {
            TranslateMessage(&message);
            DispatchMessageW(&message);
        }
        drop(runtime);
    }
}

/// 主窗口过程：处理绘制、计时、拖动、全局快捷键和菜单事件。
unsafe extern "system" fn main_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let runtime = runtime_from_window(hwnd, message, lparam);
    if runtime.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let runtime = &mut *runtime;
    match message {
        WM_CREATE => {
            runtime.hwnd = hwnd;
            0
        }
        WM_TIMER if wparam == TIMER_ID => {
            if !runtime.paused {
                runtime.monitor.tick(
                    &mut runtime.metrics,
                    runtime.config.refresh_ms,
                    runtime.config.disk_io_ms,
                    runtime.config.disk_space_ms,
                );
                update_alert_state(runtime);
                invalidate_window(hwnd);
            }
            0
        }
        WM_HOTKEY if wparam as i32 == HOTKEY_ID => {
            toggle_window_visibility(hwnd);
            0
        }
        WM_PAINT => {
            paint_main_window(hwnd, runtime);
            0
        }
        WM_ERASEBKGND => 1,
        WM_LBUTTONDOWN => {
            begin_drag(runtime, hwnd);
            0
        }
        WM_MOUSEMOVE if runtime.dragging => {
            move_window_by_cursor(runtime, hwnd);
            0
        }
        WM_LBUTTONUP => {
            end_drag(runtime, hwnd);
            0
        }
        WM_LBUTTONDBLCLK => {
            runtime.show_detail = !runtime.show_detail;
            invalidate_window(hwnd);
            0
        }
        WM_RBUTTONUP | WM_CONTEXTMENU => {
            show_context_menu(hwnd, runtime);
            0
        }
        WM_COMMAND => {
            handle_main_command(runtime, wparam as usize);
            0
        }
        TRAY_MESSAGE => {
            if lparam as u32 == 0x0202 {
                toggle_window_visibility(hwnd);
            } else if lparam as u32 == 0x0205 || lparam as u32 == 0x0204 {
                show_context_menu(hwnd, runtime);
            }
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            KillTimer(hwnd, TIMER_ID);
            if runtime.hotkey_registered {
                unregister_global_hotkey(hwnd);
                runtime.hotkey_registered = false;
            }
            remove_tray_icon(hwnd);
            if !runtime.tray_icon.is_null() {
                DestroyIcon(runtime.tray_icon);
                runtime.tray_icon = null_mut();
            }
            save_window_position(runtime);
            runtime.config.save();
            if !runtime.mutex.is_null() {
                CloseHandle(runtime.mutex);
                runtime.mutex = null_mut();
            }
            PostQuitMessage(0);
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// 设置窗口过程：按需创建配置控件并保存用户修改。
unsafe extern "system" fn settings_window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    let runtime = runtime_from_window(hwnd, message, lparam);
    if runtime.is_null() {
        return DefWindowProcW(hwnd, message, wparam, lparam);
    }
    let runtime = &mut *runtime;
    match message {
        WM_CREATE => {
            create_settings_controls(hwnd, runtime);
            0
        }
        WM_COMMAND if (wparam as usize & 0xFFFF) == CONTROL_SAVE => {
            save_settings_from_controls(hwnd, runtime);
            0
        }
        WM_CLOSE => {
            DestroyWindow(hwnd);
            0
        }
        WM_DESTROY => {
            runtime.settings_hwnd = null_mut();
            0
        }
        _ => DefWindowProcW(hwnd, message, wparam, lparam),
    }
}

/// 从窗口用户数据中取出运行时指针，并在创建阶段写入指针。
unsafe fn runtime_from_window(hwnd: HWND, message: u32, lparam: LPARAM) -> *mut Runtime {
    if message == WM_NCCREATE {
        let create = &*(lparam as *const CREATESTRUCTW);
        SetWindowLongPtrW(hwnd, GWLP_USERDATA, create.lpCreateParams as isize);
    }
    GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut Runtime
}

/// 根据当前指标和阈值生成资源提醒内容，并控制对话框展开状态。
unsafe fn update_alert_state(runtime: &mut Runtime) {
    let was_active = !runtime.alert_text.is_empty();
    let mut lines = Vec::with_capacity(3);
    let cpu_keep = was_active
        && runtime.alert_text.contains("CPU")
        && runtime.metrics.cpu_percent >= runtime.config.cpu_alert_percent.saturating_sub(5) as f32;
    let memory_keep = was_active
        && runtime.alert_text.contains("MEM")
        && runtime.metrics.memory_percent
            >= runtime.config.memory_alert_percent.saturating_sub(5) as f32;
    let disk_keep = was_active
        && runtime.alert_text.contains("DISK")
        && runtime.metrics.disk_used_percent
            >= runtime.config.disk_alert_percent.saturating_sub(5) as f32;

    if runtime.metrics.cpu_percent >= runtime.config.cpu_alert_percent as f32 || cpu_keep {
        lines.push(format!("CPU 过高：{:.0}%", runtime.metrics.cpu_percent));
    }
    if runtime.metrics.memory_percent >= runtime.config.memory_alert_percent as f32 || memory_keep {
        lines.push(format!("MEM 过高：{:.0}%", runtime.metrics.memory_percent));
    }
    if runtime.metrics.disk_used_percent >= runtime.config.disk_alert_percent as f32 || disk_keep {
        lines.push(format!(
            "DISK 过高：{:.0}%",
            runtime.metrics.disk_used_percent
        ));
    }

    let next_text = lines.join("\n");
    if next_text != runtime.alert_text {
        runtime.alert_text = next_text;
        resize_main_window(runtime);
    }
}

/// 根据对话框是否展开调整窗口宽度，不改变宠物本体大小。
unsafe fn resize_main_window(runtime: &Runtime) {
    let width = runtime.config.size
        + if runtime.alert_text.is_empty() {
            0
        } else {
            ALERT_WIDTH
        };
    SetWindowPos(
        runtime.hwnd,
        null_mut(),
        0,
        0,
        width,
        runtime.config.size,
        SWP_NOMOVE | SWP_NOACTIVATE,
    );
}

/// 绘制透明背景、宠物主体和监控文字。
unsafe fn paint_main_window(hwnd: HWND, runtime: &Runtime) {
    let mut paint: PAINTSTRUCT = zeroed();
    let hdc = BeginPaint(hwnd, &mut paint);
    let mut rect: RECT = zeroed();
    GetClientRect(hwnd, &mut rect);
    let width = rect.right - rect.left;
    let height = rect.bottom - rect.top;
    let buffer_dc = CreateCompatibleDC(hdc);
    let buffer_bitmap = CreateCompatibleBitmap(hdc, width, height);
    let use_buffer = !buffer_dc.is_null() && !buffer_bitmap.is_null();
    let (canvas, old_bitmap) = if use_buffer {
        (buffer_dc, SelectObject(buffer_dc, buffer_bitmap))
    } else {
        (hdc, null_mut())
    };
    let background = CreateSolidBrush(0x00FF00FF);
    FillRect(canvas, &rect, background);
    DeleteObject(background);

    let size = runtime.config.size.min(width);
    let center = size / 2;
    let panel_top = size * 3 / 5;
    let panel = CreateSolidBrush(0x00343B5C);
    let body = CreateSolidBrush(0x00F2C14E);
    let dark = CreateSolidBrush(0x002D3047);
    let green = CreateSolidBrush(0x0059C36A);
    let orange = CreateSolidBrush(0x00F28F3B);
    let red = CreateSolidBrush(0x004B5FEA);

    // 深色信息面板让白色指标从宠物主体中独立出来，提高可读性。
    SelectObject(canvas, panel);
    RoundRect(canvas, 6, panel_top, size - 6, size - 6, 12, 12);
    let old = SelectObject(canvas, body);
    RoundRect(
        canvas,
        center - size / 4,
        size / 8,
        center + size / 4,
        panel_top - 8,
        18,
        18,
    );
    SelectObject(canvas, dark);
    Ellipse(canvas, center - 4, size / 12, center + 4, size / 12 + 8);
    Ellipse(
        canvas,
        center - size / 8,
        size * 2 / 5,
        center - size / 16,
        size / 2,
    );
    Ellipse(
        canvas,
        center + size / 16,
        size * 2 / 5,
        center + size / 8,
        size / 2,
    );
    SelectObject(canvas, green);
    Ellipse(
        canvas,
        center - 3,
        size * 13 / 30,
        center + 3,
        size * 13 / 30 + 6,
    );
    Rectangle(canvas, size / 5, panel_top - 8, size * 2 / 5, panel_top - 2);
    SelectObject(canvas, orange);
    Rectangle(
        canvas,
        size * 3 / 5,
        panel_top - 8,
        size * 4 / 5,
        panel_top - 2,
    );
    SelectObject(canvas, red);
    Ellipse(canvas, center - 4, size / 14, center + 4, size / 14 + 8);
    SelectObject(canvas, old);
    DeleteObject(panel);
    DeleteObject(body);
    DeleteObject(dark);
    DeleteObject(green);
    DeleteObject(orange);
    DeleteObject(red);

    let font_size = runtime.config.text_size.max(1);
    let font = CreateFontW(
        font_size,
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        1,
        0,
        0,
        0,
        0,
        wide("Segoe UI").as_ptr(),
    );
    let old_font = SelectObject(canvas, font);
    SetBkMode(canvas, TRANSPARENT as i32);
    SetTextColor(canvas, 0x00FFFFFF);
    let metric_x = 14;
    let value_right_x = size - 14;
    draw_text(canvas, metric_x, panel_top + 2, "CPU");
    draw_right_aligned_text(
        canvas,
        value_right_x,
        panel_top + 2,
        &format!("{:.0}%", runtime.metrics.cpu_percent),
    );
    draw_text(canvas, metric_x, panel_top + font_size + 2, "MEM");
    draw_right_aligned_text(
        canvas,
        value_right_x,
        panel_top + font_size + 2,
        &format!("{:.0}%", runtime.metrics.memory_percent),
    );
    draw_text(canvas, metric_x, panel_top + font_size * 2 + 2, "DISK");
    draw_right_aligned_text(
        canvas,
        value_right_x,
        panel_top + font_size * 2 + 2,
        &format!("{:.0}%", runtime.metrics.disk_used_percent),
    );
    SelectObject(canvas, old_font);
    DeleteObject(font);
    if !runtime.alert_text.is_empty() {
        draw_alert_bubble(canvas, size, &runtime.alert_text, runtime.config.text_size);
    }
    if use_buffer {
        BitBlt(hdc, 0, 0, width, height, canvas, 0, 0, SRCCOPY);
        SelectObject(canvas, old_bitmap);
        DeleteObject(buffer_bitmap);
        DeleteDC(buffer_dc);
    } else if !buffer_dc.is_null() {
        DeleteDC(buffer_dc);
    }
    EndPaint(hwnd, &paint);
}

/// 在宠物右侧绘制不抢焦点的对话框样式资源提醒。
unsafe fn draw_alert_bubble(hdc: HDC, pet_size: i32, message: &str, text_size: i32) {
    let bubble_left = pet_size + 8;
    let bubble_top = 10;
    let bubble_right = pet_size + ALERT_WIDTH - 8;
    let bubble_bottom = pet_size - 10;
    let bubble_brush = CreateSolidBrush(0x00343B5C);
    let accent_brush = CreateSolidBrush(0x004B5FEA);
    let old_brush = SelectObject(hdc, bubble_brush);
    RoundRect(
        hdc,
        bubble_left,
        bubble_top,
        bubble_right,
        bubble_bottom,
        14,
        14,
    );
    SelectObject(hdc, accent_brush);
    RoundRect(
        hdc,
        bubble_left + 8,
        bubble_top + 8,
        bubble_right - 8,
        bubble_top + 14,
        4,
        4,
    );
    let tail = [
        POINT {
            x: pet_size,
            y: pet_size / 2 - 8,
        },
        POINT {
            x: pet_size + 12,
            y: pet_size / 2,
        },
        POINT {
            x: pet_size,
            y: pet_size / 2 + 8,
        },
    ];
    Polygon(hdc, tail.as_ptr(), tail.len() as i32);
    SelectObject(hdc, old_brush);
    DeleteObject(bubble_brush);
    DeleteObject(accent_brush);

    let font = CreateFontW(
        text_size.max(1),
        0,
        0,
        0,
        600,
        0,
        0,
        0,
        1,
        0,
        0,
        0,
        0,
        wide("Segoe UI").as_ptr(),
    );
    let old_font = SelectObject(hdc, font);
    SetBkMode(hdc, TRANSPARENT as i32);
    SetTextColor(hdc, 0x00FFFFFF);
    draw_text(hdc, bubble_left + 14, bubble_top + 20, "资源提醒");
    for (index, line) in message.lines().enumerate() {
        draw_text(
            hdc,
            bubble_left + 14,
            bubble_top + 42 + index as i32 * (text_size.max(1) + 3),
            line,
        );
    }
    SelectObject(hdc, old_font);
    DeleteObject(font);
}

/// 在指定位置绘制一段 UTF-16 文本。
unsafe fn draw_text(hdc: HDC, x: i32, y: i32, text: &str) {
    let text = wide(text);
    TextOutW(hdc, x, y, text.as_ptr(), (text.len() - 1) as i32);
}

/// 将指标数值按右侧边界对齐，确保数字和百分号落在同一列。
unsafe fn draw_right_aligned_text(hdc: HDC, right_x: i32, y: i32, text: &str) {
    let text_wide = wide(text);
    let mut extent = SIZE { cx: 0, cy: 0 };
    let text_width = if GetTextExtentPoint32W(
        hdc,
        text_wide.as_ptr(),
        (text_wide.len() - 1) as i32,
        &mut extent,
    ) != 0
    {
        extent.cx
    } else {
        0
    };
    draw_text(hdc, right_x - text_width, y, text);
}

/// 开始拖动主窗口，并记录鼠标相对窗口的位置。
unsafe fn begin_drag(runtime: &mut Runtime, hwnd: HWND) {
    let mut cursor = POINT { x: 0, y: 0 };
    GetCursorPos(&mut cursor);
    let mut rect = RECT::default();
    GetWindowRect(hwnd, &mut rect);
    runtime.dragging = true;
    runtime.moved = false;
    runtime.drag_start = cursor;
    runtime.drag_offset = POINT {
        x: cursor.x - rect.left,
        y: cursor.y - rect.top,
    };
    SetCapture(hwnd);
}

/// 按鼠标位置移动主窗口。
unsafe fn move_window_by_cursor(runtime: &mut Runtime, hwnd: HWND) {
    let mut cursor = POINT { x: 0, y: 0 };
    GetCursorPos(&mut cursor);
    if (cursor.x - runtime.drag_start.x).abs() > 3 || (cursor.y - runtime.drag_start.y).abs() > 3 {
        runtime.moved = true;
    }
    SetWindowPos(
        hwnd,
        null_mut(),
        cursor.x - runtime.drag_offset.x,
        cursor.y - runtime.drag_offset.y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE,
    );
}

/// 结束拖动并在短点击时切换详情显示。
unsafe fn end_drag(runtime: &mut Runtime, hwnd: HWND) {
    if runtime.dragging {
        runtime.dragging = false;
        ReleaseCapture();
        if !runtime.moved {
            runtime.show_detail = !runtime.show_detail;
            invalidate_window(hwnd);
        } else {
            save_window_position(runtime);
            // 拖动结束后立即持久化坐标，确保下次启动恢复最近位置。
            runtime.config.save();
        }
    }
}

/// 保存窗口左上角坐标。
unsafe fn save_window_position(runtime: &mut Runtime) {
    let mut rect = RECT::default();
    if GetWindowRect(runtime.hwnd, &mut rect) != 0 {
        runtime.config.window_x = rect.left;
        runtime.config.window_y = rect.top;
    }
}

/// 根据配置设置窗口是否置顶。
unsafe fn apply_topmost(runtime: &Runtime) {
    let target = if runtime.config.always_on_top {
        HWND_TOPMOST
    } else {
        HWND_NOTOPMOST
    };
    SetWindowPos(
        runtime.hwnd,
        target,
        0,
        0,
        0,
        0,
        SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE,
    );
}

/// 生成与宠物主体一致的 32×32 托盘图标。
unsafe fn create_pet_icon() -> HICON {
    let screen = GetDC(null_mut());
    let memory_dc = CreateCompatibleDC(screen);
    let mask_dc = CreateCompatibleDC(screen);
    let color_bitmap: HBITMAP = CreateCompatibleBitmap(screen, 32, 32);
    let mask_bitmap: HBITMAP = CreateBitmap(32, 32, 1, 1, null());
    if !screen.is_null() {
        ReleaseDC(null_mut(), screen);
    }
    if memory_dc.is_null() || mask_dc.is_null() || color_bitmap.is_null() || mask_bitmap.is_null() {
        if !memory_dc.is_null() {
            DeleteDC(memory_dc);
        }
        if !mask_dc.is_null() {
            DeleteDC(mask_dc);
        }
        if !color_bitmap.is_null() {
            DeleteObject(color_bitmap);
        }
        if !mask_bitmap.is_null() {
            DeleteObject(mask_bitmap);
        }
        return null_mut();
    }

    let old = SelectObject(memory_dc, color_bitmap);
    let old_mask = SelectObject(mask_dc, mask_bitmap);
    let background = CreateSolidBrush(0x00343B5C);
    let body = CreateSolidBrush(0x00F2C14E);
    let dark = CreateSolidBrush(0x002D3047);
    let green = CreateSolidBrush(0x0059C36A);
    let white = CreateSolidBrush(0x00FFFFFF);
    let black = CreateSolidBrush(0x00000000);
    let background_rect = RECT {
        left: 0,
        top: 0,
        right: 32,
        bottom: 32,
    };
    FillRect(memory_dc, &background_rect, background);
    SelectObject(memory_dc, body);
    RoundRect(memory_dc, 2, 2, 30, 31, 8, 8);
    SelectObject(memory_dc, dark);
    Rectangle(memory_dc, 14, 0, 18, 5);
    Ellipse(memory_dc, 8, 12, 14, 18);
    Ellipse(memory_dc, 18, 12, 24, 18);
    SelectObject(memory_dc, green);
    Ellipse(memory_dc, 14, 20, 18, 25);
    // 单色 AND 蒙版的白色区域透明，黑色区域显示机器人轮廓。
    FillRect(mask_dc, &background_rect, white);
    SelectObject(mask_dc, black);
    RoundRect(mask_dc, 2, 2, 30, 31, 8, 8);
    Rectangle(mask_dc, 14, 0, 18, 5);
    SelectObject(memory_dc, old);
    SelectObject(mask_dc, old_mask);
    DeleteObject(background);
    DeleteObject(body);
    DeleteObject(dark);
    DeleteObject(green);
    DeleteObject(white);
    DeleteObject(black);
    DeleteDC(memory_dc);
    DeleteDC(mask_dc);

    let icon_info = ICONINFO {
        fIcon: 1,
        xHotspot: 0,
        yHotspot: 0,
        hbmMask: mask_bitmap,
        hbmColor: color_bitmap,
    };
    let icon = windows_sys::Win32::UI::WindowsAndMessaging::CreateIconIndirect(&icon_info);
    DeleteObject(mask_bitmap);
    DeleteObject(color_bitmap);
    icon
}

/// 创建托盘图标。
unsafe fn add_tray_icon(hwnd: HWND, icon: HICON) {
    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ID;
    data.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
    data.uCallbackMessage = TRAY_MESSAGE;
    data.hIcon = if icon.is_null() {
        LoadIconW(null_mut(), IDI_APPLICATION)
    } else {
        icon
    };
    let tip = wide("sys_pet 系统监控");
    for (index, value) in tip.iter().take(data.szTip.len()).enumerate() {
        data.szTip[index] = *value;
    }
    Shell_NotifyIconW(NIM_ADD, &mut data);
}

/// 删除托盘图标。
unsafe fn remove_tray_icon(hwnd: HWND) {
    let mut data: NOTIFYICONDATAW = zeroed();
    data.cbSize = size_of::<NOTIFYICONDATAW>() as u32;
    data.hWnd = hwnd;
    data.uID = TRAY_ID;
    Shell_NotifyIconW(NIM_DELETE, &mut data);
}

/// 注册用于显示或隐藏宠物窗口的全局快捷键。
unsafe fn register_global_hotkey(hwnd: HWND, modifiers: u32, vk: u32) -> bool {
    if vk == 0 {
        return false;
    }
    let modifiers = modifiers & (MOD_CONTROL | MOD_ALT | MOD_SHIFT);
    RegisterHotKey(hwnd, HOTKEY_ID, modifiers, vk) != 0
}

/// 注销用于显示或隐藏宠物窗口的全局快捷键。
unsafe fn unregister_global_hotkey(hwnd: HWND) {
    UnregisterHotKey(hwnd, HOTKEY_ID);
}

/// 显示主窗口右键菜单。
unsafe fn show_context_menu(hwnd: HWND, runtime: &mut Runtime) {
    let menu = CreatePopupMenu();
    AppendMenuW(menu, MF_STRING, MENU_SETTINGS, wide("设置").as_ptr());
    AppendMenuW(
        menu,
        MF_STRING,
        MENU_PAUSE,
        wide(if runtime.paused {
            "继续监控"
        } else {
            "暂停监控"
        })
        .as_ptr(),
    );
    AppendMenuW(menu, MF_STRING, MENU_TOPMOST, wide("窗口置顶").as_ptr());
    CheckMenuItem(
        menu,
        MENU_TOPMOST as u32,
        if runtime.config.always_on_top {
            MF_CHECKED
        } else {
            MF_UNCHECKED
        },
    );
    AppendMenuW(menu, MF_SEPARATOR, 0, null());
    AppendMenuW(menu, MF_STRING, MENU_EXIT, wide("退出").as_ptr());
    let mut cursor = POINT { x: 0, y: 0 };
    GetCursorPos(&mut cursor);
    let command = TrackPopupMenu(menu, TPM_RETURNCMD, cursor.x, cursor.y, 0, hwnd, null());
    DestroyMenu(menu);
    if command != 0 {
        handle_main_command(runtime, command as usize);
    }
}

/// 处理主菜单命令。
unsafe fn handle_main_command(runtime: &mut Runtime, command: usize) {
    match command {
        MENU_SETTINGS => open_settings(runtime),
        MENU_PAUSE => {
            runtime.paused = !runtime.paused;
            invalidate_window(runtime.hwnd);
        }
        MENU_TOPMOST => {
            runtime.config.always_on_top = !runtime.config.always_on_top;
            apply_topmost(runtime);
            runtime.config.save();
        }
        MENU_EXIT => {
            PostMessageW(runtime.hwnd, WM_CLOSE, 0, 0);
        }
        _ => {}
    }
}

/// 打开按需创建的设置窗口。
unsafe fn open_settings(runtime: &mut Runtime) {
    if !runtime.settings_hwnd.is_null() {
        center_settings_on_pet(runtime, runtime.settings_hwnd);
        ShowWindow(runtime.settings_hwnd, SW_SHOW);
        return;
    }
    let instance = GetModuleHandleW(null());
    let class_name = wide("sys_pet.SettingsWindow");
    let title = wide("sys_pet 设置");
    let (settings_x, settings_y) = settings_origin(runtime);
    let hwnd = CreateWindowExW(
        WS_EX_TOOLWINDOW,
        class_name.as_ptr(),
        title.as_ptr(),
        WS_OVERLAPPED | WS_CAPTION | WS_SYSMENU,
        settings_x,
        settings_y,
        SETTINGS_WIDTH,
        SETTINGS_HEIGHT,
        runtime.hwnd,
        null_mut(),
        instance,
        runtime as *mut Runtime as *const c_void,
    );
    runtime.settings_hwnd = hwnd;
    ShowWindow(hwnd, SW_SHOW);
    UpdateWindow(hwnd);
}

/// 计算设置窗口相对于宠物本体中心的位置。
unsafe fn settings_origin(runtime: &Runtime) -> (i32, i32) {
    let mut pet_rect = RECT::default();
    if GetWindowRect(runtime.hwnd, &mut pet_rect) == 0 {
        return (80, 80);
    }
    let pet_center_x = pet_rect.left + runtime.config.size / 2;
    let pet_center_y = pet_rect.top + runtime.config.size / 2;
    (
        pet_center_x - SETTINGS_WIDTH / 2,
        pet_center_y - SETTINGS_HEIGHT / 2,
    )
}

/// 将已存在的设置窗口重新对准当前宠物中心。
unsafe fn center_settings_on_pet(runtime: &Runtime, settings_hwnd: HWND) {
    let (x, y) = settings_origin(runtime);
    SetWindowPos(
        settings_hwnd,
        null_mut(),
        x,
        y,
        0,
        0,
        SWP_NOSIZE | SWP_NOACTIVATE,
    );
}

/// 创建设置窗口中的控件。
unsafe fn create_settings_controls(hwnd: HWND, runtime: &Runtime) {
    let font = GetStockObject(DEFAULT_GUI_FONT as i32);
    create_label(hwnd, "基础刷新间隔（毫秒）", 20, 20, 150, 22);
    create_edit(
        hwnd,
        CONTROL_REFRESH,
        &runtime.config.refresh_ms.to_string(),
        190,
        18,
        120,
        24,
    );
    create_label(hwnd, "磁盘读写间隔（毫秒）", 20, 55, 150, 22);
    create_edit(
        hwnd,
        CONTROL_DISK_IO,
        &runtime.config.disk_io_ms.to_string(),
        190,
        53,
        120,
        24,
    );
    create_label(hwnd, "磁盘空间间隔（毫秒）", 20, 90, 150, 22);
    create_edit(
        hwnd,
        CONTROL_DISK_SPACE,
        &runtime.config.disk_space_ms.to_string(),
        190,
        88,
        120,
        24,
    );
    create_label(hwnd, "宠物尺寸（像素）", 20, 125, 160, 22);
    create_edit(
        hwnd,
        CONTROL_SIZE,
        &runtime.config.size.to_string(),
        190,
        123,
        120,
        24,
    );
    create_label(hwnd, "透明度（80-255）", 20, 160, 150, 22);
    create_edit(
        hwnd,
        CONTROL_OPACITY,
        &runtime.config.opacity.to_string(),
        190,
        158,
        120,
        24,
    );
    create_label(hwnd, "文字大小（像素）", 20, 195, 150, 22);
    create_edit(
        hwnd,
        CONTROL_TEXT_SIZE,
        &runtime.config.text_size.to_string(),
        190,
        193,
        120,
        24,
    );
    create_label(hwnd, "CPU 提示阈值（%）", 20, 230, 150, 22);
    create_edit(
        hwnd,
        CONTROL_CPU_ALERT,
        &runtime.config.cpu_alert_percent.to_string(),
        190,
        228,
        120,
        24,
    );
    create_label(hwnd, "内存提示阈值（%）", 20, 265, 150, 22);
    create_edit(
        hwnd,
        CONTROL_MEMORY_ALERT,
        &runtime.config.memory_alert_percent.to_string(),
        190,
        263,
        120,
        24,
    );
    create_label(hwnd, "磁盘提示阈值（%）", 20, 300, 150, 22);
    create_edit(
        hwnd,
        CONTROL_DISK_ALERT,
        &runtime.config.disk_alert_percent.to_string(),
        190,
        298,
        120,
        24,
    );
    create_label(hwnd, "显示/隐藏快捷键", 20, 335, 150, 22);
    let hotkey_control = CreateWindowExW(
        WS_EX_CLIENTEDGE,
        HOTKEY_CLASS,
        null(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP,
        190,
        333,
        120,
        24,
        hwnd,
        CONTROL_HOTKEY as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(
        hotkey_control,
        HKM_SETHOTKEY,
        pack_hotkey_for_control(runtime.config.hotkey_vk, runtime.config.hotkey_modifiers)
            as WPARAM,
        0,
    );
    SendMessageW(hotkey_control, 0x0030, font as WPARAM, 1);
    SetFocus(hotkey_control);
    create_checkbox(
        hwnd,
        CONTROL_TOPMOST,
        "窗口置顶",
        20,
        370,
        runtime.config.always_on_top,
    );
    create_checkbox(
        hwnd,
        CONTROL_AUTOSTART,
        "随 Windows 启动",
        150,
        370,
        runtime.config.autostart,
    );
    let button = CreateWindowExW(
        0,
        wide("BUTTON").as_ptr(),
        wide("保存").as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_PUSHBUTTON as u32,
        120,
        407,
        120,
        32,
        hwnd,
        CONTROL_SAVE as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(button, 0x0030, font as WPARAM, 1);
}

/// 创建一个静态标签控件。
unsafe fn create_label(hwnd: HWND, text: &str, x: i32, y: i32, width: i32, height: i32) {
    CreateWindowExW(
        0,
        wide("STATIC").as_ptr(),
        wide(text).as_ptr(),
        WS_CHILD | WS_VISIBLE,
        x,
        y,
        width,
        height,
        hwnd,
        null_mut(),
        GetModuleHandleW(null()),
        null(),
    );
}

/// 创建一个数字输入控件。
unsafe fn create_edit(hwnd: HWND, id: usize, text: &str, x: i32, y: i32, width: i32, height: i32) {
    CreateWindowExW(
        WS_EX_CLIENTEDGE,
        wide("EDIT").as_ptr(),
        wide(text).as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | ES_NUMBER as u32 | ES_AUTOHSCROLL as u32,
        x,
        y,
        width,
        height,
        hwnd,
        id as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
}

/// 创建一个复选框控件并设置初始状态。
unsafe fn create_checkbox(hwnd: HWND, id: usize, text: &str, x: i32, y: i32, checked: bool) {
    let checkbox = CreateWindowExW(
        0,
        wide("BUTTON").as_ptr(),
        wide(text).as_ptr(),
        WS_CHILD | WS_VISIBLE | WS_TABSTOP | BS_AUTOCHECKBOX as u32,
        x,
        y,
        130,
        24,
        hwnd,
        id as HMENU,
        GetModuleHandleW(null()),
        null(),
    );
    SendMessageW(checkbox, 0x00F1, if checked { 1 } else { 0 }, 0);
}

/// 将配置中的全局热键转换为原生快捷键控件使用的编码。
fn pack_hotkey_for_control(vk: u32, modifiers: u32) -> u32 {
    let mut control_modifiers = 0;
    if modifiers & MOD_SHIFT != 0 {
        control_modifiers |= HOTKEYF_SHIFT;
    }
    if modifiers & MOD_CONTROL != 0 {
        control_modifiers |= HOTKEYF_CONTROL;
    }
    if modifiers & MOD_ALT != 0 {
        control_modifiers |= HOTKEYF_ALT;
    }
    (vk & 0xFF) | ((control_modifiers & 0xFF) << 8)
}

/// 从原生快捷键控件读取虚拟键码和修饰键组合。
unsafe fn read_hotkey_from_control(hwnd: HWND) -> Option<(u32, u32)> {
    let control = GetDlgItem(hwnd, CONTROL_HOTKEY as i32);
    let value = SendMessageW(control, HKM_GETHOTKEY, 0, 0) as u32;
    let vk = value & 0xFF;
    if vk == 0 {
        return None;
    }

    let control_modifiers = (value >> 8) & 0xFF;
    let mut modifiers = 0;
    if control_modifiers & HOTKEYF_SHIFT != 0 {
        modifiers |= MOD_SHIFT;
    }
    if control_modifiers & HOTKEYF_CONTROL != 0 {
        modifiers |= MOD_CONTROL;
    }
    if control_modifiers & HOTKEYF_ALT != 0 {
        modifiers |= MOD_ALT;
    }
    Some((vk, modifiers))
}

/// 从设置控件读取、校验并持久化配置。
unsafe fn save_settings_from_controls(hwnd: HWND, runtime: &mut Runtime) {
    runtime.config.refresh_ms = read_number(hwnd, CONTROL_REFRESH, 1_000).clamp(500, 10_000);
    runtime.config.disk_io_ms = read_number(hwnd, CONTROL_DISK_IO, 1_000).clamp(500, 10_000);
    runtime.config.disk_space_ms =
        read_number(hwnd, CONTROL_DISK_SPACE, 10_000).clamp(5_000, 60_000);
    runtime.config.size = read_positive_size(hwnd, CONTROL_SIZE, 144);
    runtime.config.opacity = read_number(hwnd, CONTROL_OPACITY, 245).clamp(80, 255) as u8;
    runtime.config.text_size = read_positive_size(hwnd, CONTROL_TEXT_SIZE, 16);
    runtime.config.cpu_alert_percent = read_number(hwnd, CONTROL_CPU_ALERT, 80).clamp(1, 100);
    runtime.config.memory_alert_percent = read_number(hwnd, CONTROL_MEMORY_ALERT, 80).clamp(1, 100);
    runtime.config.disk_alert_percent = read_number(hwnd, CONTROL_DISK_ALERT, 90).clamp(1, 100);
    runtime.config.always_on_top = is_checked(GetDlgItem(hwnd, CONTROL_TOPMOST as i32));
    runtime.config.autostart = is_checked(GetDlgItem(hwnd, CONTROL_AUTOSTART as i32));

    let old_hotkey = (runtime.config.hotkey_vk, runtime.config.hotkey_modifiers);
    let selected_hotkey = read_hotkey_from_control(hwnd).unwrap_or(old_hotkey);
    if runtime.hotkey_registered {
        unregister_global_hotkey(runtime.hwnd);
        runtime.hotkey_registered = false;
    }
    runtime.config.hotkey_vk = selected_hotkey.0;
    runtime.config.hotkey_modifiers = selected_hotkey.1;
    runtime.hotkey_registered = register_global_hotkey(
        runtime.hwnd,
        runtime.config.hotkey_modifiers,
        runtime.config.hotkey_vk,
    );
    if !runtime.hotkey_registered {
        runtime.config.hotkey_vk = old_hotkey.0;
        runtime.config.hotkey_modifiers = old_hotkey.1;
        runtime.hotkey_registered = register_global_hotkey(
            runtime.hwnd,
            runtime.config.hotkey_modifiers,
            runtime.config.hotkey_vk,
        );
        let control = GetDlgItem(hwnd, CONTROL_HOTKEY as i32);
        SendMessageW(
            control,
            HKM_SETHOTKEY,
            pack_hotkey_for_control(old_hotkey.0, old_hotkey.1) as WPARAM,
            0,
        );
        let title = wide("快捷键设置");
        let message = wide("快捷键注册失败，可能已被其他程序占用，已恢复原快捷键。");
        MessageBoxW(
            hwnd,
            message.as_ptr(),
            title.as_ptr(),
            MB_OK | MB_ICONWARNING,
        );
    }
    SetLayeredWindowAttributes(
        runtime.hwnd,
        0x00FF00FF,
        runtime.config.opacity,
        LWA_COLORKEY | LWA_ALPHA,
    );
    resize_main_window(runtime);
    apply_topmost(runtime);
    set_autostart(runtime.config.autostart);
    runtime.config.save();
    invalidate_window(runtime.hwnd);
    DestroyWindow(hwnd);
}

/// 读取数字输入框中的数值。
unsafe fn read_number(hwnd: HWND, id: usize, fallback: u32) -> u32 {
    let control = GetDlgItem(hwnd, id as i32);
    let length = GetWindowTextLengthW(control);
    if length <= 0 {
        return fallback;
    }
    let mut buffer = vec![0u16; length as usize + 1];
    GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32);
    String::from_utf16_lossy(&buffer)
        .trim_matches('\0')
        .parse()
        .unwrap_or(fallback)
}

/// 读取不设上限的正整数宠物尺寸，非法或非正数时保留原值。
unsafe fn read_positive_size(hwnd: HWND, id: usize, fallback: i32) -> i32 {
    let control = GetDlgItem(hwnd, id as i32);
    let length = GetWindowTextLengthW(control);
    if length <= 0 {
        return fallback;
    }
    let mut buffer = vec![0u16; length as usize + 1];
    GetWindowTextW(control, buffer.as_mut_ptr(), buffer.len() as i32);
    let value = String::from_utf16_lossy(&buffer);
    let Ok(value) = value.trim_matches('\0').parse::<i64>() else {
        return fallback;
    };
    if value <= 0 {
        return fallback;
    }
    value.min(i32::MAX as i64) as i32
}

/// 读取复选框是否处于选中状态。
unsafe fn is_checked(control: HWND) -> bool {
    SendMessageW(control, 0x00F0, 0, 0) == 1
}

/// 修改当前用户的开机启动注册表项。
unsafe fn set_autostart(enabled: bool) {
    let subkey = wide("Software\\Microsoft\\Windows\\CurrentVersion\\Run");
    let value_name = wide("sys_pet");
    let mut key: HKEY = null_mut();
    if RegOpenKeyExW(
        HKEY_CURRENT_USER,
        subkey.as_ptr(),
        0,
        KEY_SET_VALUE,
        &mut key,
    ) != 0
    {
        return;
    }
    if enabled {
        let mut path = [0u16; 32768];
        let length = GetModuleFileNameW(null_mut(), path.as_mut_ptr(), path.len() as u32);
        if length > 0 {
            let mut command = Vec::with_capacity(length as usize + 3);
            command.push('"' as u16);
            command.extend_from_slice(&path[..length as usize]);
            command.push('"' as u16);
            command.push(0);
            RegSetValueExW(
                key,
                value_name.as_ptr(),
                0,
                REG_SZ,
                command.as_ptr() as *const u8,
                (command.len() * 2) as u32,
            );
        }
    } else {
        RegDeleteValueW(key, value_name.as_ptr());
    }
    RegCloseKey(key);
}

/// 切换主窗口的显示状态。
unsafe fn toggle_window_visibility(hwnd: HWND) {
    if IsWindowVisible(hwnd) != 0 {
        ShowWindow(hwnd, SW_HIDE);
    } else {
        ShowWindow(hwnd, SW_SHOW);
    }
}

/// 让窗口立即重绘。
unsafe fn invalidate_window(hwnd: HWND) {
    windows_sys::Win32::Graphics::Gdi::InvalidateRect(hwnd, null(), 0);
}
