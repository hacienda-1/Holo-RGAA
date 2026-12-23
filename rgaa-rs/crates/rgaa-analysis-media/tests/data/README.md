# Test fixture

`jfk.wav` — the public 16 kHz mono speech sample shipped with
[whisper.cpp](https://github.com/ggml-org/whisper.cpp) (`samples/jfk.wav`,
352078 bytes, SHA-256
`59dfb9a4acb36fe2a2affc14bacbee2920ff435cb13cc314a08c13f66ba7860e`).

Used only by the model-gated tests in `asr.rs`, `vad.rs` and `lib.rs`: those
tests verify that a real speech signal produces speech segments and a
transcription when the local models are present. They are skipped without
`RUN_MODEL_TESTS=1`, and fail loudly when `RGAA_MODEL_TESTS_REQUIRED=1` is set
in CI (see `src/testing.rs`). No model is downloaded by the plugin or by tests.

`tone-opus.webm` — generated synthetic 440 Hz sine tone for WebM/Opus
fallback tests (`src/audio.rs`, 2978 bytes, SHA-256
`a7d33bb40995775bd7ac4f45ba46af53c74ae1e5dfa83440749bffa316ab7cc9`):

```
ffmpeg -f lavfi -i sine=frequency=440:duration=1 -c:a libopus tone-opus.webm
```

Only the model/ffmpeg-gated test `webm_opus_is_decoded_by_the_ffmpeg_fallback`
verifies actual decoding; `webm_opus_without_ffmpeg_is_missing_proof` checks
that the fixture is recognized as non-decodable without ffmpeg.
