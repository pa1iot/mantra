//! Microphone to text on this computer, with whisper.cpp. Audio never leaves it.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sha2::{Digest, Sha256};

use crate::desktop::NO_WINDOW;
use crate::store;

const RATE: u32 = 16_000;
const MAX_SECONDS: u64 = 60;
/// Shows Whisper the script to write in. Deliberately not a command, in case it is echoed back.
const TELUGU_HINT: &str = "ఇది తెలుగు సంభాషణ. నేను తెలుగులో మాట్లాడుతున్నాను.";

struct Download {
    url: &'static str,
    file: &'static str,
    size: u64,
    sha256: &'static str,
}
// Pinned: a file that does not match its checksum is never used.
const PROGRAM: Download = Download {
    url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
    file: "whisper-b5907.zip",
    size: 9_168_428,
    sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
};
const MODEL: Download = Download {
    url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
    file: "ggml-small-q5_1.bin",
    size: 190_085_487,
    sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
};

fn dir() -> Result<PathBuf, String> {
    let d = store::dir()?.join("voice");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn find_program(dir: &Path) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let p = e.path();
        if p.is_dir() { find_program(&p) } else { (p.file_name()? == "whisper-cli.exe").then_some(p) }
    })
}

/// (program, model), when both are installed.
fn installed() -> Option<(PathBuf, PathBuf)> {
    let d = dir().ok()?;
    let model = d.join(MODEL.file);
    (fs::metadata(&model).ok()?.len() == MODEL.size).then_some(())?;
    Some((find_program(&d.join("whisper-b5907"))?, model))
}

pub fn ready() -> bool {
    installed().is_some()
}

/// Downloads Whisper after the person pressed the button that names its size.
pub fn install(stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), String> {
    let d = dir()?;
    let total = PROGRAM.size + MODEL.size;
    let zip = d.join(PROGRAM.file);
    fetch(&PROGRAM, &zip, stop, &|n| progress(n * 100 / total))?;
    let out = d.join("whisper-b5907");
    fs::create_dir_all(&out).map_err(|e| e.to_string())?;
    let tar = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?).join("System32\\tar.exe");
    let ok = Command::new(tar).arg("-xf").arg(&zip).arg("-C").arg(&out).creation_flags(NO_WINDOW).status();
    if !ok.is_ok_and(|s| s.success()) {
        return Err("Whisper could not be unpacked.".into());
    }
    let _ = fs::remove_file(&zip);
    fetch(&MODEL, &d.join(MODEL.file), stop, &|n| progress((PROGRAM.size + n) * 100 / total))?;
    if ready() { Ok(()) } else { Err("Whisper is incomplete.".into()) }
}

fn fetch(what: &Download, to: &Path, stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let r = agent.get(what.url).call().map_err(|e| format!("Download: {e}"))?;
    let mut from = r.into_body().into_reader().take(what.size + 1);
    let part = to.with_extension("part");
    let mut file = File::create(&part).map_err(|e| e.to_string())?;
    let (mut hash, mut done, mut buf) = (Sha256::new(), 0, vec![0; 1 << 16]);
    loop {
        if stop.load(SeqCst) {
            return Err("stopped".into());
        }
        let n = from.read(&mut buf).map_err(|e| format!("Download: {e}"))?;
        if n == 0 {
            break;
        }
        hash.update(&buf[..n]);
        file.write_all(&buf[..n]).map_err(|e| e.to_string())?;
        done += n as u64;
        progress(done);
    }
    drop(file);
    let got: String = hash.finalize().iter().map(|b| format!("{b:02x}")).collect();
    if got != what.sha256 {
        let _ = fs::remove_file(&part);
        return Err("The download does not match its checksum.".into());
    }
    fs::rename(&part, to).map_err(|e| e.to_string())
}

pub struct Recorder {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Result<Vec<f32>, String>>,
}

