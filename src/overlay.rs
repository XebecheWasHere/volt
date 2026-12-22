//! Petite fenêtre en surimpression (icône, titre, barre de volume), toujours au premier plan.
use crate::Locked;
use std::sync::atomic::{AtomicIsize, AtomicU32, Ordering};
use std::sync::Mutex;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{BOOL, COLORREF, HWND, LPARAM, LRESULT, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::*;

const W: i32 = 400;
const H: i32 = 100;
const KEY: u32 = 0x00FF00FF; // magenta = transparent
pub const WM_SHOW: u32 = WM_APP + 1;
/// Envoyé par un 2e Volt : afficher la fenêtre de réglage.
pub const WM_OPEN_UI: u32 = WM_APP + 3;

pub struct Content {
    pub glyph: char,
    pub title: String,
    pub sub: String,
    pub value: Option<f32>,
}

pub static CONTENT: Mutex<Option<Content>> = Mutex::new(None);
static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static DURATION: AtomicU32 = AtomicU32::new(1500);
static BOTTOM: std::sync::atomic::AtomicBool = std::sync::atomic::AtomicBool::new(false);

/// Surimpression en bas de l'écran (au-dessus de la barre des tâches) plutôt qu'en haut.
pub fn set_bottom(b: bool) {
    BOTTOM.store(b, Ordering::Relaxed);
}

pub fn hwnd() -> HWND {
    HWND(HWND_RAW.load(Ordering::Relaxed) as *mut _)
}

/// Appelable depuis n'importe quel fil d'exécution.
pub fn show(glyph: char, title: &str, sub: &str, value: Option<f32>, ms: u32) {
    *CONTENT.locked() = Some(Content { glyph, title: title.into(), sub: sub.into(), value });
    DURATION.store(ms, Ordering::Relaxed);
    let h = HWND_RAW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_SHOW, WPARAM(0), LPARAM(0));
        }
    }
}

fn rgb(hex: u32) -> COLORREF {
    // #RRGGBB -> 0x00BBGGRR
    COLORREF(((hex & 0xFF) << 16) | (hex & 0xFF00) | ((hex >> 16) & 0xFF))
}

fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().collect()
}

unsafe fn font(size: i32, bold: bool, face: PCWSTR) -> HFONT {
    CreateFontW(
        -size,
        0,
        0,
        0,
        if bold { 700 } else { 400 },
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        CLEARTYPE_QUALITY.0 as u32,
        0,
        face,
    )
}

unsafe fn round_rect(hdc: HDC, r: (i32, i32, i32, i32), radius: i32, fill: u32, border: Option<u32>) {
    let brush = CreateSolidBrush(rgb(fill));
    let pen = match border {
        Some(c) => CreatePen(PS_SOLID, 2, rgb(c)),
        None => CreatePen(PS_SOLID, 1, rgb(fill)),
    };
    let ob = SelectObject(hdc, brush);
    let op = SelectObject(hdc, pen);
    let _ = RoundRect(hdc, r.0, r.1, r.2, r.3, radius, radius);
    SelectObject(hdc, ob);
    SelectObject(hdc, op);
    let _ = DeleteObject(brush);
    let _ = DeleteObject(pen);
}

unsafe fn text(hdc: HDC, s: &str, r: (i32, i32, i32, i32), f: HFONT, color: u32, fmt: DRAW_TEXT_FORMAT) {
    let of = SelectObject(hdc, f);
    SetTextColor(hdc, rgb(color));
    let mut rc = RECT { left: r.0, top: r.1, right: r.2, bottom: r.3 };
    let mut w = wide(s);
    DrawTextW(hdc, &mut w, &mut rc, fmt | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX);
    SelectObject(hdc, of);
}

