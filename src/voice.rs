//! Microphone to text on this computer. Audio never leaves it and is never saved.
//! Telugu goes to IndicConformer (telugu.rs), English to whisper.cpp.
use std::fs::{self, File};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::os::windows::process::CommandExt;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::mpsc::{RecvTimeoutError, channel};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use sha2::{Digest, Sha256};

use crate::desktop::NO_WINDOW;
use crate::store;
use crate::telugu::Telugu;

const RATE: u32 = 16_000;
const FRAME_MS: u64 = 30;
/// The longest single command.
const MAX_SECONDS: u64 = 60;
/// A call with nobody speaking ends by itself.
const SILENT_CALL_SECONDS: u64 = 120;

struct Download {
    url: &'static str,
    file: &'static str,
    size: u64,
    sha256: &'static str,
}
struct Archive {
    from: Download,
    folder: &'static str,
    /// Only these members, when set.
    only: Option<&'static str>,
}
/// Everything one language needs.
struct Pack {
    archives: &'static [Archive],
    files: &'static [Download],
}

macro_rules! piper_voice {
    ($path:literal) => {
        concat!("https://huggingface.co/rhasspy/piper-voices/resolve/6f75de497640247e030d7607ac2a5fe335b6f8e9/te/te_IN/", $path)
    };
}
macro_rules! indic {
    ($path:literal) => {
        concat!("https://huggingface.co/OpenVoiceOS-Model-Exports/ai4bharat-indicconformer-te-onnx/resolve/d952dec2a1d256a1569cdfc9a9615cba05a1a2e3/", $path)
    };
}
// Pinned: a file that does not match its checksum is never used.
const ENGLISH: Pack = Pack {
    archives: &[Archive {
        from: Download {
            url: "https://github.com/ggml-org/whisper.cpp/releases/download/b5907/whisper-bin-x64.zip",
            file: "whisper-b5907.zip",
            size: 9_168_428,
            sha256: "ecca07b277d943e9b9f4712856a144b857271a6b333104e511e1988e80db582b",
        },
        folder: "whisper-b5907",
        only: None,
    }],
    files: &[Download {
        url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/5359861c739e955e79d9a303bcbc70fb988958b1/ggml-small-q5_1.bin",
        file: WHISPER_MODEL,
        size: 190_085_487,
        sha256: "ae85e4a935d7a567bd102fe55afc16bb595bdb618e11b2fc7591bc08120411bb",
    }],
};
const TELUGU: Pack = Pack {
    archives: &[
        Archive {
            from: Download {
                url: "https://files.pythonhosted.org/packages/6f/ee/a776ccc71ba54de3739c20c7c815d9695c55db1d08e2b3c621452676c23f/onnxruntime-1.32.0-cp313-cp313-win_amd64.whl",
                file: "onnxruntime-1.32.0.zip",
                size: 16_697_937,
                sha256: "c7f9aa98036ba2a47aa041a4a8c6d0a1f7bfe1bde44c131dcd15ce334f2f148d",
            },
            folder: "onnxruntime-1.32.0",
            only: Some("onnxruntime/capi/onnxruntime*.dll"),
        },
        Archive {
            from: Download {
                url: "https://github.com/rhasspy/piper/releases/download/2023.11.14-2/piper_windows_amd64.zip",
                file: "piper-2023.zip",
                size: 22_477_236,
                sha256: "f3c58906402b24f3a96d92145f58acba6d86c9b5db896d207f78dc80811efcea",
            },
            folder: PIPER,
            only: None,
        },
    ],
    files: &[
        Download {
            url: indic!("model.int8.onnx"),
            file: "indicconformer-te.int8.onnx",
            size: 137_677_313,
            sha256: "d615acecbfcffca3fa04ed8bc62284ba30cf48f90f537d4d0040b1b0e75f0b1c",
        },
        Download {
            url: indic!("vocab.txt"),
            file: "indicconformer-te.txt",
            size: 2_706,
            sha256: "dc0b7bbb9eca8d3c8aebf1eb86e3144c90d692b4008cf5a32d46437b942b23ac",
        },
        Download {
            url: piper_voice!("padmavathi/medium/te_IN-padmavathi-medium.onnx.json"),
            file: "te_IN-padmavathi-medium.onnx.json",
            size: 4_974,
            sha256: "6c86e4ee99d379815f78a75f23cdad62ccf50370062dd915c233d6e22de7109f",
        },
        Download {
            url: piper_voice!("padmavathi/medium/te_IN-padmavathi-medium.onnx"),
            file: WOMAN,
            size: 63_516_050,
            sha256: "414aa5960d91ceb6e45bbdf8c27fdc71af09f205130d7be4e99470f3c2cfa57d",
        },
        Download {
            url: piper_voice!("venkatesh/medium/te_IN-venkatesh-medium.onnx.json"),
            file: "te_IN-venkatesh-medium.onnx.json",
            size: 4_973,
            sha256: "59bad556763d1f24b3434201d7bdee275bb1a70db3e1c65d38e6c3d39b224343",
        },
        Download {
            url: piper_voice!("venkatesh/medium/te_IN-venkatesh-medium.onnx"),
            file: MAN,
            size: 63_516_050,
            sha256: "dfaa5b7833cd48d946f3fe18c9c934aaa4e8590aac6922fddf34783a694c3c87",
        },
    ],
};
const WHISPER_MODEL: &str = "ggml-small-q5_1.bin";
pub const PIPER: &str = "piper-2023";
pub const WOMAN: &str = "te_IN-padmavathi-medium.onnx";
pub const MAN: &str = "te_IN-venkatesh-medium.onnx";

