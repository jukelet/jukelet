# tts-check

Throwaway evidence for row D1 of `docs/plan-0.3.md` (R-07, decision D41): how fast the two local speech engines
speak typical Polish utterances on the machines the project has. It is not a base to build on and it is not part
of the production workspace. Nothing here is linked into Jukelet: Piper (`piper-tts`, GPL-3.0) and sherpa-onnx
(Apache-2.0) run in their own Python environment, as the external program of ADR 0021 would.

## What it measures

For every Polish voice found in the work directory:

- **cold start** – wall time of a new process that imports the engine, loads the voice and writes utterance 1 to
  a WAV file (Python start and imports included);
- **load** – time to load the voice inside an already running process;
- **synthesis** – for each of the six utterances in `measure.py`, one warm-up and then three runs in one process;
  the median wall time of a whole synthesis (these engines return audio only at the end), the audio duration and
  the real-time factor (synthesis time / audio duration);
- **peak RSS** of the process that did the warm runs (`getrusage`, so no `/usr/bin/time` is needed);
- **model size** – the ONNX files of the voice.

Threads: Piper does not expose a thread count, so ONNX Runtime's default applies (one per physical core).
sherpa-onnx runs with the setting its documentation shows (1 thread for the Piper voices, 2 for Supertonic) and
with every count given in `--extra-threads`.

Since sherpa-onnx 2.0.0 (pull request 4055) espeak-ng is no longer built into sherpa-onnx, so a Piper voice in
sherpa-onnx needs its phonemes from outside. `measure.py` takes them from the espeak-ng that `piper-tts` embeds,
as the sherpa-onnx example does with `piper-phonemize`; the phonemisation is counted in the synthesis time.
Supertonic 3 needs no phonemizer.

## How to run

On the machine itself (macOS on Apple silicon, Linux x86_64 or aarch64; no root rights needed):

```sh
./setup.sh WORK_DIR                    # uv, Python 3.12, piper-tts, sherpa-onnx and the voices (about 1.3 GB)
WORK_DIR/venv/bin/python -I measure.py run --work WORK_DIR --out results-NAME.jsonl --host NAME \
  --extra-threads 4 [--wav-dir DIR]    # DIR keeps utterances 1, 3 and 4 of every voice
python3 -I measure.py table results-*.jsonl
```

On another machine over ssh, with everything under `~/tts-check` there:

```sh
./remote.sh HOST NAME -- --extra-threads 4
ssh HOST rm -rf tts-check              # afterwards
```

`--only` and `--skip` take comma-separated parts of voice names. Versions are pinned in `setup.sh`; the record of
D1 says which were current on the day of the run and where they came from.

`results/` holds the runs of 2026-12-04 (one JSON line per engine, voice and thread count), from which the record
of D1 is written.
