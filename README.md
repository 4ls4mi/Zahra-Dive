# Zahra: an AI voice assistant app that uses your Windows PC for you

> A free, open-source Windows app, and an alternative to ChatGPT Skydive: talk to her, and she does the work on your PC.

**Zahra** (زهرة, "flower") is a free, open-source desktop assistant for **Windows 10 and 11**. She lives in a small glass bubble on your screen. Tell her what you want, by voice or by typing, in **Arabic or English**, and she does it on your PC: she looks at the screen, clicks, types, scrolls, opens apps and pages, moves and resizes windows, and draws on the desktop to show you things.

She works **in the background**. Your mouse and keyboard stay yours, and her own pointer shows what she is doing. Your speech is turned into text **on your PC**.

<p align="center">
  <img src="docs/media/orb-work.gif" alt="Zahra's bubble at work, with a label saying what she is doing" width="400">
  <img src="docs/media/window-resize.gif" alt="Zahra resizing, moving and snapping a window, with her pointer grabbing the corner" width="560">
</p>

**[Download the latest installer](https://github.com/4ls4mi/Zahra-Dive/releases/latest)** · [What she can do](#what-she-can-do) · [Any AI model](#use-any-ai-model) · [How she compares](#how-she-compares) · [Guide](#guide) · [Build from source](#build-from-source)

---

## What she can do

### Talk to her, in Arabic or English

Say **"Zahra, come to me"** (or «زهرة تعالي») and she wakes up. Then just say what you want. She answers in the language you speak: Egyptian Arabic when you speak Arabic, English when you speak English. She sticks to it and doesn't switch halfway through.

Everything she shows follows your language too, including the label under the bubble.

<p align="center"><img src="docs/media/pill-en-ar.png" alt="The label under the bubble in English (Clicking Save) and in Arabic" width="720"></p>

Speech recognition is Whisper large-v3-turbo running **on your own PC**, on your graphics card if you have one. Your voice is not uploaded.

### She uses your PC without taking your mouse

Zahra clicks, types, scrolls, presses keys and drags **in the background**, inside the app she is working on. You can keep working, browsing or watching a video meanwhile. Her own pointer flies to each spot and shows every action: a ripple for a click, a box for a drag, a squeeze for a key press.

<p align="center"><img src="docs/media/cursor-actions.gif" alt="Zahra's pointer clicking, dragging a selection, typing and scrolling" width="640"></p>

### Windows: resize, move, snap, maximize

Ask her to make a window bigger, drag it from a corner, put it on the left half, fill the screen, minimize it or bring it to the front. She does it through Windows itself, so it works on every app. The window glides to its new place while her pointer grabs the corner and pulls it, inside a glowing outline.

<p align="center"><img src="docs/media/window-resize.gif" alt="A window growing from its corner, moving to the centre and snapping to the right half" width="720"></p>

### She draws on your desktop

To explain something, point at a button or just for fun, she draws right on the screen: arrows, boxes and labels, or whole illustrations stroke by stroke, even animated ones. Drawings stay until you clear them.

<p align="center"><img src="docs/media/desktop-drawing.gif" alt="A flower drawn stroke by stroke on the desktop, swaying gently" width="420"></p>

### Use any AI model

Zahra comes with **[Free Claude Code](https://github.com/Alishahryar1/free-claude-code)** (FCC), a small local server that connects her to almost any AI provider. Nothing else needs to be installed.

1. Install Zahra with **Model providers (FCC)** ticked. If you skipped it, run **Zahra - set up model providers** from the Start menu.
2. Right-click the bubble, open **Brain**, and choose **Add a model provider…**. FCC's own page opens in your browser.
3. Add an API key (OpenAI, Gemini, OpenRouter, NVIDIA NIM, Anthropic…), sign in with a subscription, or point it at a model on your PC (Ollama, LM Studio, llama.cpp, any OpenAI-compatible server).
4. Back in **Brain**, choose **Refresh the model lists** and pick the model under **Your models (through FCC)**.

Your keys stay in FCC's settings on your PC (`%USERPROFILE%\.fcc`). Zahra never sees them.

### She asks before risky steps

Before something that can't be undone, such as sending a message or deleting files, she asks you. Answer on screen with **Allow / Don't allow**, by voice ("yes" / "no", or «آه» / «لأ»), or both.

<p align="center"><img src="docs/media/ask-card.png" alt="A card asking: Allow Send?" width="420"></p>

### Settings that stay out of your way

Right-click the bubble or the tray icon for settings: the brain she uses, how she answers, how fast she works, the languages she hears, the wake word and the safety prompt. Each choice explains itself in one line.

<p align="center"><img src="docs/media/menu.png" alt="Zahra's settings menu" width="360"></p>

### She keeps herself up to date

When a new version is out, a card appears beside the bubble. Choose **Update now** and she closes, updates and opens again.

<p align="center"><img src="docs/media/update-card.png" alt="A card saying a new version of Zahra is out, with Later and Update now" width="420"></p>

### Small things done carefully

- The label stays centred under the bubble, and slides back onto the screen when the bubble is near an edge.

  <p align="center"><img src="docs/media/pill-edges.png" alt="The label staying on screen at the left and right edges" width="720"></p>

- Arabic is joined and laid out right to left properly, never as broken separate letters.
- Say "stop", press Esc, or click the stop button on her label, and she stops at once.
- **New conversation** in her menu makes her forget earlier requests, whichever brain she uses.

---

## How she compares

On 14 December 2026, [Interesting Engineering reported](https://interestingengineering.com/ai-robotics/openai-skydive-chatgpt-desktop-control) that OpenAI is rolling out **Skydive**, which lets ChatGPT control desktop apps by voice or text. Here is how Zahra differs, going by that report:

| | **Zahra** | **ChatGPT Skydive** (as reported) |
|---|---|---|
| Windows | **Works today** on Windows 10 and 11 | macOS first; Windows planned, no date announced |
| Your mouse while it works | **Stays yours**: she acts in the background with her own pointer | It gives way when you move your mouse |
| Speech recognition | **On your PC** (Whisper) | Audio streams to the model |
| Arabic | **Built in**: Egyptian Arabic replies and an Arabic interface | No languages listed |
| Which AI | **Any**: Claude, OpenAI, Gemini, OpenRouter, Ollama, LM Studio, any OpenAI-compatible server | ChatGPT |
| Window tools | Resize from any corner, move, snap, maximize, minimize | Not described |
| Drawing on the desktop | **Yes**, with animations | Not described |
| Price and source | **Free, open source (AGPL-3.0)** | Part of ChatGPT |

Both ask before risky steps such as sending messages or deleting files.

---

## Install

1. Download `Zahra-x.y.z-Setup.exe` from the [latest release](https://github.com/4ls4mi/Zahra-Dive/releases/latest).
2. Run it. It installs for your user only, so no admin rights are needed.
3. Keep **Set up voice** ticked so she can hear you. It installs Python 3.12 if needed, faster-whisper and the Whisper large-v3-turbo model (about 1.6 GB, once).

### What she needs

- Windows 10 or 11, 64-bit.
- **A brain**:
  - **Claude** works on its own: install [Claude Code](https://docs.claude.com/en/docs/claude-code) and sign in.
  - **Any other model**: tick **Model providers (FCC)** in the installer (about 400 MB, downloaded once). Then connect OpenAI, Gemini, OpenRouter, Ollama, LM Studio or any OpenAI-compatible server. See [Use any AI model](#use-any-ai-model).
- **DeskDive**, the desktop-control engine she uses to see and act on the screen. If it is missing, she tells you how to install it.

---

## Guide

| You want to | Do this |
|---|---|
| Start or stop her | Click the bubble |
| Wake her by voice | Say "Zahra, come to me", «زهرة تعالي» or «زهرت علي» |
| Give a task | Speak, or right-click the bubble and type it |
| Stop her right now | Say "stop", press **Esc**, or click ■ on her label |
| Pause and resume (Claude) | Click ‖ on her label |
| Open settings | Right-click the bubble or the tray icon |
| Hide or show the bubble | Left-click the tray icon |
| Start fresh | **New conversation** in the menu |
| Remove her drawings | **Clear drawings** in the menu, or ask her |
| Move the bubble | Drag it anywhere. Its menu and label open toward the free side. |

**Things to try**

- "Open Notepad and write a shopping list."
- "Make this window bigger from the corner." / «كبّر الشباك ده»
- "Put Chrome on the left half and Explorer on the right."
- "Draw an arrow to the Save button."
- "Find the biggest files in my Downloads folder."

**Settings**

- **Brain**: Claude models, and every model you connect in **Add a model provider…**.
- **Answer with**: text on the desktop, her voice, or both.
- **Speed**: fast or careful.
- **Hears**: the languages she listens for. Fewer languages are quicker and get mixed up less.
- **Reacts to**: any speech, or only when you say her name.
- **Ask before risky steps**: on screen, by voice, or both.

---

## Build from source

You need [Rust](https://rustup.rs) (stable) and, for the installer, [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
cargo build --release --workspace
.\target\release\AlsamiStudio.exe --deskdive
```

Installer:

```powershell
iscc /DVersion=0.1.1 installer\zahra.iss
```

The program is shared with ALSAMI AI Code Studio (`AlsamiStudio.exe`); `--deskdive` opens Zahra. The workspace has three crates:

- `studio-core`: settings, models and history.
- `studio-engine`: the local API on 127.0.0.1.
- `studio-desktop`: the GPU-drawn app and the bubble (egui on wgpu), with her pointer, the window tools (`winctl.rs`) and the desktop drawings.

### Releases

Push a tag that matches the version in `Cargo.toml`:

```powershell
git tag v0.1.1
git push origin v0.1.1
```

GitHub Actions builds the app, makes the installer and publishes the release. Installed copies notice it within a few hours.

## License

GNU Affero General Public License v3.0 (AGPL-3.0-only). See [LICENSE](LICENSE).

Zahra includes [Free Claude Code](https://github.com/Alishahryar1/free-claude-code) 6.19.73 by Ali Khokhar, unchanged, under the same license. See [fcc/NOTICE.md](fcc/NOTICE.md).