impl Recorder {
    pub fn start() -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        Recorder { stop, thread: std::thread::spawn(move || record(&flag)) }
    }

    /// 16 kHz mono samples.
    pub fn finish(self) -> Result<Vec<f32>, String> {
        self.stop.store(true, SeqCst);
        self.thread.join().map_err(|_| "The microphone failed.")?
    }
}

fn record(stop: &AtomicBool) -> Result<Vec<f32>, String> {
    let mic = cpal::default_host().default_input_device().ok_or("No microphone was found.")?;
    let supported = mic.default_input_config().map_err(|e| format!("Microphone: {e}"))?;
    let (rate, channels, format) = (supported.sample_rate(), supported.channels() as usize, supported.sample_format());
    let heard = Arc::new(Mutex::new(Vec::<f32>::new()));
    macro_rules! stream {
        ($t:ty) => {{
            let heard = heard.clone();
            mic.build_input_stream(
                supported.config(),
                move |data: &[$t], _: &_| {
                    let mono = data.chunks(channels).map(|f| {
                        f.iter().map(|s| <f32 as cpal::FromSample<$t>>::from_sample_(*s)).sum::<f32>() / channels as f32
                    });
                    heard.lock().unwrap().extend(mono);
                },
                |_| {},
                None,
            )
        }};
    }
    let stream = match format {
        cpal::SampleFormat::F32 => stream!(f32),
        cpal::SampleFormat::I16 => stream!(i16),
        cpal::SampleFormat::I32 => stream!(i32),
        f => return Err(format!("This microphone uses an unsupported format ({f}).")),
    }
    .map_err(|e| format!("Microphone: {e}"))?;
    stream.play().map_err(|e| format!("Microphone: {e}"))?;
    let begin = Instant::now();
    while !stop.load(SeqCst) && begin.elapsed() < Duration::from_secs(MAX_SECONDS) {
        std::thread::sleep(Duration::from_millis(10));
    }
    drop(stream);
    let samples = std::mem::take(&mut *heard.lock().unwrap());
    Ok(resample(&samples, rate))
}

/// Averages down to 16 kHz, which is all speech needs.
fn resample(from: &[f32], rate: u32) -> Vec<f32> {
    let step = rate as f64 / RATE as f64;
    (0..(from.len() as f64 / step) as usize)
        .map(|i| {
            let a = (i as f64 * step) as usize;
            let b = (((i + 1) as f64 * step) as usize).clamp(a + 1, from.len().max(a + 1));
            from[a..b].iter().sum::<f32>() / (b - a) as f32
        })
        .collect()
}

fn wav(samples: &[f32]) -> Vec<u8> {
    let size = samples.len() as u32 * 2;
    let mut w = Vec::with_capacity(44 + size as usize);
    w.extend(b"RIFF");
    w.extend((36 + size).to_le_bytes());
    w.extend(b"WAVEfmt \x10\0\0\0\x01\0\x01\0");
    w.extend(RATE.to_le_bytes());
    w.extend((RATE * 2).to_le_bytes());
    w.extend(b"\x02\0\x10\0data");
    w.extend(size.to_le_bytes());
    w.extend(samples.iter().flat_map(|s| ((s.clamp(-1.0, 1.0) * 32767.0) as i16).to_le_bytes()));
    w
}

/// Empty when nothing was said.
pub fn transcribe(samples: &[f32], language: &str, stop: &AtomicBool) -> Result<String, String> {
    let (program, model) = installed().ok_or("Set up voice first.")?;
    let loudest = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
    if samples.len() < RATE as usize / 3 || loudest < 0.01 {
        return Ok(String::new());
    }
    let file = dir()?.join("speech.wav");
    fs::write(&file, wav(samples)).map_err(|e| e.to_string())?;
    let result = whisper(&program, &model, &file, language, stop);
    let _ = fs::remove_file(&file); // no recording is kept
    result
}

