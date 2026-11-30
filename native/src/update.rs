// Tray "Check for updates": ask GitHub for the latest release; if it's newer, swap this exe for it and restart.
// Windows lets a running exe be renamed (not deleted), so: running -> beebo.old.exe, download -> beebo.exe, relaunch.
use std::sync::atomic::{AtomicBool, AtomicU32, Ordering};
use windows::Win32::Foundation::*;
use windows::Win32::Networking::WinHttp::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

const REPO: &str = "FactorOfTheThird/beebo";
pub const VERSION: &str = env!("CARGO_PKG_VERSION");
pub static MAIN_THREAD: AtomicU32 = AtomicU32::new(0);
static BUSY: AtomicBool = AtomicBool::new(false);

struct Handle(*mut core::ffi::c_void);
impl Drop for Handle { fn drop(&mut self) { unsafe { let _ = WinHttpCloseHandle(self.0); } } }
fn handle(p: *mut core::ffi::c_void) -> std::result::Result<Handle, String> {
    if p.is_null() { Err(Error::from_thread().message()) } else { Ok(Handle(p)) }
}

// HTTPS GET, following redirects (release downloads bounce to GitHub's asset host). Only a 200 counts.
fn get(host: &str, path: &str) -> std::result::Result<Vec<u8>, String> {
    let e = |e: Error| e.message();
    unsafe {
        let s = handle(WinHttpOpen(w!("Beebo"), WINHTTP_ACCESS_TYPE_AUTOMATIC_PROXY, PCWSTR::null(), PCWSTR::null(), 0))?;
        let c = handle(WinHttpConnect(s.0, &HSTRING::from(host), INTERNET_DEFAULT_HTTPS_PORT, 0))?;
        let r = handle(WinHttpOpenRequest(c.0, w!("GET"), &HSTRING::from(path), PCWSTR::null(), PCWSTR::null(), std::ptr::null(), WINHTTP_FLAG_SECURE))?;
        WinHttpSendRequest(r.0, None, None, 0, 0, 0).map_err(e)?;
        WinHttpReceiveResponse(r.0, std::ptr::null_mut()).map_err(e)?;
        let (mut code, mut len) = (0u32, 4u32);
        WinHttpQueryHeaders(r.0, WINHTTP_QUERY_STATUS_CODE | WINHTTP_QUERY_FLAG_NUMBER, PCWSTR::null(), Some(&mut code as *mut u32 as _), &mut len, std::ptr::null_mut()).map_err(e)?;
        if code != 200 { return Err(format!("HTTP {code}")) }
        let (mut out, mut buf) = (vec![], vec![0u8; 1 << 16]);
        loop {
            let mut n = 0;
            WinHttpReadData(r.0, buf.as_mut_ptr() as _, buf.len() as u32, &mut n).map_err(e)?;
            if n == 0 { return Ok(out) }
            out.extend_from_slice(&buf[..n as usize]);
        }
    }
}

fn newer(latest: &str, current: &str) -> bool {
    let v = |s: &str| s.split('.').map(|x| x.parse::<u32>().unwrap_or(0)).collect::<Vec<_>>();
    v(latest) > v(current)
}

fn msg(text: &str, style: MESSAGEBOX_STYLE) -> MESSAGEBOX_RESULT {
    unsafe { MessageBoxW(None, &HSTRING::from(text), w!("Beebo"), style | MB_TOPMOST | MB_SETFOREGROUND) }
}

fn run() -> std::result::Result<(), String> {
    let json = match get("api.github.com", &format!("/repos/{REPO}/releases/latest")) {
        Err(e) if e == "HTTP 404" => String::new(), // no releases published yet
        r => String::from_utf8_lossy(&r?).into_owned(),
    };
    let caps = regex::Regex::new(r#""tag_name"\s*:\s*"(v?([^"]+))""#).unwrap().captures(&json);
    let (tag, latest) = caps.as_ref().map_or(("", VERSION), |c| (c.get(1).unwrap().as_str(), c.get(2).unwrap().as_str()));
    if !newer(latest, VERSION) {
        msg(&format!("Beebo v{VERSION} is up to date."), MB_ICONINFORMATION);
        return Ok(());
    }
    if msg(&format!("Beebo v{latest} is available (you have v{VERSION}).\n\nUpdate now?"), MB_YESNO | MB_ICONQUESTION) != IDYES { return Ok(()) }

    let exe = get("github.com", &format!("/{REPO}/releases/download/{tag}/beebo.exe"))?;
    if exe.len() < 100_000 || !exe.starts_with(b"MZ") { return Err("The download is broken.".into()) }
    let cur = std::env::current_exe().map_err(|e| e.to_string())?;
    let (new, old) = (cur.with_extension("new.exe"), cur.with_extension("old.exe"));
    std::fs::write(&new, &exe).map_err(|e| e.to_string())?;
    let _ = std::fs::remove_file(&old);
    std::fs::rename(&cur, &old).map_err(|e| e.to_string())?;
    if let Err(e) = std::fs::rename(&new, &cur) {
        let _ = std::fs::rename(&old, &cur);
        return Err(e.to_string());
    }
    std::process::Command::new(&cur).spawn().map_err(|e| e.to_string())?;
    unsafe { let _ = PostThreadMessageW(MAIN_THREAD.load(Ordering::Relaxed), WM_QUIT, WPARAM(0), LPARAM(0)); }
    Ok(())
}

pub fn check() {
    if BUSY.swap(true, Ordering::SeqCst) { return }
    std::thread::spawn(|| {
        if let Err(e) = run() { msg(&format!("Update failed.\n\n{e}"), MB_ICONWARNING); }
        BUSY.store(false, Ordering::SeqCst);
    });
}

// after an update the previous exe is left behind as beebo.old.exe; it's still exiting when we start, so retry a bit
pub fn cleanup() {
    std::thread::spawn(|| {
        let Ok(old) = std::env::current_exe().map(|p| p.with_extension("old.exe")) else { return };
        for _ in 0..20 {
            if !old.exists() || std::fs::remove_file(&old).is_ok() { return }
            std::thread::sleep(std::time::Duration::from_millis(500));
        }
    });
}

#[test]
fn versions() {
    assert!(newer("0.1.1", "0.1.0"));
    assert!(newer("0.10.0", "0.9.9"));
    assert!(newer("1.0", "0.9.9"));
    assert!(!newer("0.1.0", "0.1.0"));
    assert!(!newer("0.0.9", "0.1.0"));
}
