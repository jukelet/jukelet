#!/usr/bin/env python3
"""Measures Polish speech synthesis with Piper and sherpa-onnx on the machine it runs on.

Run it with the Python of the work directory that setup.sh prepared, in isolated mode:

    WORK/venv/bin/python -I measure.py run --work WORK --out results.jsonl [--wav-dir DIR]
    python3 -I measure.py table results-*.jsonl

For every engine and voice found under WORK/models, `run` starts two fresh processes:

- cold: a new Python process imports the engine, loads the voice and synthesises one short
  utterance to a WAV file; its wall time is the cold start of a one-shot external program;
- warm: a new process loads the voice once (load time measured in the process), synthesises
  every utterance once as a warm-up and then REPEAT times; the median is reported, with the
  real-time factor (synthesis time / audio duration) and the peak resident set size.

Each result is one JSON line. Nothing here is linked into Jukelet.
"""

import argparse
import json
import os
import platform
import resource
import statistics
import subprocess
import sys
import time
import wave
from pathlib import Path

UTTERANCES = [
    "Jest godzina siedemnasta trzydzieści dwie.",
    "Na dziś to już wszystkie bajki. Jutro będą następne.",
    "Teraz gra: Bohemian Rhapsody, Queen.",
    "Teraz gra: Here Comes the Sun, The Beatles.",
    "Ta stacja nie mówi, co teraz gra.",
    "Nie mogę teraz włączyć tej bajki, bo na dziś wykorzystałeś już cały czas słuchania. "
    "Poproś rodzica albo spróbuj jeszcze raz jutro rano, po śniadaniu. Do zobaczenia!",
]
REPEAT = 3
# Utterances whose audio is kept when --wav-dir is given: the two English titles and one
# Polish sentence (1-based numbers, as in the README).
KEPT = (1, 3, 4)


def peak_rss_mib() -> float:
    rss = resource.getrusage(resource.RUSAGE_SELF).ru_maxrss
    # ru_maxrss is in bytes on macOS and in kibibytes on Linux.
    return rss / (1024 * 1024) if sys.platform == "darwin" else rss / 1024


def model_size_mib(path: Path) -> float:
    """Size of the ONNX files of a voice (not the espeak-ng data or tokens)."""
    return sum(p.stat().st_size for p in path.rglob("*.onnx")) / (1024 * 1024)


def write_wav(path: Path, samples, sample_rate: int) -> None:
    import numpy as np

    pcm = (np.clip(np.asarray(samples, dtype=np.float32), -1.0, 1.0) * 32767).astype("<i2")
    with wave.open(str(path), "wb") as w:
        w.setnchannels(1)
        w.setsampwidth(2)
        w.setframerate(sample_rate)
        w.writeframes(pcm.tobytes())


class PiperEngine:
    name = "piper"

    def __init__(self, voice_dir: Path, threads: int):
        from piper_tts import PiperVoice

        # Piper does not expose a thread count; ONNX Runtime's default applies.
        self.voice = PiperVoice.load(next(voice_dir.glob("*.onnx")))

    def synthesize(self, text: str):
        import numpy as np

        chunks = list(self.voice.synthesize(text))
        samples = np.concatenate([c.audio_float_array for c in chunks])
        return samples, chunks[0].sample_rate


