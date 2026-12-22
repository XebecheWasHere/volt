//! Volumes (général et par application) et sorties audio, via les API Windows.
use crate::config::Track;
use crate::Locked;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use windows::core::{Interface, Result, GUID, HRESULT, HSTRING, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, BOOL};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioSessionControl, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
    ISimpleAudioVolume, MMDeviceEnumerator, DEVICE_STATE_ACTIVE,
};
use windows::Win32::System::Com::{CoCreateInstance, CoTaskMemFree, CLSCTX_ALL, STGM_READ};
use windows::Win32::System::Threading::{
    OpenProcess, QueryFullProcessImageNameW, PROCESS_NAME_WIN32, PROCESS_QUERY_LIMITED_INFORMATION,
};

fn enumerator() -> Result<IMMDeviceEnumerator> {
    unsafe { CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL) }
}

fn master() -> Result<IAudioEndpointVolume> {
    unsafe {
        let dev = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        dev.Activate::<IAudioEndpointVolume>(CLSCTX_ALL, None)
    }
}

fn process_path(pid: u32) -> Option<String> {
    if pid == 0 {
        return None;
    }
    unsafe {
        let h = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, BOOL::from(false), pid).ok()?;
        let mut buf = [0u16; 1024];
        let mut len = buf.len() as u32;
        let r = QueryFullProcessImageNameW(h, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut len);
        let _ = CloseHandle(h);
        r.ok()?;
        Some(String::from_utf16_lossy(&buf[..len as usize]))
    }
}

/// Noms affichés déjà trouvés : nom de l'exe -> description du fichier.
static NAMES: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());

/// Lit la « Description du fichier » d'un .exe (ex. chrome.exe -> Google Chrome).
fn describe(path: &str) -> Option<String> {
    use std::ffi::c_void;
    use windows::Win32::Storage::FileSystem::{GetFileVersionInfoSizeW, GetFileVersionInfoW, VerQueryValueW};
    let wide = |s: &str| s.encode_utf16().chain(std::iter::once(0)).collect::<Vec<u16>>();
    let wp = wide(path);
    unsafe {
        let size = GetFileVersionInfoSizeW(PCWSTR(wp.as_ptr()), None);
        if size == 0 {
            return None;
        }
        let mut buf = vec![0u8; size as usize];
        GetFileVersionInfoW(PCWSTR(wp.as_ptr()), 0, size, buf.as_mut_ptr() as *mut c_void).ok()?;
        let mut p: *mut c_void = std::ptr::null_mut();
        let mut len = 0u32;
        let mut langs: Vec<String> = Vec::new();
        let tr = wide("\\VarFileInfo\\Translation");
        if VerQueryValueW(buf.as_ptr() as *const c_void, PCWSTR(tr.as_ptr()), &mut p, &mut len).as_bool() && len >= 4 {
            let n = len as usize / 4;
            let s = std::slice::from_raw_parts(p as *const u16, n * 2);
            for i in 0..n {
                langs.push(format!("{:04x}{:04x}", s[i * 2], s[i * 2 + 1]));
            }
        }
        langs.extend(["040904b0", "040c04b0", "040904e4"].map(String::from));
        for l in langs {
            let key = wide(&format!("\\StringFileInfo\\{l}\\FileDescription"));
            if VerQueryValueW(buf.as_ptr() as *const c_void, PCWSTR(key.as_ptr()), &mut p, &mut len).as_bool()
                && len > 1
            {
                let s = std::slice::from_raw_parts(p as *const u16, len as usize);
                let t = String::from_utf16_lossy(s).trim_end_matches('\0').trim().to_string();
                if !t.is_empty() && t.chars().count() <= 48 {
                    return Some(t);
                }
            }
        }
    }
    None
}

/// Chemin complet de chaque appli vue (nom de l'exe -> chemin), pour lire son icône.
static PATHS: Mutex<BTreeMap<String, String>> = Mutex::new(BTreeMap::new());
/// Cache pid -> nom de l'exe (les niveaux sont lus plusieurs fois par seconde).
static PIDS: Mutex<BTreeMap<u32, String>> = Mutex::new(BTreeMap::new());

