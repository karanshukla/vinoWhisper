# vinoEcho

Echo cancellation for vinoWhisper's two-lane captions. Currently an internal Python package in this repository.

```python
from vinoecho import Echo

cleaned, gate = echo.process(mic, ref)  # 16 kHz float32, any length
```

- `cleaned`: mic audio with speaker echo removed by LocalVQE's Kalman filter (preserves near-end speech, passed to Whisper).
- `gate`: LocalVQE v1.2 output used only for the speech gate, suppressing faint far-end residual speech while you are silent.
- `process()` returns complete chunks and buffers any remaining samples.
- `state()` and `restore()` persist filter state across sessions for a warm start.

The Kalman filter lives in `daf.py` (NumPy, converted `.npz` weights). The v1.2 gate model is exported to OpenVINO IR by `export/` (requiring `torch` and `einops`, not shipped in the package) and hash-pinned by vinoWhisper. Licensed under Apache-2.0 with LocalVQE's notice (separate from vinoWhisper's MIT license).

