//! Seeing and controlling Windows, and noticing when the person takes over.
//! A Mac or Linux version replaces this file and store.rs.
use std::os::windows::process::CommandExt;
use std::process::Command;
use std::sync::atomic::{AtomicBool, AtomicIsize, AtomicU64, Ordering::SeqCst};
use std::sync::{Arc, Condvar, Mutex};
use std::time::{Duration, Instant};

use base64::{Engine, prelude::BASE64_STANDARD};
use enigo::{Axis, Button, Direction, Enigo, Key, Keyboard, Mouse, Settings};
use image::{DynamicImage, codecs::jpeg::JpegEncoder, imageops::FilterType};
use uiautomation::types::{ControlType, Point, PropertyConditionFlags, TreeScope, UIProperty};
use uiautomation::variants::Variant;
use uiautomation::{UIAutomation, UIElement};
use windows_sys::Win32::Foundation::{CloseHandle, HWND, POINT, RECT};
use windows_sys::Win32::System::Threading::*;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_ESCAPE};
use windows_sys::Win32::UI::WindowsAndMessaging::*;

use crate::safety::{Action, Place};

pub const NO_WINDOW: u32 = 0x0800_0000;
const MAX_SIDE: u32 = 1280;
/// Pixels the pointer may drift (touchpad jitter) before it counts as a takeover.
const TAKEOVER: i32 = 40;

/// Shared by the window, the watcher and the worker.
pub struct Control {
    pub stop: AtomicBool,
    pub busy: AtomicBool,
    /// A hands-free conversation is on.
    pub call: AtomicBool,
    said: AtomicU64,
    spoken: AtomicU64,
    armed: AtomicBool,
    pointer: Mutex<(i32, i32)>,
    own_escape: Mutex<Option<Instant>>,
    last_window: AtomicIsize,
    question: Mutex<(u64, Option<bool>)>,
    answered: Condvar,
}

fn pointer() -> (i32, i32) {
    let mut p = POINT { x: 0, y: 0 };
    // SAFETY: valid out pointer.
    unsafe { GetCursorPos(&mut p) };
    (p.x, p.y)
}

fn foreground() -> HWND {
    // SAFETY: no arguments; may return null.
    unsafe { GetForegroundWindow() }
}

fn pid_of(h: HWND) -> u32 {
    let mut pid = 0;
    // SAFETY: a stale handle only leaves pid at 0.
    unsafe { GetWindowThreadProcessId(h, &mut pid) };
    pid
}

impl Control {
    pub fn start() -> Arc<Self> {
        let c = Arc::new(Control {
            stop: AtomicBool::new(false),
            busy: AtomicBool::new(false),
            call: AtomicBool::new(false),
            said: AtomicU64::new(0),
            spoken: AtomicU64::new(0),
            armed: AtomicBool::new(false),
            pointer: Mutex::new((0, 0)),
            own_escape: Mutex::new(None),
            last_window: AtomicIsize::new(0),
            question: Mutex::new((0, None)),
            answered: Condvar::new(),
        });
        let w = c.clone();
        std::thread::spawn(move || {
            loop {
                std::thread::sleep(Duration::from_millis(15));
                w.watch();
            }
        });
        c
    }

    fn watch(&self) {
        let h = foreground();
        if !h.is_null() && pid_of(h) != std::process::id() {
            self.last_window.store(h as isize, SeqCst);
        }
        if !self.busy.load(SeqCst) {
            return;
        }
        // SAFETY: plain key state query.
        let escape = unsafe { GetAsyncKeyState(VK_ESCAPE as i32) } < 0;
        let ours = self.own_escape.lock().unwrap().is_some_and(|t| t.elapsed() < Duration::from_millis(300));
        if escape && !ours {
            self.halt();
        }
        // The lock is held while the agent moves the pointer, so only the person's moves show here.
        let expected = self.pointer.lock().unwrap();
        let now = pointer();
        if self.armed.load(SeqCst) && ((now.0 - expected.0).abs() > TAKEOVER || (now.1 - expected.1).abs() > TAKEOVER) {
            drop(expected);
            self.halt();
        }
    }

    pub fn halt(&self) {
        self.stop.store(true, SeqCst);
        self.answered.notify_all();
    }

    fn arm(&self, on: bool) {
        *self.pointer.lock().unwrap() = pointer();
        self.armed.store(on, SeqCst);
    }

    pub fn begin(&self) {
        self.arm(false);
        self.stop.store(false, SeqCst);
        self.busy.store(true, SeqCst);
    }