class SherpaEngine:
    name = "sherpa-onnx"

    def __init__(self, voice_dir: Path, threads: int):
        import sherpa_onnx as so

        model = so.OfflineTtsModelConfig(num_threads=threads, provider="cpu")
        self.gen = so.GenerationConfig()
        self.gen.sid = 0
        self.gen.speed = 1.0
        if (voice_dir / "tts.json").exists():
            # Supertonic 3, multilingual: settings as on its sherpa-onnx page.
            st = model.supertonic
            for field in ("duration_predictor", "text_encoder", "vector_estimator", "vocoder"):
                setattr(st, field, str(next(voice_dir.glob(f"{field}*.onnx"))))
            st.tts_json = str(voice_dir / "tts.json")
            st.unicode_indexer = str(voice_dir / "unicode_indexer.bin")
            st.voice_style = str(voice_dir / "voice.bin")
            self.gen.num_steps = 8
            self.gen.extra = {"lang": "pl"}
        else:
            vits = model.vits
            vits.model = str(next(voice_dir.glob("*.onnx")))
            vits.tokens = str(voice_dir / "tokens.txt")
            # Since sherpa-onnx 2.0.0 (#4055) espeak-ng is no longer built in: a Piper voice
            # needs its phonemes from outside. They come from the espeak-ng that piper-tts
            # embeds (GPL-3.0), as the sherpa-onnx example does with piper-phonemize.
            from piper_tts.phonemize_espeak import EspeakPhonemizer

            self.phonemizer = EspeakPhonemizer()
        config = so.OfflineTtsConfig(model=model)
        if not config.validate():
            raise RuntimeError(f"invalid sherpa-onnx configuration for {voice_dir}")
        self.tts = so.OfflineTts(config)
        self.lang = getattr(self.tts, "lang", "") or "pl"

    def synthesize(self, text: str):
        if hasattr(self, "phonemizer"):
            # Phonemisation is part of the synthesis time, as it is inside Piper.
            sentences = self.phonemizer.phonemize(self.lang, text)
            self.gen.phoneme_codepoints = [[ord(c) for c in s] for s in sentences]
            text = ""
        audio = self.tts.generate(text, self.gen)
        if len(audio.samples) == 0:
            raise RuntimeError(f"no audio for {text!r}")
        return audio.samples, audio.sample_rate


ENGINES = {"piper": PiperEngine, "sherpa-onnx": SherpaEngine}


def engine_version(engine: str) -> str:
    import importlib.metadata as md

    pkg = {"piper": "piper-tts", "sherpa-onnx": "sherpa-onnx"}[engine]
    return f"{pkg} {md.version(pkg)}, onnxruntime {md.version('onnxruntime') if engine == 'piper' else 'bundled'}"


def worker(args) -> None:
    """One process, one voice: prints one JSON object on stdout."""
    voice_dir = Path(args.voice_dir)
    t0 = time.perf_counter()
    engine = ENGINES[args.engine](voice_dir, args.threads)
    load_s = time.perf_counter() - t0
    out = {"engine": args.engine, "voice": voice_dir.name, "threads": args.threads, "load_s": load_s}
    if args.once:
        samples, rate = engine.synthesize(UTTERANCES[0])
        if args.wav and len(samples):
            write_wav(Path(args.wav), samples, rate)
        out["once_audio_s"] = len(samples) / rate
    else:
        rows = []
        for n, text in enumerate(UTTERANCES, 1):
            engine.synthesize(text)  # warm-up
            times = []
            for _ in range(REPEAT):
                t = time.perf_counter()
                samples, rate = engine.synthesize(text)
                times.append(time.perf_counter() - t)
            audio_s = len(samples) / rate
            med = statistics.median(times)
            rows.append({"n": n, "median_s": med, "audio_s": audio_s, "rtf": med / audio_s, "times": times})
            if args.wav_dir and n in KEPT:
                tag = f"{args.engine}-{voice_dir.name}" + (f"-t{args.threads}" if args.engine != "piper" else "")
                write_wav(Path(args.wav_dir) / f"{tag}-{n}.wav", samples, rate)
        out["utterances"] = rows
    out["peak_rss_mib"] = peak_rss_mib()
    print(json.dumps(out))


def voices(work: Path):
    for d in sorted((work / "models" / "piper").glob("*")):
        if d.is_dir():
            yield "piper", d
    for d in sorted((work / "models" / "sherpa").glob("*")):
        if d.is_dir():
            yield "sherpa-onnx", d


