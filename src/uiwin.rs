//! Fenêtre de réglage de Volt : une vraie fenêtre sans barre de titre Windows,
//! qui affiche la page locale avec le moteur d'Edge intégré à Windows (WebView2).
//! Si WebView2 est absent, Volt retombe sur le navigateur (voir main::open_ui_browser).
use std::sync::{Mutex, OnceLock};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy, EventLoopWindowTarget};
use tao::platform::windows::{IconExtWindows, WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{WebView, WebViewBuilder};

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
    PROXY.get().map(|p| p.lock().unwrap().send_event(e).is_ok()).unwrap_or(false)
}

fn build(target: &EventLoopWindowTarget<UiEvent>, port: u16) -> Result<(Window, WebView), Box<dyn std::error::Error>> {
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

    let proxy = PROXY.get().ok_or("boucle absente")?.lock().unwrap().clone();
    let webview = WebViewBuilder::new()
        .with_url(format!("http://127.0.0.1:{port}/"))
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

/// Fait tourner la boucle de messages du fil principal (fenêtre, surimpression, raccourcis).
pub fn run(port: u16, open_now: bool) -> ! {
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
                    match build(target, port) {
                        Ok(v) => ui = Some(v),
                        Err(_) => crate::open_ui_browser(port),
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