fn process_name(pid: u32) -> Option<String> {
    if let Some(n) = PIDS.locked().get(&pid) {
        return Some(n.clone());
    }
    let full = process_path(pid)?;
    let exe = full.rsplit('\\').next().unwrap_or(&full).to_lowercase();
    {
        let mut pids = PIDS.locked();
        if pids.len() > 512 {
            pids.clear();
        }
        pids.insert(pid, exe.clone());
    }
    PATHS.locked().insert(exe.clone(), full.clone());
    let known = NAMES.locked().contains_key(&exe);
    if !known {
        // Retenu même vide, pour ne pas relire le fichier à chaque fois.
        let d = describe(&full).unwrap_or_default();
        NAMES.locked().insert(exe.clone(), d);
    }
    Some(exe)
}

/// Noms affichés connus (applis vues depuis le lancement de Volt).
pub fn known_names() -> BTreeMap<String, String> {
    NAMES.locked().iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Une appli qui joue (ou peut jouer) du son sur une des sorties.
#[derive(Clone)]
struct Sess {
    name: String,
    pid: u32,
    vol: ISimpleAudioVolume,
}

/// Passe sur les sessions audio de TOUTES les sorties actives (pas seulement celle par défaut :
/// une piste peut avoir sa propre sortie). Donne le n° de processus et la session.
fn each_session(mut f: impl FnMut(u32, &IAudioSessionControl)) {
    let r: Result<()> = (|| unsafe {
        let coll = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for d in 0..coll.GetCount()? {
            let Ok(dev) = coll.Item(d) else { continue };
            let Ok(mgr) = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None) else { continue };
            let Ok(list) = mgr.GetSessionEnumerator() else { continue };
            for i in 0..list.GetCount().unwrap_or(0) {
                let Ok(ctl) = list.GetSession(i) else { continue };
                let Ok(c2) = ctl.cast::<IAudioSessionControl2>() else { continue };
                f(c2.GetProcessId().unwrap_or(0), &ctl);
            }
        }
        Ok(())
    })();
    let _ = r;
}

/// Les sessions, relues au plus une fois toutes les 300 ms par fil : un rafraîchissement de la
/// fenêtre (volumes, « Autres », applis qui jouent, couleurs) ne parcourt les sorties qu'une fois.
/// Gardé par fil car les objets COM ne passent pas d'un fil à l'autre.
fn sessions() -> Vec<Sess> {
    use std::cell::RefCell;
    use std::time::{Duration, Instant};
    thread_local! {
        static CACHE: RefCell<Option<(Instant, Vec<Sess>)>> = const { RefCell::new(None) };
    }
    CACHE.with(|c| {
        if let Some((t, ss)) = &*c.borrow() {
            if t.elapsed() < Duration::from_millis(300) {
                return ss.clone();
            }
        }
        let ss = read_sessions();
        *c.borrow_mut() = Some((Instant::now(), ss.clone()));
        ss
    })
}

fn read_sessions() -> Vec<Sess> {
    let mut out = Vec::new();
    each_session(|pid, ctl| {
        if let (Some(name), Ok(vol)) = (process_name(pid), ctl.cast::<ISimpleAudioVolume>()) {
            out.push(Sess { name, pid, vol });
        }
    });
    out
}

fn names(ss: &[Sess]) -> Vec<String> {
    ss.iter().map(|s| s.name.clone()).collect::<BTreeSet<_>>().into_iter().collect()
}

pub fn running_apps() -> Vec<String> {
    names(&sessions())
}

fn claimed(tracks: &[Track]) -> BTreeSet<String> {
    tracks.iter().flat_map(|t| t.apps.iter().map(|a| a.to_lowercase())).collect()
}

/// L'appli `exe` fait-elle partie de la piste `t` ? (« Autres » = tout ce qu'aucune piste ne réclame.)
fn in_track(t: &Track, all: &[Track], exe: &str) -> bool {
    if t.master {
        false
    } else if t.others {
        !claimed(all).contains(exe)
    } else {
        t.apps.iter().any(|a| a.to_lowercase() == exe)
    }
}

fn sessions_for(t: &Track, all: &[Track]) -> Vec<Sess> {
    sessions().into_iter().filter(|s| in_track(t, all, &s.name)).collect()
}

pub fn apps_in_others(t: &Track, all: &[Track]) -> Vec<String> {
    names(&sessions_for(t, all))
}

