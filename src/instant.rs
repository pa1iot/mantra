//! Simple commands that need no AI: nothing leaves the computer and nothing is paid.
//! A command must match completely; anything longer or unclear is left to the AI.
use crate::safety::Action;

#[derive(Debug, PartialEq)]
pub enum Instant {
    Do(Action),
    /// The same keys several times.
    Keys(&'static str, usize),
    /// An app name to look up among the installed apps.
    Open(String),
    /// The visible name of a button or link in the active window.
    Click(String),
    /// Click where the mouse already is.
    ClickHere { right: bool, double: bool },
    /// Move the mouse, in pixels.
    Mouse(f64, f64),
    /// Positive is down.
    Scroll(i32),
    Time,
    Date,
    Help,
    /// End the hands-free call.
    Bye,
}

const KEYS: &[(&str, usize, &[&str])] = &[
    ("alt+left", 1, &[
        "go back", "back", "వెనక్కి వెళ్ళు", "వెనక్కి వెళ్లు", "వెనక్కి", "బ్యాక్", "previous page",
        "go to the previous page", "take me to the previous page", "ముందు పేజీకి తిరిగి వెళ్ళు",
        "ఇంతకుముందు పేజీకి వెళ్ళు", "ఇంతకుముందు ఉన్న పేజీ చూపించు", "వెనక్కి రా",
    ]),
    ("alt+right", 1, &[
        "go forward", "forward", "ముందుకు వెళ్ళు", "ముందుకు వెళ్లు", "next page", "go to the next page",
        "తర్వాతి పేజీకి వెళ్ళు", "తర్వాత పేజీ చూపించు",
    ]),
    ("ctrl+t", 1, &[
        "new tab", "open new tab", "open a new tab", "కొత్త ట్యాబ్", "కొత్త ట్యాబ్ తెరువు", "న్యూ ట్యాబ్",
        "another tab", "give me another tab", "ఇంకో ట్యాబ్", "ఇంకో ట్యాబ్ కావాలి", "ఇంకో ట్యాబ్ తెరువు",
        "కొత్త ట్యాబ్ ఓపెన్ చేయి", "కొత్త ట్యాబ్ ఒకటి ఓపెన్ చేయి",
    ]),
    ("ctrl+a", 1, &[
        "select all", "అన్నీ సెలెక్ట్ చేయి", "సెలెక్ట్ ఆల్", "select everything", "highlight everything",
        "మొత్తం సెలెక్ట్ చేయి", "అంతా సెలెక్ట్ చేయి", "అంతా ఎంచుకో",
    ]),
    ("ctrl+c", 1, &[
        "copy", "copy this", "కాపీ", "కాపీ చేయి", "ఇది కాపీ చేయి", "copy that", "copy this text",
        "make a copy of this text", "దీన్ని కాపీ చేయి", "దీన్ని కాపీ చేసుకో", "ఈ టెక్స్ట్ కాపీ చేయి",
        "ఈ టెక్స్ట్ కాపీ కొట్టు",
    ]),
    ("ctrl+z", 1, &[
        "undo", "అన్డూ", "అన్‌డూ చేయి", "undo that", "undo my last change", "revert my last change",
        "ఇప్పుడు చేసింది రద్దు చేయి", "చివరి మార్పు రద్దు చేయి", "చివరి మార్పు వెనక్కి తీసుకో",
    ]),
    ("f5", 1, &[
        "refresh", "reload", "రిఫ్రెష్", "రిఫ్రెష్ చేయి", "refresh the page", "reload the page",
        "load this page again", "పేజీ రిఫ్రెష్ చేయి", "పేజీ మళ్ళీ లోడ్ చేయి", "ఈ పేజీని తాజా చేయి",
    ]),
    ("alt+tab", 1, &[
        "switch window", "next window", "విండో మార్చు", "వేరే విండో", "other window", "go to the other window",
        "ఇంకో విండో", "ఇంకో విండోకి వెళ్ళు", "పక్క విండో చూపించు",
    ]),
    ("win", 1, &[
        "start menu", "open start menu", "స్టార్ట్ మెనూ", "స్టార్ట్ మెనూ తెరువు", "windows menu",
        "show me the windows menu", "స్టార్ట్ మెనూ చూపించు", "విండోస్ మెనూ చూపించు", "స్టార్ట్ బటన్ నొక్కు",
    ]),
    ("win+d", 1, &[
        "show desktop", "డెస్క్‌టాప్ చూపించు", "డెస్క్‌టాప్", "go to the desktop", "take me to the desktop",
        "డెస్క్‌టాప్‌కి వెళ్ళు", "అన్ని విండోలు దాచు",
    ]),
    ("win+down", 1, &[
        "minimize", "minimise", "minimize window", "మినిమైజ్ చేయి", "విండో చిన్నది చేయి", "hide this window",
        "hide this window for now", "make this window small", "ఈ విండోని దాచు", "ఈ విండోని కిందికి దాచు",
        "విండో మినిమైజ్ చేయి", "ఈ విండో చిన్నది చేయి",
    ]),
    ("win+up", 1, &[
        "maximize", "maximise", "maximize window", "మాగ్జిమైజ్ చేయి", "విండో పెద్దది చేయి", "make this window big",
        "make this window full size", "విండో మాగ్జిమైజ్ చేయి", "విండోని ఫుల్ స్క్రీన్ చేయి", "ఈ విండో పెద్దది చేయి",
        "ఈ విండో పూర్తిగా పెద్దగా చూపించు",
    ]),
    ("alt+f4", 1, &[
        "close window", "close this", "close this window", "విండో మూసేయి", "ఇది మూసేయి", "విండో క్లోజ్ చేయి",
        "shut this window", "ఈ విండో మూసేయి", "ఈ విండోని క్లోజ్ చేయి", "ఇది క్లోజ్ చేయి",
    ]),
    ("ctrl+home", 1, &[
        "go to top", "scroll to top", "పైకి వెళ్ళు", "మొదటికి వెళ్ళు", "top of the page",
        "go to the top of the page", "jump to the start of the page", "పేజీ మొదటికి వెళ్ళు",
        "పేజీ మొదటికి తీసుకెళ్ళు", "అన్నిటికంటే పైకి వెళ్ళు",
    ]),
    ("ctrl+end", 1, &[
        "go to bottom", "scroll to bottom", "చివరికి వెళ్ళు", "bottom of the page", "go to the bottom of the page",
        "jump to the end of the page", "పేజీ చివరికి వెళ్ళు", "పేజీ చివరకు తీసుకెళ్ళు", "అన్నిటికంటే కిందికి వెళ్ళు",
    ]),
    ("volumeup", 5, &[
        "volume up", "increase volume", "వాల్యూమ్ పెంచు", "సౌండ్ పెంచు", "శబ్దం పెంచు", "louder", "make it louder",
        "turn it up", "turn up the volume", "సౌండ్ ఎక్కువ చేయి", "సౌండ్ ఇంకొంచెం ఎక్కువ చేయి", "కొంచెం సౌండ్ పెంచు",
        "సౌండ్ ఇంకా పెంచు", "నాకు వినపడట్లేదు",
    ]),
    ("volumedown", 5, &[
        "volume down", "decrease volume", "వాల్యూమ్ తగ్గించు", "సౌండ్ తగ్గించు", "శబ్దం తగ్గించు", "quieter",
        "make it quieter", "turn it down", "turn down the volume", "సౌండ్ తక్కువ చేయి", "సౌండ్ కొంచెం తక్కువ చేయి",
        "కొంచెం సౌండ్ తగ్గించు", "సౌండ్ ఇంకా తగ్గించు",
    ]),
    ("mute", 1, &[
        "mute", "unmute", "మ్యూట్", "మ్యూట్ చేయి", "సౌండ్ ఆపు", "turn the sound off", "turn off the sound",
        "సౌండ్ బంద్ చేయి", "సౌండ్ పూర్తిగా బంద్ చేయి", "శబ్దం ఆపు", "శబ్దం రాకుండా చేయి",
    ]),
    ("playpause", 1, &[
        "play", "pause", "పాట ఆపు", "ప్లే చేయి", "పాజ్ చేయి", "వీడియో ఆపు", "pause the video", "play the video",
        "resume the video", "pause the song", "stop the music", "పాట కాసేపు ఆపు", "వీడియో కాసేపు ఆపు",
        "వీడియో ప్లే చేయి", "పాట ప్లే చేయి", "వీడియో మళ్ళీ మొదలుపెట్టు",
    ]),
];
const DOWN: &[&str] = &[
    "scroll down", "page down", "కిందికి స్క్రోల్ చేయి", "కిందకి స్క్రోల్ చేయి", "కిందికి స్క్రోల్",
    "కిందకు స్క్రోల్ చేయి", "కిందికి స్కౌల్ చేయి", "కిందికి జరుపు", "స్క్రోల్ డౌన్", "స్క్రోల్ చేయి",
    "scroll down a little", "go down", "go down a little", "move the page down", "కొంచెం కిందికి వెళ్ళు",
    "కిందికి వెళ్ళు", "కొంచెం కిందికి జరుపు", "ఇంకా కిందికి", "కింద ఏముందో చూపించు", "ఇంకా కింద ఏముందో చూపించు",
];
const UP: &[&str] = &[
    "scroll up", "page up", "పైకి స్క్రోల్ చేయి", "పైకి స్క్రోల్", "పైకి స్కౌల్ చేయి", "పైకి జరుపు", "స్క్రోల్ అప్",
    "scroll up a little", "go up", "go up a little", "move the page up", "move the page up a little",
    "కొంచెం పైకి వెళ్ళు", "కొంచెం పైకి జరుపు", "ఇంకా పైకి", "పైన ఏముందో చూపించు",
];
const MOUSE: &[((f64, f64), &[&str])] = &[
    ((0.0, -150.0), &["mouse up", "move mouse up", "మౌస్ పైకి", "మౌస్ పైకి జరుపు"]),
    ((0.0, 150.0), &["mouse down", "move mouse down", "మౌస్ కిందికి", "మౌస్ కిందికి జరుపు"]),
    ((-150.0, 0.0), &["mouse left", "move mouse left", "మౌస్ ఎడమకి", "మౌస్ ఎడమకు", "మౌస్ ఎడమకి జరుపు"]),
    ((150.0, 0.0), &["mouse right", "move mouse right", "మౌస్ కుడికి", "మౌస్ కుడి వైపుకు", "మౌస్ కుడికి జరుపు"]),
];
const CLICK: &[&str] = &[
    "click", "click here", "క్లిక్", "క్లిక్ చేయి", "ఇక్కడ నొక్కు", "నొక్కు", "press here", "ఇక్కడ క్లిక్ చేయి",
    "ఇక్కడే ఒకసారి క్లిక్ కొట్టు",
];
const DOUBLE: &[&str] = &[
    "double click", "డబుల్ క్లిక్", "డబుల్ క్లిక్ చేయి", "click twice", "click two times",
    "రెండు సార్లు క్లిక్ చేయి", "ఇక్కడ రెండు సార్లు క్లిక్ చేయి",
];
const RIGHT: &[&str] = &[
    "right click", "రైట్ క్లిక్", "రైట్ క్లిక్ చేయి", "click with the right button", "కుడి క్లిక్ చేయి",
    "కుడి బటన్ క్లిక్ చేయి",
];
const BYE: &[&str] = &[
    "bye", "goodbye", "end call", "hang up", "stop listening", "బై", "కాల్ ఆపు", "కాల్ ముగించు", "కాల్ కట్ చేయి",
    "ఇక చాలు", "that's all", "talk to you later", "ఇక ఉంటాను", "మళ్ళీ మాట్లాడదాం", "కాల్ పెట్టేయ్",
    "సరే కాల్ పెట్టేయ్",
];
const TIME: &[&str] = &[
    "time", "what time is it", "what is the time", "టైం ఎంత", "టైమ్ ఎంత", "టైన్ ఎంత", "టైండ్ ఎంత", "సమయం ఎంత",
    "టైం ఎంత అయింది", "ఇప్పుడు టైం ఎంత", "what's the time", "tell me the time", "tell me the current time",
    "ఎన్ని గంటలయింది", "ఇప్పుడు ఎన్ని గంటలయింది", "గంట ఎంత", "గంట ఎంత అయ్యింది", "టైం చెప్పు", "సమయం చెప్పు",
];
const DATE: &[&str] = &[
    "date", "what is the date", "what is today's date", "ఈరోజు తేదీ", "ఈ రోజు తేదీ", "ఈరోజు తేదీ ఎంత",
    "ఈ రోజు తేదీ ఎంత", "తేదీ ఎంత", "what's the date", "today's date", "what day is it", "what day is it today",
    "ఇవాళ తేదీ ఎంత", "ఇవాళ ఎన్నో తారీఖు", "ఈ రోజు ఎన్నో తారీఖు", "ఈ రోజు డేట్ చెప్పు", "ఈ రోజు ఏ వారం",
    "ఇవాళ ఏ రోజు",
];
const HELP: &[&str] = &[
    "help", "what can you do", "సహాయం", "హెల్ప్", "నువ్వు ఏం చేయగలవు", "ఏం చేయగలవు", "నువ్వేం చేయగలవు",
    "what are you able to do", "what can i say", "నీకు ఏమేం వచ్చు", "నువ్వు ఏమేం చేయగలవు",
    "నీతో ఏమేం పనులు చేయించుకోవచ్చు",
];

const OPEN_BEFORE: &[&str] = &["open", "start", "launch", "ఓపెన్"];
const OPEN_AFTER: &[&str] = &[
    "తెరువు", "తెరవు", "తెరవండి", "తెరువండి", "ఓపెన్ చేయి", "ఓపెన్ చెయ్యి", "ఓపెన్ చెయ్", "ఓపెన్ చేయండి", "ఓపెన్ చే", "ఓపెన్", "open",
];
const YOUTUBE_BEFORE: &[&str] = &["search youtube for", "youtube search", "యూట్యూబ్ లో", "యూట్యూబ్లో"];
const YOUTUBE_AFTER: &[&str] = &["వెతుకు", "సెర్చ్ చేయి", "ప్లే చేయి", "పెట్టు", "చూపించు"];
const SEARCH_BEFORE: &[&str] = &["search google for", "search for", "google search"];
const SEARCH_AFTER: &[&str] = &[
    "గూగుల్లో వెతుకు", "గూగుల్ లో వెతుకు", "గూగుల్లో సెర్చ్ చేయి", "గురించి వెతుకు", "అని వెతుకు",
];
const TYPE_BEFORE: &[&str] = &["type", "టైప్ చేయి"];
const TYPE_AFTER: &[&str] = &["అని టైప్ చేయి", "అని రాయి", "అని రాయండి", "టైప్ చేయి"];
const CLICK_BEFORE: &[&str] = &["click on", "click", "press"];
const CLICK_AFTER: &[&str] = &["మీద నొక్కు", "నొక్కు", "నొక్కండి", "క్లిక్ చేయి", "మీద క్లిక్ చేయి", "బటన్ నొక్కు"];
/// Two requests in one: only the AI can take them apart.
const JOINED: &[&str] = &["and", "then", "after", "తర్వాత", "మరియు", "తెరిచి", "చేసి", "వెళ్ళి", "వెళ్లి"];

const SITES: &[(&str, &[&str])] = &[
    ("https://www.youtube.com/", &["youtube", "యూట్యూబ్"]),
    ("https://www.google.com/", &["google", "గూగుల్"]),
    ("https://mail.google.com/", &["gmail", "జీమెయిల్", "జిమెయిల్"]),
];
/// Telugu spellings of Start menu names.
const APPS: &[(&str, &[&str])] = &[
    ("notepad", &["నోట్‌ప్యాడ్", "నోట్ ప్యాడ్", "నోట్‌పాడ్", "నోట్ పాడ్", "note pad"]),
    ("calculator", &["కాలిక్యులేటర్", "క్యాలిక్యులేటర్", "కాల్కులేటర్", "కాలికి లేటర్", "క్యాలుక్యులేటర్"]),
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

/// The ways to say "do it", with the vowels already short. All mean the same as the first.
const DO_IT: &[&str] = &["చెయి", "చెయ్యి", "చెయ్", "చెయండి", "చెయ్యండి", "చెయవా", "చెయ్యవా", "చెసెయి", "చెసెయ్", "చెసెయండి"];

/// One spelling for comparison: lower case, no punctuation, and no difference between long and
/// short vowels, which speech recognition often mixes up.
pub fn plain(text: &str) -> String {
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
    same.split_whitespace().map(|w| if DO_IT.contains(&w) { "చెయి" } else { w }).collect::<Vec<_>>().join(" ")
}

/// What is left of the words when they start (or end) with one of the phrases, as it was said.
fn rest(words: &[&str], phrases: &[&str], at_end: bool) -> Option<String> {
    phrases.iter().find_map(|p| {
        let p = plain(p);
        let n = p.split(' ').count();
        let split = if at_end { words.len().checked_sub(n)? } else { n };
        let (a, b) = words.split_at_checked(split)?;
        let (phrase, left) = if at_end { (b, a) } else { (a, b) };
        (!left.is_empty() && same(&plain(&phrase.join(" ")), &p)).then(|| left.join(" "))
    })
}

/// The same phrase, or in Telugu nearly the same: the speech model may miss a letter or two.
fn same(said: &str, phrase: &str) -> bool {
    let phrase = plain(phrase);
    if said == phrase {
        return true;
    }
    if said.contains("ఎక్కువ") != phrase.contains("ఎక్కువ") {
        return false; // "more" and "less" are one letter apart
    }
    let (a, b): (Vec<char>, Vec<char>) = (said.chars().collect(), phrase.chars().collect());
    let allowed = (b.len() / 5).min(2);
    let telugu = |t: &[char]| t.iter().all(|c| *c == ' ' || ('\u{c00}'..='\u{c7f}').contains(c));
    telugu(&a) && telugu(&b) && a.len().abs_diff(b.len()) <= allowed && distance(&a, &b) <= allowed
}

/// How many letters must be added, dropped or changed to turn one into the other.
fn distance(a: &[char], b: &[char]) -> usize {
    let mut row: Vec<usize> = (0..=b.len()).collect();
    for (i, x) in a.iter().enumerate() {
        let mut corner = row[0];
        row[0] = i + 1;
        for (j, y) in b.iter().enumerate() {
            let change = corner + usize::from(x != y);
            corner = row[j + 1];
            row[j + 1] = change.min(corner + 1).min(row[j] + 1);
        }
    }
    row[b.len()]
}

fn trimmed(words: &str) -> String {
    words.trim_matches(|c: char| ".,?!".contains(c)).to_string()
}

fn website(base: &str, field: &str, words: &str) -> Instant {
    let url = url::Url::parse_with_params(base, [(field, trimmed(words))]).expect("fixed address");
    Instant::Do(Action::OpenUrl(url.into()))
}

pub fn parse(text: &str) -> Option<Instant> {
    let mut words: Vec<&str> = text.split_whitespace().collect();
    if words.first().is_some_and(|w| ["please", "mantra", "మంత్ర"].contains(&plain(w).as_str())) {
        words.remove(0);
    }
    if words.last().is_some_and(|w| ["please", "ప్లిజ్"].contains(&plain(w).as_str())) {
        words.pop();
    }
    let said = plain(&words.join(" "));
    let is = |phrases: &[&str]| phrases.iter().any(|p| same(&said, p));
    if let Some(((x, y), _)) = MOUSE.iter().find(|(_, p)| is(p)) {
        return Some(Instant::Mouse(*x, *y));
    }
    if let Some((keys, times, _)) = KEYS.iter().find(|(_, _, p)| is(p)) {
        return Some(Instant::Keys(keys, *times));
    }
    for (phrases, command) in [
        (DOWN, Instant::Scroll(5)),
        (UP, Instant::Scroll(-5)),
        (TIME, Instant::Time),
        (DATE, Instant::Date),
        (HELP, Instant::Help),
        (BYE, Instant::Bye),
        (CLICK, Instant::ClickHere { right: false, double: false }),
        (DOUBLE, Instant::ClickHere { right: false, double: true }),
        (RIGHT, Instant::ClickHere { right: true, double: false }),
    ] {
        if is(phrases) {
            return Some(command);
        }
    }
    let joined = said.split(' ').any(|w| JOINED.iter().any(|j| plain(j) == w));
    if joined {
        return None;
    }
    let either = |before: &[&str], after: &[&str]| rest(&words, before, false).or_else(|| rest(&words, after, true));
    if let Some(name) = either(OPEN_BEFORE, OPEN_AFTER) {
        let name = plain(&name);
        let known = |list: &[(&'static str, &[&str])]| {
            list.iter().find(|(n, p)| *n == name || p.iter().any(|p| same(&name, p))).map(|(n, _)| *n)
        };
        if let Some(url) = known(SITES) {
            return Some(Instant::Do(Action::OpenUrl(url.into())));
        }
        return Some(Instant::Open(known(APPS).map(String::from).unwrap_or(name)));
    }
    if let Some(what) = rest(&words, YOUTUBE_BEFORE, false) {
        let what = rest(&what.split_whitespace().collect::<Vec<_>>(), YOUTUBE_AFTER, true).unwrap_or(what);
        return Some(website("https://www.youtube.com/results", "search_query", &what));
    }
    if let Some(what) = either(SEARCH_BEFORE, SEARCH_AFTER) {
        return Some(website("https://www.google.com/search", "q", &what));
    }
    if let Some(what) = either(TYPE_BEFORE, TYPE_AFTER) {
        return Some(Instant::Do(Action::Type(what.trim_end_matches('.').to_string())));
    }
    either(CLICK_BEFORE, CLICK_AFTER).map(|name| Instant::Click(trimmed(&name)))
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
        assert_eq!(opens("మంత్ర, నోట్ ప్యాడ్ ఓపెన్ చేయి").as_deref(), Some("notepad"));
        // As heard: long vowels instead of short ones.
        assert_eq!(opens("క్రోమ్ తేరువు").as_deref(), Some("google chrome"));
        assert_eq!(parse("కిందికి స్క్రోల్ చేయి"), Some(Instant::Scroll(5)));
        assert_eq!(parse("Scroll up"), Some(Instant::Scroll(-5)));
        assert_eq!(parse("Go back"), Some(Instant::Keys("alt+left", 1)));
        assert_eq!(parse("వాల్యూమ్ పెంచు"), Some(Instant::Keys("volumeup", 5)));
        assert_eq!(parse("టైం ఎంత?"), Some(Instant::Time));
        assert_eq!(parse("Save నొక్కు"), Some(Instant::Click("Save".into())));
        assert_eq!(parse("Type Hello World"), Some(Instant::Do(Action::Type("Hello World".into()))));
        assert_eq!(parse("నమస్తే అని టైప్ చేయి"), Some(Instant::Do(Action::Type("నమస్తే".into()))));
    }

    /// Real output of the speech model for clear Telugu speech.
    #[test]
    fn small_hearing_mistakes_are_forgiven() {
        assert_eq!(opens("నోట్ పాడు తెరువు").as_deref(), Some("notepad"));
        assert_eq!(opens("కాలకి లేటరు ఓపెన్ చేయి").as_deref(), Some("calculator"));
        assert_eq!(parse("టైని ఎంత"), Some(Instant::Time));
        assert_eq!(opens("క్రోమ్ తెరుగు").as_deref(), Some("google chrome"));
        assert_eq!(parse("కిందికి స్కోల్ చేయి"), Some(Instant::Scroll(5)));
        assert_eq!(parse("వాల్యూము పెంచు"), Some(Instant::Keys("volumeup", 5)));
        assert_eq!(parse("వాల్యూమ్ తగ్గించు"), Some(Instant::Keys("volumedown", 5)));
        assert_eq!(parse("మౌస్ కుడికి"), Some(Instant::Mouse(150.0, 0.0)));
        assert_eq!(parse("కాల్ ఆపు"), Some(Instant::Bye));
    }

    #[test]
    fn everyday_wordings_work() {
        for (text, keys, times) in [
            ("సౌండ్ ఇంకొంచెం ఎక్కువ చెయ్యవా", "volumeup", 5),
            ("make it quieter", "volumedown", 5),
            ("శబ్దం రాకుండా చేయండి", "mute", 1),
            ("విండో మినిమైజ్ చెయ్యి ప్లీజ్", "win+down", 1),
            ("Load this page again, please.", "f5", 1),
            ("ఇంతకుముందు పేజీకి వెళ్ళు", "alt+left", 1),
            ("డెస్క్‌టాప్‌కి వెళ్ళు", "win+d", 1),
        ] {
            assert_eq!(parse(text), Some(Instant::Keys(keys, times)), "{text}");
        }
        assert_eq!(parse("కొంచెం పైకి వెళ్ళు"), Some(Instant::Scroll(-5)));
        assert_eq!(parse("కొంచెం కిందికి వెళ్ళు"), Some(Instant::Scroll(5)));
        assert_eq!(parse("ఇప్పుడు ఎన్ని గంటలయింది?"), Some(Instant::Time));
        assert_eq!(parse("ఇవాళ ఎన్నో తారీఖు"), Some(Instant::Date));
        assert_eq!(opens("నోట్‌ప్యాడ్ ఓపెన్ చెయ్యవా").as_deref(), Some("notepad"));
        // Close to a command, but something else.
        for text in ["బ్రైట్‌నెస్ పెంచు", "వైఫై ఆపు", "పేస్ట్ చేయి", "ఈ ఫైల్ డిలీట్ చేయి", "turn off the wifi", "delete this file"] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    /// Forgiving mistakes must never turn one command into another.
    #[test]
    fn different_commands_stay_different() {
        let groups: Vec<(String, &[&str])> = (KEYS.iter().map(|(k, _, p)| (k.to_string(), *p)))
            .chain(MOUSE.iter().map(|(m, p)| (format!("{m:?}"), *p)))
            .chain([(DOWN, "down"), (UP, "up"), (TIME, "time"), (DATE, "date"), (HELP, "help"), (BYE, "bye")].map(|(p, n)| (n.to_string(), p)))
            .chain([(CLICK, "click"), (DOUBLE, "double"), (RIGHT, "right")].map(|(p, n)| (n.to_string(), p)))
            .collect();
        for (name, phrases) in &groups {
            for (other, others) in &groups {
                for (a, b) in phrases.iter().flat_map(|a| others.iter().map(move |b| (a, b))) {
                    assert!(name == other || !same(&plain(a), b), "{a} / {b}");
                }
            }
        }
    }

    #[test]
    fn searches_open_the_right_site() {
        let url = |text: &str| match parse(text) {
            Some(Instant::Do(Action::OpenUrl(url))) => url,
            other => panic!("{text}: {other:?}"),
        };
        assert_eq!(url("యూట్యూబ్ తెరువు"), "https://www.youtube.com/");
        assert!(url("search for weather in Hyderabad?").starts_with("https://www.google.com/search?"));
        assert!(url("search for weather in Hyderabad?").ends_with("q=weather+in+Hyderabad"));
        assert!(url("వాతావరణం గురించి వెతుకు").starts_with("https://www.google.com/search?"));
        assert!(url("యూట్యూబ్లో తెలుగు పాటలు వెతుకు").starts_with("https://www.youtube.com/results?"));
        assert_eq!(url("యూట్యూబ్లో తెలుగు పాటలు వెతుకు"), url("యూట్యూబ్ లో తెలుగు పాటలు ప్లే చేయి"));
    }

    #[test]
    fn longer_requests_go_to_the_ai() {
        for text in [
            "What is on my screen?",
            "scroll down and click the first link",
            "open notepad and write hello",
            "type hello and press enter",
            "నోట్‌ప్యాడ్ తెరిచి నమస్తే అని రాయి",
            "open",
            "",
        ] {
            assert_eq!(parse(text), None, "{text}");
        }
    }

    #[test]
    fn shortcuts_are_valid_and_only_closing_asks() {
        use crate::safety::{Place, Verdict, parse as tool, review};
        for (keys, ..) in KEYS {
            let action = tool("press_keys", &serde_json::json!({"keys":keys})).unwrap();
            let asks = review(&action, &Place { known: true, ..Default::default() }) != Verdict::Allow;
            assert_eq!(asks, *keys == "alt+f4", "{keys}");
        }
    }
}
