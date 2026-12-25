#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]
//! The window, the talk shortcut, and the worker thread that does everything slow.
mod agent;
mod auth;
mod desktop;
mod instant;
mod model;
mod safety;
mod store;
mod voice;

use std::fs::{self, File};
use std::sync::Arc;
use std::sync::atomic::Ordering::SeqCst;
use std::sync::mpsc::{Receiver, Sender, channel};

use global_hotkey::hotkey::{Code, HotKey, Modifiers};
use global_hotkey::{GlobalHotKeyEvent, GlobalHotKeyManager, HotKeyState};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use tao::dpi::{LogicalSize, PhysicalPosition};
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder, EventLoopProxy};
use tao::window::WindowBuilder;
use wry::{NewWindowResponse, WebContext, WebViewBuilder};

use auth::Account;
use desktop::{Control, Desktop};
use model::Provider;

/// Shown to the person and registered with OpenAI at sign-in: keep it the same.
pub const APP_NAME: &str = "Mantra";
/// Names the data folder.
pub const APP_ID: &str = "mantra";
const KEY_FILE: &str = "deepseek.bin";

enum Ui {
    Show(Value),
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
    Run(String),
    Heard(Result<Vec<f32>, String>),
}

#[derive(Serialize, Deserialize, Default)]
#[serde(default)]
struct Prefs {
    provider: Provider,
    model: String,
    english: bool,
}

struct Worker {
    ctl: Arc<Control>,
    ui: EventLoopProxy<Ui>,
    account: Account,
    key: Option<String>,
    prefs: Prefs,
    models: Vec<(String, String)>,
}

impl Worker {
    fn show(&self, v: Value) {
        let _ = self.ui.send_event(Ui::Show(v));
    }

    fn state(&self) {
        self.show(json!({
            "app": APP_NAME, "provider": self.prefs.provider, "english": self.prefs.english,
            "signed_in": self.account.signed_in(), "email": self.account.email, "has_key": self.key.is_some(),
            "models": self.models, "model": self.prefs.model, "voice_ready": voice::ready(), "phase": "idle",
        }));
    }

    fn load_models(&mut self) -> Result<(), String> {
        let token = self.account.access_token()?;
        self.models = model::list(&token)?;
        if !self.models.iter().any(|m| m.0 == self.prefs.model) {
            self.prefs.model = self.models.first().ok_or("This plan offers no models.")?.0.clone();
        }
        Ok(())
    }

    fn save_prefs(&self) -> Result<(), String> {
        let text = serde_json::to_vec(&self.prefs).map_err(|e| e.to_string())?;
        fs::write(store::dir()?.join("prefs.json"), text).map_err(|e| e.to_string())
    }

