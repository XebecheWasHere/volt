//! Volt : volume par application, piloté par la molette du Razer BlackWidow V3.
//!   molette          -> volume de la piste choisie
//!   bouton multimédia, appui simple -> piste suivante
//!   bouton multimédia, double appui -> sortie suivante (casque / haut-parleurs)
//!   bouton multimédia, triple appui -> ouvrir la fenêtre de réglage
//!   Ctrl+Alt+1..4    -> choisir une piste, Ctrl+Alt+5 -> sortie suivante
//! Lancer une 2e fois le .exe rouvre la fenêtre de réglage.
//! Option --background : ne pas ouvrir la fenêtre au démarrage.
#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

mod audio;
mod autostart;
mod config;
mod overlay;
mod server;
mod tray;
mod uiwin;
mod update;

use std::sync::atomic::{AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{BOOL, HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct App {
    pub cfg: Mutex<config::Config>,
    pub selected: AtomicUsize,
    pub token: String,
}

static APP: OnceLock<App> = OnceLock::new();
static TX: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

pub fn app() -> &'static App {
    APP.get().expect("app")
}

#[derive(Clone, Copy)]
enum Cmd {
    Up,
    Down,
    NextTrack,
    NextOutput,
    Select(usize),
    OpenUi,
}

fn send(c: Cmd) {
    if let Some(tx) = TX.get() {
        let _ = tx.lock().unwrap().send(c);
    }
}

// Glyphes de la police « Segoe MDL2 Assets »
fn glyph(id: &str) -> char {
    match id {
        "master" => '\u{E767}',
        "games" => '\u{E7FC}',
        "music" => '\u{E8D6}',
        "discord" => '\u{E8BD}',
        _ => '\u{E767}',
    }
}

fn show_track(i: usize, v: Option<f32>) {
    let cfg = app().cfg.lock().unwrap();
    if let Some(t) = cfg.tracks.get(i) {
        let sub = if t.muted { "Son coupé" } else if v.is_some() { "Volume" } else { "Aucune appli active" };
        overlay::show(glyph(&t.id), &t.name, sub, v, cfg.overlay_ms);
    }
}

fn worker(rx: std::sync::mpsc::Receiver<Cmd>) {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
    }
    let mut last_step: Option<std::time::Instant> = None;
    let mut streak = 0u32;
    for cmd in rx {
        let a = app();
        let cfg = a.cfg.lock().unwrap().clone();
        let n = cfg.tracks.len().max(1);
        match cmd {
            Cmd::Up | Cmd::Down => {
                let i = a.selected.load(Ordering::Relaxed).min(n - 1);
                // Accélération : des crans rapprochés font des pas plus grands.
                let now = std::time::Instant::now();
                let fast = last_step.map(|t| now.duration_since(t).as_millis() < 70).unwrap_or(false);
                streak = if fast { streak + 1 } else { 0 };
                last_step = Some(now);
                let mult = if cfg.accel && streak >= 2 { 3.0 } else { 1.0 };
                let up = matches!(cmd, Cmd::Up) != cfg.invert;
                let d = if up { cfg.step } else { -cfg.step } * mult;
                // Tourner la molette remet le son d'une piste coupée.
                if cfg.tracks.get(i).is_some_and(|t| t.muted) {
                    let mut c = a.cfg.lock().unwrap();
                    c.tracks[i].muted = false;
                    config::save(&c);
                    audio::set_mute(&c.tracks[i], &c.tracks, false);
                }
                let v = cfg.tracks.get(i).and_then(|t| audio::change_volume(t, &cfg.tracks, d));
                show_track(i, v);
            }
            Cmd::NextTrack | Cmd::Select(_) => {
                let i = match cmd {
                    Cmd::Select(i) => i.min(n - 1),
                    _ => (a.selected.load(Ordering::Relaxed) + 1) % n,
                };
                a.selected.store(i, Ordering::Relaxed);
                let v = cfg.tracks.get(i).and_then(|t| audio::get_volume(t, &cfg.tracks));
                show_track(i, v);
            }
            Cmd::OpenUi => open_ui(cfg.ui_port),
            Cmd::NextOutput => {
                let outs: Vec<_> = cfg.outputs.iter().filter(|o| !o.id.is_empty()).collect();
                if outs.is_empty() {
                    overlay::show('\u{E7F6}', "Sortie non configurée", "À régler dans la fenêtre de réglage", None, cfg.overlay_ms);
                    continue;
                }
                let cur = audio::default_output_id();
                let idx = outs.iter().position(|o| o.id == cur).map(|p| p + 1).unwrap_or(0) % outs.len();
                let target = outs[idx];
                let ok = audio::set_default_output(&target.id).is_ok();
                let g = if target.label.to_lowercase().contains("casque") { '\u{E7F6}' } else { '\u{E7F5}' };
                let sub = if ok { "Sortie audio" } else { "Échec du changement de sortie" };
                overlay::show(g, &target.label, sub, None, cfg.overlay_ms);
            }
        }
    }
}