pub fn get_volume(t: &Track, all: &[Track]) -> Option<f32> {
    unsafe {
        if t.master {
            return master().ok()?.GetMasterVolumeLevelScalar().ok();
        }
        let ss = sessions_for(t, all);
        // Aucune appli de la piste ne joue : on affiche le volume mémorisé.
        match ss.first() {
            Some(s) => s.vol.GetMasterVolume().ok(),
            None => t.volume,
        }
    }
}

pub fn set_volume(t: &Track, all: &[Track], v: f32) -> Option<f32> {
    let v = v.clamp(0.0, 1.0);
    unsafe {
        if t.master {
            master().ok()?.SetMasterVolumeLevelScalar(v, std::ptr::null()).ok()?;
            return Some(v);
        }
        // Même sans appli ouverte, le volume est retenu (main.rs le mémorise) pour plus tard.
        for s in &sessions_for(t, all) {
            let _ = s.vol.SetMasterVolume(v, std::ptr::null());
        }
        Some(v)
    }
}

/// Donne le volume de la piste aux applis qui viennent d'apparaître dans `seen` (pas aux autres :
/// si tu règles une appli à part dans le mélangeur de Windows, Volt ne revient pas dessus).
pub fn sync_new(t: &Track, all: &[Track], v: f32, seen: &mut BTreeSet<String>) {
    let ss = sessions_for(t, all);
    let now: BTreeSet<String> = ss.iter().map(|s| s.name.clone()).collect();
    for s in &ss {
        if !seen.contains(&s.name) {
            unsafe {
                let _ = s.vol.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null());
            }
        }
    }
    // Une appli fermée puis rouverte reprendra le volume de la piste.
    *seen = now;
}

/// Coupe ou remet le son d'une piste.
pub fn set_mute(t: &Track, all: &[Track], m: bool) {
    unsafe {
        if t.master {
            if let Ok(ep) = master() {
                let _ = ep.SetMute(BOOL::from(m), std::ptr::null());
            }
            return;
        }
        for s in sessions_for(t, all) {
            let _ = s.vol.SetMute(BOOL::from(m), std::ptr::null());
        }
    }
}

/// Niveau sonore instantané (crête, 0 à 1) de chaque appli qui a une session audio.
pub fn levels() -> BTreeMap<String, f32> {
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    let mut out: BTreeMap<String, f32> = BTreeMap::new();
    each_session(|pid, ctl| unsafe {
        let Some(name) = process_name(pid) else { return };
        let Ok(m) = ctl.cast::<IAudioMeterInformation>() else { return };
        let p = m.GetPeakValue().unwrap_or(0.0);
        let e = out.entry(name).or_insert(0.0);
        if p > *e {
            *e = p;
        }
    });
    out
}

pub fn known_path(exe: &str) -> bool {
    PATHS.locked().contains_key(exe)
}

/// Couleur dominante de l'icône d'une appli déjà vue, en #rrggbb.
pub fn icon_color(exe: &str) -> Option<String> {
    let path = PATHS.locked().get(exe).cloned()?;
    dominant_color(&path)
}

