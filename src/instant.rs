//! Simple commands that need no AI: nothing leaves the computer and nothing is paid.
//! A command must match completely; anything longer or unclear is left to the AI.
use crate::safety::Action;

pub enum Instant {
    Do(Action),
    /// An app name to look up among the installed apps.
    Open(String),
    /// Positive is down.
    Scroll(i32),
}

const KEYS: &[(&str, &[&str])] = &[
    ("alt+left", &["go back", "back", "వెనక్కి వెళ్ళు", "వెనక్కి వెళ్లు", "వెనక్కి", "బ్యాక్"]),
    ("alt+right", &["go forward", "forward", "ముందుకు వెళ్ళు", "ముందుకు వెళ్లు"]),
    ("ctrl+t", &["new tab", "open new tab", "కొత్త ట్యాబ్", "కొత్త ట్యాబ్ తెరువు", "న్యూ ట్యాబ్"]),
    ("ctrl+a", &["select all", "అన్నీ సెలెక్ట్ చేయి", "సెలెక్ట్ ఆల్"]),
    ("ctrl+c", &["copy", "copy this", "కాపీ", "కాపీ చేయి", "ఇది కాపీ చేయి"]),
    ("ctrl+z", &["undo", "అన్డూ", "అన్‌డూ చేయి"]),
    ("f5", &["refresh", "reload", "రిఫ్రెష్", "రిఫ్రెష్ చేయి"]),
    ("alt+tab", &["switch window", "next window", "విండో మార్చు", "వేరే విండో"]),
    ("win", &["start menu", "open start menu", "స్టార్ట్ మెనూ", "స్టార్ట్ మెనూ తెరువు"]),
    ("ctrl+home", &["go to top", "scroll to top", "పైకి వెళ్ళు", "మొదటికి వెళ్ళు"]),
    ("ctrl+end", &["go to bottom", "scroll to bottom", "చివరికి వెళ్ళు"]),
];
const DOWN: &[&str] = &[
    "scroll down", "page down", "కిందికి స్క్రోల్ చేయి", "కిందకి స్క్రోల్ చేయి", "కిందికి స్క్రోల్", "కిందకు స్క్రోల్ చేయి",
    "కిందికి జరుపు", "స్క్రోల్ డౌన్", "స్క్రోల్ చేయి",
];
const UP: &[&str] = &["scroll up", "page up", "పైకి స్క్రోల్ చేయి", "పైకి స్క్రోల్", "పైకి జరుపు", "స్క్రోల్ అప్"];
const OPEN_BEFORE: &[&str] = &["open ", "start ", "launch ", "ఓపెన్ "];
const OPEN_AFTER: &[&str] = &[
    " తెరువు", " తెరవు", " తెరవండి", " తెరువండి", " ఓపెన్ చేయి", " ఓపెన్ చెయ్యి", " ఓపెన్ చెయ్", " ఓపెన్ చేయండి", " ఓపెన్",
    " open cheyi", " open",
];
const SITES: &[(&str, &[&str])] = &[
    ("https://www.youtube.com/", &["youtube", "యూట్యూబ్"]),
    ("https://www.google.com/", &["google", "గూగుల్"]),
    ("https://mail.google.com/", &["gmail", "జీమెయిల్", "జిమెయిల్"]),
];
/// Telugu spellings of Start menu names.
const APPS: &[(&str, &[&str])] = &[
    ("notepad", &["నోట్‌ప్యాడ్", "నోట్ ప్యాడ్", "note pad"]),
    ("calculator", &["కాలిక్యులేటర్", "క్యాలిక్యులేటర్", "కాల్కులేటర్"]),
    ("google chrome", &["chrome", "క్రోమ్", "గూగుల్ క్రోమ్"]),
    ("microsoft edge", &["edge", "ఎడ్జ్"]),
    ("settings", &["సెట్టింగ్స్", "సెట్టింగులు"]),
    ("file explorer", &["explorer", "files", "ఫైల్స్", "ఫైల్ ఎక్స్‌ప్లోరర్"]),
    ("paint", &["పెయింట్"]),
    ("word", &["వర్డ్"]),
    ("excel", &["ఎక్సెల్"]),
    ("camera", &["కెమెరా"]),
    ("whatsapp", &["వాట్సాప్", "వాట్సప్"]),
];

