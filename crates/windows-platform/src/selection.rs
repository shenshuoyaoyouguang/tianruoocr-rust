//! 绘制顺序为原始截图、选区外遮罩、边框与文字；裁剪只读取原始位图。
//! 画笔、画刷、字体与背景缓存由一次框选持有，DPI 变化替换字体；退出自动释放。
use super::{
    ScreenBounds,
    capture::{CaptureHandles, capture_with_bitmap},
    geometry::{
        hint::{HintCache, HintRect, placement as hint_placement},
        label_placement, logical_size, selection_is_large_enough,
    },
};
use std::sync::mpsc::{Receiver, TryRecvError};
use tianruo_core::{ImageInput, OcrError, Point};
use windows::{
    Win32::{
        Foundation::{COLORREF, HINSTANCE, HWND, LPARAM, LRESULT, POINT, RECT, WPARAM},
        Graphics::Gdi::*,
        UI::{
            HiDpi::{GetDpiForMonitor, MDT_EFFECTIVE_DPI},
            Input::KeyboardAndMouse::{
                GetCapture, MOD_NOREPEAT, RegisterHotKey, ReleaseCapture, SetCapture,
                UnregisterHotKey, VK_ESCAPE,
            },
            WindowsAndMessaging::*,
        },
    },
    core::w,
};

const RELEASING: isize = 1;
const CANCELLED: isize = 2;
const ESCAPE_HOTKEY: i32 = 1;
const DPI_REFRESH: u32 = WM_APP + 1;

// 原生平台绘制令牌，不依赖桌面端主题模块。
const BRAND: COLORREF = COLORREF(0x00eb6325);
const SURFACE: COLORREF = COLORREF(0x002a170f);
const WHITE: COLORREF = COLORREF(0x00ffffff);
const HINT_TEXT: &str = "拖动鼠标框选要识别的文字 · 松开识别 · Esc 或 右键 取消";

struct PaintResources {
    dark_dc: HDC,
    dark_bitmap: HBITMAP,
    brand: HBRUSH,
    surface: HBRUSH,
    white: HBRUSH,
    border_pen: HPEN,
    outer_pen: HPEN,
    font: HFONT,
    label_font: HFONT,
    dpi: u32,
    hints: HintCache,
}

impl Drop for PaintResources {
    fn drop(&mut self) {
        unsafe {
            // 先释放 DC，保证位图不再被选中；字体每次绘制后均恢复原对象。
            if !self.dark_dc.is_invalid() {
                let _ = DeleteDC(self.dark_dc);
            }
            let objects: [HGDIOBJ; 8] = [
                self.dark_bitmap.into(),
                self.brand.into(),
                self.surface.into(),
                self.white.into(),
                self.font.into(),
                self.label_font.into(),
                self.border_pen.into(),
                self.outer_pen.into(),
            ];
            for object in objects {
                if !object.is_invalid() {
                    let _ = DeleteObject(object);
                }
            }
        }
    }
}

impl PaintResources {
    fn new(bitmap: HDC, dpi: u32) -> Result<Self, OcrError> {
        unsafe {
            let mut resources = Self {
                dark_dc: CreateCompatibleDC(Some(bitmap)),
                dark_bitmap: HBITMAP::default(),
                brand: CreateSolidBrush(BRAND),
                surface: CreateSolidBrush(SURFACE),
                white: CreateSolidBrush(WHITE),
                border_pen: CreatePen(PS_SOLID, 2, BRAND),
                outer_pen: CreatePen(PS_SOLID, 1, WHITE),
                font: HFONT::default(),
                label_font: HFONT::default(),
                dpi: 0,
                hints: HintCache::default(),
            };
            resources.dark_bitmap = CreateCompatibleBitmap(bitmap, 1, 1);
            if resources.dark_dc.is_invalid()
                || resources.dark_bitmap.is_invalid()
                || resources.brand.is_invalid()
                || resources.surface.is_invalid()
                || resources.white.is_invalid()
                || resources.border_pen.is_invalid()
                || resources.outer_pen.is_invalid()
            {
                return Err(OcrError::Backend("无法创建框选绘图资源".into()));
            }
            if SelectObject(resources.dark_dc, resources.dark_bitmap.into()).is_invalid() {
                return Err(OcrError::Backend("无法选择框选遮罩位图".into()));
            }
            if FillRect(
                resources.dark_dc,
                &RECT {
                    left: 0,
                    top: 0,
                    right: 1,
                    bottom: 1,
                },
                resources.surface,
            ) == 0
            {
                return Err(OcrError::Backend("无法填充框选遮罩".into()));
            }
            resources.update_dpi(dpi)?;
            Ok(resources)
        }
    }

