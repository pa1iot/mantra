#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The window, the talk shortcut, and the worker thread that does everything slow.
mod agent;
mod auth;
mod desktop;
mod instant;
mod model;
mod mouth;
mod safety;
mod store;
mod telugu;
mod update;
mod voice;

use std::fs::{self, File};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use base64::{Engine, prelude::BASE64_STANDARD};
use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::platform::windows::{WindowBuilderExtWindows, WindowExtWindows};
use tao::window::{Icon, Window, WindowBuilder};
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use auth::Account;
use desktop::{Control, Desktop};
use model::Provider;
use voice::Ear;

/// Shown to the person and registered with OpenAI at sign-in: keep it the same.
pub const APP_NAME: &str = "Mantra";
/// Names the data folder.
pub const APP_ID: &str = "mantra";
const KEY_FILE: &str = "deepseek.bin";

/// Antivirus programs and offices that check web traffic use a certificate only Windows knows.
pub fn windows_trust() -> ureq::tls::TlsConfig {
    ureq::tls::TlsConfig::builder().root_certs(ureq::tls::RootCerts::PlatformVerifier).build()
}

enum Ui {
    Show(Value),
    /// Close, and start this program instead.
    Restart(std::path::PathBuf),
    HotKey(bool),
    Ipc(String),
}

enum Job {
    Hello,
    SignIn,
    SignOut,
    Key(String),
    Set(String, String),
    InstallVoice,
    CheckUpdate,
    Update,
    Call,
    Run(String),
    Heard(Result<Vec<f32>, String>),
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Prefs {
    provider: Provider,
    model: String,
    english: bool,
    /// "off", "man", or anything else for the woman's voice.
    voice: String,
    /// Look for a newer version at every start and install it.
    auto_update: bool,
}

struct Worker {
    ctl: Arc<Control>,
    ui: EventLoopProxy<Ui>,
    account: Account,
    key: Option<String>,
    prefs: Prefs,
    models: Vec<(String, String)>,
    ear: Option<Ear>,
    desk: Option<Desktop>,
    talk: agent::Talk,
    /// None until asked; then the newer release, if there is one.
    update: Option<Option<update::Release>>,
}

impl Worker {
    fn show(&self, v: Value) {
        let _ = self.ui.send_event(Ui::Show(v));
    }

    fn state(&self) {
        self.show(json!({
            "app": APP_NAME, "provider": self.prefs.provider, "english": self.prefs.english,
            "signed_in": self.account.signed_in(), "email": self.account.email, "has_key": self.key.is_some(),
            "models": self.models, "model": self.prefs.model, "voice": self.prefs.voice, "phase": "idle",
            "voice_ready": voice::ready(self.prefs.english), "call": self.ctl.call.load(SeqCst),
            "auto_update": self.prefs.auto_update, "version": env!("CARGO_PKG_VERSION"),
            "update": self.update.as_ref().map(|u| u.as_ref().map_or("", |r| &r.version)),
        }));
    }

    /// An answer or a problem: shown, and spoken unless the voice is off.
    fn tell(&self, who: &str, text: &str) {
        let say = if self.prefs.voice == "off" { 0 } else { self.ctl.say() };
        self.show(json!({"log":{"who":who,"text":text,"say":say}}));
    }

    /// Loads the speech model for the chosen language, if it is installed.
    fn warm(&mut self) -> Result<(), String> {
        let english = self.prefs.english;
        if self.ear.as_ref().is_none_or(|e| e.english() != english) {
            self.ear = None;
            if voice::ready(english) {
                self.ear = Some(Ear::load(english)?);
            }
        }
        Ok(())
    }

    fn hear(&mut self, samples: &[f32]) -> Result<String, String> {
        self.warm()?;
        let result = self.ear.as_mut().ok_or("need_voice")?.hear(samples, &self.ctl.stop);
        if result.is_err() {
            self.ear = None; // a stopped or broken one is loaded afresh
        }
        result
    }

