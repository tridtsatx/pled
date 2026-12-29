---
name: media-generation
description: Generate images and videos using `generate_image`/`generate_video` tools or `pled image`/`pled video` CLI commands.
---

# Media Generation

Generate images or short videos either via the lazy tools (`tool` dispatcher) when available, or directly via `"$PLED_EXE"`.

## Tools (via `tool` dispatcher)
Read `pled://docs/tools/generate_image` or `pled://docs/tools/generate_video` for full schemas. Both are toggled by `tools.generate_image.enabled` / `tools.generate_video.enabled`.

- **`generate_image`**: required `prompt`; optional `model` (`provider/model`), `size` (e.g. `1024x1024`), `aspect_ratio` (e.g. `16:9`), `count` (`>= 1`), `reference_images` (array of paths/URLs), `output_path`.
- **`generate_video`**: required `prompt`; optional `model`, `size` (e.g. `1280x720`), `aspect_ratio`, `duration_secs` (`>= 1`), `reference_images`, `output_path`.

Results include saved absolute file paths, dimensions, duration (for video), elapsed time, cost (when reported), and any revised prompt. Link files handed to the user as `pled://file/<path>`.

## CLI commands
Use `"$PLED_EXE"` (`pled` may not be on `PATH`):

```bash
"$PLED_EXE" image "Minimalist isometric icon of a rust gear" \
  --size 1024x1024 --aspect-ratio 1:1 --count 1 --out ./icon.png

"$PLED_EXE" video "Slow pan over a sunlit workshop desk" \
  --aspect-ratio 16:9 --duration 5 --out ./desk.mp4
```

Common flags: `--model provider/model`, `--size WxH`, `--aspect-ratio W:H`, `--ref <path-or-url>` (repeatable), `--out <path>`, `--json` (machine-readable output).
`image` adds `--count <N>`; `video` adds `--duration <SECS>`.

## Config keys (user sets via `/config`)
- `media.image_model`, `media.video_model` (empty picks automatically)
- `media.output_dir` (default folder for saved outputs)
- `media.default_image_size`, `media.default_video_duration_secs` (`1..=60`, default `5`)

Tips:
- Be concrete about subject, framing, lighting, style, and text to exclude.
- Pass `--ref` / `reference_images` to maintain style or character consistency.
- Check dimensions and saved paths before referencing outputs in documents or slides.
