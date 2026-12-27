//! Touches du clavier : molette et bouton multimédia du Razer BlackWidow V3.
//! Deux chemins amènent ces touches à Volt :
//!   1. le crochet clavier (toutes les fenêtres) : la touche est prise avant Windows ;
//!   2. WM_APPCOMMAND : la commande arrive à la fenêtre de Volt quand elle est au premier plan.
//!
//! Dans les deux cas Volt garde la touche pour lui, sinon le lecteur de musique la reçoit aussi.
use crate::{send, Cmd};
use std::sync::atomic::{AtomicU32, AtomicUsize, Ordering};
use std::sync::OnceLock;
use windows::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Input::KeyboardAndMouse::{
    GetAsyncKeyState, VIRTUAL_KEY, VK_CONTROL, VK_LMENU, VK_LWIN, VK_RMENU, VK_RWIN, VK_SHIFT,
};
use windows::Win32::UI::WindowsAndMessaging::*;

/// Touche du clavier (code virtuel) -> action de Volt.
fn key_action(vk: u32) -> Option<Cmd> {
    match vk {
        0xAF => Some(Cmd::Up),         // VK_VOLUME_UP : molette
        0xAE => Some(Cmd::Down),       // VK_VOLUME_DOWN
        0xB3 => Some(Cmd::NextTrack),  // VK_MEDIA_PLAY_PAUSE : 1 appui
        0xB0 => Some(Cmd::NextOutput), // VK_MEDIA_NEXT_TRACK : 2 appuis
        0xB1 => Some(Cmd::OpenUi),     // VK_MEDIA_PREV_TRACK : 3 appuis
        _ => None,
    }
}

/// Chiffre de Ctrl+Alt+1..5 -> action de Volt.
pub fn digit_action(n: u32) -> Option<Cmd> {
    match n {
        1..=4 => Some(Cmd::Select(n as usize - 1)),
        5 => Some(Cmd::NextOutput),
        _ => None,
    }
}

/// Touches de combinaison enfoncées au moment où un chiffre arrive.
#[derive(Clone, Copy, Default)]
struct Mods {
    ctrl: bool,
    left_alt: bool,
    alt_gr: bool,
    other: bool, // Maj ou Windows
}

impl Mods {
    unsafe fn now() -> Self {
        let down = |k: VIRTUAL_KEY| GetAsyncKeyState(k.0 as i32) < 0;
        Mods {
            ctrl: down(VK_CONTROL),
            left_alt: down(VK_LMENU),
            alt_gr: down(VK_RMENU),
            other: down(VK_SHIFT) || down(VK_LWIN) || down(VK_RWIN),
        }
    }

    /// Ctrl + Alt de gauche. AltGr (que Windows annonce comme Ctrl + Alt de droite) n'en est pas un :
    /// il sert à écrire ~ # { [ sur un clavier AZERTY.
    fn is_shortcut(self) -> bool {
        self.ctrl && self.left_alt && !self.alt_gr && !self.other
    }
}

/// Chiffre (code virtuel) pris par Ctrl+Alt+1..5 et pas encore relâché ; 0 = aucun.
static HELD_DIGIT: AtomicU32 = AtomicU32::new(0);

/// Ctrl+Alt+1..5. Vrai si Volt garde la touche.
unsafe fn on_digit(vk: u32, down: bool) -> bool {
    let Some(c) = vk.checked_sub(0x30).and_then(digit_action) else { return false };
    let held = HELD_DIGIT.load(Ordering::Relaxed) == vk;
    // Relâchement : pris seulement si l'appui l'a été.
    let take = if down { Mods::now().is_shortcut() } else { held };
    // Touche gardée enfoncée : prise aussi, sans refaire l'action.
    if take && down && !held {
        send(c);
    }
    if take || held {
        HELD_DIGIT.store(if take && down { vk } else { 0 }, Ordering::Relaxed);
    }
    take
}

