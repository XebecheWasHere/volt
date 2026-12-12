//! Petit serveur local (127.0.0.1) qui sert la fenêtre de réglage.
use crate::{app, audio, autostart, config, overlay, update};
use serde_json::{json, Value};
use std::io::Read;
use std::sync::atomic::Ordering;
use tiny_http::{Header, Request, Response, Server};

const UI: &str = include_str!("../ui.html");

fn reply(req: Request, code: u16, body: String, ctype: &str) {
    let h = Header::from_bytes("Content-Type", format!("{ctype}; charset=utf-8")).unwrap();
    let _ = req.respond(Response::from_string(body).with_status_code(code).with_header(h));
}

fn header(req: &Request, name: &'static str) -> String {
    req.headers()
        .iter()
        .find(|h| h.field.equiv(name))
        .map(|h| h.value.as_str().to_string())
        .unwrap_or_default()
}

fn desc(t: &config::Track) -> String {
    match t.kind() {
        "master" => "Volume principal de Windows".into(),
        "others" => "Toutes les applications qui ne sont dans aucune autre piste".into(),
        _ if t.apps.is_empty() => "Aucune application".into(),
        _ => t
            .apps
            .iter()
            .map(|a| {
                let n = a.trim_end_matches(".exe");
                let mut c = n.chars();
                c.next().map(|f| f.to_uppercase().collect::<String>() + c.as_str()).unwrap_or_default()
            })
            .collect::<Vec<_>>()
            .join(", "),
    }
}

/// Couleurs des applis rangées dans les pistes : lues une fois dans l'icône, puis gardées.
fn app_colors(cfg: &config::Config) -> std::collections::BTreeMap<String, String> {
    let mut colors = cfg.colors.clone();
    let mut learned = Vec::new();
    for a in cfg.tracks.iter().flat_map(|t| t.apps.iter()).cloned().chain(audio::running_apps()) {
        let a = a.to_lowercase();
        // Seulement les applis déjà vues (chemin connu). Retenue même vide si l'icône est illisible.
        if !colors.contains_key(&a) && audio::known_path(&a) {
            let c = audio::icon_color(&a).unwrap_or_default();
            colors.insert(a.clone(), c.clone());
            learned.push((a, c));
        }
    }
    if !learned.is_empty() {
        let mut c = app().cfg.lock().unwrap();
        c.colors.extend(learned);
        config::save(&c);
    }
    colors
}

fn snapshot() -> Value {
    let cfg = app().cfg.lock().unwrap().clone();
    let tracks: Vec<Value> = cfg
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut v = json!({
                "index": i, "id": t.id, "name": t.name, "icon": t.icon, "kind": t.kind(),
                "desc": desc(t), "volume": audio::get_volume(t, &cfg.tracks), "muted": t.muted
            });
            match t.kind() {
                "apps" => v["apps"] = json!(t.apps),
                "others" => v["apps"] = json!(audio::apps_in_others(t, &cfg.tracks)),
                _ => {}
            }
            v
        })
        .collect();
    let claimed: Vec<String> = cfg.tracks.iter().flat_map(|t| t.apps.iter().map(|a| a.to_lowercase())).collect();
    let cur = audio::default_output_id();
    let outputs: Vec<Value> = cfg
        .outputs
        .iter()
        .map(|o| json!({"label": o.label, "id": o.id, "name": o.name, "current": !o.id.is_empty() && o.id == cur}))
        .collect();
    let colors = app_colors(&cfg);
    let mut names = cfg.names.clone();
    names.extend(audio::known_names());
    let available: Vec<Value> = audio::list_outputs().into_iter().map(|d| json!({"id": d.id, "name": d.name})).collect();
    json!({
        "tracks": tracks, "selected": app().selected.load(Ordering::Relaxed),
        "serial": "Connecté (clavier)", "running": audio::running_apps(), "open": audio::open_apps(), "claimed": claimed,
        "outputs": outputs, "available": available,
        "version": update::current(), "update": update::available().map(|l| l.version),
        "names": names,
        "colors": colors,
        "settings": {"step": (cfg.step * 100.0).round(), "overlay_ms": cfg.overlay_ms,
                     "overlay_bottom": cfg.overlay_bottom, "autostart": autostart::enabled(),
                     "invert": cfg.invert, "accel": cfg.accel, "theme": cfg.theme, "auto_update": cfg.auto_update}
    })
}