pub fn dir() -> Result<PathBuf, String> {
    let d = store::dir()?.join("voice");
    fs::create_dir_all(&d).map_err(|e| e.to_string())?;
    Ok(d)
}

fn find(dir: &Path, name: &str) -> Option<PathBuf> {
    fs::read_dir(dir).ok()?.flatten().find_map(|e| {
        let p = e.path();
        if p.is_dir() { find(&p, name) } else { (p.file_name()? == name).then_some(p) }
    })
}

macro_rules! runtime {
    ($($name:literal),*) => { [$(($name, include_bytes!(concat!("../assets/runtime/", $name)) as &[u8])),*] };
}
/// Microsoft's C++ runtime. The voice programs need it and many computers do not have it.
const RUNTIME: [(&str, &[u8]); 5] =
    runtime!["msvcp140.dll", "msvcp140_1.dll", "vcruntime140.dll", "vcruntime140_1.dll", "vcomp140.dll"];

/// A downloaded program or library, with the runtime beside it, where Windows looks first.
pub fn program(folder: &Path, name: &str) -> Result<PathBuf, String> {
    let path = find(folder, name).ok_or(format!("{name} is missing."))?;
    for (file, bytes) in RUNTIME {
        let to = path.with_file_name(file);
        if fs::metadata(&to).map_or(true, |m| m.len() != bytes.len() as u64) {
            fs::write(&to, bytes).map_err(|e| format!("{file}: {e}"))?;
        }
    }
    Ok(path)
}

fn pack(english: bool) -> &'static Pack {
    if english { &ENGLISH } else { &TELUGU }
}

fn have(file: &Download, dir: &Path) -> bool {
    fs::metadata(dir.join(file.file)).is_ok_and(|m| m.len() == file.size)
}

pub fn ready(english: bool) -> bool {
    let pack = pack(english);
    dir().is_ok_and(|d| pack.archives.iter().all(|a| d.join(a.folder).is_dir()) && pack.files.iter().all(|f| have(f, &d)))
}

/// Downloads what is missing, after the person pressed the button that names the size.
pub fn install(english: bool, stop: &AtomicBool, progress: &dyn Fn(u64)) -> Result<(), String> {
    let (d, pack) = (dir()?, pack(english));
    let total: u64 = pack.archives.iter().map(|a| a.from.size).chain(pack.files.iter().map(|f| f.size)).sum();
    let mut done = 0;
    for a in pack.archives {
        if !d.join(a.folder).is_dir() {
            let zip = d.join(a.from.file);
            fetch(a.from.url, a.from.size, a.from.sha256, &zip, stop, &|n| progress((done + n) * 100 / total))?;
            unpack(&zip, a, &d)?;
            let _ = fs::remove_file(&zip);
        }
        done += a.from.size;
    }
    for f in pack.files {
        if !have(f, &d) {
            fetch(f.url, f.size, f.sha256, &d.join(f.file), stop, &|n| progress((done + n) * 100 / total))?;
        }
        done += f.size;
    }
    Ok(())
}

