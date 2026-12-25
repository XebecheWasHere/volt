//! Petite fenêtre en surimpression, toujours au premier plan, dessinée comme la présentation choisie :
//! un curseur horizontal pour « Table de mixage », un cadran rond pour « Molette ».
use crate::dessin::{sur_cadran, Toile};
use crate::Locked;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU32, AtomicU8, Ordering};
use std::sync::Mutex;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HWND, LPARAM, LRESULT, POINT, RECT, SIZE, WPARAM};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Registry::{RegGetValueW, HKEY_CURRENT_USER, RRF_RT_REG_DWORD};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Place laissée autour du panneau pour son ombre.
const MARGE: i32 = 16;
pub const WM_SHOW: u32 = WM_APP + 1;
/// Envoyé par un 2e Volt : afficher la fenêtre de réglage.
pub const WM_OPEN_UI: u32 = WM_APP + 3;

struct Content {
    glyph: char,
    title: String,
    sub: String,
    value: Option<f32>,
    muted: bool,
}

static CONTENT: Mutex<Option<Content>> = Mutex::new(None);
static HWND_RAW: AtomicIsize = AtomicIsize::new(0);
static DURATION: AtomicU32 = AtomicU32::new(1500);
static BOTTOM: AtomicBool = AtomicBool::new(false);
static MOLETTE: AtomicBool = AtomicBool::new(false);
/// 0 : comme Windows, 1 : clair, 2 : sombre.
static THEME: AtomicU8 = AtomicU8::new(0);

/// Surimpression en bas de l'écran (au-dessus de la barre des tâches) plutôt qu'en haut.
pub fn set_bottom(b: bool) {
    BOTTOM.store(b, Ordering::Relaxed);
}

/// Présentation (« mixage » ou « molette ») et thème (« auto », « clair » ou « sombre »).
pub fn set_style(look: &str, theme: &str) {
    MOLETTE.store(look == "molette", Ordering::Relaxed);
    let t = match theme {
        "clair" => 1,
        "sombre" => 2,
        _ => 0,
    };
    THEME.store(t, Ordering::Relaxed);
}

pub fn hwnd() -> HWND {
    HWND(HWND_RAW.load(Ordering::Relaxed) as *mut _)
}

/// Message simple (icône, titre, détail). Appelable depuis n'importe quel fil d'exécution.
pub fn show(glyph: char, title: &str, sub: &str, ms: u32) {
    post(Content { glyph, title: title.into(), sub: sub.into(), value: None, muted: false }, ms);
}

/// Volume d'une piste (`None` : aucune de ses applis ne joue de son).
pub fn show_volume(glyph: char, title: &str, value: Option<f32>, muted: bool, ms: u32) {
    let sub = match value {
        _ if muted => "Son coupé",
        None => "Aucune appli active",
        _ => "",
    };
    post(Content { glyph, title: title.into(), sub: sub.into(), value, muted }, ms);
}

fn post(c: Content, ms: u32) {
    *CONTENT.locked() = Some(c);
    DURATION.store(ms, Ordering::Relaxed);
    let h = HWND_RAW.load(Ordering::Relaxed);
    if h != 0 {
        unsafe {
            let _ = PostMessageW(HWND(h as *mut _), WM_SHOW, WPARAM(0), LPARAM(0));
        }
    }
}

/// Mêmes couleurs que la fenêtre (ui.css).
struct Colors {
    card: u32,
    deep: u32,
    line: u32,
    edge: u32,
    ink: u32,
    dim: u32,
    acc: u32,
    accink: u32,
    mute: u32,
}

fn colors(molette: bool, dark: bool) -> Colors {
    let c = |card, deep, line, edge, ink, dim, acc, accink, mute| Colors {
        card,
        deep,
        line,
        edge,
        ink,
        dim,
        acc,
        accink,
        mute,
    };
    match (molette, dark) {
        (false, true) => c(0x1C1B19, 0x282623, 0x45423C, 0x857F73, 0xF3F0E9, 0xACA698, 0xFF7A33, 0x1A0D05, 0x6B665C),
        (false, false) => c(0xD9D6CF, 0xC6C2B9, 0xAEAA9F, 0x76726A, 0x22211F, 0x4B4740, 0xBD440A, 0xFFFFFF, 0x8B867B),
        (true, true) => c(0x0D0B14, 0x1A1626, 0x3A3350, 0x7F749B, 0xF5F2FF, 0xB4AACF, 0xA98BFF, 0x160A30, 0x625880),
        (true, false) => c(0xF7F5FC, 0xECE7F7, 0xCDC4E4, 0x776C94, 0x1C1433, 0x564C70, 0x6B3FD4, 0xFFFFFF, 0xA59CBD),
    }
}

