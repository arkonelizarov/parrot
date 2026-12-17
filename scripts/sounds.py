#!/usr/bin/env python3
"""Makes Say's two sounds: a rising pair of soft notes when recording starts,
the same pair falling when it ends. Usage: python3 scripts/sounds.py"""
import math
import struct
import wave
from pathlib import Path

RATE = 48000
LENGTH = 0.42
LOW, HIGH = 659.26, 987.77  # E5, B5
OUT = Path(__file__).resolve().parent.parent / "src-tauri" / "resources"


def note(t: float, freq: float, decay: float) -> float:
    if t < 0:
        return 0.0
    attack = min(1.0, t / 0.006)
    attack = attack * attack * (3 - 2 * attack)
    # A sine with a trace of overtones that die first: glass, not wood.
    return attack * (
        math.sin(2 * math.pi * freq * t) * math.exp(-t / decay)
        + 0.16 * math.sin(2 * math.pi * freq * 2 * t) * math.exp(-t / (decay * 0.5))
        + 0.05 * math.sin(2 * math.pi * freq * 3.01 * t) * math.exp(-t / (decay * 0.25))
    )


def write(name: str, first: float, second: float, peak: float) -> None:
    samples = []
    for i in range(int(RATE * LENGTH)):
        t = i / RATE
        fade = min(1.0, (LENGTH - t) / 0.06)
        samples.append(
            fade * (0.7 * note(t - 0.01, first, 0.05) + note(t - 0.095, second, 0.085))
        )
    scale = peak / max(abs(s) for s in samples)
    with wave.open(str(OUT / name), "wb") as out:
        out.setnchannels(2)
        out.setsampwidth(2)
        out.setframerate(RATE)
        out.writeframes(
            b"".join(struct.pack("<hh", *[round(s * scale * 32767)] * 2) for s in samples)
        )


write("say_start.wav", LOW, HIGH, 0.42)
write("say_stop.wav", HIGH, LOW, 0.42)
