//! Volt : volume par application, piloté par la molette du Razer BlackWidow V3.
//!   molette          -> volume de la piste choisie
//!   bouton multimédia, appui simple -> piste suivante
//!   bouton multimédia, double appui -> sortie suivante (casque / haut-parleurs)
//!   bouton multimédia, triple appui -> ouvrir la fenêtre de réglage
//!   Ctrl+Alt+1..4    -> choisir une piste, Ctrl+Alt+5 -> sortie suivante
//! Chaque piste peut avoir sa propre sortie (musique sur les haut-parleurs, Discord dans le casque).
//! Lancer une 2e fois le .exe rouvre la fenêtre de réglage (verrou système, pas de serveur).
//! Option --background : ne pas ouvrir la fenêtre au démarrage.
#![windows_subsystem = "windows"]
#![allow(non_snake_case)]

mod api;
mod audio;
mod autostart;
mod config;
mod keys;
mod overlay;
mod tray;
mod uiwin;
mod update;

use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::mpsc::{channel, Sender};
use std::sync::{Mutex, OnceLock};
use windows::Win32::Foundation::{BOOL, LPARAM, WPARAM};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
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
    let mut c = app().cfg.locked();
    if let Some(t) = c.tracks.get_mut(i).filter(|t| !t.master) {
        t.volume = Some(v);
        VOL_DIRTY.store(true, Ordering::Relaxed);
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub(crate) enum Cmd {
    Up,
    Down,
    NextTrack,
    NextOutput,
    Select(usize),
    OpenUi,
}

/// Lit un verrou même si un fil a planté en le tenant : les réglages restent utilisables
/// au lieu de faire tomber tout Volt (ce que faisait `.lock().unwrap()`).
pub(crate) trait Locked<T> {
    fn locked(&self) -> std::sync::MutexGuard<'_, T>;
}
impl<T> Locked<T> for Mutex<T> {
    fn locked(&self) -> std::sync::MutexGuard<'_, T> {
        self.lock().unwrap_or_else(|e| e.into_inner())
    }
}

pub(crate) fn send(c: Cmd) {
    if let Some(tx) = TX.get() {
        let _ = tx.locked().send(c);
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
    let cfg = app().cfg.locked();
    if let Some(t) = cfg.tracks.get(i) {
        let sub = if t.muted {
            "Son coupé"
        } else if v.is_some() {
            "Volume"
        } else {
            "Aucune appli active"
        };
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
        // Une erreur imprévue sur une touche ne doit pas couper la molette pour la suite.
        let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| run_cmd(cmd, &mut last_step, &mut streak)));
    }
}

/// Exécute une commande du clavier (`last_step` et `streak` servent à l'accélération de la molette).
fn run_cmd(cmd: Cmd, last_step: &mut Option<std::time::Instant>, streak: &mut u32) {
    let a = app();
    let cfg = a.cfg.locked().clone();
    let n = cfg.tracks.len().max(1);
    match cmd {
        Cmd::Up | Cmd::Down => {
            let i = a.selected.load(Ordering::Relaxed).min(n - 1);
            // Accélération : des crans rapprochés font des pas plus grands.
            let now = std::time::Instant::now();
            let fast = last_step.map(|t| now.duration_since(t).as_millis() < 70).unwrap_or(false);
            *streak = if fast { *streak + 1 } else { 0 };
            *last_step = Some(now);
            let mult = if cfg.accel && *streak >= 2 { 3.0 } else { 1.0 };
            let up = matches!(cmd, Cmd::Up) != cfg.invert;
            let d = if up { cfg.step } else { -cfg.step } * mult;
            // Tourner la molette remet le son d'une piste coupée.
            if cfg.tracks.get(i).is_some_and(|t| t.muted) {
                let mut c = a.cfg.locked();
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
                overlay::show(
                    '\u{E7F6}',
                    "Sortie non configurée",
                    "À régler dans la fenêtre de réglage",
                    None,
                    cfg.overlay_ms,
                );
                return;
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

/// Quitte Volt en retirant son icône de la zone de notification.
pub fn quit() -> ! {
    tray::remove();
    // Écrit le dernier volume s'il n'a pas encore été enregistré.
    if VOL_DIRTY.load(Ordering::Relaxed) {
        config::save(&app().cfg.locked());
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
                    // Le handle n'est jamais fermé : le verrou reste pris toute la vie du programme.
                    let _ = h;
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
    if id >= 0x100 {
        keys::on_hotkey_vk((id - 0x100) as u32);
        return;
    }
    match id {
        5 => send(Cmd::NextOutput),
        i @ 1..=4 => send(Cmd::Select(i - 1)),
        _ => {}
    }
}

fn main() {
    let cfg = config::load();
    update::cleanup();
    // Ancien journal de diagnostic (0.8.4 à 0.8.6) : supprimé.
    let _ = std::fs::remove_file(config::path().with_file_name("touches_multimedia.log"));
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
        let auto = app().cfg.locked().auto_update;
        if auto && update::available().is_some() && update::apply(false).is_ok() {
            quit();
        }
        std::thread::sleep(std::time::Duration::from_secs(6 * 3600));
    });
    // Toutes les 2 s : volumes mémorisés donnés aux applis qui s'ouvrent (et à toutes au démarrage),
    // sourdine maintenue, sortie de chaque piste, et volumes changés écrits dans config.json.
    std::thread::spawn(|| {
        unsafe {
            let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        }
        let mut seen: Vec<std::collections::BTreeSet<String>> = Vec::new();
        loop {
            // Une erreur imprévue ne doit pas arrêter ce relevé pour toute la session.
            let _ = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
                let cfg = app().cfg.locked().clone();
                seen.resize(cfg.tracks.len(), Default::default());
                for (i, t) in cfg.tracks.iter().enumerate().filter(|(_, t)| !t.master) {
                    if let Some(v) = t.volume {
                        audio::sync_new(t, &cfg.tracks, v, &mut seen[i]);
                    }
                    if t.muted {
                        audio::set_mute(t, &cfg.tracks, true);
                    }
                }
                // Applis envoyées sur la sortie de leur piste (celles qui viennent de s'ouvrir aussi).
                audio::apply_outputs(&cfg.tracks);
                if VOL_DIRTY.swap(false, Ordering::Relaxed) {
                    config::save(&app().cfg.locked());
                }
            }));
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    });

    unsafe {
        let _ = overlay::create();
        tray::add(overlay::hwnd());
        std::thread::spawn(|| keys::hook_thread());
        for (i, key) in ['1', '2', '3', '4', '5'].iter().enumerate() {
            let _ = RegisterHotKey(overlay::hwnd(), i as i32 + 1, MOD_CONTROL | MOD_ALT | MOD_NOREPEAT, *key as u32);
        }
        // Molette et bouton multimédia aussi en raccourcis globaux (numéro = 0x100 + touche) :
        // quand la fenêtre de Volt a le focus, le crochet clavier ne voit pas ces touches et
        // Windows réglait alors le volume général. Un raccourci global passe avant la fenêtre.
        for vk in keys::VKS {
            let _ = RegisterHotKey(overlay::hwnd(), 0x100 + vk as i32, Default::default(), vk);
        }
    }

    if after_update {
        let ms = app().cfg.locked().overlay_ms;
        overlay::show('\u{E895}', "Volt mis à jour", &format!("Version {}", update::current()), None, ms + 1500);
    }
    // Boucle de messages du fil principal : fenêtre de réglage, surimpression, raccourcis.
    uiwin::run(after_update || !background);
}