/// Les touches prises par Volt (aussi enregistrées en raccourcis globaux).
pub const VKS: [u32; 5] = [0xAF, 0xAE, 0xB3, 0xB0, 0xB1];

/// Touche arrivée par raccourci global : le crochet ne l'a donc pas prise (sinon Windows ne
/// l'aurait pas transmise), pas de risque de double action avec lui.
pub fn on_hotkey_vk(vk: u32) {
    if let Some(c) = key_action(vk) {
        LAST_HOOK_MS.store(now_ms(), Ordering::Relaxed); // évite un doublon par WM_APPCOMMAND
        send(c);
    }
}

/// Commande multimédia de Windows (APPCOMMAND_…) -> action de Volt.
fn appcommand_action(cmd: u32) -> Option<Cmd> {
    match cmd {
        10 => Some(Cmd::Up),                  // VOLUME_UP
        9 => Some(Cmd::Down),                 // VOLUME_DOWN
        14 | 46 | 47 => Some(Cmd::NextTrack), // MEDIA_PLAY_PAUSE, MEDIA_PLAY, MEDIA_PAUSE
        11 => Some(Cmd::NextOutput),          // MEDIA_NEXTTRACK
        12 => Some(Cmd::OpenUi),              // MEDIA_PREVIOUSTRACK
        _ => None,
    }
}

/// Numéro de la commande dans le paramètre de WM_APPCOMMAND (12 bits du mot haut).
pub fn appcommand_of(lparam: isize) -> u32 {
    ((lparam as usize >> 16) & 0x0FFF) as u32
}

/// Moment (ms) de la dernière touche prise par le crochet.
static LAST_HOOK_MS: AtomicUsize = AtomicUsize::new(0);

fn now_ms() -> usize {
    static START: OnceLock<std::time::Instant> = OnceLock::new();
    START.get_or_init(std::time::Instant::now).elapsed().as_millis() as usize + 1000
}

/// Une même pression peut arriver par les deux chemins : la 2e, à moins de 400 ms, est ignorée.
fn is_duplicate(now: usize, last_hook: usize) -> bool {
    now.saturating_sub(last_hook) < 400
}

unsafe extern "system" fn kb_hook(code: i32, w: WPARAM, l: LPARAM) -> LRESULT {
    if code >= 0 {
        let k = &*(l.0 as *const KBDLLHOOKSTRUCT);
        let m = w.0 as u32;
        let down = m == WM_KEYDOWN || m == WM_SYSKEYDOWN;
        if on_digit(k.vkCode, down) {
            return LRESULT(1);
        }
        // Les touches « injectées » par un logiciel (Razer Synapse…) sont prises aussi.
        if let Some(c) = key_action(k.vkCode) {
            LAST_HOOK_MS.store(now_ms(), Ordering::Relaxed);
            if down {
                send(c);
            }
            return LRESULT(1); // Windows ne reçoit pas la touche
        }
    }
    CallNextHookEx(HHOOK::default(), code, w, l)
}

/// Commande multimédia arrivée jusqu'à la fenêtre de Volt, donc passée à côté du crochet.
/// Vrai si Volt la garde (elle n'est alors pas rendue à Windows, qui la passerait au lecteur).
pub fn on_appcommand(cmd: u32) -> bool {
    let Some(c) = appcommand_action(cmd) else { return false };
    if !is_duplicate(now_ms(), LAST_HOOK_MS.load(Ordering::Relaxed)) {
        send(c);
    }
    true
}

