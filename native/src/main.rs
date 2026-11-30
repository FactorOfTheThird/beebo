// Beebo: a voxel bee that lives on your desktop. Native Windows: one transparent, click-through, always-on-top window.
#![windows_subsystem = "windows"]
mod art;
mod gfx;
mod senses;
mod update;
mod world;

use glam::Vec2;
use std::cell::{Cell, RefCell};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::RemoteDesktop::*;
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::*;

enum Input { Down, Up, Flash, Unlock, Layout }
thread_local! {
    static INPUT: RefCell<Vec<Input>> = const { RefCell::new(vec![]) };
    static CURSOR: Cell<u8> = const { Cell::new(0) };
    static SHELL_MSG: Cell<u32> = const { Cell::new(0) };
}
const WM_TRAY: u32 = WM_APP + 1;
const QUIT_ID: usize = 1;
const UPDATE_ID: usize = 2;
fn push(i: Input) { INPUT.with(|v| v.borrow_mut().push(i)) }

unsafe extern "system" fn wndproc(h: HWND, msg: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        match msg {
            WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
            WM_SETCURSOR => {
                let id = match CURSOR.get() { 1 => IDC_HAND, 2 => IDC_NO, _ => IDC_ARROW };
                SetCursor(LoadCursorW(None, id).ok());
                return LRESULT(1);
            }
            WM_LBUTTONDOWN => { SetCapture(h); push(Input::Down); return LRESULT(0) }
            WM_LBUTTONUP => { let _ = ReleaseCapture(); push(Input::Up); return LRESULT(0) }
            WM_WTSSESSION_CHANGE if wp.0 == WTS_SESSION_UNLOCK as usize => push(Input::Unlock),
            WM_DISPLAYCHANGE | WM_DPICHANGED => push(Input::Layout),
            WM_SETTINGCHANGE if wp.0 == SPI_SETWORKAREA.0 as usize => push(Input::Layout),
            WM_TRAY if matches!(lp.0 as u32, WM_RBUTTONUP | WM_LBUTTONUP | WM_CONTEXTMENU) => {
                let menu = CreatePopupMenu().unwrap();
                let _ = AppendMenuW(menu, MF_STRING | MF_GRAYED, 0, &HSTRING::from(format!("Beebo v{}", update::VERSION)));
                let (label, on, bold) = update::menu_item();
                let _ = AppendMenuW(menu, if on { MF_STRING } else { MF_STRING | MF_GRAYED }, UPDATE_ID, &HSTRING::from(label));
                if bold { let _ = SetMenuDefaultItem(menu, UPDATE_ID as u32, 0); }
                let _ = AppendMenuW(menu, MF_SEPARATOR, 0, None);
                let _ = AppendMenuW(menu, MF_STRING, QUIT_ID, w!("Quit"));
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let _ = SetForegroundWindow(h);
                let cmd = TrackPopupMenu(menu, TPM_RETURNCMD | TPM_RIGHTBUTTON, p.x, p.y, None, h, None);
                let _ = DestroyMenu(menu);
                match cmd.0 as usize { QUIT_ID => PostQuitMessage(0), UPDATE_ID => update::click(), _ => {} }
                return LRESULT(0);
            }
            WM_TRAY if lp.0 as u32 == NIN_BALLOONUSERCLICK => { if update::menu_item().2 { update::click() } return LRESULT(0) } // "Update available" notification
            // taskbar flash = an app wants attention (new Discord/Teams message, game ready, ...)
            m if m == SHELL_MSG.get() && wp.0 == 0x8006 => push(Input::Flash),
            _ => {}
        }
        DefWindowProcW(h, msg, wp, lp)
    }
}

fn work_area() -> RECT {
    let mut r = RECT::default();
    unsafe { let _ = SystemParametersInfoW(SPI_GETWORKAREA, 0, Some(&mut r as *mut _ as _), SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0)); }
    r
}

