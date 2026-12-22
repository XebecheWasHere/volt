//! Fenêtre de réglage de Volt : une vraie fenêtre sans barre de titre Windows,
//! qui affiche la page locale avec le moteur d'Edge intégré à Windows (WebView2).
//! La page est servie par Volt lui-même (protocole maison « volt » : http://volt.localhost/),
//! sans serveur ni port réseau. Les appels /api/... de la page arrivent dans api::handle.
use crate::Locked;
use std::sync::{Mutex, OnceLock};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub const UI_W: f64 = 532.0;
pub const UI_H: f64 = 664.0;

#[derive(Debug, Clone, Copy)]
pub enum UiEvent {
    Open,
    Drag,
    Minimize,
    Close,
}

static PROXY: OnceLock<Mutex<EventLoopProxy<UiEvent>>> = OnceLock::new();

/// Envoie un ordre à la fenêtre ; faux si la boucle de la fenêtre ne tourne pas.
pub fn send(e: UiEvent) -> bool {
    PROXY.get().map(|p| p.locked().send_event(e).is_ok()).unwrap_or(false)
}

const HOME: &str = "http://volt.localhost/";

/// Adresse de la page de Volt (et de ses fichiers), la seule que la fenêtre peut ouvrir.
fn is_home(url: &str) -> bool {
    url.strip_prefix(HOME).is_some()
}

fn build(target: &EventLoopWindowTarget<UiEvent>) -> Result<(Window, WebView), Box<dyn std::error::Error>> {
    let window = WindowBuilder::new()
        .with_title("Volt")
        .with_inner_size(LogicalSize::new(UI_W, UI_H))
        .with_min_inner_size(LogicalSize::new(420.0, 520.0))
        .with_decorations(false)
        .with_undecorated_shadow(true)
        .with_window_icon(Icon::from_resource(1, None).ok())
        .build(target)?;

    // Centrée sur l'écran.
    if let Some(m) = window.current_monitor() {
        let (s, o, p) = (m.size(), window.outer_size(), m.position());
        let x = p.x + (s.width as i32 - o.width as i32) / 2;
        let y = p.y + (s.height as i32 - o.height as i32) / 2;
        window.set_outer_position(PhysicalPosition::new(x, y));
    }

    // Coins arrondis de Windows 11.
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_WINDOW_CORNER_PREFERENCE, DWMWCP_ROUND};
        let pref = DWMWCP_ROUND;
        let _ = DwmSetWindowAttribute(
            HWND(window.hwnd() as *mut _),
            DWMWA_WINDOW_CORNER_PREFERENCE,
            &pref as *const _ as *const std::ffi::c_void,
            std::mem::size_of_val(&pref) as u32,
        );
    }

    // Les commandes multimédia qui arrivent à la fenêtre (ou remontent de la page) restent chez Volt.
    unsafe {
        use windows::Win32::Foundation::HWND;
        use windows::Win32::UI::Shell::SetWindowSubclass;
        let _ = SetWindowSubclass(HWND(window.hwnd() as *mut _), Some(appcommand_proc), 1, 0);
    }

    let proxy = PROXY.get().ok_or("boucle absente")?.locked().clone();
    let webview = WebViewBuilder::new()
        // Les trois premiers sont les réglages par défaut de wry ; HardwareMediaKeyHandling coupé
        // pour que le moteur de la page ne s'occupe jamais lui-même des touches multimédia.
        .with_additional_browser_args(
            "--disable-features=msWebOOUI,msPdfOOUI,msSmartScreenProtection,HardwareMediaKeyHandling",
        )
        .with_asynchronous_custom_protocol("volt".into(), |_id, req, responder| {
            // Chaque requête sur son propre fil : la fenêtre ne gèle pas pendant une mise à jour.
            std::thread::spawn(move || {
                unsafe {
                    use windows::Win32::System::Com::{CoInitializeEx, COINIT_MULTITHREADED};
                    let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
                }
                let post = req.method() == wry::http::Method::POST;
                let r = crate::api::handle(post, req.uri().path(), req.body());
                let resp = wry::http::Response::builder()
                    .status(r.code)
                    .header("Content-Type", r.ctype)
                    .header("Cache-Control", "no-store")
                    .header("Content-Security-Policy", crate::api::CSP)
                    .header("X-Content-Type-Options", "nosniff")
                    .body(r.body)
                    .unwrap();
                responder.respond(resp);
                if r.quit_after {
                    // Laisse la réponse arriver à la page avant de quitter.
                    std::thread::sleep(std::time::Duration::from_millis(400));
                    crate::quit();
                }
            });
        })
        .with_url(HOME)
        // La fenêtre n'affiche que la page de Volt : pas d'autre site, pas de nouvelle fenêtre,
        // pas de téléchargement. Les requêtes /api/ ne peuvent donc venir que de cette page.
        .with_navigation_handler(|url| is_home(&url))
        .with_new_window_req_handler(|_, _| wry::NewWindowResponse::Deny)
        .with_download_started_handler(|_, _| false)
        .with_background_color((27, 23, 38, 255))
        .with_ipc_handler(move |req| {
            let e = match req.body().as_str() {
                "drag" => UiEvent::Drag,
                "min" => UiEvent::Minimize,
                "close" => UiEvent::Close,
                _ => return,
            };
            let _ = proxy.send_event(e);
        })
        .build(&window)?;
    Ok((window, webview))
}