// Touches envoyées par le BlackWidow V3
const VK_VOLUME_DOWN: u32 = 0xAE;
const VK_VOLUME_UP: u32 = 0xAF;
const VK_MEDIA_NEXT: u32 = 0xB0;
const VK_MEDIA_PREV: u32 = 0xB1; // triple appui sur le bouton multimédia
const VK_MEDIA_PLAY_PAUSE: u32 = 0xB3;

unsafe extern "system" fn kb_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let injected = (k.flags.0 & LLKHF_INJECTED.0) != 0;
        if !injected {
            let cmd = match k.vkCode {
                VK_VOLUME_UP => Some(Cmd::Up),
                VK_VOLUME_DOWN => Some(Cmd::Down),
                VK_MEDIA_PLAY_PAUSE => Some(Cmd::NextTrack),
                VK_MEDIA_NEXT => Some(Cmd::NextOutput),
                VK_MEDIA_PREV => Some(Cmd::OpenUi),
                _ => None,
            };
            if let Some(c) = cmd {
                let m = w.0 as u32;
                if m == WM_KEYDOWN || m == WM_SYSKEYDOWN {
                    send(c);
                }
                return LRESULT(1); // Windows ne reçoit pas la touche
            }
        }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}

/// Taille de la fenêtre de réglage.
const UI_W: i32 = 532;
const UI_H: i32 = 664;

/// Fenêtres « Volt » ouvertes par le navigateur en mode appli.
fn ui_windows() -> Vec<isize> {
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let out = &mut *(l.0 as *mut Vec<isize>);
        let mut t = [0u16; 64];
        let n = GetWindowTextW(h, &mut t);
        if n > 0 && String::from_utf16_lossy(&t[..n as usize]) == "Volt" && IsWindowVisible(h).as_bool() {
            let mut c = [0u16; 64];
            let m = GetClassNameW(h, &mut c);
            if String::from_utf16_lossy(&c[..m.max(0) as usize]).starts_with("Chrome_WidgetWin") {
                out.push(h.0 as isize);
            }
        }
        BOOL(1)
    }
    let mut found: Vec<isize> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut found as *mut Vec<isize> as isize));
    }
    found
}

/// Le navigateur retient la dernière taille de la fenêtre : Volt la remet au format compact, centrée.
fn fit_ui_window(before: Vec<isize>) {
    std::thread::spawn(move || {
        for _ in 0..40 {
            std::thread::sleep(std::time::Duration::from_millis(150));
            let new: Vec<isize> = ui_windows().into_iter().filter(|h| !before.contains(h)).collect();
            if let Some(&h) = new.first() {
                unsafe {
                    let h = HWND(h as *mut _);
                    let x = (GetSystemMetrics(SM_CXSCREEN) - UI_W) / 2;
                    let y = (GetSystemMetrics(SM_CYSCREEN) - UI_H) / 2;
                    let _ = ShowWindow(h, SW_RESTORE);
                    let _ = SetWindowPos(h, HWND::default(), x, y, UI_W, UI_H, SWP_NOZORDER);
                    let _ = SetForegroundWindow(h);
                }
                return;
            }
        }
    });
}

/// Ouvre la fenêtre de réglage : la fenêtre Volt, ou le navigateur si WebView2 manque.
/// Quitte Volt en retirant son icône de la zone de notification.
pub fn quit() -> ! {
    tray::remove();
    std::process::exit(0)
}

pub fn open_ui(port: u16) {
    if !uiwin::send(uiwin::UiEvent::Open) {
        open_ui_browser(port);
    }
}

