//! Volumes (général et par application) et sorties audio, via les API Windows.
use crate::config::Track;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Mutex;
use windows::core::{Interface, Result, GUID, HRESULT, PCWSTR};
use windows::Win32::Devices::FunctionDiscovery::PKEY_Device_FriendlyName;
use windows::Win32::Foundation::{CloseHandle, BOOL};
use windows::Win32::Media::Audio::Endpoints::IAudioEndpointVolume;
use windows::Win32::Media::Audio::{
    eConsole, eRender, IAudioSessionControl2, IAudioSessionManager2, IMMDeviceEnumerator,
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
            if VerQueryValueW(buf.as_ptr() as *const c_void, PCWSTR(key.as_ptr()), &mut p, &mut len).as_bool() && len > 1 {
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
    if let Some(n) = PIDS.lock().unwrap().get(&pid) {
        return Some(n.clone());
    }
    let full = process_path(pid)?;
    let exe = full.rsplit('\\').next().unwrap_or(&full).to_lowercase();
    {
        let mut pids = PIDS.lock().unwrap();
        if pids.len() > 512 {
            pids.clear();
        }
        pids.insert(pid, exe.clone());
    }
    PATHS.lock().unwrap().insert(exe.clone(), full.clone());
    let known = NAMES.lock().unwrap().contains_key(&exe);
    if !known {
        // Retenu même vide, pour ne pas relire le fichier à chaque fois.
        let d = describe(&full).unwrap_or_default();
        NAMES.lock().unwrap().insert(exe.clone(), d);
    }
    Some(exe)
}

/// Noms affichés connus (applis vues depuis le lancement de Volt).
pub fn known_names() -> BTreeMap<String, String> {
    NAMES.lock().unwrap().iter().filter(|(_, v)| !v.is_empty()).map(|(k, v)| (k.clone(), v.clone())).collect()
}

/// Toutes les sessions audio en cours : (nom de l'exe, contrôle de volume).
fn sessions() -> Vec<(String, ISimpleAudioVolume)> {
    let mut out = Vec::new();
    let r: Result<()> = (|| unsafe {
        let dev = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let mgr = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?;
        let list = mgr.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let ctl = match list.GetSession(i) {
                Ok(c) => c,
                Err(_) => continue,
            };
            let ctl2: IAudioSessionControl2 = match ctl.cast() {
                Ok(c) => c,
                Err(_) => continue,
            };
            let pid = ctl2.GetProcessId().unwrap_or(0);
            if let (Some(name), Ok(vol)) = (process_name(pid), ctl.cast::<ISimpleAudioVolume>()) {
                out.push((name, vol));
            }
        }
        Ok(())
    })();
    let _ = r;
    out
}

pub fn running_apps() -> Vec<String> {
    sessions().into_iter().map(|(n, _)| n).collect::<BTreeSet<_>>().into_iter().collect()
}

fn claimed(tracks: &[Track]) -> BTreeSet<String> {
    tracks.iter().flat_map(|t| t.apps.iter().map(|a| a.to_lowercase())).collect()
}

fn sessions_for(t: &Track, all: &[Track]) -> Vec<(String, ISimpleAudioVolume)> {
    let ss = sessions();
    if t.others {
        let c = claimed(all);
        ss.into_iter().filter(|(n, _)| !c.contains(n)).collect()
    } else {
        let names: BTreeSet<String> = t.apps.iter().map(|a| a.to_lowercase()).collect();
        ss.into_iter().filter(|(n, _)| names.contains(n)).collect()
    }
}

pub fn apps_in_others(t: &Track, all: &[Track]) -> Vec<String> {
    sessions_for(t, all).into_iter().map(|(n, _)| n).collect::<BTreeSet<_>>().into_iter().collect()
}

