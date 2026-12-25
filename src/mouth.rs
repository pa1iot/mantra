//! Text to speech in Telugu on this computer, with Piper. English is spoken by Windows itself.
use std::io::{BufRead, BufReader, Write};
use std::os::windows::process::CommandExt;
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::mpsc::Receiver;
use std::time::Duration;

use base64::{Engine, prelude::BASE64_STANDARD};
use serde_json::{Value, json};

use crate::desktop::NO_WINDOW;
use crate::store;
use crate::voice::{self, MAN, PIPER, WOMAN};

pub struct Say {
    pub id: u64,
    pub text: String,
    pub man: bool,
}

/// Turns each request into sound for the window to play. Runs on its own thread, so it can speak
/// while a task waits for approval. An empty text only loads the voice.
pub fn speaker(requests: Receiver<Say>, show: impl Fn(Value)) {
    let mut mouth: Option<Mouth> = None;
    while let Ok(mut say) = requests.recv() {
        while let Ok(newer) = requests.try_recv() {
            say = newer;
        }
        if mouth.as_ref().is_none_or(|m| m.man != say.man) {
            mouth = Mouth::start(say.man).ok();
            if say.text.is_empty() {
                // The first sentence takes a second longer, so nobody hears that one.
                let _ = mouth.as_mut().map(|m| m.say("సరే"));
            }
        }
        let text = speakable(&say.text);
        let wav = if text.is_empty() { None } else { mouth.as_mut().map(|m| m.say(&text)) };
        if matches!(wav, Some(Err(_))) {
            mouth = None; // start afresh next time
        }
        let wav = wav.and_then(Result::ok).map(|w| BASE64_STANDARD.encode(w));
        show(json!({"audio":{"id":say.id,"wav":wav}}));
    }
}

/// A loaded voice, kept running so that an answer starts at once.
struct Mouth {
    man: bool,
    child: Child,
    input: ChildStdin,
    output: BufReader<ChildStdout>,
}

impl Mouth {
    fn start(man: bool) -> Result<Self, String> {
        if !voice::ready(false) {
            return Err("need_voice".into());
        }
        let d = voice::dir()?;
        let program = voice::find(&d.join(PIPER), "piper.exe").ok_or("piper.exe is missing.")?;
        let mut child = Command::new(program)
            .current_dir(d) // relative names work for every Windows user name
            .args(["--model", if man { MAN } else { WOMAN }, "--output_dir", "."])
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Piper: {e}"))?;
        store::close_with_us(&child);
        let (input, output) = (child.stdin.take().unwrap(), BufReader::new(child.stdout.take().unwrap()));
        Ok(Mouth { man, child, input, output })
    }

    /// A WAV file. Piper reads one line and answers with the path of the file it wrote.
    fn say(&mut self, text: &str) -> Result<Vec<u8>, String> {
        let bad = |e: std::io::Error| format!("Piper: {e}");
        writeln!(self.input, "{text}").and_then(|_| self.input.flush()).map_err(bad)?;
        let mut path = Vec::new();
        self.output.read_until(b'\n', &mut path).map_err(bad)?;
        let path = String::from_utf8_lossy(&path);
        let name = path.trim().rsplit(['\\', '/']).next().filter(|n| n.ends_with(".wav")).ok_or("Piper stopped.")?;
        let file = voice::dir()?.join(name);
        // Piper names the file just before it finishes writing it.
        let mut wav = Vec::new();
        for _ in 0..50 {
            wav = std::fs::read(&file).map_err(bad)?;
            if complete(&wav) {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        let _ = std::fs::remove_file(&file);
        if complete(&wav) { Ok(wav) } else { Err("Piper wrote an unfinished file.".into()) }
    }
}

impl Drop for Mouth {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn complete(wav: &[u8]) -> bool {
    wav.len() > 44 && u32::from_le_bytes([wav[40], wav[41], wav[42], wav[43]]) as usize + 44 <= wav.len()
}

/// Words only: no emoji or markup, one line, and not a whole page.
fn speakable(text: &str) -> String {
    let keep = |c: char| c.is_alphanumeric() || ('\u{c00}'..='\u{c7f}').contains(&c) || ".,?!:%₹'-\u{200c}".contains(c);
    let kept: String = text.chars().map(|c| if keep(c) { c } else { ' ' }).collect();
    let line = kept.split_whitespace().collect::<Vec<_>>().join(" ");
    if line.chars().any(char::is_alphanumeric) { line.chars().take(600).collect() } else { String::new() }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn speaks_words_not_symbols() {
        assert_eq!(speakable("**అయిపోయింది** ✅\nనోట్‌ప్యాడ్ తెరిచాను."), "అయిపోయింది నోట్‌ప్యాడ్ తెరిచాను.");
        assert_eq!(speakable("✅ ..."), "");
    }

    #[test]
    fn unfinished_sound_is_noticed() {
        let mut wav = vec![0; 46];
        wav[40] = 2;
        assert!(complete(&wav));
        wav[40] = 4;
        assert!(!complete(&wav) && !complete(&[]));
    }

    /// Needs the Telugu pack in the app's data folder.
    #[test]
    #[ignore]
    fn speaks_and_understands_itself() {
        let mut ear = voice::Ear::load(false).unwrap();
        for man in [false, true] {
            let mut mouth = Mouth::start(man).unwrap();
            for text in ["కిందికి స్క్రోల్ చేయి", "క్రోమ్ తెరువు"] {
                let begin = std::time::Instant::now();
                let wav = mouth.say(text).unwrap();
                let spoke = begin.elapsed();
                let from: Vec<f32> =
                    wav[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
                let samples = voice::resample(&from, 22_050);
                let begin = std::time::Instant::now();
                let heard = ear.hear(&samples, &false.into()).unwrap();
                println!("{text} | spoken in {spoke:?} | heard in {:?}: {heard}", begin.elapsed());
                assert!(crate::instant::parse(&heard).is_some(), "{heard}");
            }
        }
    }
}
