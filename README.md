# Mantra by NighaTech

Control a Windows 11 desktop by voice or text, in Telugu or English. Written in Rust.

- **ChatGPT plan**: press *Continue with ChatGPT*. No API key.
- **DeepSeek API**: paste your own key. DeepSeek bills you for what you use.
- The app never switches between the two by itself.

## Download

Get `mantra.exe` from the [releases page](../../releases). There is nothing to install. It is a first, early version.

- The file is not signed, so Windows may warn about an unknown publisher. Compare its SHA-256 with the one on the release page.

To update: settings, *Check for an update*. It checks the SHA-256 GitHub states for the file and starts again.
Turn on *Update by itself* to do this at every start. It is off at first, and GitHub is not asked until you want it. Version 0.1.1 and older have no such button: download once more by hand.

## Use

- **Tap the logo** to start a call: speak, it answers aloud, speak again. Tap again (or say *bye*) to end it.
  Two silent minutes end it too.
- **Hold the logo or Ctrl+Alt+Space** to say one thing. If another app has that shortcut, the window shows the one to use.
- Or type.

The first time, press *Set up voice*: Telugu downloads 305 MB, English 200 MB (checksums pinned).
To stop: **Esc**, the logo, the talk shortcut, or just move the mouse.

Simple commands run without AI, sign-in or internet: open an app, scroll, click a button by its name, move the mouse,
type, new tab, copy, volume, time and date, in Telugu and English. Google and YouTube searches need internet but no AI.
The list is in `src/instant.rs`. Everything else needs one of the AI services above.

## Safety

- The app asks before clicks that look like send, delete, pay, install, close and similar, before Enter and
  most shortcuts, before typing in command windows, and whenever Windows cannot say what is under the pointer.
  It checks the name Windows reports as well as the model's own description.
- It never types into password fields.
- The check is a word list (English and some Telugu). A risky button in another language, or with a harmless
  name, can get through. Watch it work.
- Screenshots go to the AI service you chose while a command that needs AI runs. Close private windows first.
  The last few things said go along, so that follow-up requests make sense.
  Voice is transcribed on this computer and never saved. During a call it hears everybody in the room.
- The sign-in and API key are encrypted for your Windows user (DPAPI) in `%LOCALAPPDATA%\mantra`.

It cannot control windows that run as administrator.

## Build

Needs Rust 1.89+ and the Visual Studio C++ build tools.

    cargo test
    cargo test live_ -- --ignored    # moves the mouse for ten seconds
    cargo build --release

Mac and Linux: replace `src/desktop.rs`, `src/store.rs`, the downloads and process flags in `src/voice.rs`, and the flags in `src/mouth.rs`.

## Thanks

The code is our own. These MIT and Apache-2.0 projects taught us what matters in an app like this:
[Freefall](https://github.com/walidboulanouar/freefall), [Opensky](https://github.com/saadkamal/opensky),
[DeskDive](https://github.com/lymvista/DeskDive).

`assets/runtime` holds unmodified files of the Microsoft Visual C++ runtime, under Microsoft's terms, not the MIT licence.

Downloaded at setup, each under its own licence:
[IndicConformer](https://huggingface.co/ai4bharat/indicconformer_stt_te_hybrid_ctc_rnnt_large) Telugu speech recognition by
AI4Bharat (MIT; ONNX export by OpenVoiceOS), [ONNX Runtime](https://github.com/microsoft/onnxruntime) (MIT),
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) (MIT), [Piper](https://github.com/rhasspy/piper) (MIT; its package
includes espeak-ng, GPL-3.0). The Telugu voices *padmavathi* and *venkatesh* were trained by
[PravalX](https://github.com/PravalX) on AI4Bharat's IndicVoices-R (CC BY 4.0).