fn dominant_color(path: &str) -> Option<String> {
    use std::ffi::c_void;
    use windows::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO, BITMAPINFOHEADER, BI_RGB,
        DIB_RGB_COLORS,
    };
    use windows::Win32::UI::Shell::ExtractIconExW;
    use windows::Win32::UI::WindowsAndMessaging::{DestroyIcon, GetIconInfo, HICON, ICONINFO};
    let wp: Vec<u16> = path.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let mut large = HICON::default();
        if ExtractIconExW(PCWSTR(wp.as_ptr()), 0, Some(&mut large), None, 1) == 0 || large.is_invalid() {
            return None;
        }
        let mut ii = ICONINFO::default();
        let got = GetIconInfo(large, &mut ii).is_ok();
        let _ = DestroyIcon(large);
        if !got {
            return None;
        }
        let mut bm = BITMAP::default();
        GetObjectW(ii.hbmColor, std::mem::size_of::<BITMAP>() as i32, Some(&mut bm as *mut _ as *mut c_void));
        let (w, h) = (bm.bmWidth.max(1), bm.bmHeight.max(1));
        let mut bmi = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: w,
                biHeight: -h,
                biPlanes: 1,
                biBitCount: 32,
                biCompression: BI_RGB.0,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let hdc = GetDC(None);
        let lines =
            GetDIBits(hdc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bmi, DIB_RGB_COLORS);
        ReleaseDC(None, hdc);
        let _ = DeleteObject(ii.hbmColor);
        let _ = DeleteObject(ii.hbmMask);
        if lines == 0 {
            return None;
        }
        // Teinte la plus présente parmi les pixels opaques et colorés.
        let mut buckets = [(0f64, 0f64, 0f64, 0f64); 12];
        for c in px.as_chunks::<4>().0 {
            let (b, g, r, a) = (c[0] as f64, c[1] as f64, c[2] as f64, c[3]);
            if a < 200 {
                continue;
            }
            let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
            if mx < 50.0 || (mx - mn) / mx < 0.3 {
                continue;
            }
            let d = mx - mn;
            let hue = if mx == r {
                ((g - b) / d).rem_euclid(6.0)
            } else if mx == g {
                (b - r) / d + 2.0
            } else {
                (r - g) / d + 4.0
            };
            let k = ((hue / 6.0) * 12.0) as usize % 12;
            let wgt = d / 255.0;
            buckets[k].0 += r * wgt;
            buckets[k].1 += g * wgt;
            buckets[k].2 += b * wgt;
            buckets[k].3 += wgt;
        }
        let best = buckets.iter().max_by(|x, y| x.3.total_cmp(&y.3))?;
        if best.3 < 3.0 {
            return None;
        }
        let (mut r, mut g, mut b) = (best.0 / best.3, best.1 / best.3, best.2 / best.3);
        // Assez foncée pour qu'une lettre blanche reste lisible.
        let luma = (0.299 * r + 0.587 * g + 0.114 * b) / 255.0;
        if luma > 0.62 {
            let f = 0.62 / luma;
            r *= f;
            g *= f;
            b *= f;
        }
        Some(format!("#{:02x}{:02x}{:02x}", r as u8, g as u8, b as u8))
    }
}

pub fn change_volume(t: &Track, all: &[Track], delta: f32) -> Option<f32> {
    let cur = get_volume(t, all).unwrap_or(1.0);
    set_volume(t, all, cur + delta)
}

/// Applis qui ont une fenêtre ouverte (même sans son), pour les proposer dans les pistes.
pub fn open_apps() -> Vec<String> {
    use windows::Win32::Foundation::{HWND, LPARAM};
    use windows::Win32::UI::WindowsAndMessaging::{
        EnumWindows, GetWindow, GetWindowTextLengthW, GetWindowThreadProcessId, IsWindowVisible, GW_OWNER,
    };
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        let pids = &mut *(l.0 as *mut Vec<u32>);
        let top = GetWindow(h, GW_OWNER).map(|o| o.0.is_null()).unwrap_or(true);
        if IsWindowVisible(h).as_bool() && GetWindowTextLengthW(h) > 0 && top {
            let mut pid = 0u32;
            GetWindowThreadProcessId(h, Some(&mut pid));
            pids.push(pid);
        }
        BOOL(1)
    }
    let mut pids: Vec<u32> = Vec::new();
    unsafe {
        let _ = EnumWindows(Some(cb), LPARAM(&mut pids as *mut Vec<u32> as isize));
    }
    const SKIP: [&str; 7] = [
        "applicationframehost.exe",
        "textinputhost.exe",
        "shellexperiencehost.exe",
        "searchhost.exe",
        "startmenuexperiencehost.exe",
        "systemsettings.exe",
        "volt.exe",
    ];
    let names: BTreeSet<String> =
        pids.into_iter().filter_map(process_name).filter(|n| !SKIP.contains(&n.as_str())).collect();
    names.into_iter().collect()
}

// ---------- Sorties ----------
pub struct Device {
    pub id: String,
    pub name: String,
}

pub fn list_outputs() -> Vec<Device> {
    let mut out = Vec::new();
    let r: Result<()> = (|| unsafe {
        let coll = enumerator()?.EnumAudioEndpoints(eRender, DEVICE_STATE_ACTIVE)?;
        for i in 0..coll.GetCount()? {
            let dev = coll.Item(i)?;
            let pid = dev.GetId()?;
            let id = pid.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pid.0 as *const _));
            let name = dev
                .OpenPropertyStore(STGM_READ)
                .and_then(|st| st.GetValue(&PKEY_Device_FriendlyName))
                .map(|v| v.to_string())
                .unwrap_or_else(|_| id.clone());
            out.push(Device { id, name });
        }
        Ok(())
    })();
    let _ = r;
    out
}