    pub fn end(&self) {
        self.arm(false);
        self.busy.store(false, SeqCst);
    }

    /// The number of the next spoken answer.
    pub fn say(&self) -> u64 {
        self.said.fetch_add(1, SeqCst) + 1
    }

    /// The window finished speaking this answer, or had nothing to say.
    pub fn spoke(&self, id: u64) {
        self.spoken.fetch_max(id, SeqCst);
    }

    pub fn speaking(&self) -> bool {
        self.spoken.load(SeqCst) < self.said.load(SeqCst)
    }

    pub fn check(&self) -> Result<(), String> {
        if self.stop.load(SeqCst) { Err("stopped".into()) } else { Ok(()) }
    }

    /// Shows a question and waits for this window's button. Stop counts as no.
    pub fn ask(&self, show: impl FnOnce(u64)) -> bool {
        let armed = self.armed.load(SeqCst);
        self.arm(false); // the person needs the mouse to answer
        let mut q = self.question.lock().unwrap();
        *q = (q.0 + 1, None);
        show(q.0);
        while q.1.is_none() && !self.stop.load(SeqCst) {
            q = self.answered.wait_timeout(q, Duration::from_millis(100)).unwrap().0;
        }
        let yes = q.1 == Some(true) && !self.stop.load(SeqCst);
        *q = (q.0 + 1, None); // a late click answers nothing
        drop(q);
        self.arm(armed);
        yes
    }

    pub fn answer(&self, id: u64, yes: bool) {
        let mut q = self.question.lock().unwrap();
        if q.0 == id && q.1.is_none() {
            q.1 = Some(yes);
            self.answered.notify_all();
        }
    }

    pub fn sleep(&self, ms: u64) -> Result<(), String> {
        let end = Instant::now() + Duration::from_millis(ms);
        while Instant::now() < end {
            self.check()?;
            std::thread::sleep(Duration::from_millis(20));
        }
        self.check()
    }
}

struct Shot {
    left: i32,
    top: i32,
    width: u32,
    height: u32,
    scale: f64,
    window: isize,
}

impl Shot {
    fn to_screen(&self, x: f64, y: f64) -> Result<(i32, i32), String> {
        if x < 0.0 || y < 0.0 || x >= self.width as f64 || y >= self.height as f64 {
            return Err(format!("The point is outside the {}x{} screenshot.", self.width, self.height));
        }
        Ok((self.left + (x * self.scale) as i32, self.top + (y * self.scale) as i32))
    }
}

pub struct Desktop {
    ctl: Arc<Control>,
    uia: UIAutomation,
    enigo: Enigo,
    shot: Option<Shot>,
}

impl Desktop {
    pub fn new(ctl: Arc<Control>) -> Result<Self, String> {
        Ok(Desktop {
            ctl,
            uia: UIAutomation::new().map_err(|e| e.to_string())?,
            enigo: Enigo::new(&Settings::default()).map_err(|e| e.to_string())?,
            shot: None,
        })
    }