/// Repli : la page dans un navigateur.
pub fn open_ui_browser(port: u16) {
    let url = format!("http://127.0.0.1:{port}/");
    // Navigateurs qui savent ouvrir une page en fenêtre d'appli (--app), cherchés à leurs emplacements habituels.
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let roots = [env("ProgramFiles(x86)"), env("ProgramFiles"), env("LOCALAPPDATA")];
    let rels = [
        r"Microsoft\Edge\Application\msedge.exe",
        r"Google\Chrome\Application\chrome.exe",
        r"BraveSoftware\Brave-Browser\Application\brave.exe",
    ];
    let found = rels.iter().find_map(|rel| {
        roots
            .iter()
            .filter(|r| !r.is_empty())
            .map(|r| std::path::Path::new(r).join(rel))
            .find(|p| p.exists())
    });
    let mut c = match found {
        Some(exe) => {
            let mut c = std::process::Command::new(exe);
            c.arg(format!("--app={url}")).arg(format!("--window-size={UI_W},{UI_H}"));
            fit_ui_window(ui_windows());
            c
        }
        None => {
            // Aucun : navigateur par défaut, dans un onglet normal.
            let mut c = std::process::Command::new("rundll32");
            c.args(["url.dll,FileProtocolHandler", &url]);
            c
        }
    };
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // pas de fenêtre de console
    }
    let _ = c.spawn();
}

/// Demande à la copie de Volt déjà lancée d'afficher sa fenêtre.
fn show_running(port: u16) {
    use std::io::Write;
    if let Ok(mut s) = std::net::TcpStream::connect(("127.0.0.1", port)) {
        let _ = write!(s, "GET /show HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nConnection: close\r\n\r\n");
        let mut buf = [0u8; 256];
        let _ = std::io::Read::read(&mut s, &mut buf);
    }
}

/// Raccourcis Ctrl+Alt+1..5 (reçus par la fenêtre de la surimpression).
pub fn on_hotkey(id: usize) {
    match id {
        5 => send(Cmd::NextOutput),
        i @ 1..=4 => send(Cmd::Select(i - 1)),
        _ => {}
    }
}

fn token() -> String {
    let mut b = [0u8; 24];
    let _ = getrandom::getrandom(&mut b);
    b.iter().map(|x| format!("{x:02x}")).collect()
}

fn main() {
    let cfg = config::load();
    let port = cfg.ui_port;

    // Déjà lancé ? On rouvre simplement la fenêtre de réglage.
    update::cleanup();
    let after_update = std::env::args().any(|a| a == "--after-update");

    // Après une mise à jour, l'ancienne version libère le port dans la seconde.
    let mut server = tiny_http::Server::http(("127.0.0.1", port));
    for _ in 0..40 {
        if server.is_ok() || !after_update {
            break;
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
        server = tiny_http::Server::http(("127.0.0.1", port));
    }
    // Déjà lancé ? On rouvre simplement la fenêtre de réglage.
    let background = std::env::args().any(|a| a == "--background");
    let server = match server {
        Ok(s) => s,
        Err(_) => {
            if !after_update && !background {
                show_running(port);
            }
            return;
        }
    };

    autostart::migrate();
    overlay::set_bottom(cfg.overlay_bottom);
    let _ = APP.set(App { cfg: Mutex::new(cfg), selected: AtomicUsize::new(0), token: token() });
    let (tx, rx) = channel();
    let _ = TX.set(Mutex::new(tx));

    std::thread::spawn(move || worker(rx));
    // Vérifie les mises à jour au démarrage puis toutes les 6 heures.
    std::thread::spawn(|| loop {
        update::check();
        // Mises à jour automatiques : installe et relance Volt sans ouvrir la fenêtre.
        if app().cfg.lock().unwrap().auto_update && update::available().is_some() && update::apply(false).is_ok() {
            quit();
        }
        std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
    });
    // Garde coupées les pistes en sourdine (une appli qui démarre arrive avec le son).
    std::thread::spawn(|| {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        loop {
            std::thread::sleep(std::time::Duration::from_secs(2));
            let cfg = app().cfg.lock().unwrap().clone();
            for t in cfg.tracks.iter().filter(|t| t.muted && !t.master) {
                audio::set_mute(t, &cfg.tracks, true);
            }
        }
    });
    std::thread::spawn(move || {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        server::run(server, port);
    });

    unsafe {
        let _ = overlay::create();
        tray::add(overlay::hwnd());
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        let _hook = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook), hinst, 0);
        for (i, key) in ['1', '2', '3', '4', '5'].iter().enumerate() {
            let _ = RegisterHotKey(overlay::hwnd(), i as i32 + 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, *key as u32);
        }
    }

    if after_update {
        let ms = app().cfg.lock().unwrap().overlay_ms;
        overlay::show('\u{E895}', "Volt mis à jour", &format!("Version {}", update::current()), None, ms + 1500);
    }
    // Boucle de messages du fil principal : fenêtre de réglage, surimpression, raccourcis, crochet clavier.
    uiwin::run(port, after_update || !background);
}