    /// The next thing to do. During a call that is usually the next sentence somebody speaks.
    fn next(&mut self, jobs: &Receiver<Job>) -> Option<Job> {
        let ctl = self.ctl.clone();
        let on = || ctl.call.load(SeqCst);
        while on() {
            // Listening to its own voice would start a conversation with itself.
            let begin = Instant::now();
            while on() && ctl.speaking() && begin.elapsed().as_secs() < 90 {
                if let Ok(job) = jobs.try_recv() {
                    return Some(job);
                }
                std::thread::sleep(Duration::from_millis(30));
            }
            std::thread::sleep(Duration::from_millis(200)); // the echo of the last word
            self.show(json!({"phase":"listening"}));
            let mut waiting = None;
            let level = |l: f32| self.show(json!({"level":l}));
            let heard = voice::listen(
                true,
                &mut || {
                    waiting = jobs.try_recv().ok();
                    waiting.is_some() || !on()
                },
                &level,
            );
            if waiting.is_some() {
                return waiting;
            }
            match heard {
                Ok(Some(samples)) => return Some(Job::Heard(Ok(samples))),
                Ok(None) => ctl.call.store(false, SeqCst),
                Err(e) => {
                    ctl.call.store(false, SeqCst);
                    return Some(Job::Heard(Err(e)));
                }
            }
            self.state();
        }
        jobs.recv().ok()
    }

    fn load_models(&mut self) -> Result<(), String> {
        let token = self.account.access_token()?;
        self.models = model::list(&token)?;
        if !self.models.iter().any(|m| m.0 == self.prefs.model) {
            self.prefs.model = self.models.first().ok_or("This plan offers no models.")?.0.clone();
        }
        Ok(())
    }

    fn install_update(&self) -> Result<(), String> {
        let Some(Some(release)) = &self.update else { return Ok(()) };
        self.show(json!({"phase":"downloading","progress":0}));
        let last = std::cell::Cell::new(0);
        let path = update::install(release, &self.ctl.stop, &|p| {
            if last.replace(p) != p {
                self.show(json!({"progress":p}));
            }
        })?;
        let _ = self.ui.send_event(Ui::Restart(path));
        Ok(())
    }

    fn save_prefs(&self) -> Result<(), String> {
        let text = serde_json::to_vec(&self.prefs).map_err(|e| e.to_string())?;
        fs::write(store::dir()?.join("prefs.json"), text).map_err(|e| e.to_string())
    }

    fn command(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            // In a call a cough or a door is not worth an answer.
            return if self.ctl.call.load(SeqCst) { Ok(()) } else { Err("nothing_heard".into()) };
        }
        self.show(json!({"log":{"who":"you","text":text},"phase":"working"}));
        let mut desk = match self.desk.take() {
            Some(desk) => desk,
            None => Desktop::new(self.ctl.clone())?,
        };
        let result = self.answer(&mut desk, text);
        self.desk = Some(desk);
        let (shown, meant) = result?;
        self.tell("ai", &shown);
        self.talk.push((text.to_string(), meant));
        if self.talk.len() > 6 {
            self.talk.remove(0);
        }
        Ok(())
    }

    /// (what to show, what to remember)
    fn answer(&mut self, desk: &mut Desktop, text: &str) -> Result<(String, String), String> {
        let ctl = self.ctl.clone();
        if let Some(code) = agent::offline(desk, &ctl, text, &|v| self.show(v))? {
            return Ok((code.into(), if code == "not_done" { "Not done." } else { "Done." }.into()));
        }
        let (token, model) = match self.prefs.provider {
            Provider::DeepSeek => (self.key.clone().ok_or("need_key")?, model::DEEPSEEK_MODEL.to_string()),
            Provider::ChatGpt => {
                if !self.account.signed_in() {
                    return Err("need_sign_in".into());
                }
                if self.models.is_empty() {
                    self.load_models()?;
                }
                (self.account.access_token()?, self.prefs.model.clone())
            }
        };
        let link = agent::Link { provider: self.prefs.provider, token: &token, model: &model };
        let answer = agent::run(&link, desk, &ctl, &self.talk, text, &|v| self.show(v))?;
        Ok((answer.clone(), answer))
    }