/// Fil du crochet clavier : un fil à lui, prioritaire, qui ne fait que répondre à Windows.
/// (Posé sur le fil de la fenêtre, il répondait trop tard quand elle était occupée.)
///
/// Le crochet est reposé toutes les 5 s. Ce n'est pas élégant, mais c'est voulu : Windows retire
/// sans prévenir un crochet jugé trop lent, rien ne permet de le savoir, et le dernier crochet posé
/// passe devant ceux des autres logiciels (Synapse, Spotify…). Le nouveau est posé avant de retirer
/// l'ancien, donc aucune touche ne passe entre les deux.
pub unsafe fn hook_thread() {
    use windows::Win32::System::Threading::{GetCurrentThread, SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL};
    let _ = SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL);
    let hinst = GetModuleHandleW(None).unwrap_or_default();
    let install = || SetWindowsHookExW(WH_KEYBOARD_LL, Some(kb_hook), hinst, 0).ok();
    let mut hook = install();
    let _ = SetTimer(None, 0, 5_000, None);
    let mut msg = MSG::default();
    while GetMessageW(&mut msg, None, 0, 0).as_bool() {
        if msg.message == WM_TIMER && msg.hwnd.0.is_null() {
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn touches_du_clavier() {
        assert_eq!(key_action(0xAF), Some(Cmd::Up));
        assert_eq!(key_action(0xAE), Some(Cmd::Down));
        assert_eq!(key_action(0xB3), Some(Cmd::NextTrack));
        assert_eq!(key_action(0xB0), Some(Cmd::NextOutput));
        assert_eq!(key_action(0xB1), Some(Cmd::OpenUi));
        // Les touches ordinaires (A, Entrée, Muet) ne sont jamais prises.
        assert!(VKS.iter().all(|vk| key_action(*vk).is_some()));
        for vk in [0x41, 0x0D, 0xAD, 0xB2] {
            assert_eq!(key_action(vk), None);
        }
    }

    #[test]
    fn altgr_reste_libre() {
        let ctrl_alt = Mods { ctrl: true, left_alt: true, ..Default::default() };
        assert!(ctrl_alt.is_shortcut());
        // AltGr arrive de Windows comme Ctrl + Alt de droite : # { [ ~ doivent passer.
        assert!(!Mods { ctrl: true, alt_gr: true, ..Default::default() }.is_shortcut());
        assert!(!Mods { alt_gr: true, ..ctrl_alt }.is_shortcut());
        assert!(!Mods { other: true, ..ctrl_alt }.is_shortcut());
        assert!(!Mods { ctrl: true, ..Default::default() }.is_shortcut());
        assert!(!Mods::default().is_shortcut());
    }

    #[test]
    fn chiffres_des_raccourcis() {
        assert_eq!(digit_action(1), Some(Cmd::Select(0)));
        assert_eq!(digit_action(4), Some(Cmd::Select(3)));
        assert_eq!(digit_action(5), Some(Cmd::NextOutput));
        assert_eq!(digit_action(0), None);
        assert_eq!(digit_action(6), None);
    }

    #[test]
    fn commandes_windows() {
        assert_eq!(appcommand_action(14), Some(Cmd::NextTrack));
        assert_eq!(appcommand_action(46), Some(Cmd::NextTrack));
        assert_eq!(appcommand_action(11), Some(Cmd::NextOutput));
        assert_eq!(appcommand_action(12), Some(Cmd::OpenUi));
        assert_eq!(appcommand_action(10), Some(Cmd::Up));
        assert_eq!(appcommand_action(9), Some(Cmd::Down));
        assert_eq!(appcommand_action(8), None); // Muet : laissé à Windows
    }

    #[test]
    fn numero_de_commande() {
        // Lecture/pause (14) venant du clavier : 0x000E dans le mot haut, plus les bits d'origine.
        assert_eq!(appcommand_of(0x000E_0000), 14);
        assert_eq!(appcommand_of(0x800E_0000u32 as isize), 14);
        assert_eq!(appcommand_of(0x100B_0004), 11);
    }

    #[test]
    fn pas_de_double_action() {
        assert!(is_duplicate(1500, 1200));
        assert!(!is_duplicate(2000, 1200));
        assert!(!is_duplicate(5000, 0)); // le crochet n'a encore rien vu
    }
}