def run(args) -> None:
    work = Path(args.work).resolve()
    out = open(args.out, "a", encoding="utf-8")
    me = str(Path(__file__).resolve())
    host = {
        "host": args.host or platform.node(),
        "machine": platform.machine(),
        "system": platform.platform(),
        "cpus": os.cpu_count(),
        "python": platform.python_version(),
    }
    for engine, vdir in voices(work):
        if args.only and not any(o in vdir.name for o in args.only.split(",")):
            continue
        if args.skip and any(s in vdir.name for s in args.skip.split(",")):
            continue
        thread_counts = [0] if engine == "piper" else [
            # sherpa-onnx's documented setting: 1 thread for VITS, 2 for Supertonic; plus --extra-threads.
            *([2] if (vdir / "tts.json").exists() else [1]),
            *[int(t) for t in args.extra_threads.split(",") if t],
        ]
        for threads in dict.fromkeys(thread_counts):
            base = [sys.executable, "-I", me, "worker", "--engine", engine, "--voice-dir", str(vdir),
                    "--threads", str(threads)]
            rec = dict(host, engine=engine, version=engine_version(engine), voice=vdir.name,
                       threads=threads or "ort-default", model_mib=round(model_size_mib(vdir), 1))
            try:
                t = time.perf_counter()
                cold = subprocess.run(base + ["--once", "--wav", str(work / "cold.wav")],
                                      capture_output=True, text=True, check=True, timeout=args.timeout)
                rec["cold_start_s"] = time.perf_counter() - t
                rec["cold_load_s"] = json.loads(cold.stdout.splitlines()[-1])["load_s"]
                warm = subprocess.run(base + (["--wav-dir", args.wav_dir] if args.wav_dir else []),
                                      capture_output=True, text=True, check=True, timeout=args.timeout)
                w = json.loads(warm.stdout.splitlines()[-1])
                rec.update(load_s=w["load_s"], peak_rss_mib=w["peak_rss_mib"], utterances=w["utterances"])
            except (subprocess.SubprocessError, ValueError, KeyError, IndexError) as e:
                stderr = getattr(e, "stderr", "") or ""
                rec["error"] = f"{type(e).__name__}: {e}; {stderr[-800:]}"
            print(summary(rec), flush=True)
            out.write(json.dumps(rec) + "\n")
            out.flush()


def summary(r) -> str:
    if "error" in r:
        return f"{r['host']} {r['engine']} {r['voice']} t={r['threads']}: ERROR {r['error']}"
    meds = " ".join(f"{u['median_s']:.3f}" for u in r["utterances"])
    rtf = statistics.median(u["rtf"] for u in r["utterances"])
    return (f"{r['host']} {r['engine']} {r['voice']} t={r['threads']}: cold {r['cold_start_s']:.2f}s "
            f"load {r['load_s']:.2f}s med[{meds}] rtf {rtf:.3f} rss {r['peak_rss_mib']:.0f}MiB")


def table(args) -> None:
    print("| Machine | Engine | Voice | Threads | Cold start s | Load s | Median s, utterances 1-6 | RTF median (max) "
          "| Peak RSS MiB | Model MiB |")
    print("|---|---|---|---|---|---|---|---|---|---|")
    for f in args.files:
        for line in open(f, encoding="utf-8"):
            r = json.loads(line)
            voice = r["voice"].replace("vits-piper-", "").replace("sherpa-onnx-", "")
            if "error" in r:
                print(f"| {r['host']} | {r['engine']} | {voice} | {r['threads']} | failed: {r['error'][:80]} |||||")
                continue
            meds = " / ".join(f"{u['median_s']:.2f}" for u in r["utterances"])
            rtfs = [u["rtf"] for u in r["utterances"]]
            print(f"| {r['host']} | {r['engine']} | {voice} | {r['threads']} | {r['cold_start_s']:.2f} "
                  f"| {r['load_s']:.2f} | {meds} | {statistics.median(rtfs):.3f} ({max(rtfs):.3f}) "
                  f"| {r['peak_rss_mib']:.0f} | {r['model_mib']:.0f} |")


def main() -> None:
    p = argparse.ArgumentParser(description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    sub = p.add_subparsers(dest="cmd", required=True)
    r = sub.add_parser("run", help="measure every voice under WORK/models")
    r.add_argument("--work", required=True)
    r.add_argument("--out", required=True)
    r.add_argument("--host", help="name of the machine in the results (default: its node name)")
    r.add_argument("--wav-dir", help="keep the audio of utterances 1, 3 and 4 here")
    r.add_argument("--only", help="comma-separated parts of voice names to measure")
    r.add_argument("--skip", help="comma-separated parts of voice names to leave out")
    r.add_argument("--extra-threads", default="", help="further sherpa-onnx thread counts, e.g. 4")
    r.add_argument("--timeout", type=float, default=1800)
    w = sub.add_parser("worker", help="internal: one voice in one process")
    w.add_argument("--engine", choices=ENGINES, required=True)
    w.add_argument("--voice-dir", required=True)
    w.add_argument("--threads", type=int, default=1)
    w.add_argument("--once", action="store_true")
    w.add_argument("--wav")
    w.add_argument("--wav-dir")
    t = sub.add_parser("table", help="print a Markdown table of result files")
    t.add_argument("files", nargs="+")
    args = p.parse_args()
    {"run": run, "worker": worker, "table": table}[args.cmd](args)


if __name__ == "__main__":
    main()
