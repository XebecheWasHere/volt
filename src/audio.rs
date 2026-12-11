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

fn process_name(pid: u32) -> Option<String> {
    let full = process_path(pid)?;
    let exe = full.rsplit('\\').next().unwrap_or(&full).to_lowercase();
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
        ss.first()?.1.GetMasterVolume().ok()
    }
}

pub fn set_volume(t: &Track, all: &[Track], v: f32) -> Option<f32> {
    let v = v.clamp(0.0, 1.0);
    unsafe {
        if t.master {
            master().ok()?.SetMasterVolumeLevelScalar(v, std::ptr::null()).ok()?;
            return Some(v);
        }
        let ss = sessions_for(t, all);
        if ss.is_empty() {
            return None;
        }
        for (_, s) in &ss {
            let _ = s.SetMasterVolume(v, std::ptr::null());
        }
        Some(v)
    }
}

pub fn change_volume(t: &Track, all: &[Track], delta: f32) -> Option<f32> {
    let cur = get_volume(t, all)?;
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
