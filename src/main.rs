//! Volt : volume par application, piloté par la molette du Razer BlackWidow V3.
//!   molette          -> volume de la piste choisie
//!   bouton multimédia, appui simple -> piste suivante
//!   bouton multimédia, double appui -> sortie suivante (casque / haut-parleurs)
//!   bouton multimédia, triple appui -> ouvrir la fenêtre de réglage
//!   Ctrl+Alt+1..4    -> choisir une piste, Ctrl+Alt+5 -> sortie suivante
//! Lancer une 2e fois le .exe rouvre la fenêtre de réglage (verrou système, pas de serveur).
//! Option --background : ne pas ouvrir la fenêtre au démarrage.
#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

mod audio;
mod autostart;
mod config;
mod overlay;
mod api;
mod tray;
mod uiwin;
mod update;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{BOOL, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{RegisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT};
use windows::Win32::UI::WindowsAndMessaging::*;

pub struct App {
    pub cfg: Mutex<config::Config>,
    pub selected: AtomicUsize,
}

static APP: OnceLock<App> = OnceLock::new();
/// Un volume a changé et n'est pas encore écrit dans config.json (écrit toutes les 2 s au plus).
static VOL_DIRTY: AtomicBool = AtomicBool::new(false);
static TX: OnceLock<Mutex<Sender<Cmd>>> = OnceLock::new();

pub fn app() -> &'static App {
    APP.get().expect("app")
}

/// Mémorise le volume d'une piste d'applis (le volume Général, Windows le retient déjà).
pub fn remember_volume(i: usize, v: f32) {
    let mut c = app().cfg.lock().unwrap();
    if let Some(t) = c.tracks.get_mut(i).filter(|t| !t.master) {
        t.volume = Some(v);
        VOL_DIRTY.store(true, Ordering::Relaxed);
    }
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
                if let Some(v) = v {
                    remember_volume(i, v);
                }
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
            Cmd::OpenUi => open_ui(),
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

/// Journal de diagnostic (touches_multimedia.log) : dernières touches multimédia vues.
static KEY_LOG: Mutex<Vec<String>> = Mutex::new(Vec::new());
static KEY_LOG_DIRTY: AtomicBool = AtomicBool::new(false);
/// Nombre total de touches vues par le crochet (toutes touches, seul le nombre est gardé).
static KEYS_SEEN: AtomicUsize = AtomicUsize::new(0);
static HOOK_STATUS: Mutex<String> = Mutex::new(String::new());
/// Moment (ms depuis le démarrage) de la dernière touche multimédia prise par le crochet.
static LAST_HOOK_MS: AtomicUsize = AtomicUsize::new(0);

fn now_ms() -> usize {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as usize + 1000
}

fn set_hook_status(s: String) {
    let mut cur = HOOK_STATUS.lock().unwrap();
    if *cur != s {
        *cur = s;
        KEY_LOG_DIRTY.store(true, Ordering::Relaxed);
    }
}

fn log_line(line: String) {
    // try_lock : le crochet clavier ne doit jamais attendre.
    if let Ok(mut v) = KEY_LOG.try_lock() {
        v.push(format!("{:>8} ms  {line}", now_ms()));
        let len = v.len();
        if len > 60 {
            v.drain(..len - 60);
        }
        KEY_LOG_DIRTY.store(true, Ordering::Relaxed);
    }
}

unsafe fn foreground_class() -> String {
    let mut buf = [0u16; 64];
    let n = GetClassNameW(GetForegroundWindow(), &mut buf).max(0) as usize;
    String::from_utf16_lossy(&buf[..n])
}

/// Écrit le journal s'il a changé (appelé toutes les 2 s, hors du crochet).
fn flush_key_log() {
    if KEY_LOG_DIRTY.swap(false, Ordering::Relaxed) {
        let mut text = format!(
            "Volt {}\r\nCrochet clavier : {}\r\nTouches vues par le crochet depuis le démarrage : {}\r\n\r\n",
            update::current(),
            HOOK_STATUS.lock().unwrap(),
            KEYS_SEEN.load(Ordering::Relaxed)
        );
        text.push_str(&KEY_LOG.lock().unwrap().join("\r\n"));
        let _ = std::fs::write(config::path().with_file_name("touches_multimedia.log"), text);
    }
}

unsafe extern "system" fn kb_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        KEYS_SEEN.fetch_add(1, Ordering::Relaxed);
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        // Les touches « injectées » sont aussi prises : Razer Synapse renvoie parfois les touches
        // multimédia par logiciel, et elles passaient jusqu'au lecteur. Volt n'en injecte jamais.
        let injected = (k.flags.0 & LLKHF_INJECTED.0) != 0;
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
            let down = m == WM_KEYDOWN || m == WM_SYSKEYDOWN;
            LAST_HOOK_MS.store(now_ms(), Ordering::Relaxed);
            log_line(format!(
                "touche vk=0x{:02X} {} injectee={} premier_plan={}",
                k.vkCode,
                if down { "appui" } else { "relache" },
                injected,
                foreground_class()
            ));
            if down {
                send(c);
            }
            return LRESULT(1); // Windows ne reçoit pas la touche
        }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}

