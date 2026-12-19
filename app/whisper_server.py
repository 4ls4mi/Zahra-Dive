"""Local speech-to-text server for the DeskDive bubble (and any OpenAI-style client) with the Whisper large-v3-turbo
that Code Studio's voice typing already uses. Loopback only; the audio never leaves this PC.

  POST /v1/audio/transcriptions   multipart: file (WAV), optional language -> {"text": "..."}
  GET  /v1/models                 {"data": [{"id": "large-v3-turbo"}]}

DeskDive: [profiles.whisper] adapter = "openai-transcribe", endpoint = "http://127.0.0.1:8178/v1".
usage: whisper_server.py <model folder> [port]   (run with tools/whisper-fast/venv's Python)
"""
from __future__ import annotations

import io
import json
import os
import sys
import threading
import wave
from email.parser import BytesParser
from email.policy import HTTP
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from pathlib import Path

sys.path.insert(0, str(Path(__file__).resolve().parent))
from whisper_live import RATE, VAD, free_gpu_mb, load, local_model_in_use, send, spoken  # noqa: E402  (CUDA setup, GPU/CPU choice, speech filters)

import numpy as np  # noqa: E402

MAX_BYTES = 60 * 1024 * 1024
model, device = load(sys.argv[1])  # "graphics card" when it has room, else "processor"
gpu = device == "graphics card"
lock = threading.Lock()  # one transcription at a time on the shared model


def follow_the_card() -> None:
    """The graphics card while the local chat model is not running (fast hearing), the processor while it is (so it
    keeps its writing speed): checked every 10 s, the model is moved between them without stopping the server."""
    global model, device, gpu
    import gc
    import time
    from faster_whisper import WhisperModel
    while True:
        time.sleep(10)
        try:
            busy = local_model_in_use()
            if gpu and busy:
                new = WhisperModel(sys.argv[1], device="cpu", compute_type="int8", cpu_threads=os.cpu_count() or 8)
                name = "processor"
            elif not gpu and not busy and free_gpu_mb() > 2200:
                new = WhisperModel(sys.argv[1], device="cuda", compute_type="float16")
                new.transcribe(np.zeros(RATE, np.float32), language="en", beam_size=1)   # warm up
                name = "graphics card"
            else:
                continue
            with lock:
                old, model, device, gpu = model, new, name, name == "graphics card"
            del old
            gc.collect()
            send("log", f"speech now on the {name}")
        except Exception as e:  # noqa: BLE001 - keep what works
            send("log", f"speech stays on the {device}: {e}")


threading.Thread(target=follow_the_card, daemon=True).start()


def pcm_from_wav(data: bytes) -> np.ndarray:
    with wave.open(io.BytesIO(data)) as w:
        if w.getsampwidth() != 2:
            raise ValueError("send 16-bit PCM WAV")
        frames = np.frombuffer(w.readframes(w.getnframes()), np.int16)
        if w.getnchannels() > 1:
            frames = frames.reshape(-1, w.getnchannels()).mean(axis=1).astype(np.int16)
        rate = w.getframerate()
    audio = frames.astype(np.float32) / 32768.0
    if rate != RATE and len(audio):
        n = int(len(audio) * RATE / rate)
        audio = np.interp(np.linspace(0, len(audio) - 1, n), np.arange(len(audio)), audio).astype(np.float32)
    return audio


def pick_language(audio: np.ndarray, language: str | None) -> str | None:
    """One language, or the most likely of a list such as "ar,en" (other languages are never used)."""
    if not language or "," not in language:
        return language or None
    allowed = [x.strip().split("-")[0] for x in language.split(",") if x.strip()]
    try:
        _, _, probs = model.detect_language(audio)
        # the first language (the one being spoken) stays unless another is clearly likelier
        p = dict(x for x in probs if x[0] in allowed)
        first = p.get(allowed[0], 0.0)
        other = max(allowed[1:], key=lambda k: p.get(k, 0.0)) if len(allowed) > 1 else allowed[0]
        return other if p.get(other, 0.0) > max(0.6, first * 3) else allowed[0]
    except Exception:  # noqa: BLE001
        return allowed[0]


def transcribe(audio: np.ndarray, language: str | None) -> str:
    with lock:
        language = pick_language(audio, language)
        segs, _ = model.transcribe(audio, language=language or None, beam_size=5 if gpu else 1,
                                   without_timestamps=True, condition_on_previous_text=False,
                                   no_speech_threshold=0.6, log_prob_threshold=-1.0, **VAD)
        return spoken(segs)   # music, silence and made-up sign-offs give ""


class Handler(BaseHTTPRequestHandler):
    def _json(self, code: int, body: dict) -> None:
        data = json.dumps(body, ensure_ascii=False).encode()
        self.send_response(code)
        self.send_header("Content-Type", "application/json")
        self.send_header("Content-Length", str(len(data)))
        self.end_headers()
        self.wfile.write(data)

    def do_GET(self):
        if self.path.rstrip("/") in ("/v1/models", ""):
            return self._json(200, {"data": [{"id": "large-v3-turbo", "device": device}]})
        self._json(404, {"error": "not found"})

    def do_POST(self):
        if self.path.rstrip("/") != "/v1/audio/transcriptions":
            return self._json(404, {"error": "not found"})
        size = int(self.headers.get("Content-Length") or 0)
        if not 0 < size <= MAX_BYTES:
            return self._json(413, {"error": "audio too large"})
        body = self.rfile.read(size)
        msg = BytesParser(policy=HTTP).parsebytes(
            b"Content-Type: " + self.headers.get("Content-Type", "").encode() + b"\r\n\r\n" + body)
        fields, audio = {}, None
        for part in msg.iter_parts():
            name = part.get_param("name", header="content-disposition")
            if name == "file":
                audio = part.get_payload(decode=True)
            elif name:
                fields[name] = (part.get_payload(decode=True) or b"").decode("utf-8", "replace").strip()
        if not audio:
            return self._json(400, {"error": "no file"})
        try:
            text = transcribe(pcm_from_wav(audio), fields.get("language", "") or None)
        except Exception as exc:  # noqa: BLE001
            return self._json(400, {"error": str(exc)[:200]})
        self._json(200, {"text": text})

    def log_message(self, *args):
        pass


if __name__ == "__main__":
    port = int(sys.argv[2]) if len(sys.argv) > 2 else 8178
    print(json.dumps({"type": "ready", "port": port, "device": device}), flush=True)
    ThreadingHTTPServer(("127.0.0.1", port), Handler).serve_forever()