fn atlas() -> (Vec<u8>, u32, u32) {
    // 4 faces (open, closed, happy, angry) side by side + a white strip for untextured cubes
    let faces: [&[u8]; 4] = [include_bytes!("../../faces/open.png"), include_bytes!("../../faces/closed.png"), include_bytes!("../../faces/happy.png"), include_bytes!("../../faces/angry.png")];
    let (aw, ah) = (260u32, 64u32);
    let mut px = vec![255u8; (aw * ah * 4) as usize];
    for (k, f) in faces.iter().enumerate() {
        let mut r = png::Decoder::new(std::io::Cursor::new(*f)).read_info().unwrap();
        let mut buf = vec![0; r.output_buffer_size().unwrap()];
        let info = r.next_frame(&mut buf).unwrap();
        let ch = info.color_type.samples();
        for y in 0..64usize { for x in 0..64usize {
            let s = (y * info.width as usize + x) * ch;
            let d = ((y * aw as usize) + k * 64 + x) * 4;
            px[d..d + 3].copy_from_slice(&buf[s..s + 3]);
            px[d + 3] = if ch == 4 { buf[s + 3] } else { 255 };
        }}
    }
    (px, aw, ah)
}

fn main() -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        update::MAIN_THREAD.store(windows::Win32::System::Threading::GetCurrentThreadId(), std::sync::atomic::Ordering::Relaxed);
        update::cleanup();
        let inst: HINSTANCE = GetModuleHandleW(None)?.into();
        let cls = w!("Beebo");
        RegisterClassW(&WNDCLASSW { lpfnWndProc: Some(wndproc), hInstance: inst, lpszClassName: cls, ..Default::default() });
        let mut wa = work_area();
        let ex = WS_EX_LAYERED | WS_EX_TRANSPARENT | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_NOREDIRECTIONBITMAP;
        let hwnd = CreateWindowExW(ex, cls, w!("Beebo"), WS_POPUP, wa.left, wa.top, wa.right - wa.left, wa.bottom - wa.top, None, None, Some(inst), None)?;
        let _ = SetLayeredWindowAttributes(hwnd, COLORREF(0), 255, LWA_ALPHA);
        // a plain hidden window for the tray icon, taskbar-flash hook and session (unlock) notifications
        let msgwnd = CreateWindowExW(Default::default(), cls, w!("BeeboMsg"), WS_OVERLAPPED, 0, 0, 0, 0, None, None, Some(inst), None)?;
        SHELL_MSG.set(RegisterWindowMessageW(w!("SHELLHOOK")));
        let _ = RegisterShellHookWindow(msgwnd);
        let _ = WTSRegisterSessionNotification(msgwnd, NOTIFY_FOR_THIS_SESSION);
        update::TRAY_HWND.store(msgwnd.0 as isize, std::sync::atomic::Ordering::Relaxed);
        let ico = include_bytes!("../../bee.ico");
        let icon = CreateIconFromResourceEx(&ico[22..], true, 0x00030000, 32, 32, LR_DEFAULTCOLOR)?;
        let mut nid = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: msgwnd, uID: 1, uFlags: NIF_ICON | NIF_MESSAGE | NIF_TIP,
            uCallbackMessage: WM_TRAY, hIcon: icon, ..Default::default() };
        for (d, s) in nid.szTip.iter_mut().zip("Beebo".encode_utf16()) { *d = s }
        let _ = Shell_NotifyIconW(NIM_ADD, &nid);

        let scale = |h: HWND| GetDpiForWindow(h) as f32 / 96.0;
        let mut sc = scale(hwnd);
        let (pw, ph) = ((wa.right - wa.left) as u32, (wa.bottom - wa.top) as u32);
        let (px, aw, ah) = atlas();
        let mut gfx = gfx::Gfx::new(hwnd, pw, ph, &px, aw, ah)?;
        let mut world = world::World::new(pw as f32 / sc, ph as f32 / sc);
        let _ = ShowWindow(hwnd, SW_SHOWNOACTIVATE);
        senses::spawn_media_thread();

        // ~75 fps cap: every other vblank on 120/144 Hz screens
        let mut dm = DEVMODEW { dmSize: size_of::<DEVMODEW>() as u16, ..Default::default() };
        let _ = EnumDisplaySettingsW(None, ENUM_CURRENT_SETTINGS, &mut dm);
        let sync = if dm.dmDisplayFrequency > 100 { 2 } else { 1 };

        let mut last = Instant::now();
        let mut next_sense = last;
        let mut next_idle = last;
        let mut hidden = false;
        let mut clickable = false;
        let mut draw = world::Draw::default();
        loop {
            // hidden: just keep sensing. asleep and nothing in hand: ~10 fps. else vsync paces us
            let wait = if hidden { 250 } else if world.calm() { 100 } else { 0 };
            if wait > 0 { MsgWaitForMultipleObjects(None, false, wait, QS_ALLINPUT); }
            let mut m = MSG::default();
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT {
                    let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                    return Ok(());
                }
                let _ = TranslateMessage(&m);
                DispatchMessageW(&m);
            }
            for i in INPUT.with(|v| std::mem::take(&mut *v.borrow_mut())) {
                match i {
                    Input::Down => world.pointer_down(),
                    Input::Up => world.pointer_up(),
                    Input::Flash => world.events.push(world::Ev::Flash),
                    Input::Unlock => world.events.push(world::Ev::Unlock),
                    Input::Layout => { // resolution / taskbar / scaling changed: refit the window
                        wa = work_area();
                        sc = scale(hwnd);
                        let (pw, ph) = ((wa.right - wa.left) as u32, (wa.bottom - wa.top) as u32);
                        let _ = SetWindowPos(hwnd, None, wa.left, wa.top, pw as i32, ph as i32, SWP_NOACTIVATE | SWP_NOZORDER);
                        gfx.resize(pw, ph)?;
                        world.resize(pw as f32 / sc, ph as f32 / sc);
                    }
                }
            }
            let now = Instant::now();
            let mut cp = POINT::default();
            let _ = GetCursorPos(&mut cp);
            world.mouse = Vec2::new((cp.x - wa.left) as f32 / sc, (cp.y - wa.top) as f32 / sc);

            if now >= next_sense {
                next_sense = now + Duration::from_millis(250);
                let media = senses::MEDIA.load(std::sync::atomic::Ordering::Relaxed);
                let fg = senses::fg();
                let full = fg.as_ref().is_some_and(|f| f.full);
                let game = fg.as_ref().is_some_and(senses::is_game);
                let watch = media & 1 != 0 || (full && fg.as_ref().is_some_and(|f| f.app.eq_ignore_ascii_case("Discord"))); // fullscreen Discord = watching a stream
                if game && !world.game { world.events.push(world::Ev::Game) }
                world.game = game;
                world.watching = watch || game;
                world.music = media & 2 != 0 && !watch;
                world.fg = fg.map(|f| world::Win { x: (f.x - wa.left) as f32 / sc, y: (f.y - wa.top) as f32 / sc,
                    w: f.w as f32 / sc, h: f.h as f32 / sc, max: f.max, full: f.full });
                // fullscreen app on the bee's screen -> she and her whole world vanish; maximized / desktop -> she stays
                let away = world.fg.is_some_and(|f| { let (cx, cy) = (f.x + f.w / 2.0, f.y + f.h / 2.0); f.full && cx >= 0.0 && cx < world.w && cy >= 0.0 && cy < world.h });
                if away != hidden {
                    hidden = away;
                    let _ = ShowWindow(hwnd, if hidden { SW_HIDE } else { SW_SHOWNOACTIVATE });
                }
            }
            if now >= next_idle { // no keyboard/mouse input for a while -> she dozes off
                next_idle = now + Duration::from_secs(3);
                let mut li = LASTINPUTINFO { cbSize: size_of::<LASTINPUTINFO>() as u32, dwTime: 0 };
                let _ = GetLastInputInfo(&mut li);
                world.sleepy = windows::Win32::System::SystemInformation::GetTickCount().wrapping_sub(li.dwTime) > 120_000;
            }
            if hidden { last = now; continue }

            let dt = (now - last).as_secs_f32().min(if world.calm() { 0.2 } else { 0.05 });
            last = now;
            world.step(dt);
            // click-through, except where the cursor is over the bee, a flower or the menu
            let want = world.clickable();
            if want != clickable {
                clickable = want;
                let s = GetWindowLongW(hwnd, GWL_EXSTYLE);
                SetWindowLongW(hwnd, GWL_EXSTYLE, if want { s & !(WS_EX_TRANSPARENT.0 as i32) } else { s | WS_EX_TRANSPARENT.0 as i32 });
            }
            CURSOR.set(world.cursor());
            draw.world.clear();
            draw.overlay.clear();
            world.draw(&mut draw);
            gfx.frame(&draw.world, &draw.overlay, world.w, world.h, sync)?;
        }
    }
}