    fn update_dpi(&mut self, dpi: u32) -> Result<(), OcrError> {
        let dpi = dpi.max(96);
        if self.dpi == dpi {
            return Ok(());
        }
        unsafe {
            let make_font = |pixels: u32, face: windows::core::PCWSTR| {
                CreateFontW(
                    -(((pixels * dpi + 48) / 96) as i32),
                    0,
                    0,
                    0,
                    FW_NORMAL.0 as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET,
                    OUT_DEFAULT_PRECIS,
                    CLIP_DEFAULT_PRECIS,
                    CLEARTYPE_QUALITY,
                    DEFAULT_PITCH.0 as u32,
                    face,
                )
            };
            let font = make_font(13, w!("Microsoft YaHei UI"));
            if font.is_invalid() {
                return Err(OcrError::Backend("无法创建框选提示字体".into()));
            }
            let label_font = make_font(11, w!("Consolas"));
            if label_font.is_invalid() {
                let _ = DeleteObject(font.into());
                return Err(OcrError::Backend("无法创建框选尺寸字体".into()));
            }
            let previous = std::mem::replace(&mut self.font, font);
            if !previous.is_invalid() {
                let _ = DeleteObject(previous.into());
            }
            let previous = std::mem::replace(&mut self.label_font, label_font);
            if !previous.is_invalid() {
                let _ = DeleteObject(previous.into());
            }
        }
        self.dpi = dpi;
        Ok(())
    }

    fn scaled(&self, value: i32) -> i32 {
        ((i64::from(value) * i64::from(self.dpi) + 48) / 96) as i32
    }
}

