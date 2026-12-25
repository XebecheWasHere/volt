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
    /// Sortie audio propre à la piste (identifiant du périphérique). Absent : Volt n'y touche pas ;
    /// vide : la piste suit la sortie de Windows ; sinon ses applis jouent sur ce périphérique.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub output: Option<String>,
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
            output: None,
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

fn parse(s: &str) -> Option<Config> {
    serde_json::from_str(s).ok()
}

pub fn load() -> Config {
    let p = path();
    let text = std::fs::read_to_string(&p).ok();
    match text.as_deref().and_then(parse) {
        Some(c) => c,
        None => {
            // Fichier présent mais illisible : gardé de côté au lieu d'être écrasé sans trace.
            if text.is_some() {
                let _ = std::fs::copy(&p, p.with_file_name("config.json.bak"));
            }
            let c = Config::default();
            save(&c);
            c
        }
    }
}

pub fn save(c: &Config) {
    let _ = save_to(&path(), c);
}

/// Écrit d'abord un fichier à côté, puis le met à la place de l'ancien : une coupure de courant
/// ou un plantage pendant l'écriture laisse l'ancien config.json intact au lieu d'un fichier à moitié écrit.
fn save_to(p: &std::path::Path, c: &Config) -> std::io::Result<()> {
    let s = serde_json::to_string_pretty(c)?;
    let tmp = p.with_file_name("config.json.tmp");
    let mut f = std::fs::File::create(&tmp)?;
    std::io::Write::write_all(&mut f, s.as_bytes())?;
    f.sync_all()?;
    drop(f);
    std::fs::rename(&tmp, p)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reglages_par_defaut() {
        let c = Config::default();
        assert_eq!(c.tracks.len(), 4);
        assert_eq!(c.tracks.iter().filter(|t| t.master).count(), 1);
        assert_eq!(c.tracks.iter().filter(|t| t.others).count(), 1);
        assert_eq!(c.tracks[0].kind(), "master");
        assert_eq!(c.tracks[1].kind(), "others");
        assert_eq!(c.tracks[2].kind(), "apps");
        assert_eq!(c.outputs.len(), 2);
        assert!(c.accel && !c.invert && c.theme == "auto");
    }

    /// Un config.json écrit par une vieille version (sans les champs ajoutés depuis) doit se relire.
    #[test]
    fn ancien_fichier_relu() {
        let old = r#"{"step":0.05,"overlay_ms":1200,
            "tracks":[{"id":"master","name":"Général","icon":"x","master":true},
                      {"id":"music","name":"Musique","icon":"x","apps":["spotify.exe"]}],
            "outputs":[{"label":"Casque"}]}"#;
        let c = parse(old).expect("ancien fichier");
        assert_eq!(c.step, 0.05);
        assert_eq!(c.tracks[1].apps, ["spotify.exe"]);
        assert!(c.tracks[1].volume.is_none() && c.tracks[1].output.is_none() && !c.tracks[1].muted);
        assert!(c.accel && c.theme == "auto" && !c.auto_update && !c.overlay_bottom);
        assert!(c.outputs[0].id.is_empty());
    }

    /// La 0.11.0 écrivait un choix de présentation (« look »), retiré depuis : le fichier se relit quand même.
    #[test]
    fn choix_de_presentation_ignore() {
        let c = parse(
            r#"{"step":0.02,"overlay_ms":1500,"look":"molette","outputs":[],
                "tracks":[{"id":"master","name":"Général","icon":"x","master":true}]}"#,
        );
        assert_eq!(c.expect("fichier 0.11.0").step, 0.02);
    }

    #[test]
    fn aller_retour() {
        let mut c = Config::default();
        c.tracks[2].volume = Some(0.4);
        c.tracks[3].output = Some("{0.0.0.00000000}.{abc}".into());
        c.tracks[1].output = Some(String::new());
        let s = serde_json::to_string(&c).unwrap();
        let d = parse(&s).unwrap();
        assert_eq!(d.tracks[2].volume, Some(0.4));
        assert_eq!(d.tracks[3].output.as_deref(), Some("{0.0.0.00000000}.{abc}"));
        assert_eq!(d.tracks[1].output.as_deref(), Some(""));
        // Une piste jamais réglée n'écrit pas ces champs.
        let t0 = serde_json::to_string(&c.tracks[0]).unwrap();
        assert!(!t0.contains("output") && !t0.contains("volume"));
    }

    #[test]
    fn ecriture_complete_ou_rien() {
        let dir = std::env::temp_dir().join(format!("volt-test-{}", std::process::id()));
        std::fs::create_dir_all(&dir).unwrap();
        let p = dir.join("config.json");
        let mut c = Config::default();
        save_to(&p, &c).unwrap();
        c.step = 0.05;
        save_to(&p, &c).unwrap(); // remplace le fichier existant
        let relu = parse(&std::fs::read_to_string(&p).unwrap()).unwrap();
        assert_eq!(relu.step, 0.05);
        assert!(!dir.join("config.json.tmp").exists());
        let _ = std::fs::remove_dir_all(&dir);
    }

    #[test]
    fn fichier_abime_refuse() {
        assert!(parse("").is_none());
        assert!(parse("{\"step\":").is_none());
        assert!(parse("{}").is_none()); // champs obligatoires manquants
    }
}
