pub const INSTRUCTIONS: &str = "\
Full control of this Windows PC, for any app. Work in a loop: look, act with several steps at once, \
then read the image that act returns.
- Point at what you see: [x, y] in the image, or the text on it like \"Save\". If several controls fit a \
text, nothing is pressed and you get their ids.
- Before clicking something small, zoom in with region and click in the enlarged image.
- Read documents and tables with include=[\"content\"] instead of from images.
- Ask for include=[\"elements\"] only when the image is not enough: icons without text, states, or with \
find for something that is scrolled out of sight. It is slow in some large apps, and canvases, games and \
remote desktops have none.
- Do not sleep blindly: act returns its image once the app has stopped working on your last step. If it \
says that almost nothing changed since that step, the app may be waiting for something, or the step \
missed: use wait_for, or look again.
- To answer the user on the screen whenever they need it, call watch with mode=ring. It waits until they \
hold Ctrl or Alt and left-click 3 times quickly, then returns what they point at: in one message, first \
answer with show_text, then call watch with mode=ring again. Go on like this until they tell you to stop, \
then use mode=ring_off.
- For an app that runs as administrator, act asks for administrator rights through the UAC prompt of \
Windows, which only the user can accept.
- The user is in charge. Esc cancels a running act: stop and ask them how to go on. While they use the \
mouse or keyboard, act waits. If they click elsewhere while you type, act stops and tells how much was \
typed. Ctrl+Alt+Esc blocks all input until they press it again.";

pub const LOOK_DESCRIPTION: &str = "\
See the Windows desktop. Returns an image and, on request, the controls of a window, text recognized \
in the pixels, the text of a document, the open windows or the clipboard.
Every image has a view id like v3. Coordinates read from that image go back to look or act together \
with its view id, so clicking inside an enlarged region is exact. A window behind others is captured \
without raising it.";

pub const ACT_DESCRIPTION: &str = "\
Control the mouse, keyboard, windows and apps. Put every step you can foresee into one call: they run \
in order, stop at the first failure, and end with a fresh image of the same area, telling how much of it \
changed since the last step that can show something.
Mouse: move(at or by, ms), click(at, button, count, mods), mouse_down / mouse_up(at, button), \
drag(at, to or path, button, mods, ms), scroll(at, dy, dx, mods).
Keyboard: type(text, at, replace, method), key(keys, ms), key_down / key_up(keys).
Controls, without moving the mouse, at = element id or label: invoke, set_value(value), toggle, \
expand, collapse, select, reveal, focus. set_value also chooses an item of a drop-down list by its name.
A label also finds a control, file or list item that is scrolled out of sight, and act scrolls to it.
Waiting: wait(ms), wait_stable(quiet_ms, region) until nothing changes, no loading sign turns and the \
commands started in a terminal have ended, wait_for(until).
Windows: open(app, args, folder, admin), activate, close, minimize, maximize, restore, place(rect).
Other: copy(text, files, picture or region) fills the clipboard, look(region or window, save_as) adds an \
image in the middle, elevate asks the user for administrator rights.
Every step also accepts when, until, times and optional.
Example: {\"steps\":[{\"do\":\"open\",\"app\":\"notepad\"},{\"do\":\"type\",\"text\":\"Hello\"},\
{\"do\":\"key\",\"keys\":\"ctrl+s\"},{\"do\":\"wait_for\",\"until\":{\"active\":\"Save As\"}}],\
\"observe\":\"active\"}";

pub const WATCH_DESCRIPTION: &str = "\
See what happens over time: loading, animation, video, progress, dialogs that pop up. Returns the \
moments when the picture changed, with their times, and the windows that opened or closed.
mode=start keeps recording in the background, so a later mode=read tells what happened while you were \
thinking or acting. With seconds, mode=read waits for the next change and returns no image if none came.
mode=ring waits, for hours if need be, until the user rings for you: they hold Ctrl or Alt and left-click 3 \
times quickly on what they want answered. It returns their whole monitor as it was at that moment, where \
they clicked and the text there. The screen tells them that you are looking until your show_text comes. A \
ring while you are busy waits for your next mode=ring. If this call goes on in the background, end your \
turn, the ring wakes you: answer from the text when it is enough, open the image only when it is not.";

pub const SHOW_TEXT_DESCRIPTION: &str = "\
Show text to the user in a panel on top of every window, like a teleprompter: answers, notes, a script to \
read aloud. Each call replaces the text of the last one, a call without text takes it away.
A text that is too long for its area gets pages and waits: the user turns them with Ctrl+Alt+] and \
Ctrl+Alt+[. Only with words_per_minute, for a script, it scrolls by itself.
The screen shows through the panel and clicks go through it. Windows leaves it out of screenshots and \
recordings, so look does not show it either. The user hides it, and brings it back, with Ctrl+Alt+`; until \
they bring it back or ring for you, new texts stay hidden too.";
