# windows-control-mcp

MCP server that lets AI agents see and control the whole Windows desktop: screen, mouse, keyboard, windows and the controls inside any app, across multiple monitors. Written in Rust, one `.exe`.

> There are no per-app permission prompts. A connected agent can see and click everything on your screen.

## Install

Requires Rust 1.88+ (`x86_64-pc-windows-msvc`) and Visual Studio Build Tools with C++.

```powershell
git clone https://github.com/KhaiHuynhVN/windows-control-mcp.git
cd windows-control-mcp
cargo install --path . --locked
```

Claude Code:

```powershell
claude mcp add --scope user windows-control -- windows-control-mcp
```

Other clients:

```json
{
  "mcpServers": {
    "windows-control": { "command": "windows-control-mcp" }
  }
}
```

The `.exe` needs nothing else to run. On another 64-bit PC with Windows 10 (version 2004 or later) or Windows 11, copy it over and use its full path as the command. If it was downloaded from the internet, run `Unblock-File` on it once, so that the apps it opens start just like those you open yourself.

## You stay in charge

The pointer turns orange while the agent is in control.

| You | The agent |
|---|---|
| use the mouse or keyboard | waits until you stop, then continues |
| press `Esc` | stops at once and releases every key and button |
| switch to another window, or click into the app while it types | stops and reports how much was typed |
| press `Ctrl+Alt+Esc` | is blocked until you press it again |

To control an app that runs as administrator, the server asks for the same rights through the Windows UAC prompt. If you turned UAC prompts off, Windows grants them without asking.

## Tools

### `look`

Returns a screenshot with a view id such as `v3`. Send coordinates back together with the id of the image they were read from.

| Parameter | Value |
|---|---|
| `target` | `screen` (default), `all`, `monitor:2`, `active`, `taskbar`, a window id, title or process name, an element id |
| `region`, `view` | zoom into `[x, y, width, height]` of an earlier image |
| `include` | `image`, `elements`, `ocr`, `content` (a document or a table), `windows`, `clipboard` |
| `find` | keep only matching elements or lines, and list elements that are scrolled out of sight |
| `start` | continue a long `content` from this character |
| `detail` | `low`, `normal`, `high` |

### `act`

Runs a list of steps, stops at the first failure and returns a fresh image once the app has finished reacting: no loading sign turns and the command started in a terminal has ended. It also tells how much of the picture changed since the last step.

| Group | Actions |
|---|---|
| Mouse | `move`, `click`, `mouse_down`, `mouse_up`, `drag`, `scroll` |
| Keyboard | `type`, `key`, `key_down`, `key_up` |
| Controls, without the mouse | `invoke`, `set_value`, `toggle`, `expand`, `collapse`, `select`, `reveal`, `focus` |
| Waiting | `wait`, `wait_stable`, `wait_for` |
| Windows | `open`, `activate`, `close`, `minimize`, `maximize`, `restore`, `place` |
| Other | `copy`, `look`, `elevate` |

`at` takes `[x, y]`, an element id such as `e12`, or a label such as `Save`. Every step also accepts `when`, `until`, `times` and `optional`.

- A label also finds controls, files and list items that are scrolled out of sight. If several controls fit, nothing is pressed and the answer lists them.
- `set_value` chooses an item of a drop-down list by its name.
- `copy` puts `text`, `files`, a `picture` or a `region` of the screen on the clipboard. `look` can save the image with `save_as`.

Steps stay in the window the agent looked at, opened or activated. If that window closes, the next step stops instead of landing in another app.

Set `human_mouse` to `true` and the mouse moves beautifully as it travels.

```json
{
  "steps": [
    { "do": "open", "app": "notepad" },
    { "do": "type", "text": "Hello" },
    { "do": "key", "keys": "ctrl+s" },
    { "do": "wait_for", "until": { "active": "Save As" } }
  ],
  "observe": "active"
}
```

### `watch`

Returns the moments when the picture changed and the windows that opened or closed. `mode` is `now` (default), or `start`, `read` and `stop` to record in the background.

`read` with `seconds` waits until something has changed since the last read and stands still again. If nothing changed, it returns no image.

### `show_text`

Shows text in a panel on top of every window, like a teleprompter. Clicks go through it, and Windows leaves it out of screenshots, recordings and screen sharing.

| Parameter | Value |
|---|---|
| `text` | replaces the text that is there; leave it out to take the text away |
| `place` | `top` (default), `center`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`, `bottom_right` |
| `monitor` | number of the monitor, default the main one |
| `width_percent`, `height_percent` | the most room the panel may take, default 50 and 35 |
| `font_size`, `opacity` | default 26 and 0.85 |
| `words_per_minute` | speed of a text that is too long for the panel and scrolls, default 180 |

The text disappears when the server stops.

To have the agent answer whatever comes up in one place:

1. `{ "mode": "start", "region": [x, y, width, height] }` with `watch`, once.
2. `{ "mode": "read", "seconds": 60, "frames": 1 }` with `watch`, again and again.
3. `{ "text": "..." }` with `show_text`, whenever there is something to answer.

## Limits

- UAC prompts, the lock screen and copy-protected content cannot be captured or controlled.
- A window that blocks screenshots is missing from the picture, but its elements can still be read and used.
- A camera pointed at the screen still sees the text of `show_text`.
- You and the agent share one mouse pointer.
- When an app waits for the network and shows no sign of it, `act` cannot tell that it has not finished; it only reports how little of the picture changed.
- `ocr` reads only the languages installed in Windows.