fn monitor_dpi(point: Point) -> u32 {
    let mut x = 96;
    let mut y = 96;
    unsafe {
        let monitor = MonitorFromPoint(
            POINT {
                x: point.x,
                y: point.y,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        if GetDpiForMonitor(monitor, MDT_EFFECTIVE_DPI, &mut x, &mut y).is_err() {
            return 96;
        }
    }
    x.max(96)
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    unsafe {
        if message == WM_DPICHANGED {
            // DPI 通知可能同步到达，将更新排入拥有绘图资源的框选消息循环。
            let _ = PostMessageW(Some(hwnd), DPI_REFRESH, WPARAM(0), LPARAM(0));
            return LRESULT(0);
        }
        if matches!(message, WM_DESTROY | WM_CANCELMODE | WM_DISPLAYCHANGE)
            || (message == WM_CAPTURECHANGED && GetWindowLongPtrW(hwnd, GWLP_USERDATA) != RELEASING)
        {
            // Sent messages can run inside GetMessageW before an already queued button-up.
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, CANCELLED);
            PostQuitMessage(0);
            return LRESULT(0);
        }
        DefWindowProcW(hwnd, message, wparam, lparam)
    }
}

/// 使用原始桌面位图框选；Esc、右键、取消请求或任一边小于 4 物理像素均不返回图片。
pub fn select_screen_region(
    parent: isize,
    cancelled: &Receiver<()>,
) -> Result<Option<ImageInput>, OcrError> {
    let (desktop, handles) = capture_with_bitmap()?;
    if !matches!(cancelled.try_recv(), Err(TryRecvError::Empty)) {
        return Ok(None);
    }
    // The popup and its message queue belong to this capture worker only.
    unsafe {
        let instance =
            HINSTANCE(GetWindowLongPtrW(HWND(parent as *mut _), GWLP_HINSTANCE) as *mut _);
        let name = w!("TianruoScreenSelection");
        let mut class = WNDCLASSW::default();
        if GetClassInfoW(Some(instance), name, &mut class).is_err() {
            class = WNDCLASSW {
                hInstance: instance,
                lpszClassName: name,
                hCursor: LoadCursorW(None, IDC_CROSS)
                    .map_err(|err| OcrError::Backend(format!("LoadCursorW failed: {err}")))?,
                lpfnWndProc: Some(window_proc),
                ..Default::default()
            };
            if RegisterClassW(&class) == 0 {
                return Err(OcrError::Backend("RegisterClassW failed".into()));
            }
        }
        let hwnd = CreateWindowExW(
            WS_EX_TOPMOST | WS_EX_TOOLWINDOW,
            name,
            w!(""),
            WS_POPUP,
            desktop.origin.x,
            desktop.origin.y,
            desktop.width,
            desktop.height,
            None,
            None,
            Some(instance),
            None,
        )
        .map_err(|err| OcrError::Backend(format!("CreateWindowExW failed: {err}")))?;
        // Focus cannot deliver Escape if another window has registered it globally.
        let result =
            match RegisterHotKey(Some(hwnd), ESCAPE_HOTKEY, MOD_NOREPEAT, VK_ESCAPE.0.into()) {
                Ok(()) => {
                    let result = run_selection(hwnd, desktop, &handles, cancelled);
                    let _ = UnregisterHotKey(Some(hwnd), ESCAPE_HOTKEY);
                    result
                }
                Err(err) => Err(OcrError::Backend(format!(
                    "无法注册 Esc 取消截图，请检查热键冲突：{err}"
                ))),
            };
        let _ = DestroyWindow(hwnd);
        result
    }
}

fn run_selection(
    hwnd: HWND,
    desktop: ScreenBounds,
    handles: &CaptureHandles,
    cancelled: &Receiver<()>,
) -> Result<Option<ImageInput>, OcrError> {
    let mut anchor = None;
    let mut pointer = Point::default();
    let mut msg = MSG::default();
    let mut screen_pointer = POINT::default();
    unsafe {
        let _ = GetCursorPos(&mut screen_pointer);
    }
    let mut anchor_screen = Point {
        x: screen_pointer.x,
        y: screen_pointer.y,
    };
    let mut resources = PaintResources::new(handles.memory, monitor_dpi(anchor_screen))?;
    unsafe {
        if SetTimer(Some(hwnd), 1, 50, None) == 0 {
            return Err(OcrError::Backend("SetTimer failed".into()));
        }
        let _ = ShowWindow(hwnd, SW_SHOW);
        let _ = SetForegroundWindow(hwnd);
        if GetForegroundWindow() != hwnd {
            let _ = SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                0,
                0,
                0,
                0,
                SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW,
            );
        }
        let _ = InvalidateRect(Some(hwnd), None, false);
        loop {
            match GetMessageW(&mut msg, None, 0, 0).0 {
                -1 => return Err(OcrError::Backend("GetMessageW failed".into())),
                0 => return Ok(None),
                _ => {}
            }
            if !IsWindow(Some(hwnd)).as_bool()
                || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
            {
                return Ok(None);
            }
            if msg.hwnd != hwnd {
                DispatchMessageW(&msg);
                continue;
            }
            match msg.message {
                WM_TIMER => {
                    if !matches!(cancelled.try_recv(), Err(TryRecvError::Empty)) {
                        return Ok(None);
                    }
                }
                WM_HOTKEY if msg.wParam.0 == ESCAPE_HOTKEY as usize => return Ok(None),
                WM_KEYDOWN if msg.wParam.0 == VK_ESCAPE.0 as usize => return Ok(None),
                WM_RBUTTONDOWN => return Ok(None),
                WM_LBUTTONDOWN | WM_MOUSEMOVE | WM_LBUTTONUP => {
                    pointer = desktop.local_point(Point {
                        x: msg.pt.x,
                        y: msg.pt.y,
                    });
                    if msg.message == WM_LBUTTONDOWN {
                        SetCapture(hwnd);
                        if GetCapture() != hwnd {
                            return Ok(None);
                        }
                        anchor = Some(pointer);
                        anchor_screen = Point {
                            x: msg.pt.x,
                            y: msg.pt.y,
                        };
                    }
                    if anchor.is_none() {
                        anchor_screen = Point {
                            x: msg.pt.x,
                            y: msg.pt.y,
                        };
                    }
                    resources.update_dpi(monitor_dpi(anchor_screen))?;
                    let Some(start) = anchor else {
                        let _ = InvalidateRect(Some(hwnd), None, false);
                        continue;
                    };
                    if msg.message == WM_LBUTTONUP {
                        if GetCapture() != hwnd
                            || !matches!(cancelled.try_recv(), Err(TryRecvError::Empty))
                        {
                            return Ok(None);
                        }
                        // ReleaseCapture synchronously sends WM_CAPTURECHANGED even on success.
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, RELEASING);
                        if ReleaseCapture().is_err()
                            || GetWindowLongPtrW(hwnd, GWLP_USERDATA) == CANCELLED
                        {
                            return Ok(None);
                        }
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        if !selection_is_large_enough(start, pointer) {
                            return Ok(None);
                        }
                        if let Some(image) = desktop.read_drag(handles.pixels(), start, pointer)? {
                            return Ok(Some(image));
                        }
                    }
                    // 标签可能移到选区之外，重绘整个浮层以清除上一帧。
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                DPI_REFRESH => {
                    resources.update_dpi(monitor_dpi(anchor_screen))?;
                    let _ = InvalidateRect(Some(hwnd), None, false);
                }
                WM_PAINT => paint_selection(
                    hwnd,
                    handles,
                    desktop,
                    anchor,
                    pointer,
                    anchor_screen,
                    &mut resources,
                )?,
                _ => {
                    DispatchMessageW(&msg);
                }
            }
        }
    }
}