unsafe fn paint(hwnd: HWND) {
    let mut ps = PAINTSTRUCT::default();
    let hdc = BeginPaint(hwnd, &mut ps);
    let all = RECT { left: 0, top: 0, right: W, bottom: H };
    let bg = CreateSolidBrush(COLORREF(KEY));
    FillRect(hdc, &all, bg);
    let _ = DeleteObject(bg);
    SetBkMode(hdc, TRANSPARENT);

    if let Some(c) = CONTENT.locked().as_ref() {
        round_rect(hdc, (1, 1, W - 1, H - 1), 26, 0x1B1726, Some(0x2F2842));
        round_rect(hdc, (16, 18, 80, 82), 18, 0x2C2445, None);

        let fi = font(26, false, w!("Segoe MDL2 Assets"));
        text(hdc, &c.glyph.to_string(), (16, 18, 80, 82), fi, 0xA98BFF, DT_CENTER);
        let ft = font(19, true, w!("Segoe UI"));
        let fs = font(13, false, w!("Segoe UI"));
        text(hdc, &c.title, (98, 18, W - 16, 44), ft, 0xF3F1F8, DT_LEFT);
        text(hdc, &c.sub, (98, 44, W - 16, 62), fs, 0xC3BCD6, DT_LEFT);

        if let Some(v) = c.value {
            let (x0, x1) = (98, W - 70);
            round_rect(hdc, (x0, 70, x1, 78), 8, 0x2F2842, None);
            let xf = x0 + ((x1 - x0) as f32 * v.clamp(0.0, 1.0)) as i32;
            if xf > x0 + 4 {
                round_rect(hdc, (x0, 70, xf, 78), 8, 0xA98BFF, None);
            }
            let fp = font(13, true, w!("Segoe UI"));
            text(hdc, &format!("{} %", (v * 100.0).round() as i32), (W - 66, 62, W - 18, 86), fp, 0xF3F1F8, DT_RIGHT);
            let _ = DeleteObject(fp);
        }
        let _ = DeleteObject(fi);
        let _ = DeleteObject(ft);
        let _ = DeleteObject(fs);
    }
    let _ = EndPaint(hwnd, &ps);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if crate::tray::handle(hwnd, msg, l) {
        return LRESULT(0);
    }
    match msg {
        WM_SHOW => {
            let _ = InvalidateRect(hwnd, None, BOOL::from(true));
            let x = (GetSystemMetrics(SM_CXSCREEN) - W) / 2;
            let y = if BOTTOM.load(Ordering::Relaxed) { GetSystemMetrics(SM_CYSCREEN) - H - 96 } else { 48 };
            let _ = SetWindowPos(hwnd, HWND_TOPMOST, x, y, 0, 0, SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
            let _ = SetTimer(hwnd, 1, DURATION.load(Ordering::Relaxed), None);
            LRESULT(0)
        }
        WM_TIMER => {
            let _ = KillTimer(hwnd, 1);
            let _ = ShowWindow(hwnd, SW_HIDE);
            LRESULT(0)
        }
        WM_OPEN_UI => {
            crate::open_ui();
            LRESULT(0)
        }
        WM_HOTKEY => {
            crate::on_hotkey(w.0);
            LRESULT(0)
        }
        WM_PAINT => {
            paint(hwnd);
            LRESULT(0)
        }
        _ => DefWindowProcW(hwnd, msg, w, l),
    }
}

/// À appeler sur le fil principal (celui qui fait tourner la boucle de messages).
pub fn create() -> Result<()> {
    unsafe {
        let hinst = GetModuleHandleW(None)?;
        let wc = WNDCLASSW {
            lpfnWndProc: Some(wndproc),
            hInstance: hinst.into(),
            lpszClassName: w!("VoltOverlay"),
            ..Default::default()
        };
        RegisterClassW(&wc);
        let x = (GetSystemMetrics(SM_CXSCREEN) - W) / 2;
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("VoltOverlay"),
            w!(""),
            WS_POPUP,
            x,
            48,
            W,
            H,
            None,
            None,
            hinst,
            None,
        )?;
        SetLayeredWindowAttributes(hwnd, COLORREF(KEY), 245, LWA_COLORKEY | LWA_ALPHA)?;
        HWND_RAW.store(hwnd.0 as isize, Ordering::Relaxed);
    }
    Ok(())
}