pub fn default_output_id() -> String {
    (|| -> Result<String> {
        unsafe {
            let dev = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
            let pid = dev.GetId()?;
            let id = pid.to_string().unwrap_or_default();
            CoTaskMemFree(Some(pid.0 as *const _));
            Ok(id)
        }
    })()
    .unwrap_or_default()
}

// Interface non documentée de Windows qui permet de changer la sortie par défaut.
#[windows_core::interface("F8679F50-850A-41CF-9C72-430F290290C8")]
unsafe trait IPolicyConfig: windows_core::IUnknown {
    fn GetMixFormat(&self) -> HRESULT;
    fn GetDeviceFormat(&self) -> HRESULT;
    fn ResetDeviceFormat(&self) -> HRESULT;
    fn SetDeviceFormat(&self) -> HRESULT;
    fn GetProcessingPeriod(&self) -> HRESULT;
    fn SetProcessingPeriod(&self) -> HRESULT;
    fn GetShareMode(&self) -> HRESULT;
    fn SetShareMode(&self) -> HRESULT;
    fn GetPropertyValue(&self) -> HRESULT;
    fn SetPropertyValue(&self) -> HRESULT;
    fn SetDefaultEndpoint(&self, id: PCWSTR, role: u32) -> HRESULT;
    fn SetEndpointVisibility(&self, id: PCWSTR, visible: i32) -> HRESULT;
}

const CLSID_POLICY_CONFIG: GUID = GUID::from_u128(0x870AF99C_171D_4F9E_AF0D_E63DF40C2BC9);

pub fn set_default_output(id: &str) -> Result<()> {
    let wide: Vec<u16> = id.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        let pc: IPolicyConfig = CoCreateInstance(&CLSID_POLICY_CONFIG, None, CLSCTX_ALL)?;
        for role in 0..3u32 {
            // console, multimédia, communications
            pc.SetDefaultEndpoint(PCWSTR(wide.as_ptr()), role).ok()?;
        }
    }
    Ok(())
}

// ---------- Sortie par piste ----------
// Windows sait envoyer chaque appli sur une sortie différente (Paramètres > Son > Mélangeur de
// volume). Volt utilise la même fonction, non documentée : la fabrique « AudioPolicyConfig ».
// Son identifiant a changé avec Windows 10 21H2 / Windows 11 ; les deux sont essayés.
#[windows_core::interface("ab3d4648-e242-459f-b02f-541c70306324")]
unsafe trait IAudioPolicyConfigRecent: windows_core::IUnknown {}
#[windows_core::interface("2a59116d-6c4f-45e0-a74f-707e3fef9258")]
unsafe trait IAudioPolicyConfigAncien: windows_core::IUnknown {}

/// Place de SetPersistedDefaultAudioEndpoint dans la table de l'interface :
/// 6 fonctions de base (IInspectable) + 19 fonctions qui la précèdent.
const SET_PERSISTED_ENDPOINT: usize = 25;

/// Identifiant d'une sortie sous la forme attendue par cette fonction de Windows.
fn device_path(id: &str) -> String {
    format!(r"\\?\SWD#MMDEVAPI#{id}#{{e6327cad-dcec-4949-ae8a-991e976a79d2}}")
}

/// Envoie le son d'un processus sur une sortie (`None` : retour à la sortie par défaut de Windows).
fn route_pid(pid: u32, device: Option<&str>) -> Result<()> {
    use std::ffi::c_void;
    use windows::Win32::System::WinRT::RoGetActivationFactory;
    type SetFn = unsafe extern "system" fn(*mut c_void, u32, i32, i32, *mut c_void) -> HRESULT;
    unsafe {
        let class = HSTRING::from("Windows.Media.Internal.AudioPolicyConfig");
        // L'objet reste en vie tant que `recent` / `ancien` existent (jusqu'à la fin de la fonction).
        let recent = RoGetActivationFactory::<IAudioPolicyConfigRecent>(&class);
        let ancien;
        let raw: *mut c_void = match &recent {
            Ok(f) => f.as_raw(),
            Err(_) => {
                ancien = RoGetActivationFactory::<IAudioPolicyConfigAncien>(&class)?;
                ancien.as_raw()
            }
        };
        let table = *(raw as *const *const *const c_void);
        let set: SetFn = std::mem::transmute(*table.add(SET_PERSISTED_ENDPOINT));
        // Chaîne vide (pointeur nul) = revenir à la sortie par défaut.
        let hs = device.map(|id| HSTRING::from(device_path(id))).unwrap_or_default();
        let hs_raw: *mut c_void = std::mem::transmute_copy(&hs);
        let mut res = Ok(());
        for role in [0, 1] {
            // console, multimédia
            if let Err(e) = set(raw, pid, 0 /* sortie */, role, hs_raw).ok() {
                res = Err(e);
            }
        }
        res
    }
}