    fn job(&mut self, job: Job) -> Result<(), String> {
        match job {
            Job::Hello => {
                self.state();
                self.show(json!({"phase":"starting"}));
                std::thread::spawn(desktop::apps);
                // Not right after an update: a wrongly numbered release would restart the app for ever.
                if self.prefs.auto_update && !after_update() {
                    // No internet is no reason to bother anybody. The button shows problems.
                    if let Ok(found @ Some(_)) = update::check() {
                        self.update = Some(found);
                        if self.install_update().is_ok() {
                            return Ok(());
                        }
                        self.show(json!({"phase":"starting"}));
                    }
                }
                if self.account.signed_in() && self.prefs.provider == Provider::ChatGpt {
                    let _ = self.load_models(); // offline it can wait until it is needed
                }
                self.warm()?;
            }
            Job::SignIn => {
                self.show(json!({"phase":"signing_in"}));
                self.account.sign_in(&self.ctl.stop)?;
                self.load_models()?;
            }
            Job::SignOut => {
                self.models.clear();
                self.talk.clear();
                self.account.sign_out()?;
            }
            Job::Key(key) => {
                let key = key.trim();
                store::write_secret(KEY_FILE, key.as_bytes())?;
                self.key = (!key.is_empty()).then(|| key.to_string());
            }
            Job::Set(name, value) => {
                match name.as_str() {
                    "provider" => {
                        self.prefs.provider = serde_json::from_value(json!(value)).map_err(|e| e.to_string())?;
                        self.talk.clear(); // one company does not get what was said to the other
                    }
                    "model" if self.models.iter().any(|m| m.0 == value) => self.prefs.model = value,
                    "language" => {
                        self.prefs.english = value == "en";
                        self.show(json!({"phase":"starting","english":self.prefs.english}));
                        self.warm()?;
                    }
                    "voice" => self.prefs.voice = value,
                    "auto_update" => self.prefs.auto_update = value == "on",
                    _ => return Ok(()),
                }
                self.save_prefs()?;
            }
            Job::InstallVoice => {
                self.show(json!({"phase":"downloading","progress":0}));
                let last = std::cell::Cell::new(0);
                voice::install(self.prefs.english, &self.ctl.stop, &|p| {
                    if last.replace(p) != p {
                        self.show(json!({"progress":p}));
                    }
                })?;
                self.warm()?;
            }
            Job::CheckUpdate => {
                self.show(json!({"phase":"checking"}));
                self.update = Some(update::check()?);
            }
            Job::Update => self.install_update()?,
            Job::Call => {
                if !voice::ready(self.prefs.english) {
                    return Err("need_voice".into());
                }
                self.ctl.call.store(true, SeqCst);
            }
            Job::Run(text) => self.command(&text)?,
            Job::Heard(samples) => {
                self.show(json!({"phase":"transcribing"}));
                let text = self.hear(&samples?)?;
                self.command(&text)?;
            }
        }
        Ok(())
    }

    fn run(mut self, jobs: Receiver<Job>) {
        while let Some(job) = self.next(&jobs) {
            self.ctl.begin();
            let result = self.job(job);
            self.ctl.end();
            if let Err(e) = result {
                self.show(json!({"settings":false})); // they hide the place where problems are shown
                self.tell("error", &e);
            }
            self.state();
        }
    }
}

