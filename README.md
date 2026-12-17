# Zahra

Zahra is a desktop assistant for Windows that lives in a small glass bubble on your screen. Talk to her in Arabic or English (or type), and she works on your PC: she looks at the screen, clicks, types, opens apps and pages, and draws on the desktop to show you things. Her own pointer shows what she is doing, so your mouse stays yours.

## Install

1. Download `Zahra-x.y.z-Setup.exe` from the [latest release](https://github.com/4ls4mi/Zahra/releases/latest).
2. Run it. It installs for your user only (no admin needed).
3. Keep **Set up voice** ticked so she can hear you. It installs Python 3.12 if needed, faster-whisper and the Whisper large-v3-turbo model (about 1.6 GB, once). Speech is turned into text on your PC only.

Zahra updates herself: when a new release is out she shows a card beside the bubble; choose **Update now** and she closes, updates and opens again. You can also pick **Check for updates** in her menu.

## What she needs

- Windows 10 or 11, 64-bit.
- A brain, one of:
  - **Claude**: [Claude Code](https://docs.claude.com/en/docs/claude-code) signed in with your account.
  - **ChatGPT**: your ChatGPT sign-in.
  - **A cloud model** you connect (Qwen, an Anthropic key and others).
- **DeskDive**, the desktop control engine she uses to see and act on the screen. If it is missing she tells you how to install it.

## Using her

- **Click the bubble** to start or stop her. **Right-click** it (or the tray icon) for settings.
- **Wake word**: say "Zahra, come to me" (or «زهرة تعالي», «زهرت علي») while she is off.
- **Stop**: say "stop", press Esc, or click the stop button on her label.
- **Ask me before risky steps**: on screen (a card with Allow / Don't allow), by voice ("yes" / "no", also in Arabic), or both.
- **Languages she hears**: pick them in the menu. Fewer languages are quicker and mix up less.

## Build from source

You need [Rust](https://rustup.rs) (stable) and, for the installer, [Inno Setup 6](https://jrsoftware.org/isinfo.php).

```powershell
cargo build --release --workspace
.\target\release\AlsamiStudio.exe --deskdive
```

Installer:

```powershell
iscc /DVersion=0.1.0 installer\zahra.iss
```

The app is the same program as ALSAMI AI Code Studio (`AlsamiStudio.exe`); `--deskdive` opens Zahra. The workspace has three crates: `studio-core` (settings, models, history), `studio-engine` (the local API on 127.0.0.1) and `studio-desktop` (the GPU-drawn app and the bubble, egui on wgpu).

## Releases

Push a tag that matches the version in `Cargo.toml`:

```powershell
git tag v0.1.0
git push origin v0.1.0
```

GitHub Actions builds the app, makes the installer and publishes the release. Installed copies see it within a few hours.

## License

MIT. See [LICENSE](LICENSE).