fn paint_selection(
    hwnd: HWND,
    handles: &CaptureHandles,
    desktop: ScreenBounds,
    anchor: Option<Point>,
    pointer: Point,
    anchor_screen: Point,
    resources: &mut PaintResources,
) -> Result<(), OcrError> {
    unsafe {
        let mut paint = PAINTSTRUCT::default();
        let dc = BeginPaint(hwnd, &mut paint);
        let result = (|| {
            let rect = paint.rcPaint;
            BitBlt(
                dc,
                rect.left,
                rect.top,
                rect.right - rect.left,
                rect.bottom - rect.top,
                Some(handles.memory),
                rect.left,
                rect.top,
                SRCCOPY,
            )
            .map_err(|err| OcrError::Backend(format!("BitBlt failed: {err}")))?;
            let selected = anchor.map(|start| RECT {
                left: start.x.min(pointer.x),
                top: start.y.min(pointer.y),
                right: start.x.max(pointer.x),
                bottom: start.y.max(pointer.y),
            });
            let full = RECT {
                left: 0,
                top: 0,
                right: desktop.width,
                bottom: desktop.height,
            };
            let parts = selected.map_or(
                [full, RECT::default(), RECT::default(), RECT::default()],
                |r| {
                    [
                        RECT {
                            bottom: r.top,
                            ..full
                        },
                        RECT {
                            top: r.bottom,
                            ..full
                        },
                        RECT {
                            top: r.top,
                            bottom: r.bottom,
                            right: r.left,
                            ..full
                        },
                        RECT {
                            top: r.top,
                            bottom: r.bottom,
                            left: r.right,
                            ..full
                        },
                    ]
                },
            );
            for r in parts {
                if r.right > r.left
                    && r.bottom > r.top
                    && !AlphaBlend(
                        dc,
                        r.left,
                        r.top,
                        r.right - r.left,
                        r.bottom - r.top,
                        resources.dark_dc,
                        0,
                        0,
                        1,
                        1,
                        BLENDFUNCTION {
                            BlendOp: AC_SRC_OVER as u8,
                            BlendFlags: 0,
                            SourceConstantAlpha: 140,
                            AlphaFormat: 0,
                        },
                    )
                    .as_bool()
                {
                    return Err(OcrError::Backend("无法绘制框选遮罩".into()));
                }
            }
            let hint_rect = paint_hint_background(
                dc,
                handles,
                desktop,
                anchor.map(|start| (start, pointer)),
                anchor_screen,
                resources,
            )?;
            if let Some(border) = selected
                && border.right > border.left
                && border.bottom > border.top
            {
                let outer = RECT {
                    left: border.left - 2,
                    top: border.top - 2,
                    right: border.right + 2,
                    bottom: border.bottom + 2,
                };
                let old_brush = SelectObject(dc, GetStockObject(NULL_BRUSH));
                let old_pen = SelectObject(dc, resources.outer_pen.into());
                let _ = RoundRect(dc, outer.left, outer.top, outer.right, outer.bottom, 8, 8);
                SelectObject(dc, resources.border_pen.into());
                let _ = RoundRect(
                    dc,
                    border.left + 1,
                    border.top + 1,
                    border.right,
                    border.bottom,
                    4,
                    4,
                );
                SelectObject(dc, old_pen);
                SelectObject(dc, old_brush);
                let r = selected.unwrap_or_default();
                for (x, y) in [
                    (r.left, r.top),
                    (r.right, r.top),
                    (r.left, r.bottom),
                    (r.right, r.bottom),
                ] {
                    FillRect(
                        dc,
                        &RECT {
                            left: x - 3,
                            top: y - 3,
                            right: x + 3,
                            bottom: y + 3,
                        },
                        resources.white,
                    );
                }
            }
            let old_font = SelectObject(dc, resources.label_font.into());
            let old_mode = SetBkMode(dc, TRANSPARENT);
            let old_color = SetTextColor(dc, WHITE);
            if let Some(r) = selected {
                let (width, height) = logical_size(
                    r.left.abs_diff(r.right),
                    r.top.abs_diff(r.bottom),
                    resources.dpi,
                );
                // 标签统一显示逻辑像素并带 px；位图裁剪仍使用物理像素。
                let text = format!("{width} × {height} px");
                let extent = text_extent(dc, &text, resources);
                let position = label_placement(
                    (
                        Point {
                            x: r.left,
                            y: r.top,
                        },
                        Point {
                            x: r.right,
                            y: r.bottom,
                        },
                    ),
                    pointer,
                    (desktop.width, desktop.height),
                    extent,
                );
                draw_label(
                    dc,
                    &text,
                    RECT {
                        left: position.x,
                        top: position.y,
                        right: position.x + extent.0,
                        bottom: position.y + extent.1,
                    },
                    resources,
                    resources.scaled(5),
                    true,
                );
            }
            SelectObject(dc, resources.font.into());
            let mut hint_text: Vec<u16> = HINT_TEXT.encode_utf16().collect();
            let mut hint_bounds = RECT {
                left: hint_rect.left,
                top: hint_rect.top,
                right: hint_rect.right,
                bottom: hint_rect.bottom,
            };
            DrawTextW(
                dc,
                &mut hint_text,
                &mut hint_bounds,
                DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
            );
            SetTextColor(dc, old_color);
            SetBkMode(dc, BACKGROUND_MODE(old_mode as u32));
            SelectObject(dc, old_font);
            Ok(())
        })();
        let _ = EndPaint(hwnd, &paint);
        result
    }
}