/// Thème sombre demandé, ou celui des applis de Windows en « auto ».
fn dark() -> bool {
    match THEME.load(Ordering::Relaxed) {
        1 => false,
        2 => true,
        _ => {
            let (mut v, mut n) = (1u32, 4u32);
            let r = unsafe {
                RegGetValueW(
                    HKEY_CURRENT_USER,
                    w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
                    w!("AppsUseLightTheme"),
                    RRF_RT_REG_DWORD,
                    None,
                    Some(&mut v as *mut u32 as *mut _),
                    Some(&mut n),
                )
            };
            r.is_ok() && v == 0
        }
    }
}

const TITRE: PCWSTR = w!("Bahnschrift");
const TEXTE: PCWSTR = w!("Segoe UI");
const ICONES: PCWSTR = w!("Segoe MDL2 Assets");

struct Police(i32, i32, PCWSTR);

/// Écrit une ligne dans le rectangle (x0, y0, x1, y1), centrée en hauteur, et rend sa largeur.
/// Windows dessine le texte en blanc sur noir ; son lissage sert ensuite d'opacité à la couleur.
unsafe fn text(t: &mut Toile, s: &str, r: (i32, i32, i32, i32), p: Police, rgb: u32, fmt: DRAW_TEXT_FORMAT) -> i32 {
    // Un texte vide n'a pas d'adresse valable à donner à Windows.
    if s.is_empty() {
        return 0;
    }
    let (w, h) = (r.2 - r.0, r.3 - r.1);
    let Some((dc, bmp, bits)) = image(w, h) else { return 0 };
    let f = CreateFontW(
        -p.0,
        0,
        0,
        0,
        p.1,
        0,
        0,
        0,
        DEFAULT_CHARSET.0 as u32,
        OUT_DEFAULT_PRECIS.0 as u32,
        CLIP_DEFAULT_PRECIS.0 as u32,
        ANTIALIASED_QUALITY.0 as u32,
        0,
        p.2,
    );
    let (ob, of) = (SelectObject(dc, bmp), SelectObject(dc, f));
    SetBkMode(dc, TRANSPARENT);
    SetTextColor(dc, COLORREF(0xFFFFFF));
    let mut u: Vec<u16> = s.encode_utf16().collect();
    let mut size = SIZE::default();
    let _ = GetTextExtentPoint32W(dc, &u, &mut size);
    let mut rc = RECT { left: 0, top: 0, right: w, bottom: h };
    DrawTextW(dc, &mut u, &mut rc, fmt | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX | DT_END_ELLIPSIS);
    let _ = GdiFlush();
    let px = std::slice::from_raw_parts(bits, (w * h) as usize);
    for y in 0..h {
        for x in 0..w {
            t.poser(r.0 + x, r.1 + y, rgb, ((px[(y * w + x) as usize] >> 8) & 0xFF) as f32 / 255.0);
        }
    }
    SelectObject(dc, ob);
    SelectObject(dc, of);
    let _ = DeleteObject(f);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(dc);
    size.cx.min(w)
}

/// Image 32 bits en mémoire (ligne du haut en premier) et l'adresse de ses pixels.
unsafe fn image(w: i32, h: i32) -> Option<(HDC, HBITMAP, *mut u32)> {
    let bi = BITMAPINFO {
        bmiHeader: BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            ..Default::default()
        },
        ..Default::default()
    };
    let dc = CreateCompatibleDC(None);
    let mut bits = std::ptr::null_mut();
    match CreateDIBSection(dc, &bi, DIB_RGB_COLORS, &mut bits, None, 0) {
        Ok(b) if !bits.is_null() => Some((dc, b, bits as *mut u32)),
        _ => {
            let _ = DeleteDC(dc);
            None
        }
    }
}