fn post(path: &str, body: &Value) {
    let a = app();
    match path {
        "/api/volume" => {
            let cfg = a.cfg.lock().unwrap().clone();
            if let (Some(i), Some(v)) = (body["track"].as_u64(), body["value"].as_f64()) {
                if let Some(t) = cfg.tracks.get(i as usize) {
                    audio::set_volume(t, &cfg.tracks, v as f32);
                }
            }
        }
        "/api/settings" => {
            let mut cfg = a.cfg.lock().unwrap();
            let mut preview = false;
            if let Some(v) = body["step"].as_f64().filter(|v| (0.5..=20.0).contains(v)) {
                cfg.step = (v / 100.0) as f32;
            }
            if let Some(v) = body["overlay_ms"].as_u64().filter(|v| (300..=10_000).contains(v)) {
                cfg.overlay_ms = v as u32;
                preview = true;
            }
            if let Some(v) = body["overlay_bottom"].as_bool() {
                cfg.overlay_bottom = v;
                overlay::set_bottom(v);
                preview = true;
            }
            if let Some(v) = body["autostart"].as_bool() {
                autostart::set(v);
            }
            if let Some(v) = body["invert"].as_bool() {
                cfg.invert = v;
            }
            if let Some(v) = body["accel"].as_bool() {
                cfg.accel = v;
            }
            if let Some(v) = body["auto_update"].as_bool() {
                cfg.auto_update = v;
            }
            if let Some(v) = body["theme"].as_str().filter(|v| ["auto", "sombre", "clair"].contains(v)) {
                cfg.theme = v.to_string();
            }
            config::save(&cfg);
            if preview {
                overlay::show('\u{E767}', "Volt", "Aperçu de la surimpression", Some(0.5), cfg.overlay_ms);
            }
        }
        "/api/mute" => {
            let mut c = a.cfg.lock().unwrap();
            if let (Some(i), Some(m)) = (body["track"].as_u64().map(|i| i as usize), body["muted"].as_bool()) {
                if i < c.tracks.len() {
                    c.tracks[i].muted = m;
                    config::save(&c);
                    audio::set_mute(&c.tracks[i], &c.tracks, m);
                }
            }
        }
        "/api/track-name" => {
            let mut c = a.cfg.lock().unwrap();
            let name: String = body["name"].as_str().unwrap_or("").trim().chars().take(20).collect();
            if let Some(i) = body["track"].as_u64().map(|i| i as usize).filter(|i| *i < c.tracks.len()) {
                if !name.is_empty() {
                    c.tracks[i].name = name;
                    config::save(&c);
                }
            }
        }
        "/api/preview" => {
            let ms = a.cfg.lock().unwrap().overlay_ms;
            overlay::show('\u{E767}', "Volt", "Aperçu de la surimpression", Some(0.5), ms);
        }
        "/api/select" => {
            let n = a.cfg.lock().unwrap().tracks.len();
            if let Some(i) = body["track"].as_u64().map(|i| i as usize).filter(|i| *i < n) {
                a.selected.store(i, std::sync::atomic::Ordering::Relaxed);
            }
        }
        "/api/apps" => {
            let mut guard = a.cfg.lock().unwrap();
            let cfg = &mut *guard;
            let mut learned: Option<(String, String)> = None;
            if let Some(t) = body["track"].as_u64().and_then(|i| cfg.tracks.get_mut(i as usize)) {
                if t.kind() == "apps" {
                    if let Some(add) = body["add"].as_str() {
                        let n = add.trim().rsplit(['\\', '/']).next().unwrap_or("").to_lowercase();
                        if !n.is_empty() && !t.apps.iter().any(|x| x.to_lowercase() == n) {
                            t.apps.push(n.clone());
                        }
                        if let Some(d) = audio::known_names().get(&n) {
                            learned = Some((n, d.clone()));
                        }
                    }
                    if let Some(rm) = body["remove"].as_str() {
                        let rm = rm.to_lowercase();
                        t.apps.retain(|x| x.to_lowercase() != rm);
                    }
                }
            }
            if let Some((n, d)) = learned {
                cfg.names.insert(n, d);
            }
            config::save(cfg);
        }
        "/api/output-device" => {
            let mut cfg = a.cfg.lock().unwrap();
            let id = body["id"].as_str().unwrap_or("");
            let dev = audio::list_outputs().into_iter().find(|d| d.id == id);
            if let Some(o) = body["slot"].as_u64().and_then(|i| cfg.outputs.get_mut(i as usize)) {
                match dev {
                    Some(d) => {
                        o.id = d.id;
                        o.name = d.name;
                    }
                    None => {
                        o.id.clear();
                        o.name.clear();
                    }
                }
            }
            config::save(&cfg);
        }
        "/api/output-switch" => {
            let id = body["slot"]
                .as_u64()
                .and_then(|i| a.cfg.lock().unwrap().outputs.get(i as usize).map(|o| o.id.clone()))
                .unwrap_or_default();
            if !id.is_empty() {
                let _ = audio::set_default_output(&id);
            }
        }
        _ => {}
    }
}

