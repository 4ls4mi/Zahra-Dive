"""Live voice typing for Code Studio with Whisper large-v3-turbo (Egyptian Arabic + English), on this PC.

The app writes raw 16 kHz mono 16-bit microphone audio to stdin and closes it to stop.
Prints one JSON line per event: ready, partial (the sentence so far), final (a finished sentence), error, log.
Runs on the graphics card when it has room, otherwise on the processor.
usage: whisper_live.py <model folder> [auto|ar|en]
"""
from __future__ import annotations

import json
import os
import subprocess
import sys
import threading
import time
from pathlib import Path

# cuBLAS 12 / cuDNN 9 for the graphics card: WHISPER_CUDA_LIBS, the nvidia-* wheels in this venv (Install.ps1 -LiveVoice),
# or a PyTorch already on this PC (no extra download)
def _cuda_dirs():
    env = os.environ.get("WHISPER_CUDA_LIBS", "")
    if env:
        yield Path(env)
    site = Path(sys.executable).resolve().parent.parent / "Lib" / "site-packages"
    yield from (site / "nvidia").glob("*/bin")
    yield Path(r"D:\ai for images-videos-and sounds\Apps\RadioDramaStudio\.venv\Lib\site-packages\torch\lib")


for lib in _cuda_dirs():
    if lib.is_dir() and (any(lib.glob("cublas64_12.dll")) or any(lib.glob("cudnn*9*.dll"))):
        os.add_dll_directory(str(lib))
        os.environ["PATH"] = str(lib) + os.pathsep + os.environ["PATH"]

import numpy as np  # noqa: E402
from faster_whisper import WhisperModel  # noqa: E402

RATE = 16000
out_lock = threading.Lock()

# What Whisper "hears" in silence, music or noise: subtitle credits and sign-offs from its training videos.
# Text made only of these is dropped, so they never reach the orb as a request.
GHOST_PHRASES = [
    "شكرا لكم", "شكرا لك", "شكرا للمشاهدة", "شكرا على المشاهدة", "شكرا لمشاهدتكم", "شكرا", "موسيقى", "موسيقي",
    "اشتركوا في القناة", "اشترك في القناة", "لا تنسوا الاشتراك في القناة", "ترجمة نانسي قنقر", "نانسي قنقر",
    "السلام عليكم ورحمة الله وبركاته", "تصبحون على خير", "مع السلامة", "الى اللقاء", "إلى اللقاء",
    "thank you", "thanks", "thank you for watching", "thanks for watching", "thank you so much for watching",
    "please subscribe", "subscribe to my channel", "like and subscribe", "bye", "bye bye", "you",
    "music", "applause", "silence", "subtitles by the amara org community", "amaraorg",
]


def _norm(t: str) -> str:
    import re
    import unicodedata
    t = unicodedata.normalize("NFKC", t).lower()
    t = re.sub(r"[\u064b-\u065f\u0670\u0640]", "", t)          # Arabic marks and tatweel
    t = t.replace("أ", "ا").replace("إ", "ا").replace("آ", "ا").replace("ى", "ي").replace("ة", "ه")
    t = re.sub(r"[\[\]()♪♫*.,!?؟،:;\"'…\-]+", " ", t)
    return " ".join(t.split())


_GHOSTS = sorted({_norm(p) for p in GHOST_PHRASES}, key=len, reverse=True)


def clean(text: str) -> str:
    """The text, or "" when it is only phrases Whisper makes up from silence or music."""
    rest = _norm(text)
    if not rest:
        return ""
    for g in _GHOSTS:
        rest = (" " + rest + " ").replace(" " + g + " ", " ").strip()
    return text.strip() if rest else ""


