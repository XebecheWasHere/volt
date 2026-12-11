//! Lancement de Volt avec Windows, par la clé « Run » du registre de l'utilisateur.
use windows::core::{w, PCWSTR};
use windows::Win32::System::Registry::{
    RegDeleteKeyValueW, RegGetValueW, RegSetKeyValueW, HKEY_CURRENT_USER, REG_SZ, RRF_RT_REG_SZ,
};

const RUN: PCWSTR = w!("Software\\Microsoft\\Windows\\CurrentVersion\\Run");

/// Ancien raccourci du dossier Démarrage, créé par install.ps1 avant la 0.4.0.
fn old_shortcut() -> Option<std::path::PathBuf> {
    let appdata = std::env::var("APPDATA").ok()?;
    Some(std::path::Path::new(&appdata).join(r"Microsoft\Windows\Start Menu\Programs\Startup\Volt.lnk"))
}

pub fn enabled() -> bool {
    unsafe { RegGetValueW(HKEY_CURRENT_USER, RUN, w!("Volt"), RRF_RT_REG_SZ, None, None, None).is_ok() }
}

pub fn set(on: bool) {
    if let Some(p) = old_shortcut() {
        let _ = std::fs::remove_file(p);
    }
    unsafe {
        if on {
            let Ok(exe) = std::env::current_exe() else { return };
            let cmd = format!("\"{}\" --background", exe.display());
            let data: Vec<u16> = cmd.encode_utf16().chain(std::iter::once(0)).collect();
            let _ = RegSetKeyValueW(
                HKEY_CURRENT_USER,
                RUN,
                w!("Volt"),
                REG_SZ.0,
                Some(data.as_ptr() as *const std::ffi::c_void),
                (data.len() * 2) as u32,
            );
        } else {
            let _ = RegDeleteKeyValueW(HKEY_CURRENT_USER, RUN, w!("Volt"));
        }
    }
}

/// Passe de l'ancien raccourci du dossier Démarrage à la clé du registre.
pub fn migrate() {
    if old_shortcut().is_some_and(|p| p.exists()) {
        set(true);
    }
}