/// The folder gets its final name only when it is complete.
fn unpack(zip: &Path, archive: &Archive, d: &Path) -> Result<(), String> {
    let part = d.join(format!("{}.part", archive.folder));
    fs::create_dir_all(&part).map_err(|e| e.to_string())?;
    let tar = PathBuf::from(std::env::var_os("SystemRoot").ok_or("SystemRoot is not set")?).join("System32\\tar.exe");
    let ok = Command::new(tar).arg("-xf").arg(zip).arg("-C").arg(&part).args(archive.only).creation_flags(NO_WINDOW).status();
    if !ok.is_ok_and(|s| s.success()) {
        return Err(format!("{} could not be unpacked.", archive.from.file));
    }
    fs::rename(&part, d.join(archive.folder)).map_err(|e| e.to_string())
}

pub fn fetch(
    url: &str,
    size: u64,
    sha256: &str,
    to: &Path,
    stop: &AtomicBool,
    progress: &dyn Fn(u64),
) -> Result<(), String> {
    let agent: ureq::Agent = ureq::Agent::config_builder()
        .https_only(true)
        .tls_config(crate::windows_trust())
        .timeout_connect(Some(Duration::from_secs(15)))
        .timeout_recv_response(Some(Duration::from_secs(30)))
        .build()
        .into();
    let r = agent.get(url).call().map_err(|e| format!("Download: {e}"))?;
    let mut from = r.into_body().into_reader().take(size + 1);
    let part = d_part(to);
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
    if got != sha256 {
        let _ = fs::remove_file(&part);
        return Err("The download does not match its checksum.".into());
    }
    fs::rename(&part, to).map_err(|e| e.to_string())
}

fn d_part(to: &Path) -> PathBuf {
    let mut name = to.as_os_str().to_owned();
    name.push(".part");
    name.into()
}

/// Records while the talk key is held.
pub struct Recorder {
    stop: Arc<AtomicBool>,
    thread: JoinHandle<Result<Option<Vec<f32>>, String>>,
}

impl Recorder {
    pub fn start(level: impl Fn(f32) + Send + 'static) -> Self {
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        Recorder { stop, thread: std::thread::spawn(move || listen(false, &mut || flag.load(SeqCst), &level)) }
    }

    /// 16 kHz mono samples.
    pub fn finish(self) -> Result<Vec<f32>, String> {
        self.stop.store(true, SeqCst);
        Ok(self.thread.join().map_err(|_| "The microphone failed.")??.unwrap_or_default())
    }
}

/// Finds where a sentence starts and ends from the loudness of 30 ms frames.
struct Turn {
    floor: f32,
    loud: u32,
    quiet: u32,
    speaking: bool,
}

impl Turn {
    fn new() -> Self {
        Turn { floor: 0.01, loud: 0, quiet: 0, speaking: false }
    }

    /// True when the person has finished a sentence.
    fn frame(&mut self, level: f32) -> bool {
        let speech = level > (self.floor * 3.0).max(0.006);
        // The room: falls at once, rises slowly, so speech does not count as noise.
        self.floor = if level < self.floor { level } else { (self.floor * 1.004).min(level).min(0.03) };
        if speech {
            self.loud += 1;
            self.quiet = 0;
        } else {
            self.quiet += 1;
            if self.quiet > 5 && !self.speaking {
                self.loud = 0;
            }
        }
        self.speaking |= self.loud >= 5;
        self.speaking && self.quiet >= 27 // 0.8 seconds
    }
}

