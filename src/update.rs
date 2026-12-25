//! Mise à jour automatique depuis les « Releases » GitHub du dépôt public.
//! Utilise curl.exe, fourni avec Windows 10 et 11 : aucune dépendance en plus.
use crate::Locked;
use std::path::PathBuf;
use std::process::Command;
use std::sync::Mutex;

pub const REPO: &str = "XebecheWasHere/volt";

#[derive(Clone)]
pub struct Latest {
    pub version: String,
    pub url: String,
    /// Empreinte SHA-256 du .exe, donnée par GitHub (champ « digest » de la release), en hexadécimal.
    pub sha256: Option<String>,
}

static LATEST: Mutex<Option<Latest>> = Mutex::new(None);

pub fn current() -> &'static str {
    env!("CARGO_PKG_VERSION")
}

fn parse(v: &str) -> Vec<u64> {
    v.trim_start_matches('v').split('.').map(|x| x.parse().unwrap_or(0)).collect()
}

/// Adresse attendue du .exe d'une release : rien d'autre n'est téléchargé.
fn release_url_ok(url: &str) -> bool {
    url.strip_prefix(&format!("https://github.com/{REPO}/releases/download/"))
        .is_some_and(|rest| rest.ends_with("/volt.exe") && !rest.contains(".."))
}

/// curl.exe de Windows, en HTTPS seulement (redirections comprises).
fn curl() -> Command {
    let mut c = Command::new("curl.exe");
    c.args(["--proto", "=https", "--proto-redir", "=https"]);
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
    let Some(asset) = v["assets"].as_array().and_then(|a| a.iter().find(|x| x["name"] == "volt.exe")) else { return };
    if let Some(url) = asset["browser_download_url"].as_str().filter(|u| release_url_ok(u)) {
        let sha256 = asset["digest"].as_str().and_then(|d| d.strip_prefix("sha256:")).map(|h| h.to_lowercase());
        *LATEST.locked() =
            Some(Latest { version: tag.trim_start_matches('v').to_string(), url: url.to_string(), sha256 });
    }
}

/// La version disponible, si elle est plus récente que celle qui tourne.
pub fn available() -> Option<Latest> {
    LATEST.locked().clone().filter(|l| parse(&l.version) > parse(current()))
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

/// Après une mise à jour : Windows garde l'ancienne icône en mémoire tant que rien ne lui signale le
/// changement. Les raccourcis (menu Démarrer, barre des tâches) reçoivent une nouvelle date, car leur
/// contenu ne change pas d'une version à l'autre, puis Windows est prié de relire les icônes.
pub fn refresh_icons() {
    use windows::Win32::UI::Shell::{SHChangeNotify, SHCNE_ASSOCCHANGED, SHCNF_IDLIST};
    if let Ok(appdata) = std::env::var("APPDATA") {
        for lnk in [
            r"Microsoft\Windows\Start Menu\Programs\Volt.lnk",
            r"Microsoft\Internet Explorer\Quick Launch\User Pinned\TaskBar\Volt.lnk",
        ] {
            // Raccourci absent (supprimé par l'utilisateur) : l'ouverture échoue, rien n'est créé.
            if let Ok(f) = std::fs::File::options().write(true).open(std::path::Path::new(&appdata).join(lnk)) {
                let _ = f.set_modified(std::time::SystemTime::now());
            }
        }
    }
    unsafe { SHChangeNotify(SHCNE_ASSOCCHANGED, SHCNF_IDLIST, None, None) };
}

/// Télécharge la nouvelle version, remplace le .exe et lance la nouvelle version.
/// Le fichier n'est installé que si son empreinte SHA-256 est celle annoncée par GitHub.
/// L'appelant doit ensuite quitter : la nouvelle version attend que l'ancienne se ferme.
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
        return Err("Téléchargement impossible. Vérifie la connexion, puis réessaie.".into());
    }
    if !digest_ok(&bytes, l.sha256.as_deref()) {
        let _ = std::fs::remove_file(&new);
        return Err("Fichier refusé : il ne correspond pas à la version publiée. Réessaie plus tard.".into());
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

/// Empreinte SHA-256, calculée par Windows (bcrypt.dll) : aucune dépendance en plus.
fn sha256_hex(data: &[u8]) -> Option<String> {
    use windows::Win32::Security::Cryptography::{BCryptHash, BCRYPT_SHA256_ALG_HANDLE};
    let mut out = [0u8; 32];
    let st = unsafe { BCryptHash(BCRYPT_SHA256_ALG_HANDLE, None, data, &mut out) };
    st.is_ok().then(|| out.iter().map(|b| format!("{b:02x}")).collect())
}

/// Le fichier est accepté seulement si GitHub a donné une empreinte et qu'elle correspond.
fn digest_ok(data: &[u8], expected: Option<&str>) -> bool {
    match (expected, sha256_hex(data)) {
        (Some(e), Some(got)) => e.eq_ignore_ascii_case(&got),
        _ => false,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn comparaison_des_versions() {
        assert!(parse("v0.10.0") > parse("0.9.1"));
        assert!(parse("0.9.1") > parse("0.9.0"));
        assert_eq!(parse("v1.2.3"), vec![1, 2, 3]);
    }

    #[test]
    fn adresse_de_telechargement() {
        assert!(release_url_ok("https://github.com/XebecheWasHere/volt/releases/download/v1.0.0/volt.exe"));
        assert!(!release_url_ok("http://github.com/XebecheWasHere/volt/releases/download/v1.0.0/volt.exe"));
        assert!(!release_url_ok("https://github.com/autre/volt/releases/download/v1.0.0/volt.exe"));
        assert!(!release_url_ok("https://github.com/XebecheWasHere/volt/releases/download/v1/../../x/volt.exe"));
        assert!(!release_url_ok("https://exemple.com/volt.exe"));
    }

    // bcrypt.dll n'existe que sous Windows : ce test tourne dans la compilation GitHub.
    #[cfg(windows)]
    #[test]
    fn empreinte_verifiee() {
        let abc = "ba7816bf8f01cfea414140de5dae2223b00361a396177a9cb410ff61f20015ad";
        assert_eq!(sha256_hex(b"abc").as_deref(), Some(abc));
        assert!(digest_ok(b"abc", Some(abc)));
        assert!(digest_ok(b"abc", Some(&abc.to_uppercase())));
        assert!(!digest_ok(b"abd", Some(abc))); // fichier modifié
        assert!(!digest_ok(b"abc", None)); // pas d'empreinte publiée : refusé
    }
}
