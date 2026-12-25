# Mantra by NighaTech

Control a Windows 11 desktop by voice or text, in Telugu or English. Written in Rust.

- **ChatGPT plan**: press *Continue with ChatGPT*. No API key.
- **DeepSeek API**: paste your own key. DeepSeek bills you for what you use.
- The app never switches between the two by itself.

## Use

Hold **Ctrl+Alt+Space** (or the button) and speak, or type a command.
If another app has that shortcut, the button shows the one to use instead.
The first time, press *Set up voice* to download whisper.cpp and its small model (200 MB, checksums pinned).

To stop: **Esc**, the Stop button, the talk shortcut, or just move the mouse.

Simple commands run without AI, sign-in or internet: *open Notepad*, *scroll down*, *go back*, *new tab*, *copy*,
*undo*, *refresh*, *switch window*, and the same in Telugu. The list is in `src/instant.rs`.
Everything else needs one of the AI services above.

## Safety

- The app asks before clicks that look like send, delete, pay, install, close and similar, before Enter and
  most shortcuts, before typing in command windows, and whenever Windows cannot say what is under the pointer.
  It checks the name Windows reports as well as the model's own description.
- It never types into password fields.
- The check is a word list (English and some Telugu). A risky button in another language, or with a harmless
  name, can get through. Watch it work.
- Screenshots go to the AI service you chose while a command that needs AI runs. Close private windows first.
  Voice is transcribed on this computer and the recording is deleted.
- The sign-in and API key are encrypted for your Windows user (DPAPI) in `%LOCALAPPDATA%\mantra`.

It cannot control windows that run as administrator.

## Build

Needs Rust 1.89+ and the Visual Studio C++ build tools.

    cargo test
    cargo test live_ -- --ignored    # moves the mouse for ten seconds
    cargo build --release

Mac and Linux: replace `src/desktop.rs`, `src/store.rs` and the process flags in `src/voice.rs`.

## Thanks

The code is our own. These MIT and Apache-2.0 projects taught us what matters in an app like this:
[Freefall](https://github.com/walidboulanouar/freefall), [Opensky](https://github.com/saadkamal/opensky),
[DeskDive](https://github.com/lymvista/DeskDive).
