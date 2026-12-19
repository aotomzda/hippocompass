#!/usr/bin/env python3
"""Thin OpenAI-compatible local Kokoro TTS service.

Serves GET /health, GET /v1/health, GET /v1/audio/voices and POST /v1/audio/speech on loopback.
Synthesis happens entirely in memory: raw float samples are converted to a
16-bit mono WAV byte string with numpy + wave + io.BytesIO and written straight
to the HTTP response. No audio or temporary files are ever created on disk.
"""

from __future__ import annotations

import argparse
import io
import json
import math
import os
import signal
import sys
import threading
import time
import wave
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer
from urllib.parse import urlparse

import numpy as np
from kokoro_onnx import Kokoro

SERVICE_NAME = "kokoro-tts"
MODEL_NAME = "kokoro-v1.0"
MAX_BODY_BYTES = 1024 * 1024  # 1 MiB JSON request cap
MAX_INPUT_CHARS = 4000
MIN_SPEED = 0.5
MAX_SPEED = 2.0
LOOPBACK_HOSTS = {"127.0.0.1", "localhost"}

# kokoro-onnx voice prefix -> espeak language code
VOICE_LANG_PREFIXES = {
    "af": "en-us",
    "am": "en-us",
    "bf": "en-gb",
    "bm": "en-gb",
    "jf": "ja",
    "jm": "ja",
    "zf": "cmn",
    "zm": "cmn",
    "ef": "es",
    "em": "es",
    "ff": "fr-fr",
    "fm": "fr-fr",
    "hf": "hi",
    "hm": "hi",
    "if": "it",
    "im": "it",
    "pf": "pt-br",
    "pm": "pt-br",
}


def voice_language(voice: str) -> str:
    prefix = voice.split("_", 1)[0].lower()
    return VOICE_LANG_PREFIXES.get(prefix, "en-us")


def clamp_speed(speed: float) -> float:
    return min(MAX_SPEED, max(MIN_SPEED, speed))


def float_samples_to_wav(samples, sample_rate: int) -> bytes:
    """Convert float samples in [-1, 1] to 16-bit mono WAV bytes in memory."""
    arr = np.asarray(samples, dtype=np.float32).reshape(-1)
    if arr.size == 0:
        raise ValueError("synthesizer produced no audio samples")
    clipped = np.clip(arr, -1.0, 1.0)
    pcm = np.rint(clipped * 32767.0).astype("<i2")
    buf = io.BytesIO()
    with wave.open(buf, "wb") as wav:
        wav.setnchannels(1)
        wav.setsampwidth(2)
        wav.setframerate(int(sample_rate))
        wav.writeframes(pcm.tobytes())
    return buf.getvalue()


def log_request(
    method: str,
    path: str,
    status: int,
    *,
    started: float | None = None,
    fields: dict[str, object] | None = None,
    error: str | None = None,
) -> None:
    parts = [time.strftime("%Y-%m-%d %H:%M:%S"), method, path, str(status)]
    if started is not None:
        parts.append(f"dur={time.monotonic() - started:.2f}s")
    if fields:
        for key, value in fields.items():
            if value is not None:
                parts.append(f"{key}={value}")
    if error:
        clean = " ".join(str(error).split())[:200]
        parts.append(f'error="{clean}"')
    print(" ".join(parts), flush=True)


class KokoroHTTPServer(ThreadingHTTPServer):
    daemon_threads = True
    allow_reuse_address = True

    def __init__(
        self,
        server_address,
        handler_class,
        *,
        kokoro: Kokoro,
        voices: list[str],
        default_voice: str,
        default_speed: float,
        lock: threading.Lock,
    ) -> None:
        self.kokoro = kokoro
        self.voices = list(voices)
        self.voices_set = frozenset(voices)
        self.default_voice = default_voice
        self.default_speed = default_speed
        self.lock = lock
        super().__init__(server_address, handler_class)

    def health_payload(self) -> dict[str, object]:
        return {
            "status": "ok",
            "service": SERVICE_NAME,
            "model": MODEL_NAME,
            "voices": len(self.voices),
        }

    def voices_payload(self) -> dict[str, object]:
        return {
            "model": MODEL_NAME,
            "voices": sorted(self.voices),
        }