    /// Gives the keyboard back to the app the person was in, if our window has it.
    pub fn refocus(&self) {
        if pid_of(foreground()) == std::process::id() {
            let h = self.ctl.last_window.load(SeqCst) as HWND;
            // SAFETY: a stale handle makes this fail without effect.
            unsafe { SetForegroundWindow(h) };
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    /// A JPEG data URL of the screen that holds the active window. Our own
    /// window is excluded from capture by Windows.
    pub fn look(&mut self) -> Result<(String, u32, u32), String> {
        let h = foreground();
        let monitor = monitor_of(h)?;
        let (left, top) = (monitor.x().map_err(|e| e.to_string())?, monitor.y().map_err(|e| e.to_string())?);
        let full = monitor.capture_image().map_err(|e| format!("Screenshot: {e}"))?;
        let scale = (full.width().max(full.height()) as f64 / MAX_SIDE as f64).max(1.0);
        let (width, height) = ((full.width() as f64 / scale) as u32, (full.height() as f64 / scale) as u32);
        let small = DynamicImage::ImageRgba8(full).resize_exact(width, height, FilterType::Triangle).to_rgb8();
        let mut jpeg = Vec::new();
        JpegEncoder::new_with_quality(&mut jpeg, 80).encode_image(&small).map_err(|e| e.to_string())?;
        self.shot = Some(Shot { left, top, width, height, scale, window: h as isize });
        Ok((format!("data:image/jpeg;base64,{}", BASE64_STANDARD.encode(jpeg)), width, height))
    }

    /// Like `look`, but only notes where things are: no picture is taken.
    pub fn aim(&mut self) -> Result<(), String> {
        let h = foreground();
        let monitor = monitor_of(h)?;
        let (left, top) = (monitor.x().map_err(|e| e.to_string())?, monitor.y().map_err(|e| e.to_string())?);
        let (width, height) = (monitor.width().map_err(|e| e.to_string())?, monitor.height().map_err(|e| e.to_string())?);
        self.shot = Some(Shot { left, top, width, height, scale: 1.0, window: h as isize });
        Ok(())
    }

    /// Where the mouse is, in screenshot pixels.
    pub fn mouse(&self) -> Result<(f64, f64), String> {
        let shot = self.shot.as_ref().ok_or("Take a screenshot first.")?;
        let (x, y) = pointer();
        Ok(((x - shot.left) as f64 / shot.scale, (y - shot.top) as f64 / shot.scale))
    }

    /// Moves the mouse by this many pixels, staying on the screen.
    pub fn nudge(&self, dx: f64, dy: f64) -> Result<(), String> {
        let (x, y) = self.mouse()?;
        let shot = self.shot.as_ref().ok_or("Take a screenshot first.")?;
        self.point((x + dx).clamp(0.0, shot.width as f64 - 1.0), (y + dy).clamp(0.0, shot.height as f64 - 1.0))
    }

    /// The middle of the one visible button, link or similar with this name in the active window.
    pub fn find(&self, name: &str) -> Option<(f64, f64)> {
        let shot = self.shot.as_ref()?;
        let named = self
            .uia
            .create_property_condition(UIProperty::Name, Variant::from(name), Some(PropertyConditionFlags::IgnoreCase))
            .ok()?;
        let window = self.uia.element_from_handle(shot.window.into()).ok()?;
        let mut found = window.find_all(TreeScope::Subtree, &named).ok()?.into_iter().filter_map(|e| {
            use ControlType::*;
            let kind = e.get_control_type().ok()?;
            let fits = matches!(
                kind,
                Button | Hyperlink | MenuItem | TabItem | ListItem | TreeItem | CheckBox | RadioButton | SplitButton | Edit
                    | ComboBox
            );
            (fits && !e.is_offscreen().ok()?).then_some(())?;
            let r = e.get_bounding_rectangle().ok()?;
            let middle = |a: i32, b: i32, origin: i32| ((a + b) / 2 - origin) as f64 / shot.scale;
            Some((middle(r.get_left(), r.get_right(), shot.left), middle(r.get_top(), r.get_bottom(), shot.top)))
        });
        let first = found.next()?;
        found.next().is_none().then_some(first) // two of them: not ours to guess
    }

    /// The middle of the active window, in screenshot pixels.
    pub fn middle(&self) -> Result<(f64, f64), String> {
        let shot = self.shot.as_ref().ok_or("Take a screenshot first.")?;
        let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
        // SAFETY: valid out pointer; a stale handle leaves the rectangle empty.
        unsafe { GetWindowRect(shot.window as HWND, &mut r) };
        let at = |a: i32, b: i32, origin: i32| ((a + b) / 2 - origin) as f64 / shot.scale;
        Ok((at(r.left, r.right, shot.left), at(r.top, r.bottom, shot.top)))
    }

    /// Where the action would land, as Windows reports it.
    pub fn place(&self, action: &Action) -> Result<Place, String> {
        let shot = self.shot.as_ref().ok_or("Take a screenshot first.")?;
        match action {
            Action::Click { x, y, .. } | Action::Scroll { x, y, .. } => {
                let (x, y) = shot.to_screen(*x, *y)?;
                // SAFETY: plain lookups. The page inside our window belongs to another process, its root does not.
                let root = || unsafe { GetAncestor(WindowFromPoint(POINT { x, y }), GA_ROOT) };
                let mut h = root();
                if pid_of(h) == std::process::id() {
                    step_aside(h, shot);
                    h = root();
                }
                if pid_of(h) == std::process::id() {
                    return Err("The assistant's own window covers that point. Reach it another way.".into());
                }
                let element = self.uia.element_from_point(Point::new(x, y)).ok();
                Ok(self.describe(element, pid_of(h)))
            }
            Action::Type(_) | Action::Press(_) => {
                let h = foreground();
                if pid_of(h) == std::process::id() || h as isize != shot.window {
                    return Err("Another window has the keyboard now. Look again.".into());
                }
                Ok(self.describe(self.uia.get_focused_element().ok(), pid_of(h)))
            }
            _ => Ok(Place::default()),
        }
    }

    fn describe(&self, element: Option<UIElement>, pid: u32) -> Place {
        let mut place = Place { exe: exe(pid), ..Default::default() };
        let Some(mut e) = element else { return place };
        let Ok(password) = e.is_password() else { return place };
        place.password = password;
        let is_frame = |e: &UIElement| matches!(e.get_control_type(), Ok(ControlType::Window | ControlType::Pane) | Err(_));
        place.known = !is_frame(&e);
        // An icon inside a button often has no name of its own.
        let walker = self.uia.get_control_view_walker().ok();
        for _ in 0..4 {
            place.name = e.get_name().unwrap_or_default().chars().take(200).collect();
            if !place.name.trim().is_empty() {
                break;
            }
            match walker.as_ref().and_then(|w| w.get_parent(&e).ok()) {
                Some(parent) if !is_frame(&parent) => e = parent,
                _ => break,
            }
        }
        place
    }

    pub fn act(&mut self, action: &Action) -> Result<(), String> {
        self.ctl.check()?;
        let bad = |e: enigo::InputError| format!("Input: {e}");
        match action {
            Action::Look => {}
            Action::Wait(ms) => self.ctl.sleep(*ms)?,
            Action::Click { x, y, right, double, .. } => {
                self.point(*x, *y)?;
                let button = if *right { Button::Right } else { Button::Left };
                for _ in 0..if *double { 2 } else { 1 } {
                    self.enigo.button(button, Direction::Press).map_err(bad)?;
                    std::thread::sleep(Duration::from_millis(40)); // some apps miss an instant click
                    self.enigo.button(button, Direction::Release).map_err(bad)?;
                }
            }
            Action::Scroll { x, y, amount } => {
                self.point(*x, *y)?;
                self.enigo.scroll(*amount, Axis::Vertical).map_err(bad)?;
            }
            Action::Type(text) => {
                self.ctl.arm(true);
                // In pieces, so Escape stops a long text part-way.
                let chars: Vec<char> = text.chars().collect();
                for piece in chars.chunks(20) {
                    self.ctl.check()?;
                    self.enigo.text(&piece.iter().collect::<String>()).map_err(bad)?;
                    std::thread::sleep(Duration::from_millis(10));
                }
            }
            Action::Press(keys) => {
                self.ctl.arm(true);
                if keys.iter().any(|k| k == "escape") {
                    *self.ctl.own_escape.lock().unwrap() = Some(Instant::now());
                }
                let keys = keys.iter().map(|k| key(k)).collect::<Result<Vec<_>, _>>()?;
                let mut result = Ok(());
                for k in &keys {
                    result = result.and(self.enigo.key(*k, Direction::Press));
                }
                for k in keys.iter().rev() {
                    result = result.and(self.enigo.key(*k, Direction::Release)); // always runs: nothing stays held
                }
                result.map_err(bad)?;
            }
            Action::OpenApp(name) => {
                let apps = apps()?;
                let id = find_app(&apps, name).ok_or("No installed app has that name.")?;
                Command::new("explorer.exe").arg(format!("shell:AppsFolder\\{id}")).spawn().map_err(|e| e.to_string())?;
            }
            Action::OpenUrl(url) => {
                webbrowser::open(url).map_err(|e| e.to_string())?;
            }
        }
        self.ctl.check()
    }

    fn point(&self, x: f64, y: f64) -> Result<(), String> {
        let (x, y) = self.shot.as_ref().ok_or("Take a screenshot first.")?.to_screen(x, y)?;
        self.ctl.arm(true);
        // A visible glide, so the person can follow it and grab the mouse to stop it.
        let from = pointer();
        for (px, py) in glide(from, (x, y)) {
            self.ctl.check()?;
            let mut expected = self.ctl.pointer.lock().unwrap();
            // SAFETY: plain call.
            unsafe { SetCursorPos(px, py) };
            *expected = pointer();
            drop(expected);
            std::thread::sleep(Duration::from_millis(GLIDE_MS));
        }
        let now = pointer();
        let there = (now.0 - x).abs() <= 2 && (now.1 - y).abs() <= 2;
        std::thread::sleep(Duration::from_millis(60)); // hover effects
        if there { self.ctl.check() } else { Err("Windows did not move the pointer there.".into()) }
    }
}

/// Moves our window to the other side of the screen, off what is about to be clicked.
fn step_aside(h: HWND, shot: &Shot) {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    let right = shot.left + (shot.width as f64 * shot.scale) as i32;
    // SAFETY: valid out pointer and our own window.
    unsafe {
        GetWindowRect(h, &mut r);
        let on_the_right = r.left + r.right > shot.left + right;
        let x = if on_the_right { shot.left + 16 } else { right - (r.right - r.left) - 16 };
        SetWindowPos(h, std::ptr::null_mut(), x, r.top, 0, 0, SWP_NOSIZE | SWP_NOZORDER | SWP_NOACTIVATE);
    }
}

const GLIDE_MS: u64 = 8;

/// Points along a gentle curve that starts and ends slowly. The last one is exactly `to`.
fn glide(from: (i32, i32), to: (i32, i32)) -> Vec<(i32, i32)> {
    let (dx, dy) = ((to.0 - from.0) as f64, (to.1 - from.1) as f64);
    let steps = ((100.0 + dx.hypot(dy) * 0.3).min(420.0) / GLIDE_MS as f64) as usize;
    (1..=steps)
        .map(|i| {
            let t = i as f64 / steps as f64;
            let along = t * t * (3.0 - 2.0 * t);
            let bend = (std::f64::consts::PI * t).sin() * 0.05;
            let at = |origin: i32, d: f64, side: f64| (origin as f64 + d * along + side * bend).round() as i32;
            if i == steps { to } else { (at(from.0, dx, -dy), at(from.1, dy, dx)) }
        })
        .collect()
}

fn monitor_of(h: HWND) -> Result<xcap::Monitor, String> {
    let mut r = RECT { left: 0, top: 0, right: 0, bottom: 0 };
    // SAFETY: valid out pointer; a stale handle leaves the rectangle empty.
    unsafe { GetWindowRect(h, &mut r) };
    xcap::Monitor::from_point((r.left + r.right) / 2, (r.top + r.bottom) / 2)
        .or_else(|_| xcap::Monitor::from_point(0, 0))
        .map_err(|e| e.to_string())
}

type Apps = Vec<(String, String)>;
static APPS: Mutex<(Apps, Option<Instant>)> = Mutex::new((Vec::new(), None));

/// The Start menu, read once: asking Windows takes a second and a half.
pub fn apps() -> Result<Apps, String> {
    let mut known = APPS.lock().unwrap();
    if known.0.is_empty() {
        *known = (installed_apps()?, Some(Instant::now()));
    }
    Ok(known.0.clone())
}

/// Whether an app has exactly this name. Reads the list again if it may have been installed since.
pub fn installed(name: &str) -> Result<bool, String> {
    let has = |apps: Apps| apps.iter().any(|(n, _)| n.to_lowercase() == name);
    if has(apps()?) {
        return Ok(true);
    }
    let mut known = APPS.lock().unwrap();
    if known.1.is_some_and(|t| t.elapsed() < Duration::from_secs(60)) {
        return Ok(false);
    }
    *known = (installed_apps()?, Some(Instant::now()));
    Ok(has(known.0.clone()))
}

fn exe(pid: u32) -> String {
    let mut buf = [0u16; 1024];
    let mut len = buf.len() as u32;
    // SAFETY: the handle is checked and closed; len bounds the buffer.
    unsafe {
        let p = OpenProcess(PROCESS_QUERY_LIMITED_INFORMATION, 0, pid);
        if p.is_null() {
            return String::new();
        }
        let ok = QueryFullProcessImageNameW(p, 0, buf.as_mut_ptr(), &mut len);
        CloseHandle(p);
        if ok == 0 {
            return String::new();
        }
    }
    let path = String::from_utf16_lossy(&buf[..len as usize]).to_lowercase();
    path.rsplit('\\').next().unwrap_or_default().trim_end_matches(".exe").to_string()
}

fn key(name: &str) -> Result<Key, String> {
    Ok(match name {
        "ctrl" => Key::Control,
        "alt" => Key::Alt,
        "shift" => Key::Shift,
        "win" => Key::Meta,
        "enter" => Key::Return,
        "tab" => Key::Tab,
        "escape" => Key::Escape,
        "space" => Key::Space,
        "backspace" => Key::Backspace,
        "delete" => Key::Delete,
        "up" => Key::UpArrow,
        "down" => Key::DownArrow,
        "left" => Key::LeftArrow,
        "right" => Key::RightArrow,
        "home" => Key::Home,
        "end" => Key::End,
        "pageup" => Key::PageUp,
        "pagedown" => Key::PageDown,
        "plus" => Key::Add,
        "minus" => Key::Subtract,
        "volumeup" => Key::VolumeUp,
        "volumedown" => Key::VolumeDown,
        "mute" => Key::VolumeMute,
        "playpause" => Key::MediaPlayPause,
        "f1" => Key::F1,
        "f2" => Key::F2,
        "f3" => Key::F3,
        "f4" => Key::F4,
        "f5" => Key::F5,
        "f6" => Key::F6,
        "f7" => Key::F7,
        "f8" => Key::F8,
        "f9" => Key::F9,
        "f10" => Key::F10,
        "f11" => Key::F11,
        "f12" => Key::F12,
        // Windows key codes for A-Z and 0-9 are their ASCII capitals, on every keyboard language.
        k if k.len() == 1 => Key::Other(k.as_bytes()[0].to_ascii_uppercase().into()),
        k => return Err(format!("unknown key {k}")),
    })
}

/// (name, app ID) of everything in the Start menu.
fn installed_apps() -> Result<Vec<(String, String)>, String> {
    let script = "[Console]::OutputEncoding=[Text.Encoding]::UTF8; Get-StartApps | ForEach-Object { $_.Name + \"`t\" + $_.AppID }";
    let out = Command::new("powershell.exe")
        .args(["-NoProfile", "-NonInteractive", "-Command", script])
        .creation_flags(NO_WINDOW)
        .output()
        .map_err(|e| e.to_string())?;
    let text = String::from_utf8_lossy(&out.stdout);
    let apps: Vec<_> = text.lines().filter_map(|l| l.trim().split_once('\t')).map(|(n, i)| (n.into(), i.into())).collect();
    if apps.is_empty() { Err("Windows did not list the installed apps.".into()) } else { Ok(apps) }
}

fn find_app<'a>(apps: &'a [(String, String)], name: &str) -> Option<&'a str> {
    let want = name.trim().to_lowercase();
    if want.is_empty() {
        return None;
    }
    apps.iter()
        .filter(|(n, _)| n.to_lowercase().contains(&want) && !crate::safety::risky(n))
        .min_by_key(|(n, _)| (n.to_lowercase() != want, !n.to_lowercase().starts_with(&want), n.len()))
        .map(|(_, id)| id.as_str())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn every_allowed_key_exists() {
        for k in crate::safety::NAMED_KEYS.iter().chain(&["ctrl", "alt", "shift", "win", "f12", "a"]) {
            key(k).unwrap();
        }
    }