/// One spelling for comparison: lower case, no punctuation, and no difference between long and
/// short vowels, which speech recognition often mixes up.
fn plain(text: &str) -> String {
    let same: String = text
        .to_lowercase()
        .chars()
        .filter(|c| !matches!(c, '\u{200c}' | '\u{200d}'))
        .map(|c| match c {
            'ే' => 'ె',
            'ో' => 'ొ',
            'ీ' => 'ి',
            'ూ' => 'ు',
            'ఏ' => 'ఎ',
            'ఓ' => 'ఒ',
            'ఈ' => 'ఇ',
            'ఊ' => 'ఉ',
            '.' | ',' | '!' | '?' | '।' | '"' => ' ',
            c => c,
        })
        .collect();
    same.split_whitespace().collect::<Vec<_>>().join(" ")
}

pub fn parse(text: &str) -> Option<Instant> {
    let said = plain(text);
    let said = said.strip_prefix("please ").unwrap_or(&said);
    let is = |phrases: &[&str]| phrases.iter().any(|p| plain(p) == said);
    if let Some((keys, _)) = KEYS.iter().find(|(_, p)| is(p)) {
        return Some(Instant::Do(Action::Press(keys.split('+').map(String::from).collect())));
    }
    if is(DOWN) {
        return Some(Instant::Scroll(5));
    }
    if is(UP) {
        return Some(Instant::Scroll(-5));
    }
    let name = OPEN_BEFORE
        .iter()
        .find_map(|p| said.strip_prefix(&format!("{} ", plain(p))))
        .or_else(|| OPEN_AFTER.iter().find_map(|p| said.strip_suffix(&format!(" {}", plain(p)))))?;
    let known = |list: &[(&'static str, &[&str])]| {
        list.iter().find(|(n, p)| *n == name || p.iter().any(|p| plain(p) == name)).map(|(n, _)| *n)
    };
    if let Some(url) = known(SITES) {
        return Some(Instant::Do(Action::OpenUrl(url.into())));
    }
    Some(Instant::Open(known(APPS).unwrap_or(name).to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn opens(text: &str) -> Option<String> {
        match parse(text) {
            Some(Instant::Open(name)) => Some(name),
            _ => None,
        }
    }

    #[test]
    fn telugu_and_english_commands() {
        assert_eq!(opens("Open Notepad.").as_deref(), Some("notepad"));
        assert_eq!(opens("నోట్‌ప్యాడ్ తెరువు").as_deref(), Some("notepad"));
        assert_eq!(opens("నోట్ ప్యాడ్ ఓపెన్ చేయి").as_deref(), Some("notepad"));
        // As heard: long vowels instead of short ones.
        assert_eq!(opens("క్రోమ్ తేరువు").as_deref(), Some("google chrome"));
        assert!(matches!(parse("కిందికి స్క్రోల్ చేయి"), Some(Instant::Scroll(5))));
        assert!(matches!(parse("Scroll up"), Some(Instant::Scroll(-5))));
        assert!(matches!(parse("యూట్యూబ్ తెరువు"), Some(Instant::Do(Action::OpenUrl(_)))));
        assert!(matches!(parse("Go back"), Some(Instant::Do(Action::Press(_)))));
    }

    #[test]
    fn longer_requests_go_to_the_ai() {
        assert!(parse("What is on my screen?").is_none());
        assert!(parse("scroll down and click the first link").is_none());
        assert!(parse("నోట్‌ప్యాడ్ తెరిచి నమస్తే అని రాయి").is_none());
        // Not an app name, so the installed-app lookup sends it to the AI.
        assert_eq!(opens("open notepad and write hello").as_deref(), Some("notepad and write hello"));
    }

    #[test]
    fn every_shortcut_is_valid_and_needs_no_approval() {
        use crate::safety::{Place, Verdict, parse as tool, review};
        for (keys, _) in KEYS {
            let action = tool("press_keys", &serde_json::json!({"keys":keys})).unwrap();
            assert_eq!(review(&action, &Place { known: true, ..Default::default() }), Verdict::Allow, "{keys}");
        }
    }
}