/// Commande multimédia (WM_APPCOMMAND) arrivée jusqu'à la fenêtre de Volt, donc passée à côté du
/// crochet clavier. Volt la garde pour lui : sans ça, Windows la transmet au lecteur (Spotify…),
/// qui relance la lecture. Vrai si la commande est prise.
pub fn on_appcommand(cmd: u32) -> bool {
    let c = match cmd {
        10 => Cmd::Up,                   // APPCOMMAND_VOLUME_UP
        9 => Cmd::Down,                  // APPCOMMAND_VOLUME_DOWN
        14 | 46 | 47 => Cmd::NextTrack,  // MEDIA_PLAY_PAUSE, MEDIA_PLAY, MEDIA_PAUSE
        11 => Cmd::NextOutput,           // MEDIA_NEXTTRACK
        12 => Cmd::OpenUi,               // MEDIA_PREVIOUSTRACK
        _ => return false,
    };
    // Si le crochet vient déjà de traiter la touche, on ne fait pas l'action une 2e fois.
    let doublon = now_ms().saturating_sub(LAST_HOOK_MS.load(Ordering::Relaxed)) < 400;
    log_line(format!("commande WM_APPCOMMAND {cmd} recue par la fenetre de Volt (doublon={doublon})"));
    if !doublon {
        send(c);
    }
    true
}

/// Fil du crochet clavier : un fil à lui, prioritaire, qui ne fait que répondre à Windows.
/// Le fil principal fait tourner la fenêtre WebView2 ; s'il est occupé, un crochet posé dessus
/// répond trop tard et Windows laisse passer la touche, puis finit par retirer le crochet.
unsafe fn hook_thread() {
    use windows::Win32::System::Threading::{GetCurrentThread, GetCurrentThreadId, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let install = || {
        let h = SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook), hinst, 0);
        set_hook_status(match &h {
            Ok(_) => format!("installé (fil {})", GetCurrentThreadId()),
            Err(e) => format!("ÉCHEC de l'installation : {e}"),
        });
        h.ok()
    };
    let mut hook = install();
    // Réinstallé toutes les 5 s : Windows retire sans prévenir un crochet jugé trop lent, et le
    // dernier crochet posé passe en premier (devant ceux de Synapse, Spotify… posés après Volt).
    let _ = SetTimer(None, 0, 5_000, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        if msg.message == WM_TIMER && msg.hwnd.0.is_null() {
            // Le nouveau d'abord, l'ancien ensuite : aucune touche ne passe entre les deux.
            let old = hook.take();
            hook = install();
            if let Some(h) = old {
                let _ = UnhookWindowsHookEx(h);
            }
            continue;
        }
        let _ = TranslateMessage(&msg);
        DispatchMessageW(&msg);
    }
}

/// Quitte Volt en retirant son icône de la zone de notification.
pub fn quit() -> ! {
    tray::remove();
    // Écrit le dernier volume s'il n'a pas encore été enregistré.
    if VOL_DIRTY.load(Ordering::Relaxed) {
        if let Ok(c) = app().cfg.try_lock() {
            config::save(&c);
        }
    }
    std::process::exit(0)
}

