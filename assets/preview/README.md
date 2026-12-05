# README preview animation

`preview.gif` shows Desktop Flashlight on a made-up desktop: icons appear only near
the cursor, fade out after the cursor rests for 1.5 s, and come back when it moves.
The icons, wallpaper and cursor are all drawn by `make_preview.py`. The fade logic
works like the real tool: 160 px radius measured to each icon's bounds (icon plus
label), 120 ms fade-in, 400 ms fade-out and a 1500 ms idle timeout.

## Regenerate

Requires Python 3.9+ with Pillow and NumPy. The labels use Segoe UI, so the GIF
matches only when you generate it on Windows. Run from the repository root:

```sh
python -m pip install pillow numpy
python assets/preview/make_preview.py
```

This overwrites `assets/preview/preview.gif`. Pass `--stills DIR` to also write
full-colour and quantized PNG stills of every 25th frame for inspection.