fn start_worker(ctl: Arc<Control>, ui: EventLoopProxy<Ui>, jobs: Receiver<Job>) -> Result<(), String> {
    let prefs = fs::read(store::dir()?.join("prefs.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let key = store::read_secret(KEY_FILE)?.and_then(|b| String::from_utf8(b).ok()).filter(|k| !k.is_empty());
    let account = Account::load()?;
    // Windows ties the desktop tools to one thread, so the worker is made on its own.
    std::thread::spawn(move || {
        // Before any listening: the microphone library sets a thread mode the desktop tools cannot start in.
        let desk = Desktop::new(ctl.clone()).ok();
        let worker = Worker {
            ctl,
            ui,
            account,
            key,
            prefs: prefs.unwrap_or_default(),
            models: Vec::new(),
            ear: None,
            desk,
            talk: Vec::new(),
            update: None,
        };
        worker.run(jobs)
    });
    Ok(())
}

fn after_update() -> bool {
    std::env::args().any(|a| a == update::AFTER_UPDATE)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Before it had a name the app kept its data in "voice-desktop". If that copy
    // is still open the move fails, and this one must not start with empty data.
    if let Some(base) = std::env::var_os("LOCALAPPDATA").map(std::path::PathBuf::from) {
        let (old, new) = (base.join("voice-desktop"), base.join(APP_ID));
        if old.exists() && !new.exists() {
            fs::rename(old, new)?;
        }
    }
    // Two copies would race to refresh the same sign-in.
    let lock = File::create(store::dir()?.join("lock"))?;
    if after_update() {
        lock.lock()?;
    } else if lock.try_lock().is_err() {
        return Ok(());
    }
    update::clean();
    let events = EventLoopBuilder::<Ui>::with_user_event().build();
    let ctl = Control::start();
    let (jobs, inbox) = channel::<Job>();
    start_worker(ctl.clone(), events.create_proxy(), inbox)?;
    let (voice, to_say) = channel::<mouth::Say>();
    let to_ui = events.create_proxy();
    std::thread::spawn(move || {
        mouth::speaker(to_say, |v| {
            let _ = to_ui.send_event(Ui::Show(v));
        })
    });

    let window = WindowBuilder::new()
        .with_title(format!("{APP_NAME} by NighaTech"))
        .with_inner_size(FULL)
        .with_resizable(false)
        .with_decorations(false)
        .with_window_icon(icon())
        .with_taskbar_icon(icon())
        .with_always_on_top(true)
        // Left out of screenshots, the agent's included. A developer may need to see it.
        .with_content_protection(!(cfg!(debug_assertions) && std::env::var_os("MANTRA_VISIBLE").is_some()))
        .build(&events)?;
    round_corners(&window);
    if let Some(m) = window.current_monitor() {
        let (screen, me) = (m.size(), window.outer_size());
        window.set_outer_position(PhysicalPosition::new(
            m.position().x + screen.width.saturating_sub(me.width + 16) as i32,
            m.position().y + screen.height.saturating_sub(me.height + 72) as i32,
        ));
    }
    let mut context = WebContext::new(Some(store::dir()?.join("webview")));
    let to_ui = events.create_proxy();
    let view = WebViewBuilder::new_with_web_context(&mut context)
        .with_html(page())
        .with_ipc_handler(move |r| {
            let _ = to_ui.send_event(Ui::Ipc(r.into_body()));
        })
        .with_navigation_handler(|url| url.starts_with("about:") || url.starts_with("data:"))
        .with_new_window_req_handler(|_, _| NewWindowResponse::Deny)
        .with_devtools(cfg!(debug_assertions))
        .build(&window)?;

    let hotkeys = GlobalHotKeyManager::new()?;
    // The first shortcut no other app has taken.
    let (ctrl, alt, shift) = (Modifiers::CONTROL, Modifiers::ALT, Modifiers::SHIFT);
    let talk = [
        ("Ctrl+Alt+Space", ctrl | alt, Code::Space),
        ("Ctrl+Shift+Space", ctrl | shift, Code::Space),
        ("Ctrl+Alt+V", ctrl | alt, Code::KeyV),
    ]
    .into_iter()
    .find(|(_, mods, code)| hotkeys.register(HotKey::new(Some(*mods), *code)).is_ok())
    .map_or("", |(name, ..)| name);
    let to_ui = events.create_proxy();
    GlobalHotKeyEvent::set_event_handler(Some(move |e: GlobalHotKeyEvent| {
        let _ = to_ui.send_event(Ui::HotKey(e.state == HotKeyState::Pressed));
    }));

    let mut recorder = None;
    let levels = events.create_proxy();
    events.run(move |event, _, flow| {
        let _keep = (&hotkeys, &lock);
        *flow = ControlFlow::Wait;
        let show = |v: Value| {
            let _ = view.evaluate_script(&format!("update({v})"));
        };
        match event {
            Event::WindowEvent { event: WindowEvent::CloseRequested, .. } => {
                ctl.halt();
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(Ui::Show(v)) => show(v),
            Event::UserEvent(Ui::Restart(path)) => {
                let _ = std::process::Command::new(path).arg(update::AFTER_UPDATE).spawn();
                ctl.halt();
                *flow = ControlFlow::Exit;
            }
            Event::UserEvent(Ui::HotKey(down)) => talk_key(down, &ctl, &mut recorder, &jobs, &levels, &show),
            Event::UserEvent(Ui::Ipc(text)) => {
                let v: Value = serde_json::from_str(&text).unwrap_or_default();
                let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
                let job = match v["do"].as_str().unwrap_or_default() {
                    "hello" => {
                        show(json!({"shortcut":talk}));
                        Job::Hello
                    }
                    "stop" => return ctl.halt(),
                    "say" => {
                        let say = mouth::Say { id: v["id"].as_u64().unwrap_or(0), text: text("text"), man: v["man"] == true };
                        let _ = voice.send(say);
                        return;
                    }
                    "spoken" => return ctl.spoke(v["id"].as_u64().unwrap_or(0)),
                    "hang_up" => {
                        ctl.call.store(false, SeqCst);
                        return ctl.halt();
                    }
                    "drag" => {
                        let _ = window.drag_window();
                        return;
                    }
                    "small" => return resize(&window, v["on"] == true),
                    "hide" => return window.set_minimized(true),
                    "close" => {
                        ctl.halt();
                        *flow = ControlFlow::Exit;
                        return;
                    }
                    "answer" => return ctl.answer(v["id"].as_u64().unwrap_or(0), v["yes"] == true),
                    "talk" => return talk_key(v["down"] == true, &ctl, &mut recorder, &jobs, &levels, &show),
                    // Everything below would queue behind a running task and surprise the person later.
                    _ if ctl.busy.load(SeqCst) => return,
                    "sign_in" => Job::SignIn,
                    "sign_out" => Job::SignOut,
                    "key" => Job::Key(text("value")),
                    "set" => Job::Set(text("name"), text("value")),
                    "install_voice" => Job::InstallVoice,
                    "check_update" => Job::CheckUpdate,
                    "update" => Job::Update,
                    "call" => Job::Call,
                    "run" => Job::Run(text("text")),
                    _ => return,
                };
                let _ = jobs.send(job);
            }
            _ => {}
        }
    });
}

const FULL: LogicalSize<f64> = LogicalSize::new(360.0, 540.0);
const SMALL: LogicalSize<f64> = LogicalSize::new(260.0, 76.0);

/// Full window or a small pill; the bottom right corner stays where it is.
fn resize(window: &Window, small: bool) {
    let (Ok(place), size) = (window.outer_position(), window.outer_size()) else { return };
    let new = if small { SMALL } else { FULL };
    let wanted = new.to_physical::<i32>(window.scale_factor());
    window.set_inner_size(new);
    window.set_outer_position(PhysicalPosition::new(
        place.x + size.width as i32 - wanted.width,
        place.y + size.height as i32 - wanted.height,
    ));
}

fn round_corners(window: &Window) {
    use windows_sys::Win32::Graphics::Dwm::*;
    let round = DWMWCP_ROUND;
    // SAFETY: a live window and a value of the size stated. Older Windows ignores it.
    unsafe {
        DwmSetWindowAttribute(
            window.hwnd() as _,
            DWMWA_WINDOW_CORNER_PREFERENCE as u32,
            (&raw const round).cast(),
            size_of_val(&round) as u32,
        )
    };
}

fn icon() -> Option<Icon> {
    let image = image::load_from_memory(include_bytes!("../assets/icon.png")).ok()?.to_rgba8();
    let (w, h) = image.dimensions();
    Icon::from_rgba(image.into_raw(), w, h).ok()
}

/// The page with its two pictures inside, so it needs no files and no web address.
fn page() -> String {
    include_str!("../ui/index.html")
        .replace("{{mark}}", &format!("data:image/webp;base64,{}", BASE64_STANDARD.encode(include_bytes!("../assets/mark.webp"))))
        .replace("{{word}}", &format!("data:image/png;base64,{}", BASE64_STANDARD.encode(include_bytes!("../assets/word.png"))))
}

/// Hold to talk. During a task it stops the task, and during a call it ends the call.
fn talk_key(
    down: bool,
    ctl: &Control,
    recorder: &mut Option<voice::Recorder>,
    jobs: &Sender<Job>,
    levels: &EventLoopProxy<Ui>,
    show: &dyn Fn(Value),
) {
    if down && ctl.busy.load(SeqCst) {
        return ctl.halt();
    }
    if down && ctl.speaking() {
        show(json!({"hush":true}));
        if ctl.call.load(SeqCst) {
            return; // it listens again at once
        }
    }
    if down && ctl.call.load(SeqCst) {
        ctl.call.store(false, SeqCst);
    } else if down && recorder.is_none() {
        let levels = levels.clone();
        *recorder = Some(voice::Recorder::start(move |l| {
            let _ = levels.send_event(Ui::Show(json!({"level":l})));
        }));
        show(json!({"phase":"listening"}));
    } else if !down && let Some(r) = recorder.take() {
        let _ = jobs.send(Job::Heard(r.finish()));
    }
}