/// Ouvre (ou remontre) la fenêtre de réglage.
pub fn open_ui() {
    if !uiwin::send(uiwin::UiEvent::Open) {
        // La boucle de la fenêtre ne tourne pas encore (tout début du démarrage) : on réessaie.
        std::thread::spawn(|| {
            std::thread::sleep(std::time::Duration::from_millis(500));
            let _ = uiwin::send(uiwin::UiEvent::Open);
        });
    }
}

/// Un seul Volt à la fois : verrou système nommé, libéré par Windows à la fermeture (même en cas de plantage).
/// Vrai si ce Volt est le seul ; le verrou reste pris jusqu'à la fin du programme.
fn single_instance(wait: bool) -> bool {
    use windows::core::w;
    use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS};
    use windows::Win32::System::Threading::CreateMutexW;
    // Après une mise à jour, l'ancienne version quitte dans la seconde : on l'attend jusqu'à 10 s.
    for _ in 0..(if wait { 40 } else { 1 }) {
        unsafe {
            if let Ok(h) = CreateMutexW(None, BOOL::from(true), w!("Local\\VoltAudioController")) {
                if GetLastError() != ERROR_ALREADY_EXISTS {
                    std::mem::forget(h); // garder le verrou pour toute la vie du programme
                    return true;
                }
                let _ = windows::Win32::Foundation::CloseHandle(h);
            }
        }
        std::thread::sleep(std::time::Duration::from_millis(250));
    }
    false
}

/// Un 2e Volt demande au premier d'afficher sa fenêtre, via la fenêtre de surimpression.
fn show_running() {
    use windows::core::w;
    unsafe {
        if let Ok(h) = FindWindowW(w!("VoltOverlay"), None) {
            let _ = AllowSetForegroundWindow(ASFW_ANY);
            let _ = PostMessageW(h, overlay::WM_OPEN_UI, WPARAM(0), LPARAM(0));
        }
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

fn main() {
    let cfg = config::load();
    update::cleanup();
    let after_update = std::env::args().any(|a| a == "--after-update");
    let background = std::env::args().any(|a| a == "--background");

    // Déjà lancé ? On rouvre simplement la fenêtre de réglage du Volt existant.
    if !single_instance(after_update) {
        if !after_update && !background {
            show_running();
        }
        return;
    }

    autostart::migrate();
    overlay::set_bottom(cfg.overlay_bottom);
    let _ = APP.set(App { cfg: Mutex::new(cfg), selected: AtomicUsize::new(0) });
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
    // Toutes les 2 s : volumes mémorisés donnés aux applis qui s'ouvrent (et à toutes au démarrage),
    // sourdine maintenue, et volumes changés écrits dans config.json.
    std::thread::spawn(|| {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut seen: Vec<std::collections::BTreeSet<String>> = Vec::new();
        loop {
            let cfg = app().cfg.lock().unwrap().clone();
            seen.resize(cfg.tracks.len(), Default::default());
            for (i, t) in cfg.tracks.iter().enumerate().filter(|(_, t)| !t.master) {
                if let Some(v) = t.volume {
                    audio::sync_new(t, &cfg.tracks, v, &mut seen[i]);
                }
                if t.muted {
                    audio::set_mute(t, &cfg.tracks, true);
                }
            }
            if VOL_DIRTY.swap(false, Ordering::Relaxed) {
                config::save(&app().cfg.lock().unwrap());
            }
            flush_key_log();
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });

    unsafe {
        let _ = overlay::create();
        tray::add(overlay::hwnd());
        std::thread::spawn(|| hook_thread());
        for (i, key) in ['1', '2', '3', '4', '5'].iter().enumerate() {
            let _ = RegisterHotKey(overlay::hwnd(), i as i32 + 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, *key as u32);
        }
    }

    if after_update {
        let ms = app().cfg.lock().unwrap().overlay_ms;
        overlay::show('\u{E895}', "Volt mis à jour", &format!("Version {}", update::current()), None, ms + 1500);
    }
    // Boucle de messages du fil principal : fenêtre de réglage, surimpression, raccourcis.
    uiwin::run(after_update || !background);
}
