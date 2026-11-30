// What's happening on the PC: video / music playing, foreground window, fullscreen game. Rects are physical pixels.
use regex::Regex;
use std::sync::atomic::{AtomicU8, Ordering};
use windows::Media::Control::*;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Threading::*;
use windows::Win32::System::WinRT::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::BOOL;

#[derive(Clone, Default, PartialEq)]
pub struct Fg { pub x: i32, pub y: i32, pub w: i32, pub h: i32, pub max: bool, pub full: bool, pub app: String }

// process name without .exe, like .NET's ProcessName
pub fn app(h: HWND) -> String {
    let mut pid = 0;
    unsafe { GetWindowThreadProcessId(h, Some(&mut pid)) };
    let Ok(p) = (unsafe { OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, false, pid) }) else { return String::new() };
    let mut buf = [0u16; 512];
    let mut n = buf.len() as u32;
    let ok = unsafe { QueryFullProcessImageNameW(p, PROCESS_NAME_WIN32, windows::core::PWSTR(buf.as_mut_ptr()), &mut n) }.is_ok();
    unsafe { let _ = CloseHandle(p); }
    if !ok { return String::new() }
    let path = String::from_utf16_lossy(&buf[..n as usize]);
    let file = path.rsplit('\\').next().unwrap_or("");
    file.strip_suffix(".exe").or(file.strip_suffix(".EXE")).unwrap_or(file).to_string()
}

fn frame(h: HWND) -> Option<RECT> {
    let mut r = RECT::default();
    unsafe { DwmGetWindowAttribute(h, DWMWA_EXTENDED_FRAME_BOUNDS, &mut r as *mut _ as _, 16) }.ok()?;
    Some(r)
}

fn title(h: HWND) -> String {
    let mut b = [0u16; 512];
    let n = unsafe { GetWindowTextW(h, &mut b) };
    String::from_utf16_lossy(&b[..n.max(0) as usize])
}

// How much of the window showing `t` is actually visible (0..1): walk windows top-down in z-order,
// sample a 6x6 grid over the target and count points not covered by any window above it.
fn visible_fraction(t: &str) -> f64 {
    let mut wins: Vec<HWND> = vec![];
    unsafe extern "system" fn cb(h: HWND, l: LPARAM) -> BOOL {
        unsafe { (*(l.0 as *mut Vec<HWND>)).push(h) };
        TRUE
    }
    unsafe { let _ = EnumWindows(Some(cb), LPARAM(&mut wins as *mut _ as isize)); }
    let (sx, sy) = unsafe { (GetSystemMetrics(SM_XVIRTUALSCREEN), GetSystemMetrics(SM_YVIRTUALSCREEN)) };
    let (sw, sh) = unsafe { (GetSystemMetrics(SM_CXVIRTUALSCREEN), GetSystemMetrics(SM_CYVIRTUALSCREEN)) };
    let mut above: Vec<RECT> = vec![];
    let mut best: f64 = 0.0;
    for h in wins {
        unsafe {
            if !IsWindowVisible(h).as_bool() || IsIconic(h).as_bool() { continue }
            let mut cloaked = 0i32; // hidden UWP / other-desktop windows
            let _ = DwmGetWindowAttribute(h, DWMWA_CLOAKED, &mut cloaked as *mut _ as _, 4);
            if cloaked != 0 { continue }
            if GetWindowLongW(h, GWL_EXSTYLE) & 0x08000020 != 0 { continue } // click-through / no-activate overlays (incl. the bee)
        }
        let Some(r) = frame(h) else { continue };
        if r.right <= r.left || r.bottom <= r.top { continue }
        if title(h).contains(t) {
            let mut seen = 0;
            for i in 0..6 { for j in 0..6 {
                let x = r.left + (r.right - r.left) * (2 * i + 1) / 12;
                let y = r.top + (r.bottom - r.top) * (2 * j + 1) / 12;
                let covered = x < sx || y < sy || x >= sx + sw || y >= sy + sh
                    || above.iter().any(|o| x >= o.left && x < o.right && y >= o.top && y < o.bottom);
                if !covered { seen += 1 }
            }}
            best = best.max(seen as f64 / 36.0);
        }
        above.push(r);
    }
    best
}