def spoken(segs) -> str:
    """Join the segments that are really speech: Whisper marks the made-up ones as likely silence."""
    out = []
    for s in segs:
        if getattr(s, "no_speech_prob", 0.0) > 0.6 and getattr(s, "avg_logprob", 0.0) < -0.5:
            continue
        if getattr(s, "avg_logprob", 0.0) < -1.2:
            continue
        out.append(s.text.strip())
    return clean(" ".join(out).strip())


# Silero voice detection (shipped with faster-whisper) cuts music, noise and silence out before reading
VAD = dict(vad_filter=True, vad_parameters=dict(threshold=0.5, min_speech_duration_ms=200, min_silence_duration_ms=300, speech_pad_ms=200))


def send(kind: str, text: str = "") -> None:
    with out_lock:
        sys.stdout.write(json.dumps({"type": kind, "text": text}, ensure_ascii=False) + "\n")
        sys.stdout.flush()


def free_gpu_mb() -> int:
    try:
        r = subprocess.run(["nvidia-smi", "--query-gpu=memory.free", "--format=csv,noheader,nounits"],
                           capture_output=True, text=True, timeout=5, creationflags=0x08000000)
        return int(r.stdout.split()[0])
    except Exception:
        return 0


def local_model_in_use() -> bool:
    """True while the chat model actually runs on this PC (Basalt or llama.cpp): its expert cache takes every free
    MB of the graphics card, and 2.5 GB held here halves its writing speed. Speech then uses the processor.
    A local model that is only chosen in settings (not loaded) does not count: speech then gets the graphics card,
    which hears you many times faster. STUDIO_WHISPER_GPU=1 forces the graphics card anyway."""
    if os.environ.get("STUDIO_WHISPER_GPU") == "1":
        return False
    try:
        out = subprocess.run(["tasklist", "/fo", "csv", "/nh"], capture_output=True, text=True, timeout=5,
                             creationflags=getattr(subprocess, "CREATE_NO_WINDOW", 0)).stdout.lower()
        return "basalt.exe" in out or "llama-server.exe" in out
    except (OSError, subprocess.SubprocessError):
        return False


def load(model_dir: str) -> tuple[WhisperModel, str]:
    if not local_model_in_use() and free_gpu_mb() > 2200:
        try:
            m = WhisperModel(model_dir, device="cuda", compute_type="float16")
            m.transcribe(np.zeros(RATE, np.float32), language="en", beam_size=1)  # warm up
            return m, "graphics card"
        except Exception as e:  # no room or no CUDA: use the processor
            send("log", f"graphics card not used: {e}")
    m = WhisperModel(model_dir, device="cpu", compute_type="int8", cpu_threads=os.cpu_count() or 8)
    return m, "processor"


