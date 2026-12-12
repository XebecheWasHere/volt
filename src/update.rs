//! Mise à jour automatique depuis les « Releases » GitHub du dépôt public.
//! Utilise curl.exe, fourni avec Windows 10 et 11 : aucune dépendance en plus.
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

pub const REPO: &str = "XebecheWasHere/volt";

#[derive(Clone)]
pub struct Latest {
    pub version: String,
    pub url: String,
}

static LATEST: Mutex<Option<Latest>> = Mutex::new(None);

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

fn curl() -> Command {
    #[allow(unused_mut)]
    let mut c = Command::new("curl.exe");
    #[cfg(target_os = "windows")]
    {
        use std::os::windows::process::CommandExt;
        c.creation_flags(0x0800_0000); // pas de fenêtre de console
    }
    c
}

/// Interroge GitHub et retient la dernière version publiée.
pub fn check() {
    let url = format!("https://api.github.com/repos/{REPO}/releases/latest");
    let out = curl()
        .args(["-sfL", "--max-time", "15", "-H", "User-Agent: volt", "-H", "Accept: application/vnd.github+json", &url])
        .output();
    let Ok(out) = out else { return };
    if !out.status.success() {
        return;
    }
    let Ok(v) = serde_json::from_slice::<serde_json::Value>(&out.stdout) else { return };
    let Some(tag) = v["tag_name"].as_str() else { return };
    let asset = v["assets"]
        .as_array()
        .and_then(|a| a.iter().find(|x| x["name"] == "volt.exe"))
        .and_then(|x| x["browser_download_url"].as_str());
    if let Some(url) = asset {
        *LATEST.lock().unwrap() = Some(Latest { version: tag.trim_start_matches('v').to_string(), url: url.to_string() });
    }
}

/// La version disponible, si elle est plus récente que celle qui tourne.
pub fn available() -> Option<Latest> {
    LATEST.lock().unwrap().clone().filter(|l| parse(&l.version) > parse(current()))
}

fn paths() -> Option<(PathBuf, PathBuf, PathBuf)> {
    let exe = std::env::current_exe().ok()?;
    let dir = exe.parent()?.to_path_buf();
    Some((exe, dir.join("volt.new.exe"), dir.join("volt.old.exe")))
}

/// Supprime les restes d'une mise à jour précédente.
pub fn cleanup() {
    if let Some((_, new, old)) = paths() {
        let _ = std::fs::remove_file(new);
        let _ = std::fs::remove_file(old);
    }
}

/// Télécharge la nouvelle version, remplace le .exe et lance la nouvelle version.
/// L'appelant doit ensuite quitter : la nouvelle version attend que le port se libère.
/// `open_ui` : la nouvelle version ouvre sa fenêtre (mise à jour lancée depuis la fenêtre).
pub fn apply(open_ui: bool) -> Result<String, String> {
    let l = available().ok_or("Volt est déjà à jour.")?;
    let (exe, new, old) = paths().ok_or("Emplacement de Volt introuvable.")?;
    let st = curl()
        .args(["-sfL", "--max-time", "180", "-H", "User-Agent: volt", "-o"])
        .arg(&new)
        .arg(&l.url)
        .status()
        .map_err(|_| "curl.exe introuvable.".to_string())?;
    let bytes = std::fs::read(&new).unwrap_or_default();
    if !st.success() || bytes.len() < 100_000 || !bytes.starts_with(b"MZ") {
        let _ = std::fs::remove_file(&new);
        return Err("Téléchargement impossible.".into());
    }
    let _ = std::fs::remove_file(&old);
    // Windows permet de renommer un .exe en cours d'exécution, pas de le supprimer.
    std::fs::rename(&exe, &old).map_err(|_| "Impossible de remplacer volt.exe.".to_string())?;
    if std::fs::rename(&new, &exe).is_err() {
        let _ = std::fs::rename(&old, &exe);
        return Err("Impossible de remplacer volt.exe.".into());
    }
    let mut c = Command::new(&exe);
    c.arg("--after-update");
    if !open_ui {
        c.arg("--background");
    }
    c.spawn().map_err(|_| "Impossible de relancer Volt.".to_string())?;
    Ok(l.version)
}
