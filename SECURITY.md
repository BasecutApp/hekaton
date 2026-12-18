# Security

Hekaton drives the real mouse, keyboard and windows of the machine it runs on, and reads any window's text and pictures. Treat it like a remote desktop that an AI model holds the keys to. The `Safety` section of README.md lists the guards (acknowledgement, the allowed-apps list, the hard-to-undo click guard, the stop keys (Shift+Esc, then Ctrl+Alt+Shift+F12 as the fallback that also resumes), `read_only`, the action log).

## The token

The daemon accepts a call only with its token. Any program running as you on this machine can read the token file and get the same power as the agent you connected. That includes anything you install.

## Allowed apps

An allowed-apps list set by the owner (`HEKATON_ONLY_APPS`, or `only_apps` in `config.json`) is a ceiling. A call may name its own `only_apps` to narrow it to fewer apps or one window, never to widen it: a call that names an app outside the owner's list, or sends an empty list, is refused before anything runs. With no owner list, a call's own list is the limit for that call.

## Local files and developer tools

Two owner settings, both off by default, close routes a person may take but an owner may not want an agent to take. `block_local_files` refuses local file addresses in a browser (`file:`, drive and share paths, typed into a browser window or sent to `goto` or `open_app`). `block_dev_tools` refuses the browser's developer tools and page source (F12, Ctrl+Shift+I/J/C/K, Ctrl+U, the Mac equivalents, `view-source:`). Both come from the environment or `config.json`, never from a call. They look at what is typed and pressed, the way a person would see it; they do not stop a program the agent runs through its own shell.

## Installing software

`open_app` refuses installers, scripts and downloaded apps in every profile except `open`, so installing software stays with the owner.

## The "AI is driving" sign and the stop key

While Hekaton acts, and for 1.5 s after, Windows shows a sign on the monitor it acts on, and the mouse pointer becomes the Hekaton pointer. The sign's windows are marked "exclude from capture", so neither Hekaton's own screenshots nor screen recorders, screen sharing or remote-desktop tools (Parsec included) show them; the person at the PC does see them. The pointer is not part of Hekaton's screenshots, but recorders and remote viewers draw it, so they see the Hekaton pointer. On Windows older than 10 version 2004 no sign is shown.

The stop on macOS is Control+Option+Shift+F12, which also resumes. The rest of this section is about Windows.

The stop on Windows: pressing Shift+Esc while Hekaton acts pauses it, like Ctrl+Alt+Shift+F12, which stays as the fallback and is the key that resumes. By default Hekaton installs no keyboard hook. Shift+Esc is a Windows hotkey (`RegisterHotKey`), registered only while the sign is up (while Hekaton acts, plus the 1.5 s hold) and released when it goes down; Windows tells Hekaton about that one key combination and nothing else. For an unsigned program this matters: a low-level keyboard hook sees every key press on the desktop, which is how a keylogger works, and antivirus tools may flag it. Two limits, both from how Windows hotkeys work. First, while Hekaton drives, Shift+Esc does not reach the app in front: Windows gives it to Hekaton instead (in Chrome, Edge and other Chromium browsers Shift+Esc opens the browser's task manager, so that shortcut does nothing while Hekaton drives). Second, Windows does not say who pressed a hotkey, so Hekaton cannot tell its own Shift+Esc from a person's. It ignores a Shift+Esc that comes within 250 ms of its own press of Esc. If the AI is asked to press Shift+Esc itself, the press goes to Hekaton, not to the app; it is ignored as Hekaton's own, so Hekaton does not stop and the app sees nothing.

Other stops an owner can pick in `stop_key`: `esc3` (Esc 3 times within 1 second) and `esc_hold` (Esc held 1 second) need a low-level keyboard hook (`WH_KEYBOARD_LL`). Hekaton then installs it only while the sign is up and removes it when the sign goes down; it reads only whether a key is Esc, keeps nothing, writes nothing to disk and passes every key on to the app. In those modes Hekaton tags its own key presses, so the AI pressing Esc never stops itself, and presses from a remote person (Parsec) do count. `pause` uses a hotkey like Shift+Esc, and `off` leaves only Ctrl+Alt+Shift+F12.

Hand-back (`hand_back`, owner setting): the moment a person moves the mouse more than 3 pixels, clicks or scrolls while Hekaton acts, or within 20 seconds of its last step, Hekaton stops, the same stop as Shift+Esc, and stays stopped until it is resumed. This needs a low-level mouse hook (`WH_MOUSE_LL`), installed when Hekaton starts acting and removed 20 seconds after its last step. It looks only at the kind of event, the pointer's position and Hekaton's own tag, keeps nothing, writes nothing to disk and passes every event on. Hekaton's own mouse input carries its tag and never counts; input from remote tools such as Parsec does count. `hand_back = all` also hears key presses (not modifier keys alone, and not chords with Ctrl, Alt or Win) and adds a low-level keyboard hook for the same time, so it is not the default. `hand_back = off` installs neither.

Owner settings, from the environment or `config.json`, never from a call: `driving_sign` (`hands` or `off`), `driving_cursor` (`true` or `false`), `stop_key` (`shift_esc` (default), `esc3`, `esc_hold`, `pause` or `off`), `driving_sign_capture` (`hidden` or `visible`), `hand_back` (`mouse` (default), `all` or `off`).

`driving_sign_capture = visible` is a demo and recording switch, off by default and owner-only (environment `HEKATON_DRIVING_SIGN_CAPTURE` or `config.json`; a call cannot set it; any other value means `hidden`). It leaves the sign's windows unmarked, so screen recorders, Parsec and Hekaton's own screenshots show the sign. That means the AI sees the sign in its pictures, and the sign can cover what it is looking at. Use it for design review and labelled film shots only, never for timed or benchmark runs. While it is on, the daemon log and `hekaton doctor` say so on every start.

## Bind address

By default the daemon listens on 127.0.0.1 only. Listening on any other address needs two settings on purpose: `bind` (or `HEKATON_BIND`) and `allow_remote_bind` (or `HEKATON_ALLOW_REMOTE_BIND=1`). Once it listens beyond loopback, the token is the only thing between the network and this desktop: anything that can reach the port and holds the token can drive it. Use it only on a network you control, and prefer a tunnel that ends on loopback.

## Remote mode

When the bind address is not loopback, or `remote_caller` is set, the calling process cannot be identified from this machine. The guard that refuses the windows of whatever is driving Hekaton (so an agent cannot click its own approval prompts) is then off. Only `protect_processes` is enforced for that purpose. The daemon prints a warning that names the protected processes when it starts in this mode. Add the program that drives Hekaton, and anything that shows its approvals, to `protect_processes`.

## Reporting a problem

Open a private security advisory on the GitHub repository, not a public issue.