    fn command(&mut self, text: &str) -> Result<(), String> {
        let text = text.trim();
        if text.is_empty() {
            return Err("nothing_heard".into());
        }
        self.show(json!({"log":{"who":"you","text":text},"phase":"working"}));
        let mut desk = Desktop::new(self.ctl.clone())?;
        if agent::offline(&mut desk, &self.ctl, text, &|v| self.show(v))? {
            self.show(json!({"log":{"who":"ai","text":"done_offline"}}));
            return Ok(());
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
        let answer = agent::run(&link, &mut desk, &self.ctl, text, &|v| self.show(v))?;
        self.show(json!({"log":{"who":"ai","text":answer}}));
        Ok(())
    }

    fn job(&mut self, job: Job) -> Result<(), String> {
        match job {
            Job::Hello => {
                self.state();
                if self.account.signed_in() && self.prefs.provider == Provider::ChatGpt {
                    self.load_models()?;
                }
            }
            Job::SignIn => {
                self.show(json!({"phase":"signing_in"}));
                self.account.sign_in(&self.ctl.stop)?;
                self.load_models()?;
            }
            Job::SignOut => {
                self.models.clear();
                self.account.sign_out()?;
            }
            Job::Key(key) => {
                let key = key.trim();
                store::write_secret(KEY_FILE, key.as_bytes())?;
                self.key = (!key.is_empty()).then(|| key.to_string());
            }
            Job::Set(name, value) => {
                match name.as_str() {
                    "provider" => self.prefs.provider = serde_json::from_value(json!(value)).map_err(|e| e.to_string())?,
                    "model" if self.models.iter().any(|m| m.0 == value) => self.prefs.model = value,
                    "language" => self.prefs.english = value == "en",
                    _ => return Ok(()),
                }
                self.save_prefs()?;
            }
            Job::InstallVoice => {
                self.show(json!({"phase":"downloading","progress":0}));
                let last = std::cell::Cell::new(0);
                voice::install(&self.ctl.stop, &|p| {
                    if last.replace(p) != p {
                        self.show(json!({"progress":p}));
                    }
                })?;
            }
            Job::Run(text) => self.command(&text)?,
            Job::Heard(samples) => {
                self.show(json!({"phase":"transcribing"}));
                let language = if self.prefs.english { "en" } else { "te" };
                let text = voice::transcribe(&samples?, language, &self.ctl.stop)?;
                self.command(&text)?;
            }
        }
        Ok(())
    }

    fn run(mut self, jobs: Receiver<Job>) {
        for job in jobs {
            self.ctl.begin();
            let result = self.job(job);
            self.ctl.end();
            if let Err(e) = result {
                self.show(json!({"log":{"who":"error","text":e}}));
            }
            self.state();
        }
    }
}

fn start_worker(ctl: Arc<Control>, ui: EventLoopProxy<Ui>, jobs: Receiver<Job>) -> Result<(), String> {
    let prefs = fs::read(store::dir()?.join("prefs.json")).ok().and_then(|b| serde_json::from_slice(&b).ok());
    let key = store::read_secret(KEY_FILE)?.and_then(|b| String::from_utf8(b).ok()).filter(|k| !k.is_empty());
    let worker =
        Worker { ctl, ui, account: Account::load()?, key, prefs: prefs.unwrap_or_default(), models: Vec::new() };
    std::thread::spawn(move || worker.run(jobs));
    Ok(())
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
    if lock.try_lock().is_err() {
        return Ok(());
    }
    let events = EventLoopBuilder::<Ui>::with_user_event().build();
    let ctl = Control::start();
    let (jobs, inbox) = channel::<Job>();
    start_worker(ctl.clone(), events.create_proxy(), inbox)?;

    let window = WindowBuilder::new()
        .with_title(format!("{APP_NAME} by NighaTech"))
        .with_inner_size(LogicalSize::new(400.0, 620.0))
        .with_min_inner_size(LogicalSize::new(320.0, 420.0))
        .with_always_on_top(true)
        .with_content_protection(true) // left out of screenshots, the agent's included
        .build(&events)?;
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
        .with_html(include_str!("../ui/index.html"))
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
            Event::UserEvent(Ui::HotKey(down)) => talk_key(down, &ctl, &mut recorder, &jobs, &show),
            Event::UserEvent(Ui::Ipc(text)) => {
                let v: Value = serde_json::from_str(&text).unwrap_or_default();
                let text = |k: &str| v[k].as_str().unwrap_or_default().to_string();
                let job = match v["do"].as_str().unwrap_or_default() {
                    "hello" => {
                        show(json!({"shortcut":talk}));
                        Job::Hello
                    }
                    "stop" => return ctl.halt(),
                    "answer" => return ctl.answer(v["id"].as_u64().unwrap_or(0), v["yes"] == true),
                    "talk" => return talk_key(v["down"] == true, &ctl, &mut recorder, &jobs, &show),
                    // Everything below would queue behind a running task and surprise the person later.
                    _ if ctl.busy.load(SeqCst) => return,
                    "sign_in" => Job::SignIn,
                    "sign_out" => Job::SignOut,
                    "key" => Job::Key(text("value")),
                    "set" => Job::Set(text("name"), text("value")),
                    "install_voice" => Job::InstallVoice,
                    "run" => Job::Run(text("text")),
                    _ => return,
                };
                let _ = jobs.send(job);
            }
            _ => {}
        }
    });
}

/// Hold to talk. Pressing it during a task stops the task instead.
fn talk_key(
    down: bool,
    ctl: &Control,
    recorder: &mut Option<voice::Recorder>,
    jobs: &Sender<Job>,
    show: &dyn Fn(Value),
) {
    if down && ctl.busy.load(SeqCst) {
        ctl.halt();
    } else if down && recorder.is_none() {
        if voice::ready() {
            *recorder = Some(voice::Recorder::start());
            show(json!({"phase":"listening"}));
        } else {
            show(json!({"log":{"who":"error","text":"need_voice"}}));
        }
    } else if !down && let Some(r) = recorder.take() {
        let _ = jobs.send(Job::Heard(r.finish()));
    }
}
