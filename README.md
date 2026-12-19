# Zahra Dive: an AI voice assistant app that uses your Windows PC for you

> A free, open-source Windows app, and an alternative to ChatGPT Skydive: talk to her, and she does the work on your PC.

**Zahra** (زهرة, "flower") is a free, open-source desktop assistant for **Windows 10 and 11**. She lives in a small glass bubble on your screen. Tell her what you want, by voice or by typing, in **Arabic or English**, and she does it on your PC: she looks at the screen, clicks, types, scrolls, opens apps and pages, moves and resizes windows, and draws on the desktop to show you things.

She works **in the background**. Your mouse and keyboard stay yours, and her own pointer shows what she is doing. Your speech is turned into text **on your PC**.

<p align="center">
  <img src="docs/media/orb-work.gif" alt="Zahra's bubble at work, with a label saying what she is doing" width="400">
  <img src="docs/media/window-resize.gif" alt="Zahra resizing, moving and snapping a window, with her pointer grabbing the corner" width="560">
</p>

**[Download the latest installer](https://github.com/4ls4mi/Zahra-Dive/releases/latest)** · [Quick start](#quick-start) · [What she can do](#what-she-can-do) · [Any AI model](#use-any-ai-model) · [How she compares](#how-she-compares) · [Guides](#guides) · [Privacy](#privacy) · [Troubleshooting](#troubleshooting) · [Build from source](#build-from-source)

---

## Quick start

1. **Download** `Zahra-x.y.z-Setup.exe` from the [latest release](https://github.com/4ls4mi/Zahra-Dive/releases/latest) and run it. It installs for your user only, so no admin rights are needed.
2. **Pick what to set up.** Keep **voice** ticked so she can hear you, and **Model providers** if you want to use models other than Claude.

   <p align="center"><img src="docs/media/installer-options.png" alt="The installer's options: set up voice, model providers (FCC), desktop shortcut, start with Windows" width="700"></p>

3. **Give her a brain.** Either install [Claude Code](https://docs.claude.com/en/docs/claude-code) and sign in, or [connect any model](#use-any-ai-model) through the built-in model providers.
4. **Click the bubble** (or say **"Zahra, come to me"**) and tell her what to do.

---

## What she can do

### Talk to her, in Arabic or English

Say **"Zahra, come to me"** (or «زهرة تعالي») and she wakes up. Then just say what you want. She answers in the language you speak: Egyptian Arabic when you speak Arabic, English when you speak English. She sticks to it and doesn't switch halfway through.

Everything she shows follows your language too, including the label under the bubble.

<p align="center"><img src="docs/media/pill-en-ar.png" alt="The label under the bubble in English (Clicking Save) and in Arabic" width="720"></p>

Speech recognition is Whisper large-v3-turbo running **on your own PC**, on your graphics card if you have one. Your voice is not uploaded. She shows "Heard: …" the moment you start talking. Speech stays on the graphics card (many times faster) unless a local chat model is actually running there; then it moves to the processor so the model keeps its speed, and back again when the model stops. Music, noise and silence are filtered out before she reads anything, so the stock phrases speech models make up from them ("thanks for watching", «شكرا للمشاهدة») never reach her as a request.

The bubble shows what she is doing at a glance: it ripples while she listens, and its label says each step while she works, in your language.

<p align="center">
  <img src="docs/media/orb-hear.gif" alt="The bubble rippling while Zahra listens" width="260">
  <img src="docs/media/orb-work.gif" alt="The bubble at work, with an English label" width="300">
  <img src="docs/media/orb-workar.gif" alt="The bubble at work, with an Arabic label" width="300">
</p>

| The bubble | Means |
|---|---|
| Still and grey, label "Stopped" | She is off. Click it or say her name. |
| Rippling | She is listening to you. |
| Glowing, with a label | She is working. The label says the step: "Opening Chrome", "Clicking Save"… |
| A card beside it | She is asking you something, or a new version is ready. |

### She uses your PC without taking your mouse

Zahra clicks, types, scrolls, presses keys and drags **in the background**, inside the app she is working on. You can keep working, browsing or watching a video meanwhile. Her own pointer flies to each spot and shows every action: a ripple for a click, a box for a drag, a squeeze for a key press. Her marker is drawn only inside the window she is working in, never over the rest of your desktop, and pages she opens in her hidden browser can no longer lock or trap your cursor.

<p align="center"><img src="docs/media/cursor-actions.gif" alt="Zahra's pointer clicking, dragging a selection, typing and scrolling" width="640"></p>

### She types in any language

She types Arabic, English or any other language straight into the app, **whatever your keyboard layout is set to**. No switching layouts, no gibberish: the text arrives exactly as she wrote it, joined and right to left for Arabic.

<p align="center"><img src="docs/media/typing-arabic.gif" alt="Arabic and English typed into a notes window, word by word" width="640"></p>

### Windows: resize, move, snap, maximize

Ask her to make a window bigger, drag it from a corner, put it on the left half, fill the screen, minimize it or bring it to the front. She does it through Windows itself, so it works on every app. The window glides to its new place while her pointer grabs the corner and pulls it, inside a glowing outline.

<p align="center"><img src="docs/media/window-resize.gif" alt="A window growing from its corner, moving to the centre and snapping to the right half" width="720"></p>

### She draws on your desktop

To explain something, point at a button or just for fun, she draws right on the screen: arrows, boxes and labels, or whole illustrations stroke by stroke, even animated ones. Drawings stay until you clear them.

<p align="center"><img src="docs/media/desktop-drawing.gif" alt="A flower drawn stroke by stroke on the desktop, swaying gently" width="420"></p>

### Use any AI model

Zahra comes with **[Free Claude Code](https://github.com/Alishahryar1/free-claude-code)** (FCC), a small local server that connects her to **more than 60 AI providers**. It is built in: you don't need any other app.

<p align="center">
  <img src="docs/media/brain-models.png" alt="The Brain menu listing models connected through FCC: DeepSeek, Gemini, LM Studio, OpenRouter, with an Add a model provider button" width="300">
  <img src="docs/media/fcc-providers.png" alt="FCC's Providers page with Connect and Configure buttons for each provider" width="520">
</p>

| Kind | Examples | What you need |
|---|---|---|
| Sign in with a subscription | OpenAI / ChatGPT, GitHub Copilot | Click **Connect** and sign in |
| Cloud API key | OpenAI, Gemini, Anthropic, OpenRouter, DeepSeek, Groq, Mistral, xAI, NVIDIA NIM, Together, Fireworks, Cerebras, Qwen Cloud, Kimi… | Paste the key under **Configure** |
| Models on your PC | Ollama, LM Studio, llama.cpp | The app running on your PC |
| Anything else | Any OpenAI-compatible server | Its address and key |

See the [step-by-step guide](#connect-a-model-provider) below. Your keys stay in FCC's settings on your PC (`%USERPROFILE%\.fcc`); Zahra never sees them.

### She asks before risky steps

Before something that can't be undone, such as sending a message or deleting files, she asks you. Click **Allow / Don't allow**, or just say it: "yes" / "no", «آه» / «موافق» / «لأ» / «مش موافق». A spoken answer works whenever a card is showing. A new card ignores clicks for a moment, so a double click can never answer the next question by mistake.

<p align="center"><img src="docs/media/ask-card.png" alt="A card asking: Allow Send?" width="420"></p>

### Settings that stay out of your way

Right-click the bubble or the tray icon for settings: the brain she uses, how she answers, how fast she works, the languages she hears, the wake word and the safety prompt. Each choice explains itself in one line.

<p align="center"><img src="docs/media/menu.png" alt="Zahra's settings menu" width="360"></p>

### She keeps herself up to date

When a new version is out, a card appears beside the bubble once she is idle. Choose **Update now** and she closes, updates and opens again. An update only replaces the app (about 10 MB); it never downloads voice or models.

<p align="center"><img src="docs/media/update-card.png" alt="A card saying a new version of Zahra is out, with Later and Update now" width="420"></p>

### Small things done carefully

- The label stays centred under the bubble, and slides back onto the screen when the bubble is near an edge.

  <p align="center"><img src="docs/media/pill-edges.png" alt="The label staying on screen at the left and right edges" width="720"></p>

- Arabic is joined and laid out right to left properly, never as broken separate letters, also while you type a command to her.
- Opened from ALSAMI AI Code Studio's Zahra switch, she closes when that Studio closes.
- Opened on her own while the Studio is on your PC, she asks once whether to **connect to Code Studio** or **run on her own** (with "Remember my choice"); switch later from her menu.
- **Add a model provider…** only opens the page once the providers server answers, and says what to do when it does not.
- With ALSAMI AI Code Studio on the PC and Claude as her brain, she can **reverse-search** what you are looking at ("what is this?", "find out about this video"): she captures the window or a few frames of a playing video, searches Yandex images in a hidden browser, and tells you what it shows and where it comes from, with Google Lens and Bing links to check yourself. The pictures go to Yandex only when you ask, and she never names a private person from a face.
- Her pointer and the "Zahra" label on it share her bubble's design and animations.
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
4. **Already have Whisper or FCC?** (for example from ALSAMI AI Code Studio) The installer asks for their folders and links Zahra to them, so nothing is downloaded or copied:
   - **Whisper folder**: the one that holds `venv` and `models\large-v3-turbo` (in the Studio: `tools\whisper-fast`).
   - **FCC folder**: the one that holds `.venv\Scripts\fcc-server.exe` (in the Studio: `free-claude-code`).

   Leave a box empty to download that part. To change it later, run **Zahra - use voice and model files I already have** from the Start menu. Uninstalling Zahra only removes the links, never the folders they point to.

### What she needs

- Windows 10 or 11, 64-bit.
- **A brain**:
  - **Claude** works on its own: install [Claude Code](https://docs.claude.com/en/docs/claude-code) and sign in.
  - **Any other model**: tick **Model providers (FCC)** in the installer (about 400 MB, downloaded once). Then connect OpenAI, Gemini, OpenRouter, Ollama, LM Studio or any OpenAI-compatible server. See [Use any AI model](#use-any-ai-model).
- **DeskDive**, the desktop-control engine she uses to see and act on the screen. If it is missing, she tells you how to install it.

---

## Guides

### Everyday use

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

### Connect a model provider

1. **Set up model providers once.** If you ticked **Model providers (FCC)** in the installer, it is done. If not, open the Start menu and run **Zahra - set up model providers**. It downloads Python 3.14 and FCC's packages (about 400 MB) into Zahra's own folder, so nothing else on your PC changes.
2. **Open the providers page.** Right-click the bubble, open **Brain**, and click **Add a model provider…**. FCC starts by itself and its page opens in your browser at `http://127.0.0.1:8082/admin`.
3. **Add a provider.**
   - *Subscription*: click **Connect** next to OpenAI / ChatGPT or GitHub Copilot and sign in.
   - *API key*: click **Configure** next to the provider, paste the key, then **Apply** at the bottom.
   - *Model on your PC*: start Ollama or LM Studio first, then **Configure** it on the page (the usual address is filled in).
4. **Choose the model.** Open **Model Config** on the same page and pick the model under **Default Model**. You can set different models for the Opus, Sonnet and Haiku slots; each one shows up in Zahra's list.
5. **Pick it in Zahra.** Back in the bubble's menu, click **Refresh the model lists**, open **Brain** and pick the model under **Your models (through FCC)**.

### Use a free local model (no account)

1. Install [Ollama](https://ollama.com) or [LM Studio](https://lmstudio.ai) and download a model that handles tools well, for example a Qwen 3 model.
2. Keep it running, then follow [Connect a model provider](#connect-a-model-provider) and choose **Ollama** or **LM Studio**.
3. Everything, from your voice to the model, now stays on your PC. Bigger models are slower but make fewer mistakes; set **Speed** to **Careful** for hard tasks.

Have ALSAMI AI Code Studio's local models on this PC (Basalt or llama.cpp)? Pick one under **Brain → Local models (this PC)**, even when she runs on her own: she starts it herself from the Studio's model files, no Studio window needed, and waits until it is ready. **Memory & speed** picks its preset (context size and speed, for example Max speed 128K).

### Change the languages she hears

Open the menu and pick **Hears**. Choose only the languages you speak: with fewer languages she understands faster and mixes them up less. She always answers in the language you used.

### Settings

- **Brain**: Claude models, and every model you connect in **Add a model provider…**.
- **Answer with**: text on the desktop, her voice, or both.
- **Talking voice**: **Microsoft voices** (clearer and more natural, with Egyptian Arabic "Hoda" and Arabic "Naayf") or **Windows basic** (the classic voices, English only on many PCs). Both are built into Windows; nothing is downloaded.
- **Thinking**: off, low, medium or high: how much she thinks before each step, for every brain (local, connected models and Claude).
- **Microphone**: the Windows default or a microphone you pick.
- **Hears**: the languages she listens for. Fewer languages are quicker and get mixed up less.
- **Reacts to**: any speech, or only when you say her name.
- **Ask before risky steps**: on screen, by voice, or both.

---

## Privacy

- **Your voice** is turned into text on your PC by Whisper. No audio leaves your PC.
- **Screenshots** of the window she works on go only to the brain you picked: Claude, the provider you connected, or a model on your own PC. A reverse search you ask for also uploads its pictures to Yandex image search.
- **API keys** stay in FCC's settings on your PC (`%USERPROFILE%\.fcc`). Zahra never reads or sends them.
- **No accounts, no telemetry.** Besides the brain you picked, Zahra only connects to GitHub, to check for a new version. Setup downloads its parts once (Python packages, the speech model, FCC).

---

## Troubleshooting

| Problem | Fix |
|---|---|
| "Voice is not set up" | If Whisper is already on your PC, run **Zahra - use voice and model files I already have** from the Start menu and choose its folder. Otherwise run **Zahra - set up voice**. |
| Arabic answers are read in an English voice | Set **Talking voice** to **Microsoft voices**. To add more voices: Windows Settings › Time & language › Speech › Add voices. |
| She doesn't hear me | Check **Listen with the microphone** in the menu and Windows' microphone privacy settings. If voice wasn't set up, run **Zahra - set up voice** from the Start menu. |
| "Model providers are not installed" | Run **Zahra - set up model providers** from the Start menu, then try again. |
| "None connected yet" under Brain | Add a provider on FCC's page, pick it in **Model Config**, then **Refresh the model lists**. |
| "FCC did not start on port 8082" | Another program uses port 8082. Close it, or set `PORT` in `%USERPROFILE%\.fcc\.env`. |
| A task goes wrong | Say "stop" or press **Esc**, then try smaller steps, or set **Speed** to **Careful**. |
| She mixes up languages | Narrow **Hears** to the languages you speak. |
| The label is hard to read | Drag the bubble away from the screen edge; the label follows. |

---

## Build from source

You need [Rust](https://rustup.rs) (stable) and, for the installer, [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
cargo build --release --workspace
.\target\release\AlsamiStudio.exe --deskdive
```

Installer:

```powershell
iscc /DVersion=0.1.10 installer\zahra.iss
```

The program is shared with ALSAMI AI Code Studio (`AlsamiStudio.exe`); `--deskdive` opens Zahra. The workspace has three crates:

- `studio-core`: settings, models and history.
- `studio-engine`: the local API on 127.0.0.1.
- `studio-desktop`: the GPU-drawn app and the bubble (egui on wgpu), with her pointer, the window tools (`winctl.rs`) and the desktop drawings.

Other folders:

- `fcc/`: Free Claude Code 6.19.73, unchanged, and the exact versions of its packages (`constraints.txt`).
- `vinput/`: the background-input tool that clicks and types without moving your mouse.
- `scripts/`: `setup-voice.ps1` and `setup-models.ps1`, which the installer runs.
- `installer/`: the Inno Setup script.

To test a second copy beside an installed one, set `CODE_STUDIO_PORT` (her engine, default 8765) and `ZAHRA_FCC_PORT` (FCC, default 8082) to free ports.

### Releases

Push a tag that matches the version in `Cargo.toml`:

```powershell
git tag v0.1.6
git push origin v0.1.6
```

GitHub Actions builds the app, makes the installer and publishes the release. Installed copies notice it within a few hours.

## License

GNU Affero General Public License v3.0 (AGPL-3.0-only). See [LICENSE](LICENSE).

Zahra includes [Free Claude Code](https://github.com/Alishahryar1/free-claude-code) 6.19.73 by Ali Khokhar, unchanged, under the same license. See [fcc/NOTICE.md](fcc/NOTICE.md).