/// Hands-free: one sentence, or None when stopped or nobody spoke. Otherwise everything until `stop`.
pub fn listen(
    hands_free: bool,
    stop: &mut dyn FnMut() -> bool,
    level: &dyn Fn(f32),
) -> Result<Option<Vec<f32>>, String> {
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

    let frame = (rate as u64 * FRAME_MS / 1000) as usize;
    let (mut all, mut seen, mut turn, mut begin) = (Vec::new(), 0, Turn::new(), Instant::now());
    loop {
        std::thread::sleep(Duration::from_millis(FRAME_MS));
        let ending = stop();
        all.append(&mut heard.lock().unwrap());
        let mut finished = false;
        while all.len() >= seen + frame {
            let loudness = rms(&all[seen..seen + frame]);
            seen += frame;
            level(loudness);
            let before = turn.speaking;
            finished |= turn.frame(loudness);
            if hands_free && !turn.speaking && seen > frame * 15 {
                all.drain(..frame); // keep only the moment before speech
                seen -= frame;
            }
            if turn.speaking && !before {
                begin = Instant::now();
            }
        }
        if !hands_free {
            if ending || begin.elapsed().as_secs() >= MAX_SECONDS {
                return Ok(Some(resample(&all, rate)));
            }
        } else if ending || (!turn.speaking && begin.elapsed().as_secs() >= SILENT_CALL_SECONDS) {
            return Ok(None);
        } else if finished || (turn.speaking && begin.elapsed().as_secs() >= MAX_SECONDS) {
            return Ok(Some(resample(&all, rate)));
        }
    }
}

fn rms(samples: &[f32]) -> f32 {
    (samples.iter().map(|s| s * s).sum::<f32>() / samples.len().max(1) as f32).sqrt()
}

/// Averages down to 16 kHz, which is all speech needs.
pub fn resample(from: &[f32], rate: u32) -> Vec<f32> {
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

/// The loaded speech model of one language. Loading it once is most of the speed.
pub enum Ear {
    Telugu(Box<Telugu>),
    English(Whisper),
}

impl Ear {
    pub fn load(english: bool) -> Result<Self, String> {
        if !ready(english) {
            return Err("need_voice".into());
        }
        let d = dir()?;
        if english {
            return Whisper::start(&d).map(Ear::English);
        }
        let runtime = program(&d.join(TELUGU.archives[0].folder), "onnxruntime.dll")?;
        let telugu = Telugu::load(&runtime, &d.join(TELUGU.files[0].file), &d.join(TELUGU.files[1].file))?;
        Ok(Ear::Telugu(Box::new(telugu)))
    }

    pub fn english(&self) -> bool {
        matches!(self, Ear::English(_))
    }

    /// Empty when nothing was said.
    pub fn hear(&mut self, samples: &[f32], stop: &AtomicBool) -> Result<String, String> {
        let loudest = samples.iter().fold(0f32, |m, s| m.max(s.abs()));
        if samples.len() < RATE as usize / 3 || loudest < 0.01 {
            return Ok(String::new());
        }
        match self {
            Ear::Telugu(t) => t.hear(samples),
            Ear::English(w) => w.hear(samples, stop),
        }
    }
}

/// whisper.cpp's own server, reachable from this computer only.
pub struct Whisper {
    child: Child,
    port: u16,
}

impl Whisper {
    fn start(d: &Path) -> Result<Self, String> {
        let program = program(&d.join(ENGLISH.archives[0].folder), "whisper-server.exe")?;
        let port = TcpListener::bind("127.0.0.1:0").and_then(|l| l.local_addr()).map_err(|e| e.to_string())?.port();
        let child = Command::new(program)
            .current_dir(d) // a relative model name works for every Windows user name
            .args(["-m", WHISPER_MODEL, "-l", "en", "--host", "127.0.0.1", "--port", &port.to_string()])
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null())
            .creation_flags(NO_WINDOW)
            .spawn()
            .map_err(|e| format!("Whisper: {e}"))?;
        store::close_with_us(&child);
        Ok(Whisper { child, port })
    }

    fn hear(&mut self, samples: &[f32], stop: &AtomicBool) -> Result<String, String> {
        // Reading only as much as was said, not a fixed 30 seconds, more than halves the time.
        let context = (samples.len() * 50 / RATE as usize + 100).clamp(512, 1500);
        let (body, port) = (form(&wav(samples), context), self.port);
        let (tx, rx) = channel();
        std::thread::spawn(move || tx.send(ask(port, &body)));
        loop {
            match rx.recv_timeout(Duration::from_millis(20)) {
                Ok(text) => return text.map(|t| clean(&t)),
                Err(RecvTimeoutError::Timeout) if !stop.load(SeqCst) => {}
                _ => return Err("stopped".into()),
            }
        }
    }
}