pub fn get_volume(t: &Track, all: &[Track]) -> Option<f32> {
    unsafe {
        if t.master {
            return master().ok()?.GetMasterVolumeLevelScalar().ok();
        }
        let ss = sessions_for(t, all);
        // Aucune appli de la piste ne joue : on affiche le volume mémorisé.
        match ss.first() {
            Some((_, s)) => s.GetMasterVolume().ok(),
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
        for (_, s) in &sessions_for(t, all) {
            let _ = s.SetMasterVolume(v, std::ptr::null());
        }
        Some(v)
    }
}

/// Donne le volume de la piste aux applis qui viennent d'apparaître dans `seen` (pas aux autres :
/// si tu règles une appli à part dans le mélangeur de Windows, Volt ne revient pas dessus).
pub fn sync_new(t: &Track, all: &[Track], v: f32, seen: &mut BTreeSet<String>) {
    let ss = sessions_for(t, all);
    let now: BTreeSet<String> = ss.iter().map(|(n, _)| n.clone()).collect();
    for (n, s) in &ss {
        if !seen.contains(n) {
            unsafe {
                let _ = s.SetMasterVolume(v.clamp(0.0, 1.0), std::ptr::null());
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
        for (_, s) in sessions_for(t, all) {
            let _ = s.SetMute(BOOL::from(m), std::ptr::null());
        }
    }
}

/// Niveau sonore instantané (crête, 0 à 1) de chaque appli qui a une session audio.
pub fn levels() -> BTreeMap<String, f32> {
    use windows::Win32::Media::Audio::Endpoints::IAudioMeterInformation;
    let mut out: BTreeMap<String, f32> = BTreeMap::new();
    let r: Result<()> = (|| unsafe {
        let dev = enumerator()?.GetDefaultAudioEndpoint(eRender, eConsole)?;
        let mgr = dev.Activate::<IAudioSessionManager2>(CLSCTX_ALL, None)?;
        let list = mgr.GetSessionEnumerator()?;
        for i in 0..list.GetCount()? {
            let Ok(ctl) = list.GetSession(i) else { continue };
            let Ok(c2) = ctl.cast::<IAudioSessionControl2>() else { continue };
            let Some(name) = process_name(c2.GetProcessId().unwrap_or(0)) else { continue };
            let Ok(m) = ctl.cast::<IAudioMeterInformation>() else { continue };
            let p = m.GetPeakValue().unwrap_or(0.0);
            let e = out.entry(name).or_insert(0.0);
            if p > *e {
                *e = p;
            }
        }
        Ok(())
    })();
    let _ = r;
    out
}

pub fn known_path(exe: &str) -> bool {
    PATHS.lock().unwrap().contains_key(exe)
}

/// Couleur dominante de l'icône d'une appli déjà vue, en #rrggbb.
pub fn icon_color(exe: &str) -> Option<String> {
    let path = PATHS.lock().unwrap().get(exe).cloned()?;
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
        let mut bmi = BITMAPINFO::default();
        bmi.bmiHeader = BITMAPINFOHEADER {
            biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
            biWidth: w,
            biHeight: -h,
            biPlanes: 1,
            biBitCount: 32,
            biCompression: BI_RGB.0,
            ..Default::default()
        };
        let mut px = vec![0u8; (w * h * 4) as usize];
        let hdc = GetDC(None);
        let lines = GetDIBits(hdc, ii.hbmColor, 0, h as u32, Some(px.as_mut_ptr() as *mut c_void), &mut bmi, DIB_RGB_COLORS);
        ReleaseDC(None, hdc);
        let _ = DeleteObject(ii.hbmColor);
        let _ = DeleteObject(ii.hbmMask);
        if lines == 0 {
            return None;
        }
        // Teinte la plus présente parmi les pixels opaques et colorés.
        let mut buckets = [(0f64, 0f64, 0f64, 0f64); 12];
        for c in px.chunks_exact(4) {
            let (b, g, r, a) = (c[0] as f64, c[1] as f64, c[2] as f64, c[3]);
            if a < 200 {
                continue;
            }
            let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
            if mx < 50.0 || (mx - mn) / mx < 0.3 {
                continue;
            }
            let d = mx - mn;
            let hue = if mx == r { ((g - b) / d).rem_euclid(6.0) } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 };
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
        "applicationframehost.exe", "textinputhost.exe", "shellexperiencehost.exe", "searchhost.exe",
        "startmenuexperiencehost.exe", "systemsettings.exe", "volt.exe",
    ];
    let names: BTreeSet<String> = pids.into_iter().filter_map(process_name).filter(|n| !SKIP.contains(&n.as_str())).collect();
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
