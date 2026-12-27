//! Ce que la fenêtre de réglage demande à Volt (/api/...).
//! Pas de serveur ni de port : la fenêtre WebView2 passe ses requêtes directement à `handle`
//! (protocole maison « volt », voir uiwin.rs). Aucun autre programme ne peut les envoyer.
use crate::Locked;
use crate::{app, audio, autostart, config, overlay, update};
use serde_json::{json, Value};
use std::sync::atomic::Ordering;

/// La page de la fenêtre, en trois fichiers intégrés au .exe.
pub const UI: &str = include_str!("../ui/index.html");
const UI_CSS: &str = include_str!("../ui/ui.css");
const UI_JS: &str = include_str!("../ui/ui.js");

/// Règles de sécurité de la page (en-tête Content-Security-Policy) : seuls les fichiers de Volt
/// peuvent s'exécuter ou être chargés. Une donnée piégée (nom d'appli, de périphérique) injectée
/// dans la page ne pourrait donc lancer aucun script. Les attributs style="" restent permis :
/// les tranches s'en servent pour leurs couleurs, et ils ne peuvent pas lancer de code.
pub const CSP: &str = "default-src 'none'; script-src 'self'; style-src 'self'; style-src-attr 'unsafe-inline'; \
img-src 'self' data:; connect-src 'self'; base-uri 'none'; form-action 'none'; frame-ancestors 'none'";

/// Réponse à la page : code HTTP, type, contenu, et « quitter Volt juste après ».
pub struct Reply {
    pub code: u16,
    pub ctype: &'static str,
    pub body: Vec<u8>,
    pub quit_after: bool,
}

fn file(ctype: &'static str, text: &str) -> Reply {
    Reply { code: 200, ctype, body: text.as_bytes().to_vec(), quit_after: false }
}

fn ok(v: Value) -> Reply {
    Reply { code: 200, ctype: "application/json", body: v.to_string().into_bytes(), quit_after: false }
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
        let mut c = app().cfg.locked();
        c.colors.extend(learned);
        config::save(&c);
    }
    colors
}

