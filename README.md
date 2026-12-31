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

An orange outline surrounds the pointer while the agent is in control. Only you see it: screenshots, recordings and screen sharing show the normal pointer.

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

Set `human_keyboard` to `true` and text is typed key by key in the uneven rhythm of a person. On-screen keyboards and key viewers show every key. `ms` sets how long the typing takes.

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

Returns the moments when the picture changed and the windows that opened or closed. `mode` is `now` (default), or `start`, `read` and `stop` to record in the background, or `ring` and `ring_off` to let you [ring for the agent](#ring-for-the-agent).

`read` with `seconds` waits until something has changed since the last read and stands still again. If nothing changed, it returns no image.

### `show_text`

Shows text in a panel on top of every window, like a teleprompter. Clicks go through it, and Windows leaves it out of screenshots, recordings and screen sharing.

| Parameter | Value |
|---|---|
| `text` | replaces the text that is there; leave it out to take the text away |
| `place` | `top` (default), `center`, `bottom`, `left`, `right`, `top_left`, `top_right`, `bottom_left`, `bottom_right` |
| `monitor` | number of the monitor, default the main one |
| `width_percent`, `height_percent` | the most room the panel may take, default 50 and 35 |
| `font_size` | default 16 |
| `opacity` | how solid the background is, 0 to 1; default 0: only a dark edge hugs the letters and the screen shows through everywhere else |
| `words_per_minute` | for a script to read aloud: a text that is too long for the panel scrolls by itself at this speed, usually 180 |

| Press | To |
|---|---|
| `Ctrl+Alt+]` | turn to the next page of a text that is too long for the panel |
| `Ctrl+Alt+[` | turn back; a scrolling script goes on from there after 2 seconds |
| <code>Ctrl+Alt+`</code> | hide the text, for example before you take a photo of the screen, and again to bring it back |

While the text is hidden, a scrolling script waits and new texts stay hidden too.

The text disappears when the server stops.

### Ring for the agent

Tell the agent to wait for your ring, then work as usual. It looks at your screen only when you ring, and answers on the screen.

1. Hold `Ctrl` or `Alt` and left-click 3 times quickly on what you want answered.
2. The screen says `Đang xem…`, then the answer takes its place.

The clicks also reach the app below, so ring on a text or an empty place, not on a link or a button.

The agent gets a picture of that monitor, the place you clicked and the text there. A ring while the agent is busy waits for its next turn. If several agents wait, the one that started to wait last answers.

The agent does this with `{ "mode": "ring" }` of `watch` and `{ "text": "..." }` of `show_text`, again and again. `{ "mode": "ring_off" }` ends it.

## Limits

- UAC prompts, the lock screen and copy-protected content cannot be captured or controlled.
- A window that blocks screenshots is missing from the picture, but its elements can still be read and used.
- A camera pointed at the screen, or a projector that mirrors it, still shows the text of `show_text` and the orange outline.
- `human_keyboard` sends characters that the current keyboard layout does not have, such as emoji, without a key press.
- A ring on the window of an app that runs as administrator is not heard; ring on another window.
- You and the agent share one mouse pointer.
- When an app waits for the network and shows no sign of it, `act` cannot tell that it has not finished; it only reports how little of the picture changed.
- `ocr` reads only the languages installed in Windows.