def main() -> None:
    model_dir = sys.argv[1]
    lang_opt = (sys.argv[2] if len(sys.argv) > 2 else "auto").lower()
    buf = bytearray()          # audio of the sentence being spoken
    lock = threading.Lock()
    done = threading.Event()
    # "auto" = any language; "ar,en" = only these (the likelier of the two is used for each phrase)
    lang = [None if lang_opt == "auto" else lang_opt]
    fast = len(sys.argv) > 3 and sys.argv[3].lower() == "fast"

    def reader() -> None:
        stdin = sys.stdin.buffer
        while True:
            chunk = stdin.read(3200)  # 100 ms
            if not chunk:
                break
            with lock:
                buf.extend(chunk)
        done.set()

    threading.Thread(target=reader, daemon=True).start()  # listen first, load second: nothing is lost
    if fast:
        # the orb may have just started the server: give it time (audio is kept meanwhile)
        for _ in range(60):
            if server_up() or done.is_set():
                break
            time.sleep(0.5)
    if fast and server_up():
        # The speech server Code Studio already runs answers in well under a second, even while
        # the local model fills the graphics card; loading a second copy here would be slow.
        send("ready", "speech server")
        fast_loop(buf, lock, done, lambda pcm: server_text(pcm, preferred(lang[0])), True)
        return
    model, where = load(model_dir)
    gpu = where == "graphics card"
    send("ready", where)

    def transcribe(pcm: bytes) -> str:
        audio = np.frombuffer(pcm, np.int16).astype(np.float32) / 32768
        if len(audio) < RATE // 4:
            return ""
        segs, info = model.transcribe(audio, language=pick_language(model, audio, lang[0]), beam_size=5 if gpu else 1, without_timestamps=True,
                                      condition_on_previous_text=False, no_speech_threshold=0.6, log_prob_threshold=-1.0, **VAD)
        return spoken(segs)

    def level(pcm: bytes) -> float:
        a = np.frombuffer(pcm, np.int16).astype(np.float32)
        return float(np.sqrt(np.mean(a * a)) / 32768) if len(a) else 0.0

    last_len, last_partial = 0, ""
    if fast:
        fast_loop(buf, lock, done, transcribe, gpu)
        return
    step = 0.5 if gpu else 1.5        # how often the sentence so far is re-read
    while True:
        finished = done.wait(step)
        with lock:
            pcm = bytes(buf)
        # a sentence ends after 0.8 s of quiet, at 25 s, or when the mic is stopped
        tail = pcm[-int(0.8 * RATE) * 2:]
        spoke = level(pcm) > 0.004 if pcm else False
        quiet_end = len(pcm) > RATE * 2 and spoke and level(tail) < 0.0035
        if finished or quiet_end or len(pcm) > 25 * RATE * 2:
            text = transcribe(pcm) if spoke else ""
            with lock:
                del buf[:len(pcm)]
            if text:
                send("final", text)
            last_len, last_partial = 0, ""
            if finished:
                break
            continue
        if len(pcm) - last_len >= RATE * 2 * step * 0.8 and spoke:
            last_len = len(pcm)
            text = transcribe(pcm)
            if text and text != last_partial:
                last_partial = text
                send("partial", text)


SERVER = os.environ.get("STUDIO_WHISPER_URL", "http://127.0.0.1:8178/v1")


def server_up() -> bool:
    import urllib.request
    try:
        with urllib.request.urlopen(SERVER + "/models", timeout=1.5) as r:
            return r.status == 200
    except Exception:
        return False


def preferred(lang: str | None) -> str | None:
    """The list with the language you are speaking now first (the bubble keeps it in WHISPER_LANG_FILE)."""
    if not lang or "," not in lang:
        return lang
    try:
        want = Path(os.environ["WHISPER_LANG_FILE"]).read_text(encoding="utf-8").strip()
        if sorted(x.strip() for x in want.split(",")) == sorted(x.strip() for x in lang.split(",")):
            return want
    except Exception:  # noqa: BLE001 - no file yet: the list as given
        pass
    return lang


def pick_language(model, audio, lang: str | None) -> str | None:
    """One language, or the most likely of a list such as "ar,en". The first one (the language you are
    speaking) is kept unless another is clearly likelier, so a short or mixed phrase does not flip it."""
    lang = preferred(lang)
    if not lang or "," not in lang:
        return lang
    allowed = [x.strip() for x in lang.split(",") if x.strip()]
    try:
        _, _, probs = model.detect_language(audio)
        p = dict(x for x in probs if x[0] in allowed)
        first = p.get(allowed[0], 0.0)
        other = max(allowed[1:], key=lambda k: p.get(k, 0.0))
        return other if p.get(other, 0.0) > max(0.6, first * 3) else allowed[0]
    except Exception:
        return allowed[0]


