# Benchmark

Measured on 17 December 2026: Intel i5-6200U, Ubuntu 26.04, GNOME Shell 50.1, 50 runs
for each line, in an invisible 1280×720 desktop. To run it again:

```sh
cargo build --release
tests/e2e/session.sh gnome python3 tests/e2e/bench.py
tests/e2e/session.sh x11 python3 tests/e2e/bench.py
```

How to read it:

- A key press comes before each timed read, so the server really reads the window
  again. "Nothing done since" is its 2-second memory.
- "Read in Python" walks the same window with the usual AT-SPI library, one element
  after another, and keeps the name, role and place. It returns fewer fields.
- The screenshot is ImageMagick's `import`. It is only an image: a model still has to
  look at it, and that time is not counted.
- Clicks include the short pauses that apps need to notice the mouse.
- Other agent tools were not measured. Electron apps were not either: expect them to
  be slower.

## GNOME on Wayland

### GTK 3 test app, 224 elements

| | median | p95 | answer |
|---|---|---|---|
| observe | 106 ms | 127 ms | 34.5 kB |
| observe, through MCP | 106 ms | 111 ms | 40.4 kB |
| same window read in Python (AT-SPI) | 151 ms | 180 ms | 13.4 kB |
| find one button | 136 ms | 148 ms | 0.3 kB |
| click a button by name | 238 ms | 284 ms |  |
| whole step: observe, click, observe | 514 ms | 593 ms | 34.5 kB |
| observe again, nothing done since | 4 ms | 9 ms | 34.5 kB |

### GTK 4 calculator, 39 elements

| | median | p95 | answer |
|---|---|---|---|
| observe | 15 ms | 17 ms | 6.4 kB |
| observe, through MCP | 15 ms | 17 ms | 7.6 kB |
| same window read in Python (AT-SPI) | 262 ms | 273 ms | 3.6 kB |
| find one button | 82 ms | 87 ms | 0.4 kB |
| click a button by name | 181 ms | 201 ms |  |
| whole step: observe, click, observe | 215 ms | 322 ms | 6.4 kB |
| observe again, nothing done since | 5 ms | 7 ms | 6.4 kB |

server: 12 MB of memory, 7.1 MB on disk

## X11

### GTK 3 test app, 28 elements

| | median | p95 | answer |
|---|---|---|---|
| observe | 144 ms | 159 ms | 6.1 kB |
| observe, through MCP | 166 ms | 365 ms | 7.2 kB |
| same window read in Python (AT-SPI) | 311 ms | 555 ms | 13.2 kB |
| screenshot of the screen (not yet understood) | 154 ms | 275 ms | 33.7 kB |
| find one button | 243 ms | 363 ms | 0.3 kB |
| click a button by name | 290 ms | 462 ms |  |
| whole step: observe, click, observe | 669 ms | 881 ms | 6.1 kB |
| observe again, nothing done since | 8 ms | 9 ms | 6.1 kB |

### GTK 4 calculator, 41 elements

| | median | p95 | answer |
|---|---|---|---|
| observe | 23 ms | 30 ms | 8.7 kB |
| observe, through MCP | 24 ms | 27 ms | 10.3 kB |
| same window read in Python (AT-SPI) | 286 ms | 298 ms | 3.8 kB |
| screenshot of the screen (not yet understood) | 156 ms | 329 ms | 41.4 kB |
| find one button | 92 ms | 114 ms | 0.3 kB |
| click a button by name | 246 ms | 271 ms |  |
| whole step: observe, click, observe | 289 ms | 379 ms | 8.8 kB |
| observe again, nothing done since | 12 ms | 14 ms | 8.8 kB |

server: 12 MB of memory, 7.1 MB on disk

