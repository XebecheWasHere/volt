use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Serialize, Deserialize, Clone)]
pub struct Track {
    pub id: String,
    pub name: String,
    pub icon: String,
    #[serde(default)]
    pub master: bool,
    #[serde(default)]
    pub others: bool,
    #[serde(default)]
    pub apps: Vec<String>,
    #[serde(default)]
    pub muted: bool,
    /// Dernier volume choisi (pistes d'applis) : réappliqué au démarrage et aux applis qui s'ouvrent.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub volume: Option<f32>,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Output {
    pub label: String,
    #[serde(default)]
    pub id: String,
    #[serde(default)]
    pub name: String,
}

#[derive(Serialize, Deserialize, Clone)]
pub struct Config {
    pub step: f32,
    pub overlay_ms: u32,
    #[serde(default)]
    pub overlay_bottom: bool,
    pub tracks: Vec<Track>,
    pub outputs: Vec<Output>,
    /// Nom affiché de chaque appli (lu dans la description de son .exe).
    #[serde(default)]
    pub names: BTreeMap<String, String>,
    /// Couleur de chaque appli (lue dans son icône), en #rrggbb.
    #[serde(default)]
    pub colors: BTreeMap<String, String>,
    /// Molette : sens inversé.
    #[serde(default)]
    pub invert: bool,
    /// Molette : tourner vite fait des pas plus grands.
    #[serde(default = "yes")]
    pub accel: bool,
    /// Thème de la fenêtre : "auto", "sombre" ou "clair".
    #[serde(default = "auto_theme")]
    pub theme: String,
    /// Installer les mises à jour sans demander.
    #[serde(default)]
    pub auto_update: bool,
}

fn yes() -> bool {
    true
}

fn auto_theme() -> String {
    "auto".into()
}

impl Track {
    pub fn kind(&self) -> &'static str {
        if self.master {
            "master"
        } else if self.others {
            "others"
        } else {
            "apps"
        }
    }
}

impl Default for Config {
    fn default() -> Self {
        let t = |id: &str, name: &str, icon: &str, master, others, apps: &[&str]| Track {
            id: id.into(),
            name: name.into(),
            icon: icon.into(),
            master,
            others,
            apps: apps.iter().map(|s| s.to_string()).collect(),
            muted: false,
            volume: None,
        };
        Config {
            step: 0.02,
            overlay_ms: 1500,
            overlay_bottom: false,
            names: BTreeMap::new(),
            colors: BTreeMap::new(),
            invert: false,
            accel: true,
            theme: auto_theme(),
            auto_update: false,
            tracks: vec![
                t("master", "Général", "🔊", true, false, &[]),
                t("games", "Jeux", "🎮", false, true, &[]),
                t("music", "Musique", "⏯", false, false, &["spotify.exe", "vlc.exe", "foobar2000.exe"]),
                t("discord", "Discord", "💬", false, false, &["discord.exe"]),
            ],
            outputs: vec![
                Output { label: "Casque".into(), id: String::new(), name: String::new() },
                Output { label: "Haut-parleurs".into(), id: String::new(), name: String::new() },
            ],
        }
    }
}

pub fn path() -> PathBuf {
    let dir = std::env::current_exe()
        .ok()
        .and_then(|p| p.parent().map(|d| d.to_path_buf()))
        .unwrap_or_else(|| PathBuf::from("."));
    dir.join("config.json")
}

pub fn load() -> Config {
    let p = path();
    match std::fs::read_to_string(&p).ok().and_then(|s| serde_json::from_str(&s).ok()) {
        Some(c) => c,
        None => {
            let c = Config::default();
            save(&c);
            c
        }
    }
}

pub fn save(c: &Config) {
    if let Ok(s) = serde_json::to_string_pretty(c) {
        let _ = std::fs::write(path(), s);
    }
}