/// Sous-classe de la fenêtre : WM_APPCOMMAND (lecture/pause, piste, volume) n'est pas rendu à
/// Windows, qui sinon le transmettrait au lecteur de musique.
unsafe extern "system" fn appcommand_proc(
    hwnd: windows::Win32::Foundation::HWND,
    msg: u32,
    w: windows::Win32::Foundation::WPARAM,
    l: windows::Win32::Foundation::LPARAM,
    _id: usize,
    _data: usize,
) -> windows::Win32::Foundation::LRESULT {
    use windows::Win32::UI::WindowsAndMessaging::WM_APPCOMMAND;
    if msg == WM_APPCOMMAND {
        if crate::keys::on_appcommand(crate::keys::appcommand_of(l.0)) {
            return windows::Win32::Foundation::LRESULT(1);
        }
    }
    windows::Win32::UI::Shell::DefSubclassProc(hwnd, msg, w, l)
}

/// Fait tourner la boucle de messages du fil principal (fenêtre, surimpression, raccourcis).
pub fn run(open_now: bool) -> ! {
    let event_loop = EventLoopBuilder::<UiEvent>::with_user_event().build();
    let _ = PROXY.set(Mutex::new(event_loop.create_proxy()));
    if open_now {
        let _ = event_loop.create_proxy().send_event(UiEvent::Open);
    }
    let mut ui: Option<(Window, WebView)> = None;
    event_loop.run(move |event, target, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::UserEvent(UiEvent::Open) => {
                if let Some((w, wv)) = &ui {
                    // Fenêtre cachée ou réduite : on la remontre telle quelle et on revérifie les mises à jour.
                    let _ = wv.set_visible(true);
                    w.set_visible(true);
                    w.set_minimized(false);
                    w.set_focus();
                    std::thread::spawn(crate::update::check);
                } else {
                    match build(target) {
                        Ok(v) => ui = Some(v),
                        Err(_) => crate::overlay::show(
                            '\u{E783}',
                            "Fenêtre impossible à ouvrir",
                            "Installe « Microsoft Edge WebView2 Runtime »",
                            None,
                            5000,
                        ),
                    }
                }
            }
            Event::UserEvent(UiEvent::Drag) => {
                if let Some((w, _)) = &ui {
                    let _ = w.drag_window();
                }
            }
            Event::UserEvent(UiEvent::Minimize) => {
                if let Some((w, _)) = &ui {
                    w.set_minimized(true);
                }
            }
            // Fermer cache la fenêtre au lieu de la détruire : recréer WebView2 dans le même
            // processus est fragile, et le triple appui ne rouvrait plus rien. Volt reste actif.
            Event::UserEvent(UiEvent::Close) | Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                if let Some((w, wv)) = &ui {
                    let _ = wv.set_visible(false); // la page passe en « cachée » et arrête ses relevés
                    w.set_visible(false);
                }
            }
            _ => {}
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn seule_la_page_de_volt() {
        assert!(is_home("http://volt.localhost/"));
        assert!(is_home("http://volt.localhost/ui.js"));
        assert!(!is_home("http://volt.localhost.evil.com/"));
        assert!(!is_home("https://example.com/"));
        assert!(!is_home("file:///C:/Windows/"));
    }
}