pub fn run(server: Server, port: u16) {
    let hosts = [format!("127.0.0.1:{port}"), format!("localhost:{port}")];
    for mut req in server.incoming_requests() {
        let host_ok = hosts.contains(&header(&req, "Host")); // protège contre le DNS rebinding
        let token_ok = header(&req, "X-Token") == app().token;
        let url = req.url().to_string();
        let is_post = *req.method() == tiny_http::Method::Post;
        if !host_ok {
            reply(req, 403, "{}".into(), "application/json");
            continue;
        }
        if url == "/show" {
            // Une 2e copie de Volt demande d'afficher la fenêtre (sans jeton : n'expose rien).
            crate::open_ui(port);
            reply(req, 200, "{}".into(), "application/json");
            continue;
        }
        if url == "/" && !is_post {
            // Chaque ouverture de la fenêtre relance une vérification des mises à jour.
            std::thread::spawn(update::check);
            reply(req, 200, UI.replace("__TOKEN__", &app().token), "text/html");
            continue;
        }
        if !token_ok {
            reply(req, 403, "{}".into(), "application/json");
            continue;
        }
        if url == "/api/levels" {
            reply(req, 200, json!(audio::levels()).to_string(), "application/json");
        } else if url == "/api/state" {
            reply(req, 200, snapshot().to_string(), "application/json");
        } else if is_post {
            let mut s = String::new();
            let _ = req.as_reader().take(64 * 1024).read_to_string(&mut s);
            let body: Value = serde_json::from_str(&s).unwrap_or(Value::Null);
            if url == "/api/check" {
                update::check();
                reply(req, 200, snapshot().to_string(), "application/json");
                continue;
            }
            if url == "/api/update" {
                match update::apply(true) {
                    Ok(v) => {
                        reply(req, 200, json!({ "ok": true, "version": v }).to_string(), "application/json");
                        std::process::exit(0);
                    }
                    Err(e) => {
                        reply(req, 200, json!({ "error": e }).to_string(), "application/json");
                        continue;
                    }
                }
            }
            if url == "/api/quit" {
                reply(req, 200, "{}".into(), "application/json");
                std::process::exit(0);
            }
            post(&url, &body);
            reply(req, 200, "{}".into(), "application/json");
        } else {
            reply(req, 404, "{}".into(), "application/json");
        }
    }
}
