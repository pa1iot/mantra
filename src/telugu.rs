//! Telugu speech to text on this computer, with AI4Bharat's IndicConformer.
//! Whisper's small model cannot follow Telugu; this one was trained on it.
use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use std::sync::OnceLock;

use ort::session::{Session, builder::GraphOptimizationLevel};
use ort::value::TensorRef;
use realfft::RealFftPlanner;
use windows_sys::Win32::System::LibraryLoader::{LOAD_WITH_ALTERED_SEARCH_PATH, LoadLibraryExW};

const FFT: usize = 512;
const WINDOW: usize = 400;
const HOP: usize = 160;
const MELS: usize = 80;

pub struct Telugu {
    session: Session,
    pieces: Vec<String>,
}

impl Telugu {
    pub fn load(runtime: &Path, model: &Path, vocab: &Path) -> Result<Self, String> {
        let bad = |e: &dyn std::fmt::Display| format!("Telugu voice model: {e}");
        let pieces = std::fs::read_to_string(vocab).map_err(|e| bad(&e))?;
        // Each line is "piece number", in order; the last one is the blank.
        let pieces = pieces.lines().filter_map(|l| Some(l.rsplit_once(' ')?.0.replace('▁', " "))).collect();
        // Only one may ever be made, and the model is loaded again after a language change or a failure.
        static ENV: OnceLock<ort::environment::Environment> = OnceLock::new();
        if ENV.get().is_none() {
            let wide: Vec<u16> = runtime.as_os_str().encode_wide().chain([0]).collect();
            // Loaded first with its own folder searched for what it needs; ort would look only in the system's.
            // SAFETY: a valid, zero-ended path. On failure the next line reports it.
            unsafe { LoadLibraryExW(wide.as_ptr(), std::ptr::null_mut(), LOAD_WITH_ALTERED_SEARCH_PATH) };
            let env = ort::init_from(runtime).map_err(|e| bad(&e))?.with_telemetry(false).build().map_err(|e| bad(&e))?;
            let _ = ENV.set(env);
        }
        let session = Session::builder(ENV.get().unwrap())
            .and_then(|b| Ok(b.with_optimization_level(GraphOptimizationLevel::Level3)?))
            .and_then(|b| Ok(b.with_intra_threads(4)?))
            .and_then(|mut b| b.commit_from_file(model))
            .map_err(|e| bad(&e))?;
        Ok(Telugu { session, pieces })
    }

    /// 16 kHz mono samples in, Telugu text out.
    pub fn hear(&mut self, samples: &[f32]) -> Result<String, String> {
        let bad = |e: ort::Error| format!("Telugu voice model: {e}");
        let (sound, frames) = features(speech(samples));
        let sound = TensorRef::from_array_view(([1, MELS, frames], &sound[..])).map_err(bad)?;
        let length = [frames as i64];
        let length = TensorRef::from_array_view(([1usize], &length[..])).map_err(bad)?;
        let out = self.session.run(ort::inputs!["audio_signal" => sound, "length" => length]).map_err(bad)?;
        let (shape, scores) = out[0].try_extract_tensor::<f32>().map_err(bad)?;
        let width = shape[shape.len() - 1] as usize;
        let best = scores.chunks(width).map(|s| (0..width).max_by(|a, b| s[*a].total_cmp(&s[*b])).unwrap_or(0));
        Ok(join(best, &self.pieces))
    }
}

/// Without the silence around it, which makes the model miss the first word.
fn speech(samples: &[f32]) -> &[f32] {
    const FRAME: usize = 320;
    let loud: Vec<f32> = samples.chunks(FRAME).map(|c| c.iter().map(|s| s * s).sum::<f32>() / c.len() as f32).collect();
    let limit = loud.iter().fold(0f32, |m, l| m.max(*l)) * 0.001; // 30 dB below the loudest moment
    let (Some(a), Some(b)) = (loud.iter().position(|l| *l > limit), loud.iter().rposition(|l| *l > limit)) else {
        return samples;
    };
    &samples[a.saturating_sub(2) * FRAME..((b + 3) * FRAME).min(samples.len())]
}

/// CTC: repeats count once and the blank separates.
fn join(best: impl Iterator<Item = usize>, pieces: &[String]) -> String {
    let (mut text, mut last) = (String::new(), usize::MAX);
    for k in best {
        if k != last && k + 1 < pieces.len() {
            text += &pieces[k];
        }
        last = k;
    }
    text.trim().to_string()
}

/// Edges of the mel filters in Hz, on the Slaney scale the model was trained with.
fn edges() -> [f64; MELS + 2] {
    let step = 6.4f64.ln() / 27.0;
    let top = 15.0 + 8f64.ln() / step;
    std::array::from_fn(|i| {
        let m = top * i as f64 / (MELS + 1) as f64;
        if m < 15.0 { m * 200.0 / 3.0 } else { 1000.0 * ((m - 15.0) * step).exp() }
    })
}