fn whisper(program: &Path, model: &Path, file: &Path, language: &str, stop: &AtomicBool) -> Result<String, String> {
    let mut child = Command::new(program)
        .arg("-m").arg(model)
        .arg("-f").arg(file)
        .args(["-l", language, "-nt", "-np"])
        .args(if language == "te" { &["--prompt", TELUGU_HINT][..] } else { &[] })
        .stdout(Stdio::piped())
        .stderr(Stdio::null())
        .creation_flags(NO_WINDOW)
        .spawn()
        .map_err(|e| format!("Whisper: {e}"))?;
    // A minute of speech is far less text than the pipe holds, so waiting first cannot block it.
    while child.try_wait().map_err(|e| e.to_string())?.is_none() {
        if stop.load(SeqCst) {
            let _ = child.kill();
            let _ = child.wait();
            return Err("stopped".into());
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    let out = child.wait_with_output().map_err(|e| e.to_string())?;
    if !out.status.success() {
        return Err(format!("Whisper failed ({}).", out.status));
    }
    let text = clean(&String::from_utf8_lossy(&out.stdout));
    if language != "te" {
        return Ok(text);
    }
    let text = telugu_script(&text);
    Ok(if TELUGU_HINT.contains(&text) { String::new() } else { text })
}

/// The small model often writes Telugu speech in Hindi letters. Both alphabets sit in the same
/// order in Unicode, 0x300 apart, so the sounds can be put back into Telugu letters.
fn telugu_script(text: &str) -> String {
    text.chars()
        .filter(|c| *c != '\u{93c}') // the dot under Hindi letters has no Telugu twin
        .map(|c| match c {
            '।' | '॥' => '.',
            'ऍ' => 'ఎ',
            'ऑ' => 'ఒ',
            'ॅ' => 'ె',
            'ॉ' => 'ొ',
            '\u{929}' => 'న',
            '\u{958}' => 'క',
            '\u{959}' => 'ఖ',
            '\u{95a}' => 'గ',
            '\u{95b}' => 'జ',
            '\u{95c}' => 'డ',
            '\u{95d}' => 'ఢ',
            '\u{95e}' => 'ఫ',
            '\u{95f}' => 'య',
            '\u{901}'..='\u{94d}' | '\u{966}'..='\u{96f}' => char::from_u32(c as u32 + 0x300).unwrap_or(c),
            c => c,
        })
        .collect()
}

/// Whisper writes sounds as [MUSIC] or (noise); those are not commands.
fn clean(text: &str) -> String {
    let mut depth = 0;
    let kept: String = text
        .chars()
        .filter(|c| match c {
            '[' | '(' => { depth += 1; false }
            ']' | ')' => { depth = (depth - 1).max(0); false }
            _ => depth == 0,
        })
        .collect();
    kept.split_whitespace().collect::<Vec<_>>().join(" ")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn audio_shapes() {
        assert_eq!(resample(&vec![0.5; 48_000], 48_000).len(), 16_000);
        assert_eq!(resample(&vec![0.5; 44_100], 44_100).len(), 16_000);
        assert_eq!(resample(&vec![0.5; 8_000], 8_000).len(), 16_000);
        assert!(resample(&[], 48_000).is_empty());
        let w = wav(&[0.0, 1.0]);
        assert_eq!((w.len(), &w[..4], &w[36..40]), (48, &b"RIFF"[..], &b"data"[..]));
    }

    #[test]
    fn hindi_letters_become_telugu() {
        assert_eq!(telugu_script("नोटपैड तेरुवु।"), "నోటపైడ తేరువు.");
        assert_eq!(telugu_script("फ़ाइल ज़ूम open"), "ఫాఇల జూమ open");
        assert_eq!(telugu_script("తెలుగు"), "తెలుగు");
    }

    #[test]
    fn noise_labels_are_not_commands() {
        assert_eq!(clean(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean(" నోట్‌ప్యాడ్ తెరువు (music)\n"), "నోట్‌ప్యాడ్ తెరువు");
    }
}