fn snapshot() -> Value {
    let cfg = app().cfg.locked().clone();
    let tracks: Vec<Value> = cfg
        .tracks
        .iter()
        .enumerate()
        .map(|(i, t)| {
            let mut v = json!({
                "index": i, "id": t.id, "name": t.name, "icon": t.icon, "kind": t.kind(),
                "desc": desc(t), "volume": audio::get_volume(t, &cfg.tracks), "muted": t.muted,
                "output": t.output.clone().unwrap_or_default()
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
    let available: Vec<Value> =
        audio::list_outputs().into_iter().map(|d| json!({"id": d.id, "name": d.name})).collect();
    json!({
        "tracks": tracks, "selected": app().selected.load(Ordering::Relaxed),
        "serial": "Connecté (clavier)", "running": audio::running_apps(), "open": audio::open_apps(), "claimed": claimed,
        "outputs": outputs, "available": available,
        "version": update::current(), "update": update::available().map(|l| l.version),
        "names": names,
        "colors": colors,
        "settings": {"step": (cfg.step * 100.0).round(), "overlay_ms": cfg.overlay_ms,
                     "overlay_bottom": cfg.overlay_bottom, "autostart": autostart::enabled(),
                     "invert": cfg.invert, "accel": cfg.accel, "theme": cfg.theme,
                     "auto_update": cfg.auto_update}
    })
}

fn post(path: &str, body: &Value) {
    let a = app();
    match path {
        "/api/volume" => {
            let cfg = a.cfg.locked().clone();
            if let (Some(i), Some(v)) = (body["track"].as_u64(), body["value"].as_f64()) {
                if let Some(t) = cfg.tracks.get(i as usize) {
                    if let Some(v) = audio::set_volume(t, &cfg.tracks, v as f32) {
                        crate::remember_volume(i as usize, v);
                    }
                }
            }
        }
        "/api/settings" => {
            let mut cfg = a.cfg.locked();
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
            overlay::set_theme(&cfg.theme);
            config::save(&cfg);
            if preview {
                overlay::show_volume('\u{E767}', "Aperçu", Some(0.5), false, cfg.overlay_ms);
            }
        }
        "/api/mute" => {
            let mut c = a.cfg.locked();
            if let (Some(i), Some(m)) = (body["track"].as_u64().map(|i| i as usize), body["muted"].as_bool()) {
                if i < c.tracks.len() {
                    c.tracks[i].muted = m;
                    config::save(&c);
                    audio::set_mute(&c.tracks[i], &c.tracks, m);
                }
            }
        }
        "/api/track-name" => {
            let mut c = a.cfg.locked();
            let name: String = body["name"].as_str().unwrap_or("").trim().chars().take(20).collect();
            if let Some(i) = body["track"].as_u64().map(|i| i as usize).filter(|i| *i < c.tracks.len()) {
                if !name.is_empty() {
                    c.tracks[i].name = name;
                    config::save(&c);
                }
            }
        }
        "/api/preview" => {
            let ms = a.cfg.locked().overlay_ms;
            overlay::show_volume('\u{E767}', "Aperçu", Some(0.5), false, ms);
        }
        "/api/select" => {
            let n = a.cfg.locked().tracks.len();
            if let Some(i) = body["track"].as_u64().map(|i| i as usize).filter(|i| *i < n) {
                a.selected.store(i, std::sync::atomic::Ordering::Relaxed);
            }
        }
        // Ctrl+Alt+1..5 tapé dans la fenêtre de Volt, où le crochet clavier ne voit pas les touches.
        "/api/shortcut" => {
            if let Some(c) = body["digit"].as_u64().and_then(|n| crate::keys::digit_action(n as u32)) {
                crate::send(c);
            }
        }
        "/api/apps" => {
            let mut guard = a.cfg.locked();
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
        "/api/track-output" => {
            // Sortie propre à une piste : vide = suivre la sortie de Windows.
            let id = body["id"].as_str().unwrap_or("");
            if id.is_empty() || audio::list_outputs().iter().any(|d| d.id == id) {
                let tracks = {
                    let mut c = a.cfg.locked();
                    if let Some(t) =
                        body["track"].as_u64().and_then(|i| c.tracks.get_mut(i as usize)).filter(|t| !t.master)
                    {
                        t.output = Some(id.to_string());
                        config::save(&c);
                    }
                    c.tracks.clone()
                };
                audio::apply_outputs(&tracks); // tout de suite, sans attendre le passage des 2 s
            }
        }
        "/api/output-device" => {
            let mut cfg = a.cfg.locked();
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
                .and_then(|i| a.cfg.locked().outputs.get(i as usize).map(|o| o.id.clone()))
                .unwrap_or_default();
            if !id.is_empty() {
                let _ = audio::set_default_output(&id);
            }
        }
        _ => {}
    }
}

/// Traite une requête de la page. Appelée sur un fil à part : peut prendre du temps (mise à jour).
pub fn handle(is_post: bool, url: &str, body: &[u8]) -> Reply {
    let url = url.split('?').next().unwrap_or("");
    if url == "/" || url.is_empty() {
        // Chaque ouverture de la fenêtre relance une vérification des mises à jour.
        std::thread::spawn(update::check);
        return file("text/html; charset=utf-8", UI);
    }
    match (is_post, url) {
        (false, "/ui.css") => file("text/css; charset=utf-8", UI_CSS),
        (false, "/ui.js") => file("text/javascript; charset=utf-8", UI_JS),
        (false, "/api/levels") => ok(json!(audio::levels())),
        (false, "/api/state") => ok(snapshot()),
        (true, "/api/check") => {
            update::check();
            ok(snapshot())
        }
        (true, "/api/update") => match update::apply(true) {
            Ok(v) => Reply { quit_after: true, ..ok(json!({ "ok": true, "version": v })) },
            Err(e) => ok(json!({ "error": e })),
        },
        (true, "/api/quit") => Reply { quit_after: true, ..ok(json!({})) },
        (true, _) => {
            let body: Value = serde_json::from_slice(&body[..body.len().min(64 * 1024)]).unwrap_or(Value::Null);
            post(url, &body);
            ok(json!({}))
        }
        _ => Reply { code: 404, ..ok(json!({})) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn description_des_pistes() {
        let c = config::Config::default();
        assert_eq!(desc(&c.tracks[0]), "Volume principal de Windows");
        assert_eq!(desc(&c.tracks[2]), "Spotify, Vlc, Foobar2000");
        let mut vide = c.tracks[3].clone();
        vide.apps.clear();
        assert_eq!(desc(&vide), "Aucune application");
    }

    #[test]
    fn page_integree() {
        assert!(UI.contains("<html") && UI.contains("/ui.js") && UI.contains("/ui.css"));
        assert!(UI_JS.contains("/api/track-output"));
        // Aucun script ni style écrit dans la page : la règle CSP les bloquerait.
        assert!(!UI.contains("<script>") && !UI.contains("<style") && !UI.contains(" onclick="));
        assert_eq!(handle(false, "/ui.js", b"").ctype, "text/javascript; charset=utf-8");
    }
}
