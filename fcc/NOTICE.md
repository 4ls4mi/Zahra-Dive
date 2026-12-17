# Free Claude Code (FCC) inside Zahra

`fcc/src` is **Free Claude Code 6.19.73** by Ali Khokhar, copied unchanged from its official release
`free_claude_code-6.19.73-py3-none-any.whl`
(SHA-256 `D4568F01248D6B1887219138E963DA0D58C8ADB557509F2BE1B6371EE2E728F6`).

- Source: https://github.com/Alishahryar1/free-claude-code
- License: GNU Affero General Public License v3.0 only. See `src/free_claude_code-6.19.73.dist-info/licenses/LICENSE`.

Zahra uses FCC as a local proxy (127.0.0.1:8082) so you can connect any model provider: OpenAI, Gemini, OpenRouter,
Ollama, LM Studio, llama.cpp, any OpenAI-compatible server and more. You add providers, API keys and subscriptions on FCC's
own page; they stay in FCC's settings on your PC (`%USERPROFILE%\.fcc`).

`constraints.txt` pins the exact versions of FCC's dependencies that Zahra was tested with.
`scripts/setup-models.ps1` packs `src` back into the wheel and installs it with those versions.