    #[test]
    fn app_lookup_prefers_the_exact_name() {
        let apps = [("Uninstall Note", "u"), ("Notepad++", "pp"), ("Notepad", "n"), ("My Notepad", "m")]
            .map(|(a, b)| (a.to_string(), b.to_string()));
        assert_eq!(find_app(&apps, "notepad"), Some("n"));
        assert_eq!(find_app(&apps, "uninstall"), None);
        assert_eq!(find_app(&apps, " "), None);
    }

    #[test]
    fn the_mouse_glides_and_arrives() {
        let path = glide((0, 0), (900, 300));
        assert_eq!(path.last(), Some(&(900, 300)));
        assert!(path.len() > 20 && path.len() <= 53);
        assert!(path[0].0 < 10, "starts slowly");
        assert_eq!(glide((5, 5), (5, 5)).last(), Some(&(5, 5)));
    }

    #[test]
    fn scaled_points_map_to_the_right_monitor() {
        let s = Shot { left: -1920, top: 0, width: 1280, height: 720, scale: 1.5, window: 0 };
        assert_eq!(s.to_screen(100.0, 10.0).unwrap(), (-1770, 15));
        assert!(s.to_screen(1280.0, 0.0).is_err());
        assert!(s.to_screen(-1.0, 0.0).is_err());
    }

    #[test]
    fn only_the_current_question_can_be_answered() {
        let c = Control::start();
        let d = c.clone();
        assert!(c.ask(|id| {
            std::thread::spawn(move || {
                d.answer(id + 1, false);
                d.answer(id, true);
            });
        }));
        c.answer(1, true); // late click on the old question
        let d = c.clone();
        assert!(!c.ask(|_| d.stop.store(true, SeqCst)));
    }
}