unsafe fn text_extent(dc: HDC, text: &str, resources: &PaintResources) -> (i32, i32) {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    let mut rect = RECT::default();
    unsafe {
        DrawTextW(dc, &mut text, &mut rect, DT_CALCRECT | DT_SINGLELINE);
    }
    (
        rect.right + resources.scaled(24),
        (rect.bottom + resources.scaled(12)).max(resources.scaled(26)),
    )
}

unsafe fn draw_label(
    dc: HDC,
    text: &str,
    mut rect: RECT,
    resources: &PaintResources,
    radius: i32,
    dot: bool,
) {
    let mut text: Vec<u16> = text.encode_utf16().collect();
    unsafe {
        let old_pen = SelectObject(dc, GetStockObject(NULL_PEN));
        let old_brush = SelectObject(dc, resources.surface.into());
        let _ = RoundRect(
            dc,
            rect.left,
            rect.top,
            rect.right,
            rect.bottom,
            radius * 2,
            radius * 2,
        );
        if dot {
            SelectObject(dc, resources.brand.into());
            let diameter = resources.scaled(5);
            let x = rect.left + resources.scaled(6);
            let y = rect.top + (rect.bottom - rect.top - diameter) / 2;
            let _ = Ellipse(dc, x, y, x + diameter, y + diameter);
        }
        SelectObject(dc, old_brush);
        SelectObject(dc, old_pen);
        DrawTextW(
            dc,
            &mut text,
            &mut rect,
            DT_CENTER | DT_VCENTER | DT_SINGLELINE | DT_END_ELLIPSIS | DT_NOPREFIX,
        );
    }
}