class Handler(BaseHTTPRequestHandler):
    protocol_version = "HTTP/1.1"
    server_version = "kokoro-tts/1.0"
    timeout = 30  # socket timeout so a stalled client cannot pin a handler thread forever
    server: KokoroHTTPServer

    def log_message(self, fmt, *args):  # silence default access logging
        return

    def _send_bytes(
        self,
        status: int,
        content_type: str,
        payload: bytes,
        extra_headers: dict[str, str] | None = None,
    ) -> bool:
        """Write a complete response; returns False if the client disconnected."""
        try:
            self.send_response(status)
            self.send_header("Content-Type", content_type)
            self.send_header("Content-Length", str(len(payload)))
            self.send_header("Cache-Control", "no-store")
            self.send_header("Connection", "close")
            if extra_headers:
                for key, value in extra_headers.items():
                    self.send_header(key, value)
            self.end_headers()
            if self.command != "HEAD" and payload:
                self.wfile.write(payload)
                self.wfile.flush()
            return True
        except (BrokenPipeError, ConnectionResetError, ConnectionAbortedError, TimeoutError, OSError):
            self.close_connection = True
            return False

    def _send_json(
        self,
        status: int,
        payload: dict[str, object],
        extra_headers: dict[str, str] | None = None,
    ) -> bool:
        data = json.dumps(payload, separators=(",", ":"), ensure_ascii=False).encode("utf-8")
        return self._send_bytes(
            status, "application/json; charset=utf-8", data, extra_headers=extra_headers
        )

    def _path(self) -> str:
        return urlparse(self.path).path

    def do_GET(self) -> None:
        started = time.monotonic()
        path = self._path()
        if path in ("/health", "/v1/health"):
            delivered = self._send_json(200, self.server.health_payload())
            log_request("GET", path, 200, started=started, fields={"delivered": int(delivered)})
        elif path == "/v1/audio/voices":
            payload = self.server.voices_payload()
            delivered = self._send_json(200, payload)
            log_request(
                "GET",
                path,
                200,
                started=started,
                fields={"voices": len(payload["voices"]), "delivered": int(delivered)},
            )
        else:
            delivered = self._send_json(404, {"error": f"not found: {path}"})
            log_request("GET", path, 404, started=started, fields={"delivered": int(delivered)})

    def _read_body(self) -> tuple[bytes | None, tuple[int, str] | None]:
        cl_header = self.headers.get("Content-Length")
        if cl_header is None:
            if self.headers.get("Transfer-Encoding"):
                return None, (411, "Content-Length header is required (chunked bodies are not supported)")
            return None, (411, "Content-Length header is required")
        try:
            length = int(cl_header.strip())
        except (TypeError, ValueError):
            return None, (400, "invalid Content-Length header")
        if length < 0:
            return None, (400, "invalid Content-Length header")
        if length > MAX_BODY_BYTES:
            return None, (413, f"request body too large (max {MAX_BODY_BYTES} bytes)")
        if length == 0:
            return b"", None
        raw = self.rfile.read(length)
        if raw is None or len(raw) != length:
            return None, (400, "incomplete request body")
        return raw, None

    def do_POST(self) -> None:
        started = time.monotonic()
        path = self._path()
        if path != "/v1/audio/speech":
            delivered = self._send_json(404, {"error": f"not found: {path}"})
            log_request("POST", path, 404, started=started, fields={"delivered": int(delivered)})
            return
        try:
            self._handle_speech(path, started)
        except Exception as exc:  # last-resort guard: keep the service alive
            print(f"kokoro-tts: unexpected handler error: {type(exc).__name__}", file=sys.stderr, flush=True)
            self._send_json(500, {"error": "internal server error"})
            log_request("POST", path, 500, started=started, error="internal_error")

    def _handle_speech(self, path: str, started: float) -> None:
        def fail(status: int, message: str, *, fields=None, log_error: str | None = None) -> None:
            delivered = self._send_json(status, {"error": message})
            f = dict(fields or {})
            f["delivered"] = int(delivered)
            log_request("POST", path, status, started=started, fields=f, error=log_error if log_error is not None else message)

        raw, body_error = self._read_body()
        if body_error is not None:
            status, message = body_error
            fail(status, message)
            return

        try:
            body = json.loads(raw.decode("utf-8"))
        except UnicodeDecodeError:
            fail(400, "request body must be UTF-8 JSON")
            return
        except json.JSONDecodeError as exc:
            fail(400, f"invalid JSON body: {exc.msg} (line {exc.lineno}, column {exc.colno})")
            return
        except (ValueError, RecursionError):
            # e.g. integer literals over the digit limit or deeply nested JSON
            fail(400, "invalid JSON body: malformed or excessively large value")
            return
        if not isinstance(body, dict):
            fail(400, "request body must be a JSON object")
            return

        # input: required non-empty string, trimmed, max 4000 chars
        input_value = body.get("input")
        if not isinstance(input_value, str):
            fail(400, "'input' must be a non-empty string")
            return
        text = input_value.strip()
        if not text:
            fail(400, "'input' must be a non-empty string")
            return
        chars = len(text)
        if chars > MAX_INPUT_CHARS:
            fail(400, f"'input' is too long ({chars} characters, max {MAX_INPUT_CHARS})", fields={"chars": chars})
            return

        # voice: optional, must be a known voice id
        voice_value = body.get("voice")
        if voice_value is None:
            voice = self.server.default_voice
        elif not isinstance(voice_value, str):
            fail(400, "'voice' must be a string", fields={"chars": chars})
            return
        else:
            voice = voice_value.strip()
        if voice not in self.server.voices_set:
            fail(
                400,
                f"unknown voice: {voice!r}",
                fields={"chars": chars, "voice": voice or "-"},
            )
            return

        # response_format: only WAV is supported
        format_value = body.get("response_format")
        if format_value is None:
            response_format = "wav"
        elif not isinstance(format_value, str):
            fail(400, "'response_format' must be a string", fields={"chars": chars, "voice": voice})
            return
        else:
            response_format = format_value.strip().lower()
        if response_format != "wav":
            fail(
                400,
                f"unsupported response_format: {format_value!r} (only 'wav' is supported)",
                fields={"chars": chars, "voice": voice},
            )
            return

        # speed: optional finite number, clamped to [0.5, 2.0]
        speed_value = body.get("speed")
        if speed_value is None:
            speed = self.server.default_speed
        elif isinstance(speed_value, bool) or not isinstance(speed_value, (int, float)):
            fail(400, "'speed' must be a number", fields={"chars": chars, "voice": voice})
            return
        else:
            try:
                speed = float(speed_value)
            except (OverflowError, ValueError):
                fail(400, "'speed' must be a finite number", fields={"chars": chars, "voice": voice})
                return
            if not math.isfinite(speed):
                fail(400, "'speed' must be a finite number", fields={"chars": chars, "voice": voice})
                return
            speed = clamp_speed(speed)

        lang = voice_language(voice)
        tts_started = time.monotonic()
        try:
            with self.server.lock:
                samples, sample_rate = self.server.kokoro.create(
                    text, voice=voice, speed=speed, lang=lang
                )
        except Exception as exc:
            # Do not put request text in the log; report a short reason to the client.
            fail(
                500,
                f"synthesis failed: {type(exc).__name__}: {exc}",
                fields={"chars": chars, "voice": voice, "lang": lang},
                log_error=f"synthesis_failed type={type(exc).__name__}",
            )
            return
        tts_seconds = time.monotonic() - tts_started

        try:
            wav_bytes = float_samples_to_wav(samples, sample_rate)
        except Exception as exc:
            fail(
                500,
                f"audio encoding failed: {type(exc).__name__}: {exc}",
                fields={"chars": chars, "voice": voice, "lang": lang},
                log_error=f"encode_failed type={type(exc).__name__}",
            )
            return
        finally:
            del samples

        total_samples = (len(wav_bytes) - 44) // 2
        delivered = self._send_bytes(200, "audio/wav", wav_bytes)
        duration = total_samples / float(sample_rate) if sample_rate else 0.0
        log_request(
            "POST",
            path,
            200,
            started=started,
            fields={
                "chars": chars,
                "voice": voice,
                "lang": lang,
                "speed": f"{speed:g}",
                "wav": len(wav_bytes),
                "dur": f"{duration:.2f}s",
                "tts": f"{tts_seconds:.2f}s",
                "delivered": int(delivered),
            },
        )
        del wav_bytes

    def _method_not_allowed(self) -> None:
        path = self._path()
        delivered = self._send_json(
            405,
            {"error": f"method not allowed: {self.command}"},
            extra_headers={"Allow": "GET, POST"},
        )
        log_request(self.command, path, 405, fields={"delivered": int(delivered)})

    do_PUT = _method_not_allowed
    do_DELETE = _method_not_allowed
    do_PATCH = _method_not_allowed
    do_OPTIONS = _method_not_allowed
    do_HEAD = _method_not_allowed


