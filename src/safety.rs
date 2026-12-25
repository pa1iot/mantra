//! What the model may ask for, and which of it the person must approve first.
//! Pure logic: nothing here touches the desktop.
use serde_json::{Value, json};

#[derive(Debug, Clone, PartialEq)]
pub enum Action {
    Look,
    Wait(u64),
    Click { x: f64, y: f64, right: bool, double: bool, target: String },
    Scroll { x: f64, y: f64, amount: i32 },
    Type(String),
    Press(Vec<String>),
    OpenApp(String),
    OpenUrl(String),
}

/// What Windows reports about the place an action would land.
#[derive(Debug, Default, Clone, PartialEq)]
pub struct Place {
    pub name: String,
    pub password: bool,
    /// False when Windows could not say what is there.
    pub known: bool,
    pub exe: String,
}

/// Reasons are codes; the window translates them.
#[derive(Debug, PartialEq)]
pub enum Verdict {
    Allow,
    Ask(&'static str),
    Refuse(&'static str),
}

const RISKY: &[&str] = &[
    "delete", "remove", "trash", "erase", "discard", "clear", "empty", "send", "submit", "post", "publish",
    "share", "tweet", "buy", "purchase", "pay", "order", "checkout", "subscribe", "book", "transfer", "donate",
    "install", "uninstall", "run", "allow", "approve", "accept", "agree", "authorize", "grant", "permission",
    "permissions", "confirm", "continue", "yes", "ok", "logout", "signout", "reset", "format", "shutdown",
    "restart", "close", "quit", "exit", "overwrite", "replace",
];
const RISKY_PHRASES: &[&str] = &[
    "sign out", "log out", "shut down", "don't save", "don’t save", "place order", "పంపు", "పంపించు", "తొలగించు",
    "తీసివేయి", "చెల్లించు", "కొను", "ఆర్డర్", "పోస్ట్", "ప్రచురించు", "షేర్", "భాగస్వామ్యం", "అనుమతించు",
    "అంగీకరి", "నిర్ధారించు", "సరే", "అవును", "మూసివేయి", "ఇన్‌స్టాల్", "కొనసాగించు",
];
const SHELLS: &[&str] = &[
    "cmd", "powershell", "powershell_ise", "pwsh", "windowsterminal", "conhost", "openconsole", "bash", "wsl",
    "mintty", "regedit", "mmc",
];
const RISKY_APPS: &[&str] = &[
    "terminal", "powershell", "command prompt", "cmd", "registry", "regedit", "bash", "ubuntu", "wsl", "uninstall",
];
const SAFE_CHORDS: &[&str] = &[
    "ctrl+a", "ctrl+c", "ctrl+f", "ctrl+l", "ctrl+t", "ctrl+z", "ctrl+tab", "ctrl+shift+tab", "ctrl+home",
    "ctrl+end", "ctrl+plus", "ctrl+minus", "shift+tab", "alt+tab", "alt+left", "alt+right", "tab", "escape", "win",
    "up", "down", "left", "right", "home", "end", "pageup", "pagedown", "backspace", "shift+left", "shift+right",
    "shift+up", "shift+down", "shift+home", "shift+end", "f5", "win+d", "win+up", "win+down", "volumeup",
    "volumedown", "mute", "playpause",
];
pub const NAMED_KEYS: &[&str] = &[
    "enter", "tab", "escape", "space", "backspace", "delete", "up", "down", "left", "right", "home", "end",
    "pageup", "pagedown", "plus", "minus", "volumeup", "volumedown", "mute", "playpause",
];
const MODIFIERS: &[&str] = &["ctrl", "alt", "shift", "win"];

pub fn risky(label: &str) -> bool {
    let label = label.to_lowercase();
    RISKY_PHRASES.iter().any(|p| label.contains(p))
        || label.split(|c: char| !c.is_alphanumeric()).any(|w| RISKY.contains(&w))
}

pub fn review(action: &Action, place: &Place) -> Verdict {
    match action {
        Action::Look | Action::Wait(_) | Action::Scroll { .. } => Verdict::Allow,
        Action::Click { target, right, .. } => {
            if risky(target) || risky(&place.name) {
                Verdict::Ask("risky_click")
            } else if *right {
                Verdict::Allow // only opens a menu; choosing from it is a separate click
            } else if !place.known || (target.trim().is_empty() && place.name.trim().is_empty()) {
                Verdict::Ask("unknown_click")
            } else {
                Verdict::Allow
            }
        }
        Action::Type(text) => {
            if place.password {
                Verdict::Refuse("password")
            } else if !place.known {
                Verdict::Ask("unknown_field")
            } else if text.contains(['\n', '\t']) {
                Verdict::Ask("type_enter")
            } else if SHELLS.contains(&place.exe.as_str()) {
                Verdict::Ask("type_shell")
            } else {
                Verdict::Allow
            }
        }
        Action::Press(keys) => {
            let chord = keys.join("+");
            if place.password && !["tab", "shift+tab", "escape"].contains(&chord.as_str()) {
                Verdict::Refuse("password")
            } else if SAFE_CHORDS.contains(&chord.as_str()) {
                Verdict::Allow
            } else {
                Verdict::Ask("keys")
            }
        }
        Action::OpenApp(name) => {
            let name = name.to_lowercase();
            if RISKY_APPS.iter().any(|a| name.contains(a)) { Verdict::Ask("open_shell") } else { Verdict::Allow }
        }
        // A long address can carry private text from the screen to a website.
        Action::OpenUrl(url) => if url.len() > 200 { Verdict::Ask("long_url") } else { Verdict::Allow },
    }
}

pub fn parse(name: &str, args: &Value) -> Result<Action, String> {
    let text = |k: &str, max: usize| -> Result<String, String> {
        let s = args[k].as_str().ok_or(format!("{k} must be text"))?;
        if s.chars().count() > max { return Err(format!("{k} is longer than {max} characters")); }
        Ok(s.to_string())
    };
    let num = |k: &str| args[k].as_f64().filter(|n| n.is_finite()).ok_or(format!("{k} must be a number"));
    Ok(match name {
        "look" => Action::Look,
        "wait" => Action::Wait(num("ms")?.clamp(0.0, 5000.0) as u64),
        "click" => Action::Click {
            x: num("x")?,
            y: num("y")?,
            right: args["button"] == "right",
            double: args["double"] == true,
            target: text("target", 200)?,
        },
        "scroll" => Action::Scroll { x: num("x")?, y: num("y")?, amount: num("amount")?.clamp(-20.0, 20.0) as i32 },
        "type_text" => {
            let s = text("text", 4000)?.replace("\r\n", "\n");
            if s.is_empty() || s.chars().any(|c| c.is_control() && c != '\n' && c != '\t') {
                return Err("text is empty or has control characters".into());
            }
            Action::Type(s)
        }
        "press_keys" => Action::Press(chord(&text("keys", 40)?)?),
        "open_app" => Action::OpenApp(text("name", 100)?.trim().to_string()),
        "open_url" => {
            let url = url::Url::parse(&text("url", 2000)?).map_err(|e| e.to_string())?;
            if !matches!(url.scheme(), "http" | "https") || !url.username().is_empty() || url.password().is_some() {
                return Err("only plain http and https addresses can be opened".into());
            }
            Action::OpenUrl(url.into())
        }
        _ => return Err(format!("unknown tool {name}")),
    })
}

/// "Shift + Ctrl+t" -> ["ctrl", "shift", "t"]: one spelling, so the safe list cannot be dodged.
fn chord(keys: &str) -> Result<Vec<String>, String> {
    let mut mods = Vec::new();
    let mut key = None;
    for part in keys.to_lowercase().split('+').map(str::trim) {
        let part = match part {
            "control" => "ctrl",
            "windows" | "meta" | "cmd" | "super" => "win",
            "return" => "enter",
            "esc" => "escape",
            "del" => "delete",
            "page_up" => "pageup",
            "page_down" => "pagedown",
            p => p,
        };
        let function = part.strip_prefix('f').and_then(|n| n.parse::<u8>().ok()).is_some_and(|n| (1..=12).contains(&n));
        if MODIFIERS.contains(&part) {
            mods.push(part.to_string());
        } else if (function
            || NAMED_KEYS.contains(&part)
            || (part.len() == 1 && part.as_bytes()[0].is_ascii_alphanumeric()))
            && key.is_none()
        {
            key = Some(part.to_string());
        } else {
            return Err(format!("unknown keys {keys}"));
        }
    }
    mods.sort_by_key(|m| MODIFIERS.iter().position(|x| x == m));
    mods.dedup();
    mods.extend(key);
    if mods.is_empty() { Err("no keys".into()) } else { Ok(mods) }
}

pub fn tools() -> Value {
    let f = |name: &str, about: &str, props: Value| {
        let required: Vec<_> = props.as_object().unwrap().keys().cloned().collect();
        json!({"type":"function","name":name,"description":about,"parameters":{
            "type":"object","properties":props,"required":required,"additionalProperties":false}})
    };
    let (n, s) = (json!({"type":"number"}), json!({"type":"string"}));
    json!([{"type":"namespace","name":"desktop","description":"See and control the user's Windows desktop.","tools":[
        f("look", "Take a new screenshot.", json!({})),
        f("wait", "Wait up to 5000 ms, then take a screenshot.", json!({"ms":n})),
        f("click", "Click a point given in pixels of the latest screenshot. target is the visible label of the control.",
            json!({"x":n,"y":n,"button":{"type":"string","enum":["left","right"]},"double":{"type":"boolean"},"target":s})),
        f("scroll", "Scroll at a point. Positive amount scrolls down, negative up.", json!({"x":n,"y":n,"amount":n})),
        f("type_text", "Type into the field that has the keyboard focus. Does not press Enter.", json!({"text":s})),
        f("press_keys", "Press one key or chord, such as enter, ctrl+l or alt+tab.", json!({"keys":s})),
        f("open_app", "Open an installed app by its Start menu name.", json!({"name":s})),
        f("open_url", "Open a web address in the default browser.", json!({"url":s}))
    ]}])
}

#[cfg(test)]
mod tests {
    use super::*;

    fn at(name: &str) -> Place {
        Place { name: name.into(), known: true, ..Default::default() }
    }
    fn click(target: &str) -> Action {
        parse("click", &json!({"x":1,"y":2,"button":"left","double":false,"target":target})).unwrap()
    }
    fn press(keys: &str) -> Action {
        parse("press_keys", &json!({"keys":keys})).unwrap()
    }

    #[test]
    fn risky_clicks_ask_even_when_the_model_hides_the_name() {
        assert_eq!(review(&click("Search"), &at("Search box")), Verdict::Allow);
        assert_eq!(review(&click("blue icon"), &at("Delete file")), Verdict::Ask("risky_click"));
        assert_eq!(review(&click("Send"), &at("")), Verdict::Ask("risky_click"));
        assert_eq!(review(&click("పంపు"), &at("")), Verdict::Ask("risky_click"));
        assert_eq!(review(&click("icon"), &Place::default()), Verdict::Ask("unknown_click"));
        assert!(!risky("Facebook"));
    }

    #[test]
    fn typing_is_guarded() {
        let hello = Action::Type("hello".into());
        assert_eq!(review(&hello, &at("Message")), Verdict::Allow);
        assert_eq!(review(&hello, &Place { password: true, ..at("x") }), Verdict::Refuse("password"));
        assert_eq!(review(&hello, &Place { exe: "powershell".into(), ..at("x") }), Verdict::Ask("type_shell"));
        assert_eq!(review(&Action::Type("a\n".into()), &at("x")), Verdict::Ask("type_enter"));
        assert_eq!(review(&hello, &Place::default()), Verdict::Ask("unknown_field"));
    }

    #[test]
    fn only_listed_keys_skip_approval() {
        for keys in ["enter", "space", "delete", "alt+f4", "win+r", "ctrl+enter", "ctrl+w", "ctrl+v"] {
            assert_eq!(review(&press(keys), &at("x")), Verdict::Ask("keys"), "{keys}");
        }
        assert_eq!(press("Tab + Shift+Control"), press("ctrl+shift+tab"));
        assert_eq!(review(&press("Control+L"), &at("x")), Verdict::Allow);
        assert!(parse("press_keys", &json!({"keys":"a+b"})).is_err());
        assert!(parse("press_keys", &json!({"keys":""})).is_err());
    }

    #[test]
    fn addresses_and_apps() {
        for bad in ["file:///C:/x", "javascript:alert(1)", "https://a:b@example.com", "ms-settings:"] {
            assert!(parse("open_url", &json!({"url":bad})).is_err(), "{bad}");
        }
        let long = Action::OpenUrl(format!("https://example.com/?q={}", "x".repeat(300)));
        assert_eq!(review(&long, &at("")), Verdict::Ask("long_url"));
        assert_eq!(review(&Action::OpenApp("Windows PowerShell".into()), &at("")), Verdict::Ask("open_shell"));
        assert_eq!(review(&Action::OpenApp("Notepad".into()), &at("")), Verdict::Allow);
    }
}