impl Drop for Whisper {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

const EDGE: &str = "mantra-7d1f0c2b9a";

fn form(wav: &[u8], context: usize) -> Vec<u8> {
    let mut body = Vec::with_capacity(wav.len() + 600);
    for (name, value) in [("response_format", "text"), ("language", "en"), ("audio_ctx", &context.to_string())] {
        body.extend(format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"{name}\"\r\n\r\n{value}\r\n").bytes());
    }
    body.extend(
        format!("--{EDGE}\r\nContent-Disposition: form-data; name=\"file\"; filename=\"a.wav\"\r\nContent-Type: audio/wav\r\n\r\n")
            .bytes(),
    );
    body.extend(wav);
    body.extend(format!("\r\n--{EDGE}--\r\n").bytes());
    body
}

fn ask(port: u16, body: &[u8]) -> Result<String, String> {
    let begin = Instant::now();
    while TcpStream::connect(("127.0.0.1", port)).is_err() {
        if begin.elapsed().as_secs() > 20 {
            return Err("Whisper did not start.".into());
        }
        std::thread::sleep(Duration::from_millis(50));
    }
    let agent: ureq::Agent =
        ureq::Agent::config_builder().proxy(None).timeout_global(Some(Duration::from_secs(120))).build().into();
    agent
        .post(format!("http://127.0.0.1:{port}/inference"))
        .header("Content-Type", format!("multipart/form-data; boundary={EDGE}"))
        .send(body)
        .and_then(|mut r| r.body_mut().read_to_string())
        .map_err(|e| format!("Whisper: {e}"))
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
    fn programs_get_the_runtime_beside_them() {
        let folder = std::env::temp_dir().join(format!("mantra-runtime-{}", std::process::id()));
        fs::create_dir_all(folder.join("bin")).unwrap();
        assert!(program(&folder, "a.exe").is_err());
        fs::write(folder.join("bin/a.exe"), "").unwrap();
        fs::write(folder.join("bin/msvcp140.dll"), "half written").unwrap();
        assert_eq!(program(&folder, "a.exe").unwrap(), folder.join("bin").join("a.exe"));
        for (file, bytes) in RUNTIME {
            assert_eq!(fs::read(folder.join("bin").join(file)).unwrap(), bytes);
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn noise_labels_are_not_commands() {
        assert_eq!(clean(" [BLANK_AUDIO]\n"), "");
        assert_eq!(clean(" Open Notepad (music)\n"), "Open Notepad");
    }

    /// The frame at which a sentence ends, for (loudness, frames) stretches.
    fn ends(parts: &[(f32, usize)]) -> Option<usize> {
        let mut turn = Turn::new();
        parts.iter().flat_map(|(l, n)| std::iter::repeat_n(*l, *n)).position(|l| turn.frame(l))
    }

    #[test]
    fn a_sentence_ends_after_a_pause_not_at_a_breath() {
        // quiet room, words, a short breath, more words, silence
        assert_eq!(ends(&[(0.001, 30), (0.05, 20), (0.001, 10), (0.05, 20), (0.001, 60)]), Some(106));
        // a noisy fan alone never counts as speech, and speech over it still does
        assert_eq!(ends(&[(0.012, 1000)]), None);
        assert!(ends(&[(0.012, 100), (0.1, 30), (0.012, 60)]).is_some());
        // a door click is too short
        assert_eq!(ends(&[(0.001, 30), (0.3, 2), (0.001, 60)]), None);
    }

    /// Needs the English pack in the app's data folder and MANTRA_WAV, a 16 kHz recording.
    #[test]
    #[ignore]
    fn whisper_hears_a_file() {
        let wav = fs::read(std::env::var("MANTRA_WAV").unwrap()).unwrap();
        let samples: Vec<f32> =
            wav[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
        let mut ear = Ear::load(true).unwrap();
        for _ in 0..2 {
            let begin = Instant::now();
            println!("{} in {:?}", ear.hear(&samples, &AtomicBool::new(false)).unwrap(), begin.elapsed());
        }
        assert_eq!(ear.hear(&samples, &AtomicBool::new(true)).unwrap_err(), "stopped");
    }
}