/// Log-mel features the way NVIDIA NeMo makes them: (80 rows of `frames` values, frames).
fn features(samples: &[f32]) -> (Vec<f32>, usize) {
    let frames = (samples.len() / HOP).max(2);
    let edges = edges();
    let fft = RealFftPlanner::<f32>::new().plan_fft_forward(FFT);
    let (mut wave, mut spectrum) = (fft.make_input_vec(), fft.make_output_vec());
    let hann: Vec<f32> =
        (0..WINDOW).map(|i| (std::f32::consts::PI * i as f32 / (WINDOW - 1) as f32).sin().powi(2)).collect();
    // Speech with its low rumble turned down.
    let at = |i: isize| match i {
        0 => samples.first().copied().unwrap_or(0.0),
        i if i > 0 && (i as usize) < samples.len() => samples[i as usize] - 0.97 * samples[i as usize - 1],
        _ => 0.0,
    };
    let mut out = vec![0f32; MELS * frames];
    for t in 0..frames {
        wave.fill(0.0);
        for i in 0..WINDOW {
            wave[i] = at((t * HOP + i) as isize - (WINDOW / 2) as isize) * hann[i];
        }
        fft.process(&mut wave, &mut spectrum).expect("fixed sizes");
        for m in 0..MELS {
            let (a, b, c) = (edges[m], edges[m + 1], edges[m + 2]);
            let energy: f64 = spectrum
                .iter()
                .enumerate()
                .map(|(k, s)| {
                    let f = k as f64 * 16_000.0 / FFT as f64;
                    let weight = ((f - a) / (b - a)).min((c - f) / (c - b)).max(0.0) * 2.0 / (c - a);
                    weight * s.norm_sqr() as f64
                })
                .sum();
            out[m * frames + t] = (energy + 2f64.powi(-24)).ln() as f32;
        }
    }
    for row in out.chunks_mut(frames) {
        let mean = row.iter().sum::<f32>() / frames as f32;
        let spread = (row.iter().map(|v| (v - mean).powi(2)).sum::<f32>() / (frames - 1) as f32).sqrt() + 1e-5;
        row.iter_mut().for_each(|v| *v = (*v - mean) / spread);
    }
    (out, frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn repeats_and_blanks_are_joined() {
        let pieces = [" నో", "ట్", "ట్‌", "<blk>"].map(String::from);
        assert_eq!(join([0, 0, 3, 1, 1, 3, 1].into_iter(), &pieces), "నోట్ట్");
    }

    #[test]
    fn silence_around_speech_is_cut() {
        let mut sound = vec![0.0; 16_000];
        sound[8_000..9_600].fill(0.5);
        assert_eq!(speech(&sound).len(), 1_600 + 4 * 320);
        assert_eq!((speech(&[0.0; 500]).len(), speech(&[]).len()), (500, 0));
    }

    #[test]
    fn features_have_the_right_shape_and_scale() {
        let tone: Vec<f32> = (0..16_000).map(|i| (i as f32 * 0.3).sin() * (i as f32 / 16_000.0)).collect();
        let (f, frames) = features(&tone);
        assert_eq!((frames, f.len()), (100, 8_000));
        assert!(f.chunks(frames).all(|r| r.iter().sum::<f32>().abs() < 0.1));
        assert!((edges()[MELS + 1] - 8_000.0).abs() < 0.01);
        assert!(features(&[]).0.iter().all(|v| v.is_finite()));
    }

    /// Needs MANTRA_EAR (folder with the model) and MANTRA_WAVS (folder of 16 kHz WAV files).
    #[test]
    #[ignore]
    fn hears_files() {
        let folder = |name| std::path::PathBuf::from(std::env::var(name).unwrap());
        let ear = folder("MANTRA_EAR");
        let begin = std::time::Instant::now();
        let load = || {
            let runtime = ear.join("onnxruntime-1.32.0/onnxruntime/capi/onnxruntime.dll");
            Telugu::load(&runtime, &ear.join("model.int8.onnx"), &ear.join("vocab.txt")).unwrap()
        };
        drop(load());
        let mut telugu = load(); // again, as after a language change
        println!("loaded in {:?}", begin.elapsed());
        let mut files: Vec<_> = std::fs::read_dir(folder("MANTRA_WAVS")).unwrap().flatten().map(|e| e.path()).collect();
        files.sort();
        for file in files {
            let wav = std::fs::read(&file).unwrap();
            let samples: Vec<f32> =
                wav[44..].as_chunks::<2>().0.iter().map(|b| i16::from_le_bytes(*b) as f32 / 32768.0).collect();
            let begin = std::time::Instant::now();
            let text = telugu.hear(&samples).unwrap();
            println!("{} | {:?} | {text}", file.file_name().unwrap().display(), begin.elapsed());
            assert!(!text.is_empty());
        }
    }
}
