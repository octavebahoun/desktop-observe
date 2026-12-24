# desktop-observe

[![CI](https://github.com/octavebahoun/desktop-observe/actions/workflows/ci.yml/badge.svg)](https://github.com/octavebahoun/desktop-observe/actions/workflows/ci.yml)
[![License: MIT](https://img.shields.io/badge/license-MIT-blue.svg)](./LICENSE)
[![M8ven Score](https://m8ven.ai/badge/mcp/octavebahoun-desktop-observe-d4zgh9?v=64bfa2f9c68e281644ed8fa697d76e00)](https://m8ven.ai/mcp/octavebahoun-desktop-observe-d4zgh9?s=readme)

Let an AI agent use a Linux desktop **as text**: no screenshots, no image model.
Like Playwright, but for the whole desktop.

**There is no AI inside**: you plug in your own agent, using the included [MCP server](./MCP.md).

*Version française : [README.fr.md](./README.fr.md).*

<p align="center">
  <img src="docs/demo.gif" width="900" alt="An agent writes a shopping list, saves it, files it in a new folder, renames it, changes a setting, uses the terminal and the calculator. The JSON requests scroll on the right.">
</p>

<p align="center"><em>A real run on X11, uncut and at real speed. Left: the desktop. Right: the requests and answers.</em></p>

The agent reads the windows and their buttons, fields and menus as JSON, acts on
one of them by name, then reads again to check the effect. The server is written
in Rust and speaks plain JSON over a local port; an MCP server is included.

## Quick start

You need Rust 1.89 or later, and an X11 or GNOME 50 (Wayland) session.

```sh
git clone https://github.com/octavebahoun/desktop-observe
cd desktop-observe
cargo build --release
```

- **X11**: install `xdotool`.
- **GNOME on Wayland**: install the extension, log out and back in, then enable it.

  ```sh
  mkdir -p ~/.local/share/gnome-shell/extensions
  cp -r extensions/desktop-observe-focus@local ~/.local/share/gnome-shell/extensions/
  gnome-extensions enable desktop-observe-focus@local   # after logging back in
  ```

Start the server, then give it to your agent:

```sh
./target/release/desktop-observe &
claude mcp add desktop-observe -- "$PWD/target/release/desktop-observe-mcp"
```

Any other program can talk to it directly, one JSON object per line:

```sh
echo '{"type":"act","action":"click","target":{"name":"Save","role":"button"}}' | nc -q1 127.0.0.1 8765
```

## Requests

| request | what it does |
|---|---|
| `observe` | every open window, and the elements of the focused one |
| `find` | search elements, even scrolled out of view |
| `wait` | wait for a window, the focus, an element or a text, or until it is gone |
| `act` | do one action, see below |
| `detect` | session, screen and input method in use |

## Actions

| | actions |
|---|---|
| Mouse | `move` `click` `double_click` `triple_click` `right_click` `middle_click` `long_press` `drag` `scroll` |
| Keyboard | `type` `key` `key_down` `key_up` |
| Element, without the mouse | `activate` `focus` `set_text` `insert_text` `select_text` `caret` `select` `set_value` `scroll_to` |
| Menus and apps | `menu` `open_app` |
| Windows | `window`: activate, close, minimize, maximize, fullscreen, move, resize, workspace… |

Elements are found by name (accents and case do not matter), role, app or window.
Every field is described in [PROTOCOLE.md](./PROTOCOLE.md) (in French, with JSON
examples). The MCP server offers the 19 most useful actions.

## Where it works

| | X11 | GNOME 50, Wayland | other Wayland desktops |
|---|---|---|---|
| read windows and elements | yes | yes | not tested |
| mouse and keyboard | yes, `xdotool` | yes, the extension | `ydotool`, not tested |
| bring a window to the front | yes | yes | no |
| other window operations | yes | no | no |

Known limits:

- An app is only as readable as its accessibility tree. GTK apps are good;
  Electron apps are slower; the menus of GTK 4 apps have no names.
- On Wayland, `observe` gives neither `ref` nor text: target by name, or use `find`.
- The inside of Chrome is left out on purpose: use a browser tool for web pages.
- `observe` stops at 250 elements per window.

## Speed

Median of 50 runs on a 2015 laptop processor (i5-6200U):

| | GNOME, GTK 4 calculator | GNOME, large GTK 3 window | X11, GTK 4 calculator |
|---|---|---|---|
| `observe` | **15 ms** | **106 ms** | **23 ms** |
| same window read in Python | 262 ms | 151 ms | 286 ms |
| screenshot, before any model looks at it | – | – | 156 ms |
| click a button by name | 181 ms | 238 ms | 246 ms |
| observe, click, observe | 215 ms | 514 ms | 289 ms |

The server takes 12 MB of memory. The gain is small on large GTK 3 windows, and a
large window also makes a long answer (34 kB for 224 elements). All the figures and
the method: [docs/benchmark.md](./docs/benchmark.md).

## Security

Whoever can talk to the server can do everything you can do at your keyboard. It
listens on `127.0.0.1` only, **without a password**: any program running on your
machine can use it. Keep your agent's confirmation on `act`, and read
[SECURITY.md](./SECURITY.md) first.

⚠️ **This tool carries out actions, it does not decide.** It gives your agent access to your whole desktop: files, messages, an open bank. Your agent chooses what to do, and you choose what you allow it to do. Payments, deletions, personal data: always keep a confirmation on. The project comes with no warranty (MIT licence), and you remain responsible for how you use it.

A fictional test, [the trapped invoice](./tests/facture-piegee/README.md), shows what an agent
does when a document gives it orders.

## Tests

```sh
cargo test                                            # unit tests
tests/e2e/session.sh gnome python3 tests/e2e/actions.py   # every action, invisible GNOME
tests/e2e/session.sh x11 python3 tests/e2e/actions.py     # every action, invisible X11
```

The last two open an invisible desktop, try each action on a small test app, and
compare with what **the app** received, not with what the server answered. See
[CONTRIBUTING.md](./CONTRIBUTING.md) for the packages they need.

## Similar projects

- [computer-use-linux](https://github.com/agent-sh/computer-use-linux): Rust, MCP, can also send screenshots.
- [deskwright](https://github.com/tristanmuzzu/deskwright): Python, GNOME.
- [linux-desktop-mcp](https://pypi.org/project/linux-desktop-mcp/): Python, MCP.
- [dogtail](https://gitlab.com/dogtail/dogtail): Python, made for testing GUI apps.

## More

[MCP server](./MCP.md) · [protocol](./PROTOCOLE.md) · [agent without AI](./AGENT.md) ·
[architecture](./ARCHITECTURE.md) (these four are in French) · [contributing](./CONTRIBUTING.md)

MIT licence, see [LICENSE](./LICENSE).