/// Panneau vide avec son ombre et son liseré ; rend l'image et la marge en décimal.
fn panel(w: i32, h: i32, radius: f32, c: &Colors) -> (Toile, f32) {
    let mut t = Toile::new(w + 2 * MARGE, h + 2 * MARGE);
    let m = MARGE as f32;
    let r = (m, m, m + w as f32, m + h as f32);
    t.ombre((r.0, r.1 + 3.0, r.2, r.3 + 3.0), radius, m - 4.0, 0.34);
    t.rect(r, radius, c.edge);
    t.rect((r.0 + 1.0, r.1 + 1.0, r.2 - 1.0, r.3 - 1.0), radius - 1.0, c.card);
    (t, m)
}

/// « Table de mixage » : une tranche couchée, avec ses graduations et son curseur.
unsafe fn draw_fader(k: &Content, v: f32, c: &Colors, dark: bool) -> Toile {
    let (mut t, m) = panel(400, 104, 10.0, c);
    let mi = MARGE;
    t.rect((m + 14.0, m + 14.0, m + 62.0, m + 90.0), 6.0, if k.muted { c.mute } else { c.acc });
    text(
        &mut t,
        &k.glyph.to_string(),
        (mi + 14, mi + 14, mi + 62, mi + 90),
        Police(24, 400, ICONES),
        c.accink,
        DT_CENTER,
    );
    let l = text(&mut t, &k.title, (mi + 78, mi + 10, mi + 300, mi + 44), Police(21, 700, TITRE), c.ink, DT_LEFT);
    if l < 200 {
        let x = mi + 78 + l + 10;
        text(&mut t, &k.sub, (x, mi + 13, mi + 304, mi + 44), Police(13, 600, TEXTE), c.dim, DT_LEFT);
    }
    let pct = format!("{} %", (v * 100.0).round() as i32);
    let ink = if k.muted { c.dim } else { c.ink };
    text(&mut t, &pct, (mi + 304, mi + 10, mi + 384, mi + 44), Police(25, 700, TITRE), ink, DT_RIGHT);
    let (x0, x1, y) = (m + 91.0, m + 371.0, m + 70.0);
    for i in 0..=10 {
        let x = x0 + (x1 - x0) * i as f32 / 10.0;
        t.rect((x - 0.5, y - 14.0, x + 0.5, y + 14.0), 0.0, c.edge);
    }
    t.rect((x0 - 13.0, y - 6.0, x1 + 13.0, y + 6.0), 3.0, c.card);
    t.rect((x0 - 13.0, y - 3.5, x1 + 13.0, y + 3.5), 3.5, if dark { 0x0B0A09 } else { 0x22211F });
    let x = x0 + (x1 - x0) * v;
    // Curseur : corps, arête sombre, repère blanc au milieu.
    let (corps, ombre, repere) = if k.muted { (0x8B867D, 0x75716A, 0xDEDBD3) } else { (0xF0702B, 0xD9530F, 0xFFFFFF) };
    t.rect((x - 13.0, y - 17.0, x + 13.0, y + 19.0), 5.0, 0x14120F);
    t.rect((x - 13.0, y - 18.0, x + 13.0, y + 17.0), 4.0, corps);
    t.rect((x + 1.0, y - 18.0, x + 13.0, y + 17.0), 4.0, ombre);
    t.rect((x - 1.5, y - 18.0, x + 1.5, y + 17.0), 0.0, repere);
    t
}

/// « Molette » : le grand cadran de la fenêtre, en petit.
unsafe fn draw_dial(k: &Content, v: f32, c: &Colors) -> Toile {
    let d = 200;
    let (mut t, m) = panel(d, d, d as f32 / 2.0, c);
    let mi = MARGE;
    let (cx, cy) = (m + d as f32 / 2.0, m + d as f32 / 2.0);
    let acc = if k.muted { c.mute } else { c.acc };
    for i in 0..=60 {
        let p = i as f32 / 60.0;
        let on = p <= v + 0.001 && v > 0.0;
        t.trait_(sur_cadran(cx, cy, 79.0, p), sur_cadran(cx, cy, 90.0, p), 2.6, if on { acc } else { c.line });
    }
    t.disque(cx, cy, 72.0, c.line);
    t.disque(cx, cy, 70.5, c.deep);
    let (px, py) = sur_cadran(cx, cy, 60.0, v);
    t.disque(px, py, 5.0, acc);
    text(&mut t, &k.glyph.to_string(), (mi + 70, mi + 44, mi + 130, mi + 68), Police(18, 400, ICONES), acc, DT_CENTER);
    let pct = format!("{} %", (v * 100.0).round() as i32);
    let ink = if k.muted { c.dim } else { c.ink };
    text(&mut t, &pct, (mi + 38, mi + 70, mi + 162, mi + 116), Police(38, 700, TITRE), ink, DT_CENTER);
    text(&mut t, &k.title, (mi + 44, mi + 116, mi + 156, mi + 138), Police(16, 600, TITRE), c.ink, DT_CENTER);
    text(&mut t, &k.sub, (mi + 56, mi + 138, mi + 144, mi + 156), Police(12, 600, TEXTE), c.dim, DT_CENTER);
    t
}