/// Ce que Volt a déjà demandé à Windows pour chaque processus (n° -> sortie, vide = par défaut).
static ROUTED: Mutex<BTreeMap<u32, String>> = Mutex::new(BTreeMap::new());

/// Sortie voulue pour une appli d'après les pistes : `None` si Volt ne doit pas y toucher.
fn wanted_output<'a>(tracks: &'a [Track], exe: &str) -> Option<&'a str> {
    tracks.iter().find(|t| in_track(t, tracks, exe)).and_then(|t| t.output.as_deref())
}

/// Met chaque appli qui joue du son sur la sortie de sa piste. Appelée toutes les 2 s et après un
/// changement de réglage ; ne redemande rien à Windows pour un processus déjà placé.
pub fn apply_outputs(tracks: &[Track]) {
    if tracks.iter().all(|t| t.output.is_none()) {
        return;
    }
    let ss = sessions();
    let mut routed = ROUTED.locked();
    // Oublie les processus fermés (leur numéro peut resservir).
    let alive: BTreeSet<u32> = ss.iter().map(|s| s.pid).collect();
    routed.retain(|pid, _| alive.contains(pid));
    for s in &ss {
        let Some(want) = wanted_output(tracks, &s.name) else { continue };
        if routed.get(&s.pid).map(String::as_str) == Some(want) {
            continue;
        }
        let _ = route_pid(s.pid, (!want.is_empty()).then_some(want));
        // Retenu même en cas d'échec : pas de nouvel essai toutes les 2 s sur un processus protégé.
        routed.insert(s.pid, want.to_string());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn track(id: &str, others: bool, apps: &[&str], output: Option<&str>) -> Track {
        Track {
            id: id.into(),
            name: id.into(),
            icon: String::new(),
            master: id == "master",
            others,
            apps: apps.iter().map(|s| s.to_string()).collect(),
            muted: false,
            volume: None,
            output: output.map(String::from),
        }
    }

    fn pistes() -> Vec<Track> {
        vec![
            track("master", false, &[], None),
            track("games", true, &[], Some("")),
            track("music", false, &["Spotify.exe"], Some("HP")),
            track("discord", false, &["discord.exe"], None),
        ]
    }

    #[test]
    fn appartenance_aux_pistes() {
        let t = pistes();
        assert!(in_track(&t[2], &t, "spotify.exe")); // la casse du réglage ne compte pas
        assert!(!in_track(&t[2], &t, "discord.exe"));
        assert!(in_track(&t[1], &t, "jeu.exe")); // « Autres » prend ce que personne ne réclame
        assert!(!in_track(&t[1], &t, "spotify.exe"));
        assert!(!in_track(&t[0], &t, "jeu.exe")); // la piste Général n'a pas d'applis
    }

    #[test]
    fn sortie_voulue() {
        let t = pistes();
        assert_eq!(wanted_output(&t, "spotify.exe"), Some("HP"));
        assert_eq!(wanted_output(&t, "jeu.exe"), Some("")); // suit la sortie de Windows
        assert_eq!(wanted_output(&t, "discord.exe"), None); // jamais réglée : Volt n'y touche pas
    }

    #[test]
    fn chemin_du_peripherique() {
        assert_eq!(
            device_path("{0.0.0.00000000}.{11111111-2222-3333-4444-555555555555}"),
            r"\\?\SWD#MMDEVAPI#{0.0.0.00000000}.{11111111-2222-3333-4444-555555555555}#{e6327cad-dcec-4949-ae8a-991e976a79d2}"
        );
    }
}