// foreground window: visible frame rect, maximized, fullscreen, process name
pub fn fg() -> Option<Fg> {
    let h = unsafe { GetForegroundWindow() };
    if h.is_invalid() { return None }
    let mut cls = [0u16; 256];
    let n = unsafe { GetClassNameW(h, &mut cls) };
    let c = String::from_utf16_lossy(&cls[..n.max(0) as usize]);
    if c == "Progman" || c == "WorkerW" || c.starts_with("Shell_") || unsafe { IsIconic(h) }.as_bool() { return None }
    let r = frame(h)?;
    let mut mi = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
    unsafe { let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut mi); }
    let (m, w) = (mi.rcMonitor, mi.rcWork);
    // covers the whole monitor, taskbar included = game / borderless / F11 / fullscreen video.
    // auto-hide taskbar (work area == monitor): a maximized normal window covers it too, so it must also be
    // un-zoomed or captionless (browsers stay "zoomed" going fullscreen from maximized, but drop WS_CAPTION)
    let auto_hide = w == m;
    let max = unsafe { IsZoomed(h) }.as_bool();
    let caption = unsafe { GetWindowLongW(h, GWL_STYLE) } as u32 & 0x00C00000 == 0x00C00000;
    let full = r.left <= m.left && r.top <= m.top && r.right >= m.right && r.bottom >= m.bottom && !(auto_hide && max && caption);
    Some(Fg { x: r.left, y: r.top, w: r.right - r.left, h: r.bottom - r.top, max, full, app: app(h) })
}

pub fn is_game(f: &Fg) -> bool {
    use std::sync::OnceLock;
    static NOT_GAMES: OnceLock<Regex> = OnceLock::new();
    f.full && !NOT_GAMES.get_or_init(|| Regex::new("(?i)^(chrome|msedge|firefox|brave|opera|vivaldi|vlc|mpv|mpc-hc64|Discord|explorer|ApplicationFrameHost)$").unwrap()).is_match(&f.app)
}

// media state from the background thread: bit 0 = watching video, bit 1 = music
pub static MEDIA: AtomicU8 = AtomicU8::new(0);

// video playing in a window you can actually see = watching; anything else playing = music. Polls every 1.5 s.
pub fn spawn_media_thread() {
    std::thread::spawn(|| unsafe {
        let _ = RoInitialize(RO_INIT_MULTITHREADED);
        let re = |s: &str| Regex::new(s).unwrap();
        let music_apps = re("(?i)Spotify|Music|Deezer|Tidal|foobar|AIMP|MusicBee"); // media sessions that are never "video"
        let artist_re = re("(?i)( - Topic|VEVO|Records|Music)$");
        // ponytail: guesses music from YouTube-style titles/channels; add patterns here when a song gets missed
        let song_re = re(r"(?i)official (music |lyric |audio )?(video|audio|visualizer)|lyrics?\b|\baudio\b|\b(ft|feat)\.|remix|\bm/?v\b|sped up|slowed|nightcore|\bost\b|^[^|]+ [-–] [^|]+$");
        let mgr = GlobalSystemMediaTransportControlsSessionManager::RequestAsync().and_then(|op| op.join()).ok();
        loop {
            let (mut watch, mut music) = (false, false);
            for s in mgr.as_ref().and_then(|m| m.GetSessions().ok()).into_iter().flatten() {
                let playing = s.GetPlaybackInfo().and_then(|p| p.PlaybackStatus())
                    .is_ok_and(|st| st == GlobalSystemMediaTransportControlsSessionPlaybackStatus::Playing);
                if !playing { continue }
                let Ok(p) = s.TryGetMediaPropertiesAsync().and_then(|op| op.join()) else { continue };
                let t = p.Title().map(|x| x.to_string()).unwrap_or_default();
                let t = t.trim_end_matches(['.', '\u{2026}', ' ']);
                let album = p.AlbumTitle().map(|x| x.to_string()).unwrap_or_default();
                let artist = p.Artist().map(|x| x.to_string()).unwrap_or_default();
                let id = s.SourceAppUserModelId().map(|x| x.to_string()).unwrap_or_default();
                let song = !album.is_empty() || artist_re.is_match(&artist) || visible_fraction("YouTube Music") > 0.0 || song_re.is_match(t);
                if !music_apps.is_match(&id) && !t.is_empty() && !song && visible_fraction(t) >= 0.4 { // at least ~40% of its window on screen
                    watch = true; continue;
                }
                music = true;
            }
            MEDIA.store(watch as u8 | (music as u8) << 1, Ordering::Relaxed);
            std::thread::sleep(std::time::Duration::from_millis(1500));
        }
    });
}