def server_text(pcm: bytes, lang: str | None) -> str:
    """Transcribe through the local speech server (OpenAI-style /audio/transcriptions)."""
    import io
    import urllib.request
    import uuid
    import wave
    if len(pcm) < RATE // 2:
        return ""
    wav = io.BytesIO()
    with wave.open(wav, "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(RATE)
        w.writeframes(pcm)
    b = uuid.uuid4().hex
    parts = [f'--{b}\r\nContent-Disposition: form-data; name="model"\r\n\r\nlarge-v3-turbo\r\n'.encode()]
    if lang:
        parts.append(f'--{b}\r\nContent-Disposition: form-data; name="language"\r\n\r\n{lang}\r\n'.encode())
    parts.append(f'--{b}\r\nContent-Disposition: form-data; name="file"; filename="a.wav"\r\nContent-Type: audio/wav\r\n\r\n'.encode() + wav.getvalue() + b"\r\n")
    parts.append(f"--{b}--\r\n".encode())
    req = urllib.request.Request(SERVER + "/audio/transcriptions", data=b"".join(parts), headers={"Content-Type": f"multipart/form-data; boundary={b}"})
    try:
        with urllib.request.urlopen(req, timeout=20) as r:
            return clean(str(json.loads(r.read()).get("text", "")))
    except Exception as e:
        send("log", f"speech server: {e}")
        return ""


def fast_loop(buf: bytearray, lock: threading.Lock, done: threading.Event, transcribe, gpu: bool) -> None:
    """Commands for the DeskDive orb: a phrase ends as soon as you pause, even over background noise.

    The quiet level is learned from the room (noise floor), so steady noise no longer hides the pause.
    A phrase also ends when its words stop changing, which catches pauses that noise covers completely.
    Audio with no speech is dropped instead of piling up.
    """
    frame = RATE // 10 * 2                     # 100 ms of 16-bit audio
    history: list[float] = []                  # recent 100 ms levels, speech and quiet alike
    step = 0.25 if gpu else 0.7
    last_text, same_since, last_read = "", 0.0, 0.0
    signalled = False                          # "speech" sent for this phrase (the orb shows it at once)

    def frames(pcm: bytes) -> list[float]:
        out = []
        for i in range(0, len(pcm) - frame + 1, frame):
            a = np.frombuffer(pcm[i:i + frame], np.int16).astype(np.float32)
            out.append(float(np.sqrt(np.mean(a * a)) / 32768))
        return out

    while True:
        finished = done.wait(step)
        with lock:
            pcm = bytes(buf)
        lv = frames(pcm)
        history = (history + lv[-int(step * 10) - 1:])[-80:]
        floor = float(np.percentile(history, 20)) if len(history) >= 5 else 0.002
        speech = max(0.004, floor * 2.6 + 0.0015)
        loud = [i for i, x in enumerate(lv) if x > speech]
        if not loud:
            # nothing said yet: keep only the last second, so noise never builds up
            if len(pcm) > RATE * 2 * 2:
                with lock:
                    del buf[:len(pcm) - RATE * 2]
            last_text = ""
            signalled = False
            if finished:
                break
            continue
        if not signalled:
            signalled = True
            send("speech")   # a voice: the orb shows that it hears you before any words are read
        quiet = max(floor * 1.8, speech * 0.6)
        tail = lv[-5:]                               # the last half second
        spoken = (len(lv) - loud[0]) / 10            # seconds since speech began
        paused = spoken >= 0.5 and len(tail) == 5 and all(x < quiet for x in tail)
        now = time.monotonic()
        text = ""
        if not paused and not finished and now - last_read >= step and spoken >= 0.4:
            last_read = now
            text = transcribe(pcm)
            if text and text != last_text:
                last_text, same_since = text, now
                send("partial", text)
        settled = bool(last_text) and spoken >= 0.8 and now - same_since >= (0.7 if gpu else 1.6)
        if finished or paused or settled or len(pcm) > 20 * RATE * 2:
            final = transcribe(pcm) if (paused or finished or not last_text) else last_text
            with lock:
                del buf[:len(pcm)]
            if final:
                send("final", final)
            last_text, same_since = "", 0.0
            signalled = False
            if finished:
                break


if __name__ == "__main__":
    try:
        main()
    except Exception as e:  # report instead of dying silently
        send("error", str(e))
        sys.exit(1)
