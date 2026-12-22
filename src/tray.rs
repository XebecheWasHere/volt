//! Icône de Volt dans la zone de notification (à côté de l'horloge).
//! Clic : ouvrir Volt. Clic droit : menu (ouvrir, rechercher une mise à jour, quitter).
//! Les messages arrivent sur la fenêtre de surimpression (overlay.rs), sur le fil principal.
use crate::Locked;
use std::sync::atomic::{AtomicU32, Ordering};
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, WPARAM};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_TRAY: u32 = WM_APP + 2;
const ID: u32 = 1;
const CMD_OPEN: usize = 1;
const CMD_UPDATE: usize = 2;
const CMD_QUIT: usize = 3;
/// Message envoyé par Windows quand la barre des tâches redémarre (l'icône doit être remise).
static TASKBAR_CREATED: AtomicU32 = AtomicU32::new(0);

fn data(hwnd: HWND) -> NOTIFYICONDATAW {
    let mut nid = NOTIFYICONDATAW {
        cbSize: std::mem::size_of::<NOTIFYICONDATAW>() as u32,
        hWnd: hwnd,
        uID: ID,
        ..Default::default()
    };
    nid.Anonymous.uVersion = NOTIFYICON_VERSION_4;
    nid
}

/// Ajoute l'icône (à appeler sur le fil principal, après overlay::create).
pub fn add(hwnd: HWND) {
    unsafe {
        TASKBAR_CREATED.store(RegisterWindowMessageW(w!("TaskbarCreated")), Ordering::Relaxed);
        let mut nid = data(hwnd);
        nid.uFlags = NIF_ICON | NIF_MESSAGE | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY;
        let hinst = GetModuleHandleW(None).unwrap_or_default();
        // Icône n°1 des ressources du .exe (le logo Volt), à la taille des petites icônes.
        nid.hIcon = LoadImageW(
            hinst,
            PCWSTR(std::ptr::without_provenance(1)), /* MAKEINTRESOURCE(1) */
            IMAGE_ICON,
            GetSystemMetrics(SM_CXSMICON),
            GetSystemMetrics(SM_CYSMICON),
            LR_DEFAULTCOLOR,
        )
        .map(|h| HICON(h.0))
        .unwrap_or_default();
        let tip: Vec<u16> = format!("Volt {}", crate::update::current()).encode_utf16().collect();
        nid.szTip[..tip.len()].copy_from_slice(&tip);
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);
        let _ = Shell_NotifyIconW(NIM_SETVERSION, &nid);
    }
}

/// Retire l'icône (sinon elle reste affichée jusqu'au passage de la souris).
pub fn remove() {
    unsafe {
        let _ = Shell_NotifyIconW(NIM_DELETE, &data(crate::overlay::hwnd()));
    }
}

/// Traite les messages de l'icône ; vrai si le message la concernait.
pub fn handle(hwnd: HWND, msg: u32, l: LPARAM) -> bool {
    let tc = TASKBAR_CREATED.load(Ordering::Relaxed);
    if tc != 0 && msg == tc {
        add(hwnd);
        return true;
    }
    if msg != WM_TRAY {
        return false;
    }
    // Avec NOTIFYICON_VERSION_4, l'événement est dans le mot bas de lParam.
    // Clic gauche ou Entrée au clavier : ouvrir. Clic droit ou touche Menu : le menu.
    let ev = (l.0 as u32) & 0xFFFF;
    if ev == WM_LBUTTONUP || ev == WM_USER + 1 {
        crate::open_ui();
    } else if ev == WM_CONTEXTMENU {
        menu(hwnd);
    }
    true
}

fn menu(hwnd: HWND) {
    unsafe {
        let Ok(m) = CreatePopupMenu() else { return };
        let upd: Vec<u16> = match crate::update::available() {
            Some(l) => format!("Installer la version {}", l.version),
            None => "Rechercher une mise à jour".into(),
        }
        .encode_utf16()
        .chain([0])
        .collect();
        let ver: Vec<u16> = format!("Volt {}", crate::update::current()).encode_utf16().chain([0]).collect();
        let _ = AppendMenuW(m, MF_STRING | MF_GRAYED, 0, PCWSTR(ver.as_ptr()));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, CMD_OPEN, w!("Ouvrir Volt"));
        let _ = AppendMenuW(m, MF_STRING, CMD_UPDATE, PCWSTR(upd.as_ptr()));
        let _ = AppendMenuW(m, MF_SEPARATOR, 0, None);
        let _ = AppendMenuW(m, MF_STRING, CMD_QUIT, w!("Quitter Volt"));
        let _ = SetMenuDefaultItem(m, CMD_OPEN as u32, 0);
        let mut pt = POINT::default();
        let _ = GetCursorPos(&mut pt);
        // Sans ça, le menu ne se ferme pas quand on clique ailleurs.
        let _ = SetForegroundWindow(hwnd);
        let cmd = TrackPopupMenu(m, TPM_RETURNCMD | TPM_RIGHTBUTTON | TPM_BOTTOMALIGN, pt.x, pt.y, 0, hwnd, None);
        let _ = PostMessageW(hwnd, WM_NULL, WPARAM(0), LPARAM(0));
        let _ = DestroyMenu(m);
        match cmd.0 as usize {
            CMD_OPEN => crate::open_ui(),
            CMD_UPDATE => {
                std::thread::spawn(check_and_install);
            }
            CMD_QUIT => crate::quit(),
            _ => {}
        }
    }
}

/// Vérifie tout de suite sur GitHub ; installe si une version plus récente existe.
fn check_and_install() {
    let ms = crate::app().cfg.locked().overlay_ms;
    crate::overlay::show('\u{E895}', "Recherche d'une mise à jour…", "Sur GitHub", None, ms + 3000);
    crate::update::check();
    match crate::update::available() {
        None => crate::overlay::show(
            '\u{E73E}',
            "Volt est à jour",
            &format!("Version {}", crate::update::current()),
            None,
            ms + 1000,
        ),
        Some(l) => {
            crate::overlay::show(
                '\u{E896}',
                &format!("Installation de la version {}…", l.version),
                "Volt va redémarrer",
                None,
                15000,
            );
            match crate::update::apply(false) {
                Ok(_) => crate::quit(),
                Err(e) => crate::overlay::show('\u{E783}', "Mise à jour impossible", &e, None, ms + 3000),
            }
        }
    }
}