fn paint_hint_background(
    dc: HDC,
    handles: &CaptureHandles,
    desktop: ScreenBounds,
    selection: Option<(Point, Point)>,
    anchor_screen: Point,
    resources: &mut PaintResources,
) -> Result<HintRect, OcrError> {
    unsafe {
        let previous = SelectObject(dc, resources.font.into());
        let mut extent = text_extent(dc, HINT_TEXT, resources);
        SelectObject(dc, previous);
        extent.1 = extent.1.max(resources.scaled(34));
        let monitor = MonitorFromPoint(
            POINT {
                x: anchor_screen.x,
                y: anchor_screen.y,
            },
            MONITOR_DEFAULTTONEAREST,
        );
        let mut info = MONITORINFO {
            cbSize: size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let screen = if GetMonitorInfoW(monitor, &mut info).as_bool() {
            HintRect {
                left: info.rcMonitor.left - desktop.origin.x,
                top: info.rcMonitor.top - desktop.origin.y,
                right: info.rcMonitor.right - desktop.origin.x,
                bottom: info.rcMonitor.bottom - desktop.origin.y,
            }
        } else {
            HintRect {
                left: 0,
                top: 0,
                right: desktop.width,
                bottom: desktop.height,
            }
        };
        let rect = hint_placement(screen, selection, extent, resources.scaled(16));
        let width = rect.right - rect.left;
        let height = rect.bottom - rect.top;
        let bitmap = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: -height,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        // 8px是逻辑像素，按锚点屏DPI换成物理sigma；只读原截图，绝不采样已画的窗口。
        let sigma = resources.scaled(8) as u32;
        let pixels = resources.hints.render(
            handles.pixels(),
            ScreenBounds {
                origin: Point::default(),
                ..desktop
            },
            rect,
            selection,
            sigma,
        )?;
        // 直接传送缓存像素，不随鼠标移动创建DC、位图或区域句柄。
        if StretchDIBits(
            dc,
            rect.left,
            rect.top,
            width,
            height,
            0,
            0,
            width,
            height,
            Some(pixels.as_ptr().cast()),
            &bitmap,
            DIB_RGB_COLORS,
            SRCCOPY,
        ) <= 0
        {
            return Err(OcrError::Backend("无法绘制提示背景".into()));
        }
        Ok(rect)
    }
}
