# descend

[简体中文](README.md) | English

`descend` wraps model training commands or tails log files and plots live loss curves in a small, always-on-top Windows overlay controlled from the system tray.

![descend HUD](docs/screenshot.png)

## Features

- Single native Windows executable built with Win32, Direct2D, and DirectWrite.
- Four built-in themes checked against W3C WCAG 2.1 contrast targets (Obsidian, Paper Light, dot-matrix Phosphor, and gradient Velvet Dusk), each independently pairable with Solid, Windows 11 Acrylic frosted glass, or Mica backdrops.
- Runs alongside existing scripts with no code changes: `descend run` sets `PYTHONUNBUFFERED=1`, forwards stdout and stderr verbatim, and preserves the child process exit code.
- Draws raw step loss alongside an EMA-smoothed monotone cubic curve, with `eval_loss` / `nll` overlay, warmup spike auto-trimming, logarithmic Y-axis scaling, and pinned reference run comparison.
- Flags `NaN` or non-finite values immediately and shows a conservative amber overfit indicator when validation loss rises across consecutive evaluations while training loss continues to fall.
- Parses HuggingFace `transformers` / `trl` Python dicts, JSONL lines, generic `key=value` or `key: value` logs, and `tqdm` progress bars.
- Compiles natively on Linux and macOS (CLI-only forwarder without Win32 dependencies) and pairs with SSH port forwarding to stream remote GPU training runs back to your local Windows desktop.

## Usage

Wrap a training command:

```powershell
descend run -- uv run train.py
descend run --name qwen35-sft -- uv run scripts/train.py --epochs 3
```

Pipe stdout/stderr or watch an existing log file:

```powershell
uv run train.py 2>&1 | descend pipe --name exp1
descend watch train.log
```

Monitor a remote Linux GPU host over SSH by forwarding the default local port (`47891`):

```powershell
ssh -R 47891:127.0.0.1:47891 user@remote-host
```

Run a synthetic CPU-only demo without a GPU:

```powershell
descend demo
descend demo --nan
```

## Controls

- `Ctrl+Shift+L` toggles the overlay window globally.
- Left-clicking the tray icon shows or hides the overlay; left-clicking the top-left session title cycles through active or recent runs.
- Right-clicking the tray icon or overlay opens options for Always on Top, Click-Through, Auto-Show on New Run, Auto-Trim Warmup Spike, Logarithmic Y-Axis, local NVIDIA GPU telemetry (`Show GPU Stats`), one-click clipboard capture (`Copy Screenshot`), Theme and Backdrop selection, switching or pinning recent sessions, Start with Windows, and Exit.
- Hovering the top-right corner of the overlay reveals quick toggles for Auto-Trim, Log Scale, Pin, and Hide.

## Building

```powershell
cargo test
cargo install --path .
```

Session history and window preferences are stored under `%LOCALAPPDATA%\descend\`.

## License

MIT