def parse_args(argv: list[str] | None = None) -> argparse.Namespace:
    parser = argparse.ArgumentParser(
        description="Local OpenAI-compatible Kokoro TTS service (in-memory WAV synthesis)."
    )
    parser.add_argument("--host", default="127.0.0.1", help="loopback host to bind: 127.0.0.1 or localhost (default: 127.0.0.1)")
    parser.add_argument("--port", type=int, default=8880, help="port to bind (default: 8880)")
    parser.add_argument("--model", required=True, help="path to kokoro-v1.0.onnx")
    parser.add_argument("--voices", required=True, help="path to voices-v1.0.bin")
    parser.add_argument("--voice", default="bf_emma", help="default voice id (default: bf_emma)")
    parser.add_argument("--speed", type=float, default=1.0, help="default speed, clamped to 0.5-2.0 (default: 1.0)")
    args = parser.parse_args(argv)
    if args.host not in LOOPBACK_HOSTS:
        parser.error("--host must be a loopback address (127.0.0.1 or localhost)")
    if not 1 <= args.port <= 65535:
        parser.error("--port must be between 1 and 65535")
    if not math.isfinite(args.speed):
        parser.error("--speed must be a finite number")
    return args


def main(argv: list[str] | None = None) -> int:
    args = parse_args(argv)
    model_path = os.path.abspath(args.model)
    voices_path = os.path.abspath(args.voices)
    for label, path in (("model", model_path), ("voices", voices_path)):
        if not os.path.isfile(path):
            print(f"kokoro-tts: {label} file not found: {path}", file=sys.stderr, flush=True)
            return 1

    try:
        kokoro = Kokoro(model_path, voices_path)
    except Exception as exc:
        print(f"kokoro-tts: failed to load Kokoro model: {exc}", file=sys.stderr, flush=True)
        return 1

    try:
        voices = sorted(kokoro.get_voices())
    except Exception:
        voices = sorted(kokoro.voices.keys())
    if not voices:
        print("kokoro-tts: no voices loaded", file=sys.stderr, flush=True)
        return 1

    default_voice = args.voice.strip()
    if default_voice not in set(voices):
        print(
            f"kokoro-tts: default voice {default_voice!r} is not available "
            f"({len(voices)} voices loaded, e.g. {', '.join(voices[:5])})",
            file=sys.stderr,
            flush=True,
        )
        return 1

    try:
        server = KokoroHTTPServer(
            (args.host, args.port),
            Handler,
            kokoro=kokoro,
            voices=voices,
            default_voice=default_voice,
            default_speed=clamp_speed(args.speed),
            lock=threading.Lock(),
        )
    except OSError as exc:
        print(f"kokoro-tts: failed to bind {args.host}:{args.port}: {exc}", file=sys.stderr, flush=True)
        return 1

    stop = threading.Event()

    def request_stop(signum, _frame) -> None:
        stop.set()

    signal.signal(signal.SIGTERM, request_stop)
    signal.signal(signal.SIGINT, request_stop)

    worker = threading.Thread(
        target=server.serve_forever,
        kwargs={"poll_interval": 0.2},
        name="kokoro-http",
        daemon=True,
    )
    worker.start()
    host, port = server.server_address[:2]
    print(
        f"kokoro-tts: listening on http://{host}:{port} "
        f"(voices={len(voices)}, default_voice={default_voice}, "
        f"model={os.path.basename(model_path)})",
        flush=True,
    )
    try:
        while not stop.is_set() and worker.is_alive():
            stop.wait(0.5)
    except KeyboardInterrupt:
        stop.set()
    finally:
        server.shutdown()
        server.server_close()
        worker.join(timeout=5)
    print("kokoro-tts: stopped", flush=True)
    return 0


if __name__ == "__main__":
    sys.exit(main())