/// Message sans volume : même panneau que la présentation, icône à gauche, deux lignes de texte.
unsafe fn draw_message(k: &Content, molette: bool, c: &Colors) -> Toile {
    let (mut t, m) = panel(400, 84, if molette { 42.0 } else { 10.0 }, c);
    let mi = MARGE;
    let ink = if molette {
        t.disque(m + 42.0, m + 42.0, 31.0, c.acc);
        t.disque(m + 42.0, m + 42.0, 28.5, c.deep);
        c.acc
    } else {
        t.rect((m + 14.0, m + 14.0, m + 70.0, m + 70.0), 6.0, c.acc);
        c.accink
    };
    text(&mut t, &k.glyph.to_string(), (mi + 14, mi + 14, mi + 70, mi + 70), Police(24, 400, ICONES), ink, DT_CENTER);
    text(&mut t, &k.title, (mi + 88, mi + 14, mi + 380, mi + 44), Police(19, 700, TITRE), c.ink, DT_LEFT);
    text(&mut t, &k.sub, (mi + 88, mi + 44, mi + 380, mi + 68), Police(14, 400, TEXTE), c.dim, DT_LEFT);
    t
}

/// Dessine le contenu courant et place la fenêtre, transparence comprise.
unsafe fn render(hwnd: HWND) {
    let (molette, dark) = (MOLETTE.load(Ordering::Relaxed), dark());
    let c = colors(molette, dark);
    let t = match CONTENT.locked().as_ref() {
        None => return,
        Some(k) => match k.value.map(|v| v.clamp(0.0, 1.0)) {
            Some(v) if molette => draw_dial(k, v, &c),
            Some(v) => draw_fader(k, v, &c, dark),
            None => draw_message(k, molette, &c),
        },
    };
    let Some((dc, bmp, bits)) = image(t.w, t.h) else { return };
    let px = t.bgra();
    std::ptr::copy_nonoverlapping(px.as_ptr(), bits as *mut u8, px.len());
    let ob = SelectObject(dc, bmp);
    let y = if BOTTOM.load(Ordering::Relaxed) { GetSystemMetrics(SM_CYSCREEN) - t.h + MARGE - 96 } else { 48 - MARGE };
    let pos = POINT { x: (GetSystemMetrics(SM_CXSCREEN) - t.w) / 2, y };
    let blend = BLENDFUNCTION {
        BlendOp: AC_SRC_OVER as u8,
        SourceConstantAlpha: 255,
        AlphaFormat: AC_SRC_ALPHA as u8,
        ..Default::default()
    };
    let _ = UpdateLayeredWindow(
        hwnd,
        None,
        Some(&pos),
        Some(&SIZE { cx: t.w, cy: t.h }),
        dc,
        Some(&POINT::default()),
        COLORREF(0),
        Some(&blend),
        ULW_ALPHA,
    );
    SelectObject(dc, ob);
    let _ = DeleteObject(bmp);
    let _ = DeleteDC(dc);
}

unsafe extern "system" fn wndproc(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    if crate::tray::handle(hwnd, msg, l) {
        return LRESULT(0);
    }
    match msg {
        WM_SHOW => {
            render(hwnd);
            let _ =
                SetWindowPos(hwnd, HWND_TOPMOST, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOACTIVATE | SWP_SHOWWINDOW);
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
        // Taille, place et transparence sont données à chaque affichage par render().
        let hwnd = CreateWindowExW(
            WS_EX_LAYERED | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_TRANSPARENT,
            w!("VoltOverlay"),
            w!(""),
            WS_POPUP,
            0,
            0,
            1,
            1,
            None,
            None,
            hinst,
            None,
        )?;
        HWND_RAW.store(hwnd.0 as isize, Ordering::Relaxed);
    }
    Ok(())
}
